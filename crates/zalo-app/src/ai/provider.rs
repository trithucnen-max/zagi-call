//! Core types and traits for Zagi Call's AI Relationship Intelligence layer.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;

/// Supported AI execution backends (local subscription CLIs first, BYOK HTTP APIs as fallback).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    ClaudeCli,
    AgyCli,
    CodexCli,
    AnthropicApi,
    OpenAiApi,
    GeminiApi,
}

impl ProviderKind {
    /// Default priority order: local CLIs first (use machine's existing subscriptions), then BYOK APIs.
    pub fn default_priority() -> Vec<Self> {
        vec![
            Self::ClaudeCli,
            Self::AgyCli,
            Self::CodexCli,
            Self::AnthropicApi,
            Self::OpenAiApi,
            Self::GeminiApi,
        ]
    }

    pub fn is_cli(self) -> bool {
        matches!(self, Self::ClaudeCli | Self::AgyCli | Self::CodexCli)
    }

    pub fn binary_name(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCli => Some("claude"),
            Self::AgyCli => Some("agy"),
            Self::CodexCli => Some("codex"),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::ClaudeCli => "Claude Code CLI",
            Self::AgyCli => "Antigravity CLI (agy)",
            Self::CodexCli => "Codex CLI (ChatGPT)",
            Self::AnthropicApi => "Anthropic API",
            Self::OpenAiApi => "OpenAI API",
            Self::GeminiApi => "Gemini API",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCli => "claude_cli",
            Self::AgyCli => "agy_cli",
            Self::CodexCli => "codex_cli",
            Self::AnthropicApi => "anthropic_api",
            Self::OpenAiApi => "openai_api",
            Self::GeminiApi => "gemini_api",
        }
    }
}

/// Availability status shown in Settings -> AI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ProviderStatus {
    Ready { detail: String },
    NotInstalled,
    NotSignedIn,
    NoApiKey,
    Error { message: String },
}

impl ProviderStatus {
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }
}

/// Snapshot of a provider's probe result for UI rendering.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProviderProbe {
    pub kind: ProviderKind,
    pub label: String,
    pub status: ProviderStatus,
    pub resolved_path: Option<PathBuf>,
}

/// Persistent AI configuration (API keys are stored encrypted separately via `vault`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiConfig {
    pub enabled: bool,
    pub priority: Vec<ProviderKind>,
    /// Optional user-specified absolute binary paths overriding auto-discovery.
    pub cli_paths: HashMap<ProviderKind, PathBuf>,
    /// Optional model overrides per provider.
    pub models: HashMap<ProviderKind, String>,
    /// Default timeout in seconds for a single AI completion call.
    pub timeout_secs: u64,
    /// Prefer HTTP API over CLI for background scheduled digests.
    pub prefer_api_for_scheduled: bool,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            priority: ProviderKind::default_priority(),
            cli_paths: HashMap::new(),
            models: HashMap::new(),
            timeout_secs: 90,
            prefer_api_for_scheduled: false,
        }
    }
}

/// Input to an AI provider.
#[derive(Clone, Debug)]
pub struct AiRequest {
    pub system_prompt: String,
    pub user_prompt: String,
    /// Optional JSON schema string passed to providers that support structured output.
    pub json_schema: Option<String>,
    pub max_tokens: u32,
    pub timeout_secs: u64,
}

impl AiRequest {
    pub fn new(system_prompt: impl Into<String>, user_prompt: impl Into<String>) -> Self {
        Self {
            system_prompt: system_prompt.into(),
            user_prompt: user_prompt.into(),
            json_schema: None,
            max_tokens: 2048,
            timeout_secs: 90,
        }
    }
}

/// Output from an AI provider.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiResponse {
    pub provider: ProviderKind,
    pub model: String,
    pub raw_text: String,
    pub json: Value,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiError {
    NotAvailable(String),
    Timeout(u64),
    Cancelled,
    InvalidJson(String),
    RateLimited(String),
    AuthFailed(String),
    CommandFailed { code: Option<i32>, stderr: String },
    HttpFailed { status: u16, body: String },
    AllProvidersFailed(Vec<(ProviderKind, String)>),
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAvailable(m) => write!(f, "provider unavailable: {m}"),
            Self::Timeout(s) => write!(f, "timed out after {s}s"),
            Self::Cancelled => write!(f, "request cancelled"),
            Self::InvalidJson(m) => write!(f, "invalid JSON output: {m}"),
            Self::RateLimited(m) => write!(f, "rate limited: {m}"),
            Self::AuthFailed(m) => write!(f, "authentication failed: {m}"),
            Self::CommandFailed { code, stderr } => {
                write!(f, "CLI exited with {code:?}: {}", truncate(stderr, 200))
            }
            Self::HttpFailed { status, body } => {
                write!(f, "HTTP {status}: {}", truncate(body, 200))
            }
            Self::AllProvidersFailed(attempts) => {
                let summary: Vec<String> = attempts
                    .iter()
                    .map(|(k, e)| format!("{}: {}", k.display_name(), e))
                    .collect();
                write!(f, "all AI providers failed: {}", summary.join(" | "))
            }
        }
    }
}

