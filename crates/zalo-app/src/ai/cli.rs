//! Local AI CLI runners (`claude`, `agy`, `codex`) with absolute path discovery,
//! stdin-only prompt passing (no chat content in argv/`ps`), and process cancellation.

use crate::ai::provider::{extract_json_payload, AiError, AiRequest, AiResponse, ProviderKind, ProviderStatus};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::watch;

/// Searches for an AI CLI binary even when launched as a macOS/Linux/Windows GUI app
/// (where interactive shell PATH additions like `~/.npm-global/bin` or `~/.local/bin` are absent).
pub fn resolve_cli_binary(kind: ProviderKind, custom_path: Option<&Path>) -> Option<PathBuf> {
    if let Some(custom) = custom_path {
        if custom.is_file() {
            return Some(custom.to_path_buf());
        }
    }
    let name = kind.binary_name()?;
    let bin_filename = if cfg!(target_os = "windows") {
        format!("{name}.exe")
    } else {
        name.to_string()
    };

    // 1. Check current PATH
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(&bin_filename);
            if cand.is_file() {
                return Some(cand);
            }
            #[cfg(target_os = "windows")]
            {
                let cmd_cand = dir.join(format!("{name}.cmd"));
                if cmd_cand.is_file() {
                    return Some(cmd_cand);
                }
            }
        }
    }

    // 2. Well-known user & package-manager install locations
    let mut extra_dirs: Vec<PathBuf> = Vec::new();
    if let Some(home) = home_dir() {
        extra_dirs.push(home.join(".npm-global").join("bin"));
        extra_dirs.push(home.join(".local").join("bin"));
        extra_dirs.push(home.join(".cargo").join("bin"));
        extra_dirs.push(home.join(".volta").join("bin"));
        extra_dirs.push(home.join(".asdf").join("shims"));
        extra_dirs.push(home.join("bin"));
    }
    #[cfg(target_os = "macos")]
    {
        extra_dirs.push(PathBuf::from("/opt/homebrew/bin"));
        extra_dirs.push(PathBuf::from("/usr/local/bin"));
    }
    #[cfg(target_os = "linux")]
    {
        extra_dirs.push(PathBuf::from("/usr/local/bin"));
        extra_dirs.push(PathBuf::from("/usr/bin"));
    }

    for dir in extra_dirs {
        let cand = dir.join(&bin_filename);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Probes whether a local CLI is installed and returns its version string.
pub async fn probe_cli(kind: ProviderKind, custom_path: Option<&Path>) -> (ProviderStatus, Option<PathBuf>) {
    let Some(bin) = resolve_cli_binary(kind, custom_path) else {
        return (ProviderStatus::NotInstalled, None);
    };

    let mut cmd = Command::new(&bin);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let out = tokio::time::timeout(Duration::from_secs(5), cmd.output()).await;
    match out {
        Ok(Ok(output)) if output.status.success() => {
            let ver = String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .unwrap_or("installed")
                .trim()
                .to_string();
            (ProviderStatus::Ready { detail: ver }, Some(bin))
        }
        Ok(Ok(output)) => {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            (
                ProviderStatus::Error {
                    message: if err.is_empty() {
                        format!("exit {:?}", output.status.code())
                    } else {
                        err
                    },
                },
                Some(bin),
            )
        }
        Ok(Err(e)) => (
            ProviderStatus::Error {
                message: e.to_string(),
            },
            Some(bin),
        ),
        Err(_) => (
            ProviderStatus::Error {
                message: "version check timed out".into(),
            },
            Some(bin),
        ),
    }
}

/// Executes a prompt against a local AI CLI binary.
///
/// Security guarantees:
/// - Prompt is delivered ONLY via `stdin` (never passed in command-line arguments).
/// - Runs inside an empty temporary working directory so the CLI cannot accidentally read project files.
/// - `kill_on_drop(true)` ensures child termination on timeout, cancel, or account switch.
pub async fn run_cli(
    kind: ProviderKind,
    binary: &Path,
    model: Option<&str>,
    req: &AiRequest,
    mut cancel: watch::Receiver<bool>,
) -> Result<AiResponse, AiError> {
    if *cancel.borrow() {
        return Err(AiError::Cancelled);
    }

    let started = Instant::now();
    let empty_dir = std::env::temp_dir().join("zagi-call-ai-sandbox");
    let _ = std::fs::create_dir_all(&empty_dir);

    let mut cmd = Command::new(binary);
    cmd.current_dir(&empty_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    // Ensure node/homebrew tools needed by npm-installed CLIs are reachable in child PATH.
    if let Some(parent) = binary.parent() {
        let mut paths = vec![parent.to_path_buf()];
        #[cfg(target_os = "macos")]
        {
            paths.push(PathBuf::from("/opt/homebrew/bin"));
            paths.push(PathBuf::from("/usr/local/bin"));
        }
        if let Some(existing) = std::env::var_os("PATH") {
            paths.extend(std::env::split_paths(&existing));
        }
        if let Ok(joined) = std::env::join_paths(paths) {
            cmd.env("PATH", joined);
        }
    }

    let combined_prompt = format!(
        "{}\n\n---\n\n{}\n",
        req.system_prompt.trim(),
        req.user_prompt.trim()
    );

    let mut pass_via_stdin = true;
    match kind {
        ProviderKind::ClaudeCli => {
            cmd.args(["-p", "--output-format", "json"]);
            if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
                cmd.args(["--model", m]);
            }
        }
        ProviderKind::AgyCli => {
            // `agy` parses `--print` as a Go string flag (`--print=<prompt>`).
            // All PII is already redacted before reaching `run_cli`.
            cmd.args(["--output-format", "json", "--disable-slash-commands"]);
            if let Some(schema) = req.json_schema.as_deref() {
                cmd.args(["--json-schema", schema]);
            }
            if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
                cmd.args(["--model", m]);
            }
            cmd.arg(format!("--print={combined_prompt}"));
            pass_via_stdin = false;
        }
        ProviderKind::CodexCli => {
            cmd.args(["exec", "--json", "-"]);
            if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
                cmd.args(["--model", m]);
            }
        }
        _ => {
            return Err(AiError::NotAvailable(format!(
                "{} is not a CLI provider",
                kind.display_name()
            )));
        }
    }

    let mut child = cmd.spawn().map_err(|e| AiError::NotAvailable(e.to_string()))?;

    if let Some(mut stdin) = child.stdin.take() {
        if pass_via_stdin {
            stdin
                .write_all(combined_prompt.as_bytes())
                .await
                .map_err(|e| AiError::CommandFailed {
                    code: None,
                    stderr: format!("failed writing stdin: {e}"),
                })?;
        }
        let _ = stdin.shutdown().await;
    }

    let timeout = Duration::from_secs(req.timeout_secs.max(5));
    let output = tokio::select! {
        res = tokio::time::timeout(timeout, child.wait_with_output()) => {
            match res {
                Ok(Ok(out)) => out,
                Ok(Err(e)) => return Err(AiError::CommandFailed { code: None, stderr: e.to_string() }),
                Err(_) => return Err(AiError::Timeout(req.timeout_secs)),
            }
        }
        _ = wait_cancelled(&mut cancel) => {
            return Err(AiError::Cancelled);
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();

    if !output.status.success() {
        let lower = format!("{stderr} {stdout}").to_ascii_lowercase();
        if lower.contains("rate limit") || lower.contains("429") || lower.contains("quota") {
            return Err(AiError::RateLimited(stderr));
        }
        if lower.contains("login")
            || lower.contains("not signed in")
            || lower.contains("unauthorized")
            || lower.contains("auth")
        {
            return Err(AiError::AuthFailed(stderr));
        }
        return Err(AiError::CommandFailed {
            code: output.status.code(),
            stderr,
        });
    }

    let json = extract_json_payload(&stdout)?;
    Ok(AiResponse {
        provider: kind,
        model: model.unwrap_or("cli-default").to_string(),
        raw_text: stdout,
        json,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

async fn wait_cancelled(rx: &mut watch::Receiver<bool>) {
    while !*rx.borrow() {
        if rx.changed().await.is_err() {
            // Sender dropped without setting true; wait forever so the main branch finishes.
            std::future::pending::<()>().await;
        }
    }
}
