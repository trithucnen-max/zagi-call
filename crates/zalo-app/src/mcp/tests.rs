use super::*;
use rusqlite::params;

fn setup_test_ctx(name: &str) -> (PathBuf, McpContext) {
    let dir = std::env::temp_dir().join(format!("zagi-mcp-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let db = Db::open(&dir).expect("temp db");

    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO conversations (id, name, conv_type, member_count, unread, last_ts, last_text, hidden, pin_hash)
             VALUES ('g_dev', 'Nhóm Dự Án Zagi', 'group', 12, 3, 1700000005000, 'Họp 9h sáng mai', 0, '')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversations (id, name, conv_type, member_count, unread, last_ts, last_text, hidden, pin_hash)
             VALUES ('g_secret', 'Nhóm Ẩn', 'group', 4, 2, 1700000006000, 'bí mật', 1, '')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversations (id, name, conv_type, member_count, unread, last_ts, last_text, hidden, pin_hash)
             VALUES ('u_hien', 'Vợ Hiền', 'user', 0, 1, 1700000004000, 'Nhớ đón con', 0, '')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversations (id, name, conv_type, member_count, unread, last_ts, last_text, hidden, pin_hash)
             VALUES ('u_pin', 'Khóa PIN', 'user', 0, 1, 1700000003000, 'riêng tư', 0, 'argon2hash')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages (thread_id, direction, sender, sender_uid, text, ts, hidden, trashed)
             VALUES ('u_hien', 'in', 'Hiền', 'u_hien', ?1, 1700000004000, 0, 0)",
            params!["Gọi số 0912345678 đón con nhé"],
        )
        .unwrap();
    })
    .unwrap();

    let ctx = McpContext {
        data_dir: dir.clone(),
        forced_uid: Some("test_uid".into()),
        override_db: Some(db),
    };
    (dir, ctx)
}