impl std::error::Error for AiError {}

pub(crate) fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

/// Extracts the best JSON object from raw model text, handling:
/// - direct JSON,
/// - markdown ```json fences,
/// - CLI envelope objects (`{"result": "..."}` / `{"response": "..."}`),
/// - multiple concatenated JSON objects (e.g. `{...}\n{}\n{...}` emitted by `agy --json-schema`).
pub fn extract_json_payload(raw: &str) -> Result<Value, AiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AiError::InvalidJson("empty output".into()));
    }

    // 1. Direct single JSON parse
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        return unwrap_cli_envelope(val);
    }

    // 2. Markdown code fence ```json ... ``` or ``` ... ```
    if let Some(start) = trimmed.find("```") {
        let after_fence = &trimmed[start + 3..];
        let body_start = after_fence.find('\n').map(|i| i + 1).unwrap_or(0);
        let body = &after_fence[body_start..];
        if let Some(end) = body.find("```") {
            let candidate = body[..end].trim();
            if let Ok(val) = extract_json_payload(candidate) {
                return Ok(val);
            }
        }
    }

    // 3. Stream-scan all valid JSON objects embedded in `trimmed` and pick the richest one.
    if let Some(best) = find_best_embedded_json_object(trimmed) {
        return unwrap_cli_envelope(best);
    }

    Err(AiError::InvalidJson(truncate(trimmed, 160)))
}

/// Scans `text` for all valid top-level JSON objects (even when concatenated like `{...}\n{}\n{...}`
/// or surrounded by prose) and returns the highest-scoring object.
fn find_best_embedded_json_object(text: &str) -> Option<Value> {
    let mut best: Option<(usize, Value)> = None;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let mut stream =
                serde_json::Deserializer::from_str(&text[i..]).into_iter::<Value>();
            if let Some(Ok(val)) = stream.next() {
                if let Some(obj) = val.as_object() {
                    let mut score = obj.len();
                    for important in [
                        "summary",
                        "key_points",
                        "commitments",
                        "answer",
                        "relationship_summary",
                    ] {
                        if obj.contains_key(important) {
                            score += 10;
                        }
                    }
                    if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                        best = Some((score, val));
                    }
                }
                let consumed = stream.byte_offset().max(1);
                i += consumed;
                continue;
            }
        }
        i += 1;
    }
    best.map(|(_, v)| v)
}

fn unwrap_cli_envelope(val: Value) -> Result<Value, AiError> {
    // Claude Code / agy `--output-format json` wraps the assistant text inside `result` or `response`.
    if let Some(obj) = val.as_object() {
        // Detect explicit CLI error envelopes (e.g. agy `{"status":"ERROR","error":"..."}`).
        if obj.get("status").and_then(|v| v.as_str()) == Some("ERROR") {
            let err_msg = obj
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("CLI returned status=ERROR")
                .to_string();
            return Err(AiError::CommandFailed {
                code: None,
                stderr: err_msg,
            });
        }
        let is_cli_envelope = obj.contains_key("conversation_id")
            || obj.contains_key("num_turns")
            || obj.contains_key("duration_seconds")
            || obj.get("type").and_then(|v| v.as_str()) == Some("result");

        for key in ["result", "response", "text", "output"] {
            if let Some(Value::String(inner)) = obj.get(key) {
                let inner_trim = inner.trim();
                if inner_trim.is_empty() {
                    continue;
                }
                // Try extracting a JSON object from anywhere inside the inner string first.
                if let Ok(parsed) = extract_json_payload(inner_trim) {
                    return Ok(parsed);
                }
                // If this was a CLI envelope containing plain prose (not JSON), preserve it as
                // both `summary` and `answer` so callers never receive an empty default struct.
                if is_cli_envelope {
                    return Ok(serde_json::json!({
                        "summary": inner_trim,
                        "answer": inner_trim,
                    }));
                }
            }
        }
    }
    Ok(val)
}
