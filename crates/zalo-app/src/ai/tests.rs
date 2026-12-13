use super::http::{decrypt_api_keys, encrypt_api_keys};
use super::provider::{extract_json_payload, AiConfig, AiError, AiRequest, ProviderKind};
use super::router::ProviderRouter;
use std::collections::HashMap;
use tokio::sync::watch;

#[test]
fn extract_json_handles_raw_fenced_and_cli_envelope() {
    let raw = r#"{"summary":"ok","key_points":["a"]}"#;
    let v = extract_json_payload(raw).expect("raw json");
    assert_eq!(v["summary"], "ok");

    let fenced = "Here is the result:\n```json\n{\"summary\":\"fenced\"}\n```\n";
    let v2 = extract_json_payload(fenced).expect("fenced json");
    assert_eq!(v2["summary"], "fenced");

    let claude_envelope = r#"{"type":"result","result":"```json\n{\"summary\":\"wrapped\"}\n```"}"#;
    let v3 = extract_json_payload(claude_envelope).expect("envelope json");
    assert_eq!(v3["summary"], "wrapped");

    // Multi-JSON output emitted by `agy --output-format json --json-schema`
    let agy_multi = r#"{"conversation_id":"c1","status":"SUCCESS","response":"{\"summary\":\"first\",\"key_points\":[\"a\"]}\n{}\n{\"summary\":\"second\",\"key_points\":[\"a\",\"b\"],\"commitments\":[]}"}"#;
    let v4 = extract_json_payload(agy_multi).expect("agy multi json");
    assert_eq!(v4["summary"], "second");
    assert_eq!(v4["key_points"].as_array().unwrap().len(), 2);

    assert!(matches!(
        extract_json_payload("not json at all"),
        Err(AiError::InvalidJson(_))
    ));
}

#[test]
fn api_keys_vault_encryption_roundtrip_and_tamper_detection() {
    let master = [0x42u8; 32];
    let wrong_master = [0x99u8; 32];
    let mut keys = HashMap::new();
    keys.insert(ProviderKind::AnthropicApi, "sk-ant-test-123".into());
    keys.insert(ProviderKind::OpenAiApi, "sk-openai-test-456".into());

    let blob = encrypt_api_keys(&master, &keys).expect("encrypt");
    assert!(!blob.contains("sk-ant-test-123"));

    let restored = decrypt_api_keys(&master, &blob).expect("decrypt");
    assert_eq!(restored, keys);

    assert!(decrypt_api_keys(&wrong_master, &blob).is_err());
}

#[cfg(unix)]
fn write_mock_script(dir: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write mock");
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).expect("chmod");
    path
}