#[tokio::test]
async fn mcp_initialize_discover_and_tools_list() {
    let (dir, ctx) = setup_test_ctx("init");
    let init = handle_request(&ctx, json!(1), "initialize", &json!({})).await;
    assert!(init.error.is_none());
    assert_eq!(init.result.unwrap()["serverInfo"]["name"], "zagi-call-mcp");

    let disc = handle_request(&ctx, json!(2), "server/discover", &json!({})).await;
    assert!(disc.error.is_none());

    let tools = handle_request(&ctx, json!(3), "tools/list", &json!({})).await;
    let list = tools.result.unwrap()["tools"].as_array().unwrap().clone();
    assert_eq!(list.len(), 20);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn mcp_search_groups_people_unread_and_privacy_exclusion() {
    let (dir, ctx) = setup_test_ctx("search");

    // Search groups without Vietnamese diacritics
    let g = handle_request(
        &ctx,
        json!(1),
        "tools/call",
        &json!({ "name": "zagi_call_search_groups", "arguments": { "query": "du an" } }),
    )
    .await;
    let g_items = g.result.unwrap()["structuredContent"]["items"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(g_items.len(), 1);
    assert_eq!(g_items[0]["thread_id"], "g_dev");

    // Search people without diacritics — excludes PIN-locked user
    let p = handle_request(
        &ctx,
        json!(2),
        "tools/call",
        &json!({ "name": "zagi_call_search_people", "arguments": { "query": "vo hien" } }),
    )
    .await;
    let p_items = p.result.unwrap()["structuredContent"]["items"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(p_items.len(), 1);
    assert_eq!(p_items[0]["thread_id"], "u_hien");

    // Unread only returns non-hidden, non-PIN threads (g_dev and u_hien)
    let u = handle_request(
        &ctx,
        json!(3),
        "tools/call",
        &json!({ "name": "zagi_call_get_unread", "arguments": {} }),
    )
    .await;
    let u_items = u.result.unwrap()["structuredContent"]["unread"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(u_items.len(), 2);

    // Hidden thread message read is blocked
    let blocked = handle_request(
        &ctx,
        json!(4),
        "tools/call",
        &json!({ "name": "zagi_call_get_thread_messages", "arguments": { "thread_id": "g_secret" } }),
    )
    .await;
    assert_eq!(blocked.result.unwrap()["isError"], true);

    // Normal thread redacts phone number by default
    let msgs = handle_request(
        &ctx,
        json!(5),
        "tools/call",
        &json!({ "name": "zagi_call_get_thread_messages", "arguments": { "thread_id": "u_hien" } }),
    )
    .await;
    let text = msgs.result.unwrap()["structuredContent"]["messages"][0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(!text.contains("0912345678"));
    assert!(text.contains("[PHONE_1]"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn mcp_todos_crud_and_invalid_params_code() {
    let (dir, ctx) = setup_test_ctx("todos");

    // Invalid params -> -32602
    let bad = handle_request(
        &ctx,
        json!(1),
        "tools/call",
        &json!({ "name": "zagi_call_search_people", "arguments": {} }),
    )
    .await;
    assert_eq!(bad.error.unwrap().code, -32602);

    // Create todo
    let created = handle_request(
        &ctx,
        json!(2),
        "tools/call",
        &json!({
            "name": "zagi_call_manage_todos",
            "arguments": { "action": "create", "content": "Họp nhóm Zagi 9h", "thread_id": "g_dev", "due_ms": 1700010000000i64 }
        }),
    )
    .await;
    let todo_id = created.result.unwrap()["structuredContent"]["created"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Toggle done
    let toggled = handle_request(
        &ctx,
        json!(3),
        "tools/call",
        &json!({ "name": "zagi_call_manage_todos", "arguments": { "action": "toggle", "id": todo_id, "done": true } }),
    )
    .await;
    assert_eq!(toggled.result.unwrap()["structuredContent"]["done"], true);

    // Delete
    let del = handle_request(
        &ctx,
        json!(4),
        "tools/call",
        &json!({ "name": "zagi_call_manage_todos", "arguments": { "action": "delete", "id": todo_id } }),
    )
    .await;
    assert_eq!(del.result.unwrap()["structuredContent"]["deleted"], true);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn mcp_recordings_auto_record_consent_and_thread_details() {
    let (dir, ctx) = setup_test_ctx("rec_v201");

    // Toggle auto-record on & read back
    let set_on = handle_request(
        &ctx,
        json!(1),
        "tools/call",
        &json!({ "name": "zagi_call_auto_record", "arguments": { "action": "set", "enabled": true } }),
    )
    .await;
    assert_eq!(set_on.result.unwrap()["structuredContent"]["auto_record_enabled"], true);

    let get_rec = handle_request(
        &ctx,
        json!(2),
        "tools/call",
        &json!({ "name": "zagi_call_list_recordings", "arguments": { "limit": 10 } }),
    )
    .await;
    assert_eq!(get_rec.result.unwrap()["structuredContent"]["auto_record_enabled"], true);

    // Path traversal outside recordings dir is strictly refused
    let traversal = handle_request(
        &ctx,
        json!(3),
        "tools/call",
        &json!({ "name": "zagi_call_manage_recording", "arguments": { "action": "delete", "path": "/etc/hosts" } }),
    )
    .await;
    assert!(traversal.error.is_some());

    // Set AI consent and verify list_ai_consent + thread_details
    let consent = handle_request(
        &ctx,
        json!(4),
        "tools/call",
        &json!({ "name": "zagi_call_set_ai_consent", "arguments": { "thread_id": "u_hien", "enabled": true } }),
    )
    .await;
    assert!(consent.error.is_none());

    let list_c = handle_request(
        &ctx,
        json!(5),
        "tools/call",
        &json!({ "name": "zagi_call_list_ai_consent", "arguments": {} }),
    )
    .await;
    let consented = list_c.result.unwrap()["structuredContent"]["threads"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(consented.len(), 1);
    assert_eq!(consented[0]["thread_id"], "u_hien");

    let details = handle_request(
        &ctx,
        json!(6),
        "tools/call",
        &json!({ "name": "zagi_call_thread_details", "arguments": { "thread_id": "u_hien" } }),
    )
    .await;
    let det_val = details.result.unwrap()["structuredContent"].clone();
    assert_eq!(det_val["name"], "Vợ Hiền");
    assert_eq!(det_val["ai_consented"], true);

    // Hidden thread details are refused
    let hidden_det = handle_request(
        &ctx,
        json!(7),
        "tools/call",
        &json!({ "name": "zagi_call_thread_details", "arguments": { "thread_id": "g_secret" } }),
    )
    .await;
    assert_eq!(hidden_det.result.unwrap()["isError"], true);

    // Recordings resource works
    let res = handle_request(
        &ctx,
        json!(8),
        "resources/read",
        &json!({ "uri": "zagicall://recordings" }),
    )
    .await;
    assert!(res.error.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}