#[cfg(unix)]
#[tokio::test]
async fn router_falls_back_on_cli_failure_and_reads_prompt_from_stdin() {
    let dir = std::env::temp_dir().join(format!("zagi-ai-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);

    let fail_cli = write_mock_script(&dir, "fail_cli.sh", "echo 'rate limit 429' >&2\nexit 1");
    let ok_cli = write_mock_script(
        &dir,
        "ok_cli.sh",
        r#"
# AgyCli passes prompt via --print=<prompt>
ARGS="$*"
case "$ARGS" in
  *"--print="*"SECRET_PROMPT_MARKER"*)
    printf '{"response":"{\\"summary\\":\\"from_agy_ok\\",\\"argv_count\\":%d}"}\n' "$#"
    ;;
  *)
    echo "missing --print prompt: $ARGS" >&2
    exit 2
    ;;
esac
"#,
    );

    let mut cfg = AiConfig {
        enabled: true,
        priority: vec![ProviderKind::ClaudeCli, ProviderKind::AgyCli],
        cli_paths: HashMap::new(),
        models: HashMap::new(),
        timeout_secs: 10,
        prefer_api_for_scheduled: false,
    };
    cfg.cli_paths.insert(ProviderKind::ClaudeCli, fail_cli);
    cfg.cli_paths.insert(ProviderKind::AgyCli, ok_cli);

    let router = ProviderRouter::new(cfg, HashMap::new());
    let (_tx, rx) = watch::channel(false);
    let req = AiRequest::new("system", "hello SECRET_PROMPT_MARKER");
    let resp = router.complete(&req, false, rx).await.expect("fallback succeeds");
    assert_eq!(resp.provider, ProviderKind::AgyCli);
    assert_eq!(resp.json["summary"], "from_agy_ok");

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn router_retries_once_on_invalid_json_then_falls_back() {
    let dir = std::env::temp_dir().join(format!("zagi-ai-retry-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);

    let bad_json_cli = write_mock_script(&dir, "bad_json.sh", "cat >/dev/null\necho 'not valid json'");
    let good_cli = write_mock_script(
        &dir,
        "good.sh",
        "cat >/dev/null\necho '{\"summary\":\"fallback_ok\"}'",
    );

    let mut cfg = AiConfig {
        enabled: true,
        priority: vec![ProviderKind::ClaudeCli, ProviderKind::CodexCli],
        cli_paths: HashMap::new(),
        models: HashMap::new(),
        timeout_secs: 10,
        prefer_api_for_scheduled: false,
    };
    cfg.cli_paths.insert(ProviderKind::ClaudeCli, bad_json_cli);
    cfg.cli_paths.insert(ProviderKind::CodexCli, good_cli);

    let router = ProviderRouter::new(cfg, HashMap::new());
    let (_tx, rx) = watch::channel(false);
    let req = AiRequest::new("sys", "user");
    let resp = router.complete(&req, false, rx).await.expect("fallback after retry");
    assert_eq!(resp.provider, ProviderKind::CodexCli);
    assert_eq!(resp.json["summary"], "fallback_ok");

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn router_cancels_running_cli_immediately() {
    let dir = std::env::temp_dir().join(format!("zagi-ai-cancel-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);

    let slow_cli = write_mock_script(&dir, "slow.sh", "cat >/dev/null\nsleep 15\necho '{}'");
    let mut cfg = AiConfig {
        enabled: true,
        priority: vec![ProviderKind::ClaudeCli],
        cli_paths: HashMap::new(),
        models: HashMap::new(),
        timeout_secs: 20,
        prefer_api_for_scheduled: false,
    };
    cfg.cli_paths.insert(ProviderKind::ClaudeCli, slow_cli);

    let router = ProviderRouter::new(cfg, HashMap::new());
    let (tx, rx) = watch::channel(false);
    let req = AiRequest::new("sys", "user");

    let handle = tokio::spawn(async move { router.complete(&req, false, rx).await });
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    let _ = tx.send(true);

    let res = handle.await.expect("join");
    assert_eq!(res.unwrap_err(), AiError::Cancelled);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn redactor_masks_vn_phone_email_otp_bank_and_preserves_vietnamese() {
    let mut r = super::redact::RedactionMap::default();
    let input = "Chào vợ Hiền, gọi số 0912 345 678 hoặc +84987654321, gửi mail duong@basancorp.vn. Mã OTP là 482910. CK vào STK Vietcombank 1029384756 nhé!";
    let out = r.redact(input);
    assert!(out.contains("Chào vợ Hiền"));
    assert!(!out.contains("0912 345 678"));
    assert!(!out.contains("+84987654321"));
    assert!(!out.contains("duong@basancorp.vn"));
    assert!(!out.contains("482910"));
    assert!(!out.contains("1029384756"));
    assert!(out.contains("[PHONE_1]"));
    assert!(out.contains("[PHONE_2]"));
    assert!(out.contains("[EMAIL_1]"));
    assert!(out.contains("[OTP_1]"));
    assert!(out.contains("[BANK_1]"));
}

#[test]
fn chunker_sorts_chronologically_and_respects_token_budget() {
    let mut r = super::redact::RedactionMap::default();
    let mut rows = Vec::new();
    for i in (0..40).rev() {
        rows.push(super::chunk::AiMessageRow {
            msg_id: format!("m{i}"),
            thread_id: "t1".into(),
            thread_name: "Nhóm Dự Án".into(),
            sender_uid: "u1".into(),
            sender_name: "Minh".into(),
            direction: "in".into(),
            text: format!("Tin nhắn số {i} bàn về tiến độ dự án Zagi Call tuần này rất chi tiết."),
            ts: 1_700_000_000_000 + i * 1000,
        });
    }
    let chunks = super::chunk::build_chunks(&rows, 500, &mut r);
    assert!(chunks.len() >= 2, "expected multiple chunks, got {}", chunks.len());
    assert!(chunks[0].contains("Tin nhắn số 0 "));
    assert!(chunks.last().unwrap().contains("Tin nhắn số 39 "));
}

#[cfg(unix)]
#[tokio::test]
async fn end_to_end_consent_hidden_pin_exclusion_cache_and_person_notes() {
    use crate::db::Db;
    use rusqlite::params;

    let dir = std::env::temp_dir().join(format!("zagi-ai-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let db = Db::open(&dir).expect("temp db");
    // Seed 3 conversations: normal, hidden, pin-protected
    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO conversations (id, name, conv_type, hidden, pin_hash) VALUES ('t_ok', 'Vợ Hiền', 'user', 0, '')",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO conversations (id, name, conv_type, hidden, pin_hash) VALUES ('t_hidden', 'Ẩn', 'user', 1, '')",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO conversations (id, name, conv_type, hidden, pin_hash) VALUES ('t_pin', 'Khóa PIN', 'user', 0, 'argon2hash')",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO messages (thread_id, direction, sender, sender_uid, text, ts, hidden, trashed) VALUES (?1, 'in', 'Hiền', 'u_hien', ?2, ?3, 0, 0)",
            params!["t_ok", "Anh nhớ gọi số 0912345678 đón con lúc 17h nhé", 1_700_000_001_000i64],
        ).unwrap();
        conn.execute(
            "INSERT INTO messages (thread_id, direction, sender, sender_uid, text, ts, hidden, trashed) VALUES (?1, 'out', 'Tôi', 'me', ?2, ?3, 0, 0)",
            params!["t_ok", "Ok vợ yêu", 1_700_000_002_000i64],
        ).unwrap();
    })
    .unwrap();

    // Hidden & PIN threads must refuse consent
    assert!(super::store::set_thread_consent(&db, "t_hidden", true).is_err());
    assert!(super::store::set_thread_consent(&db, "t_pin", true).is_err());
    // Unconsented thread must refuse query
    assert!(super::store::query_thread_messages(&db, "t_ok", 0, i64::MAX, 50).is_err());

    // Opt-in normal thread
    super::store::set_thread_consent(&db, "t_ok", true).expect("opt-in ok");

    // Mock CLI checks that raw phone number was redacted before reaching CLI
    let mock_cli = write_mock_script(
        &dir,
        "digest_cli.sh",
        r#"
INPUT=$(cat)
case "$INPUT" in
  *"0912345678"*)
    echo "PII LEAK DETECTED" >&2
    exit 9
    ;;
esac
echo '{"summary":"Vợ nhắc đón con lúc 17h.","key_points":["Đón con 17h"],"decisions":[],"commitments":[{"who":"Tôi","what":"Đón con lúc 17h","due":"17:00"}],"open_questions":[],"mentions_me":[],"needs_reply":true,"urgency":"high"}'
"#,
    );

    let mut cfg = AiConfig {
        enabled: true,
        priority: vec![ProviderKind::ClaudeCli],
        cli_paths: HashMap::new(),
        models: HashMap::new(),
        timeout_secs: 10,
        prefer_api_for_scheduled: false,
    };
    cfg.cli_paths.insert(ProviderKind::ClaudeCli, mock_cli);
    let router = ProviderRouter::new(cfg, HashMap::new());
    let (_tx, rx) = watch::channel(false);

    // First call hits CLI
    let res1 = super::service::summarize_thread(&db, &router, "t_ok", 0, 2_000_000_000_000, false, rx.clone())
        .await
        .expect("summarize_thread");
    assert!(!res1.from_cache);
    assert_eq!(res1.msg_count, 2);
    assert!(res1.data.needs_reply);
    assert_eq!(res1.data.commitments.len(), 1);

    // Second call with no new messages hits SQLCipher cache
    let res2 = super::service::summarize_thread(&db, &router, "t_ok", 0, 2_000_000_000_000, false, rx.clone())
        .await
        .expect("cached summarize_thread");
    assert!(res2.from_cache);
    assert_eq!(res2.data.summary, res1.data.summary);

    // Period digest aggregates opted-in threads
    let period = super::service::summarize_period(&db, &router, 0, 2_000_000_000_000, 10, rx)
        .await
        .expect("period digest");
    assert_eq!(period.highlights.len(), 1);
    assert_eq!(period.priority_replies.len(), 1);

    // Person manual note is preserved when AI profile updates
    super::store::save_person_user_note(&db, "u_hien", "Ghi chú tay của anh").unwrap();
    super::store::save_person_profile(&db, "u_hien", r#"{"relationship_tone":"Thân thiết"}"#).unwrap();
    let note = super::store::get_person_note(&db, "u_hien").unwrap().unwrap();
    assert_eq!(note.user_note, "Ghi chú tay của anh");
    assert!(note.profile.contains("Thân thiết"));

    // Promote commitment to local_todos
    let todo_id = super::store::promote_commitment_to_todo(&db, "t_ok", "Đón con lúc 17h", 0).unwrap();
    assert!(todo_id.starts_with("ai-todo-"));

    let _ = std::fs::remove_dir_all(&dir);
}
