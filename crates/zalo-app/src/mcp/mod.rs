//! Native Pure-Rust Model Context Protocol (MCP) stdio server for Zagi Call.
//!
//! Exposes read-only search, unread triage, AI summarization, relationship profiles,
//! and todo/reminder scheduling directly over the per-account SQLCipher database
//! while strictly excluding hidden/PIN conversations and redacting PII by default.

use crate::ai::{self, AiConfig, ProviderKind, ProviderRouter};
use crate::db::Db;
use crate::vault;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::watch;

#[cfg(test)]
mod tests;

const PROTOCOL_VERSION: &str = "2025-03-26";
const SERVER_NAME: &str = "zagi-call-mcp";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i32,
    message: String,
}

impl JsonRpcResponse {
    fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }

    fn err(id: Value, code: i32, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

/// Runtime context for the MCP server (data dir + optional fixed account UID).
pub struct McpContext {
    pub data_dir: PathBuf,
    pub forced_uid: Option<String>,
    /// Optional pre-opened DB used by unit tests.
    pub override_db: Option<Db>,
}

impl McpContext {
    pub fn from_env() -> Self {
        let data_dir = std::env::var_os("ZAGI_CALL_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::default_data_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let forced_uid = std::env::var("ZAGI_CALL_UID")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self {
            data_dir,
            forced_uid,
            override_db: None,
        }
    }

    fn list_accounts(&self) -> Vec<Value> {
        let path = self.data_dir.join("accounts_index.json");
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<Value>>(&raw).ok())
            .unwrap_or_default()
    }

    fn resolve_uid(&self, requested: Option<&str>) -> Option<String> {
        if let Some(u) = requested.map(str::trim).filter(|s| !s.is_empty()) {
            return Some(u.to_string());
        }
        if let Some(u) = self.forced_uid.as_deref() {
            return Some(u.to_string());
        }
        // Pick the most recently used account from accounts_index.json
        let mut accounts = self.list_accounts();
        accounts.sort_by_key(|a| std::cmp::Reverse(a["last_used_ms"].as_i64().unwrap_or(0)));
        accounts
            .first()
            .and_then(|a| a["uid"].as_str())
            .map(ToString::to_string)
    }

    fn open_db(&self, requested_uid: Option<&str>) -> Result<(Option<String>, Db), String> {
        if let Some(db) = &self.override_db {
            return Ok((requested_uid.map(ToString::to_string), db.clone()));
        }
        let uid = self.resolve_uid(requested_uid).ok_or_else(|| {
            format!(
                "Không tìm thấy tài khoản Zalo nào trong {}",
                self.data_dir.display()
            )
        })?;
        let db = Db::open_for_account(&self.data_dir, &uid)?;
        Ok((Some(uid), db))
    }
}

/// Runs the MCP JSON-RPC 2.0 server loop over stdin/stdout (NDJSON).
pub async fn run_stdio_server(ctx: McpContext) -> Result<(), String> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let resp = JsonRpcResponse::err(Value::Null, -32700, format!("Parse error: {e}"));
                write_response(&mut stdout, &resp).await?;
                continue;
            }
        };

        // Notifications (no id) require no response per JSON-RPC 2.0.
        let Some(id) = req.id.clone() else {
            continue;
        };

        let resp = handle_request(&ctx, id, &req.method, &req.params).await;
        write_response(&mut stdout, &resp).await?;
    }
    Ok(())
}

async fn write_response(
    stdout: &mut tokio::io::Stdout,
    resp: &JsonRpcResponse,
) -> Result<(), String> {
    let mut raw = serde_json::to_string(resp).map_err(|e| e.to_string())?;
    raw.push('\n');
    stdout
        .write_all(raw.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    stdout.flush().await.map_err(|e| e.to_string())
}

/// Dispatches a single MCP JSON-RPC request (public for unit testing).
async fn handle_request(
    ctx: &McpContext,
    id: Value,
    method: &str,
    params: &Value,
) -> JsonRpcResponse {
    match method {
        "initialize" | "server/discover" => JsonRpcResponse::ok(
            id,
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "subscribe": false, "listChanged": false }
                },
                "serverInfo": {
                    "name": SERVER_NAME,
                    "version": SERVER_VERSION
                }
            }),
        ),
        "ping" => JsonRpcResponse::ok(id, json!({})),
        "tools/list" => JsonRpcResponse::ok(id, json!({ "tools": tool_definitions() })),
        "resources/list" => JsonRpcResponse::ok(
            id,
            json!({
                "resources": [
                    {
                        "uri": "zagicall://accounts",
                        "name": "Zagi Call Accounts",
                        "description": "Saved Zalo accounts on this machine",
                        "mimeType": "application/json"
                    },
                    {
                        "uri": "zagicall://unread",
                        "name": "Unread Conversations",
                        "description": "Non-hidden conversations with unread messages",
                        "mimeType": "application/json"
                    },
                    {
                        "uri": "zagicall://todos",
                        "name": "Local Todos & Reminders",
                        "description": "User tasks and scheduled reminders in Zagi Call",
                        "mimeType": "application/json"
                    },
                    {
                        "uri": "zagicall://recordings",
                        "name": "Call Recordings Index",
                        "description": "Chronological list of saved 16kHz WAV call recordings and auto-record setting",
                        "mimeType": "application/json"
                    }
                ]
            }),
        ),
        "resources/read" => {
            let uri = params["uri"].as_str().unwrap_or("");
            match read_resource(ctx, uri) {
                Ok(val) => JsonRpcResponse::ok(
                    id,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": serde_json::to_string_pretty(&val).unwrap_or_default()
                        }]
                    }),
                ),
                Err(msg) => JsonRpcResponse::err(id, -32602, msg),
            }
        }
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return JsonRpcResponse::err(id, -32602, "Missing required parameter: name");
            };
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match call_tool(ctx, name, &args).await {
                Ok(structured) => JsonRpcResponse::ok(
                    id,
                    json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string_pretty(&structured).unwrap_or_default()
                        }],
                        "structuredContent": structured,
                        "isError": false
                    }),
                ),
                Err((code, msg)) => {
                    if code == -32602 {
                        JsonRpcResponse::err(id, code, msg)
                    } else {
                        JsonRpcResponse::ok(
                            id,
                            json!({
                                "content": [{ "type": "text", "text": msg }],
                                "isError": true
                            }),
                        )
                    }
                }
            }
        }
        _ => JsonRpcResponse::err(id, -32601, format!("Method not found: {method}")),
    }
}

fn read_resource(ctx: &McpContext, uri: &str) -> Result<Value, String> {
    match uri {
        "zagicall://accounts" => Ok(json!({ "accounts": ctx.list_accounts() })),
        "zagicall://unread" => {
            let (_, db) = ctx.open_db(None)?;
            query_unread(&db, 50)
        }
        "zagicall://todos" => {
            let (_, db) = ctx.open_db(None)?;
            Ok(json!({
                "local_todos": db.todo_list_local(),
                "chat_reminders": db.todo_list_from_chat_reminders()
            }))
        }
        "zagicall://recordings" => Ok(build_recordings_payload(ctx, None, 100)),
        _ => Err(format!("Unknown resource URI: {uri}")),
    }
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "zagi_call_status",
            "description": "Check Zagi Call active account, conversation count, and local AI CLI availability (Claude Code, Antigravity, Codex, BYOK APIs).",
            "annotations": { "readOnlyHint": true, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "uid": { "type": "string", "description": "Optional Zalo account UID override." }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_list_accounts",
            "description": "List saved Zalo accounts registered in Zagi Call on this machine.",
            "annotations": { "readOnlyHint": true, "idempotentHint": true },
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "zagi_call_search_groups",
            "description": "Search Zalo groups by Vietnamese name (diacritic-insensitive). Always excludes hidden or PIN-locked groups.",
            "annotations": { "readOnlyHint": true, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Group name filter (empty returns recent groups)." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 },
                    "uid": { "type": "string" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_search_people",
            "description": "Search Zalo contacts/people by name across 1:1 chats and cached user_names (diacritic-insensitive). Excludes hidden/PIN chats.",
            "annotations": { "readOnlyHint": true, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Person name to search." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 },
                    "uid": { "type": "string" }
                },
                "required": ["query"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_search_messages",
            "description": "Full-text Vietnamese FTS5 search across locally synced Zalo messages (supports with/without diacritics). Excludes hidden/PIN chats.",
            "annotations": { "readOnlyHint": true, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query text." },
                    "thread_id": { "type": "string", "description": "Optional thread/group ID filter." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 25 },
                    "uid": { "type": "string" }
                },
                "required": ["query"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_get_thread_messages",
            "description": "Read recent messages of a conversation or group over an optional time window. Redacts phone numbers, emails, OTPs, and bank accounts by default.",
            "annotations": { "readOnlyHint": true, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "thread_id": { "type": "string", "description": "Conversation or group ID." },
                    "from_ts": { "type": "integer", "description": "Start timestamp in epoch milliseconds." },
                    "to_ts": { "type": "integer", "description": "End timestamp in epoch milliseconds." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50 },
                    "redact_pii": { "type": "boolean", "default": true },
                    "uid": { "type": "string" }
                },
                "required": ["thread_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_get_unread",
            "description": "List non-hidden conversations and groups with unread messages, ordered by latest activity.",
            "annotations": { "readOnlyHint": true, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 30 },
                    "uid": { "type": "string" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_set_ai_consent",
            "description": "Enable or disable AI summarization consent for a specific conversation/group. Refuses hidden or PIN-protected chats.",
            "annotations": { "readOnlyHint": false, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "thread_id": { "type": "string" },
                    "enabled": { "type": "boolean" },
                    "uid": { "type": "string" }
                },
                "required": ["thread_id", "enabled"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_summarize_thread",
            "description": "Run AI summarization for an opted-in conversation or group over today, 7d, or 30d using local AI CLIs with SQLCipher cache.",
            "annotations": { "readOnlyHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "thread_id": { "type": "string" },
                    "range": { "type": "string", "enum": ["today", "7d", "30d"], "default": "7d" },
                    "force_refresh": { "type": "boolean", "default": false },
                    "uid": { "type": "string" }
                },
                "required": ["thread_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_summarize_period",
            "description": "Generate an AI Overview and prioritized Needs-Reply digest across all opted-in conversations/groups.",
            "annotations": { "readOnlyHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "range": { "type": "string", "enum": ["today", "7d", "30d"], "default": "7d" },
                    "max_threads": { "type": "integer", "minimum": 1, "maximum": 30, "default": 12 },
                    "uid": { "type": "string" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_person_profile",
            "description": "Get or refresh an AI relationship profile for a person (across 1:1 and consented shared groups), or save a manual user_note.",
            "annotations": { "readOnlyHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "person_uid": { "type": "string" },
                    "action": { "type": "string", "enum": ["get", "refresh", "set_note"], "default": "get" },
                    "range": { "type": "string", "enum": ["today", "7d", "30d"], "default": "30d" },
                    "user_note": { "type": "string", "description": "Manual note text when action is set_note." },
                    "uid": { "type": "string" }
                },
                "required": ["person_uid"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_manage_todos",
            "description": "List, create, toggle, or delete local scheduled todos and view chat reminders in Zagi Call.",
            "annotations": { "readOnlyHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "create", "toggle", "delete"], "default": "list" },
                    "id": { "type": "string", "description": "Todo ID for toggle/delete." },
                    "content": { "type": "string", "description": "Todo description for create." },
                    "thread_id": { "type": "string", "description": "Optional related thread/group ID." },
                    "due_ms": { "type": "integer", "description": "Optional due timestamp in epoch ms." },
                    "done": { "type": "boolean", "description": "Completion state for toggle." },
                    "uid": { "type": "string" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_list_recordings",
            "description": "List saved call recordings (16 kHz mono WAV in ~/Documents/ZagiCall Recordings), newest first, optionally filtered by Zalo contact/group name.",
            "annotations": { "readOnlyHint": true, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "person_name": { "type": "string", "description": "Optional Zalo contact or group display name filter (diacritic-insensitive)." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50 }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_manage_recording",
            "description": "Play, stop playback, reveal in Finder/Explorer, or delete a call recording inside ~/Documents/ZagiCall Recordings.",
            "annotations": { "readOnlyHint": false },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["play", "stop_playback", "reveal", "delete"] },
                    "path": { "type": "string", "description": "Full path or filename inside ZagiCall Recordings (optional for stop_playback and reveal)." }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_auto_record",
            "description": "Get or toggle automatic call recording (when enabled, every 1:1 and group call automatically starts recording on connect).",
            "annotations": { "readOnlyHint": false, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["get", "set"], "default": "get" },
                    "enabled": { "type": "boolean", "description": "Required when action is set." }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_devices",
            "description": "List available cameras and saved audio/video device preferences, or set preferred camera/mic/speaker for calls.",
            "annotations": { "readOnlyHint": false, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "set_camera", "set_audio"], "default": "list" },
                    "camera": { "type": "string", "description": "Camera device ID/path for set_camera." },
                    "input": { "type": "string", "description": "Microphone device name/ID for set_audio." },
                    "output": { "type": "string", "description": "Speaker device name/ID for set_audio." }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_ask_ai",
            "description": "Ask a natural-language question about a consented conversation/group using its AI digest and recent redacted messages.",
            "annotations": { "readOnlyHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "thread_id": { "type": "string", "description": "Conversation or group ID." },
                    "question": { "type": "string", "description": "Question to ask about the conversation." },
                    "range": { "type": "string", "enum": ["today", "7d", "30d"], "default": "7d" },
                    "uid": { "type": "string" }
                },
                "required": ["thread_id", "question"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_list_ai_consent",
            "description": "List all non-hidden conversations and groups currently opted-in for AI summarization.",
            "annotations": { "readOnlyHint": true, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "uid": { "type": "string" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_ai_providers",
            "description": "Inspect AI CLI and BYOK API provider readiness, or change the primary AI provider (never returns raw API keys).",
            "annotations": { "readOnlyHint": false, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["status", "set_primary"], "default": "status" },
                    "provider": {
                        "type": "string",
                        "enum": ["claude_cli", "agy_cli", "codex_cli", "anthropic_api", "openai_api", "gemini_api"],
                        "description": "Primary provider ID when action is set_primary."
                    },
                    "uid": { "type": "string" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_thread_details",
            "description": "Get a 360-degree view of a conversation/group: metadata, AI consent, cached AI digest, relationship profile/user_note, and matching call recordings.",
            "annotations": { "readOnlyHint": true, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "thread_id": { "type": "string", "description": "Conversation or group ID." },
                    "uid": { "type": "string" }
                },
                "required": ["thread_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "zagi_call_auto_sync_tasks",
            "description": "Get or toggle automatic AI chat-to-Zalo-Task assignment (when enabled, summarizing a chat automatically syncs extracted commitments into Zalo To-Do / Chat Reminders and local todos).",
            "annotations": { "readOnlyHint": false, "idempotentHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["get", "set"], "default": "get" },
                    "enabled": { "type": "boolean", "description": "Required when action is set." },
                    "uid": { "type": "string" }
                },
                "additionalProperties": false
            }
        }),
    ]
}

async fn call_tool(ctx: &McpContext, name: &str, args: &Value) -> Result<Value, (i32, String)> {
    let uid_arg = args["uid"].as_str();
    match name {
        "zagi_call_list_accounts" => Ok(json!({ "accounts": ctx.list_accounts() })),
        "zagi_call_status" => {
            let (uid, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            let router = load_router(&db);
            let probes = router.probe_all().await;
            let conv_count: i64 = db
                .with_bg_read(|conn| {
                    conn.query_row(
                        "SELECT COUNT(*) FROM conversations WHERE hidden = 0 AND length(trim(pin_hash)) = 0",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap_or(0)
                })
                .unwrap_or(0);
            Ok(json!({
                "active_uid": uid,
                "data_dir": ctx.data_dir.display().to_string(),
                "visible_conversations": conv_count,
                "recordings_dir": crate::call_recordings_dir().display().to_string(),
                "recordings_count": crate::list_call_recordings().len(),
                "auto_record_enabled": crate::call_engine::auto_record_calls_pref(&ctx.data_dir),
                "ai_providers": probes
            }))
        }
        "zagi_call_search_groups" => {
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            let q = args["query"].as_str().unwrap_or("");
            let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 100) as usize;
            search_conversations(&db, q, true, limit).map_err(|e| (-32000, e))
        }
        "zagi_call_search_people" => {
            let q = args["query"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (-32602, "Missing required string parameter: query".to_string()))?;
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 100) as usize;
            search_conversations(&db, q, false, limit).map_err(|e| (-32000, e))
        }
        "zagi_call_search_messages" => {
            let q = args["query"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (-32602, "Missing required string parameter: query".to_string()))?;
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            let tid = args["thread_id"].as_str();
            let limit = args["limit"].as_u64().unwrap_or(25).clamp(1, 100) as usize;
            let hits = db
                .search_messages(tid, q, limit)
                .map_err(|e| (-32000, e))?;
            // Filter out any hidden/PIN threads defensively
            let restricted = list_restricted_thread_ids(&db);
            let filtered: Vec<Value> = hits
                .into_iter()
                .filter(|h| {
                    let t = h["thread_id"].as_str().unwrap_or("");
                    !restricted.contains(t)
                })
                .collect();
            Ok(json!({ "count": filtered.len(), "matches": filtered }))
        }
        "zagi_call_get_thread_messages" => {
            let tid = args["thread_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (-32602, "Missing required parameter: thread_id".to_string()))?;
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            if is_thread_restricted(&db, tid) {
                return Err((-32000, "Hội thoại đang ẩn hoặc khóa PIN — bị chặn truy cập MCP".into()));
            }
            let from_ts = args["from_ts"].as_i64().unwrap_or(0);
            let to_ts = args["to_ts"].as_i64().unwrap_or(i64::MAX);
            let limit = args["limit"].as_u64().unwrap_or(50).clamp(1, 200) as usize;
            let redact = args["redact_pii"].as_bool().unwrap_or(true);
            read_thread_messages(&db, tid, from_ts, to_ts, limit, redact)
                .map_err(|e| (-32000, e))
        }
        "zagi_call_get_unread" => {
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            let limit = args["limit"].as_u64().unwrap_or(30).clamp(1, 100) as usize;
            query_unread(&db, limit).map_err(|e| (-32000, e))
        }
        "zagi_call_set_ai_consent" => {
            let tid = args["thread_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (-32602, "Missing required parameter: thread_id".to_string()))?;
            let enabled = args["enabled"]
                .as_bool()
                .ok_or_else(|| (-32602, "Missing required boolean parameter: enabled".to_string()))?;
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            ai::store::set_thread_consent(&db, tid, enabled).map_err(|e| (-32000, e))?;
            Ok(json!({ "thread_id": tid, "ai_consented": enabled }))
        }
        "zagi_call_summarize_thread" => {
            let tid = args["thread_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (-32602, "Missing required parameter: thread_id".to_string()))?;
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            let (from_ts, to_ts) = range_window_ms(args["range"].as_str().unwrap_or("7d"));
            let force = args["force_refresh"].as_bool().unwrap_or(false);
            let router = load_router(&db);
            let (_tx, rx) = watch::channel(false);
            let res = ai::summarize_thread(&db, &router, tid, from_ts, to_ts, force, rx)
                .await
                .map_err(|e| (-32000, e.to_string()))?;
            Ok(json!({
                "thread_id": tid,
                "provider": res.provider,
                "model": res.model,
                "msg_count": res.msg_count,
                "from_cache": res.from_cache,
                "digest": res.data
            }))
        }
        "zagi_call_summarize_period" => {
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            let (from_ts, to_ts) = range_window_ms(args["range"].as_str().unwrap_or("7d"));
            let max_threads = args["max_threads"].as_u64().unwrap_or(12).clamp(1, 30) as usize;
            let router = load_router(&db);
            let (_tx, rx) = watch::channel(false);
            let res = ai::summarize_period(&db, &router, from_ts, to_ts, max_threads, rx)
                .await
                .map_err(|e| (-32000, e.to_string()))?;
            Ok(serde_json::to_value(res).unwrap_or_else(|_| json!({})))
        }
        "zagi_call_person_profile" => {
            let person_uid = args["person_uid"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (-32602, "Missing required parameter: person_uid".to_string()))?;
            let action = args["action"].as_str().unwrap_or("get");
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            match action {
                "set_note" => {
                    let note = args["user_note"].as_str().unwrap_or("");
                    ai::store::save_person_user_note(&db, person_uid, note)
                        .map_err(|e| (-32000, e))?;
                    Ok(json!({ "person_uid": person_uid, "user_note": note, "saved": true }))
                }
                "refresh" => {
                    let (from_ts, to_ts) =
                        range_window_ms(args["range"].as_str().unwrap_or("30d"));
                    let router = load_router(&db);
                    let (_tx, rx) = watch::channel(false);
                    let res = ai::summarize_person(&db, &router, person_uid, from_ts, to_ts, rx)
                        .await
                        .map_err(|e| (-32000, e.to_string()))?;
                    Ok(json!({
                        "person_uid": person_uid,
                        "provider": res.provider,
                        "msg_count": res.msg_count,
                        "profile": res.data
                    }))
                }
                _ => {
                    let note = ai::store::get_person_note(&db, person_uid)
                        .map_err(|e| (-32000, e))?;
                    Ok(json!({ "person_uid": person_uid, "stored": note }))
                }
            }
        }
        "zagi_call_manage_todos" => {
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            let action = args["action"].as_str().unwrap_or("list");
            match action {
                "create" => {
                    let content = args["content"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| (-32602, "Missing required parameter: content".to_string()))?;
                    let due_ms = args["due_ms"].as_i64().unwrap_or(0);
                    let tid = args["thread_id"].as_str().unwrap_or("");
                    let created = db
                        .todo_insert_local(content, due_ms, tid)
                        .map_err(|e| (-32000, e))?;
                    Ok(json!({ "created": created }))
                }
                "toggle" => {
                    let id = args["id"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| (-32602, "Missing required parameter: id".to_string()))?;
                    let done = args["done"].as_bool().unwrap_or(true);
                    db.todo_toggle_local(id, done).map_err(|e| (-32000, e))?;
                    Ok(json!({ "id": id, "done": done }))
                }
                "delete" => {
                    let id = args["id"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| (-32602, "Missing required parameter: id".to_string()))?;
                    db.todo_delete_local(id).map_err(|e| (-32000, e))?;
                    Ok(json!({ "id": id, "deleted": true }))
                }
                _ => Ok(json!({
                    "local_todos": db.todo_list_local(),
                    "chat_reminders": db.todo_list_from_chat_reminders()
                })),
            }
        }
        "zagi_call_list_recordings" => {
            let person = args["person_name"].as_str().map(str::trim).filter(|s| !s.is_empty());
            let limit = args["limit"].as_u64().unwrap_or(50).clamp(1, 200) as usize;
            Ok(build_recordings_payload(ctx, person, limit))
        }
        "zagi_call_manage_recording" => {
            let action = args["action"]
                .as_str()
                .ok_or_else(|| (-32602, "Missing required parameter: action".to_string()))?;
            let rec_dir = crate::call_recordings_dir();
            match action {
                "stop_playback" => {
                    crate::stop_call_recording_playback();
                    Ok(json!({ "stopped": true }))
                }
                "reveal" => {
                    let target = match args["path"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        Some(p) => resolve_recording_path(&rec_dir, p).map_err(|e| (-32602, e))?,
                        None => rec_dir.clone(),
                    };
                    crate::reveal_call_recording(&target);
                    Ok(json!({ "revealed": target.display().to_string() }))
                }
                "play" => {
                    let raw = args["path"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| (-32602, "Missing required parameter: path".to_string()))?;
                    let target = resolve_recording_path(&rec_dir, raw).map_err(|e| (-32602, e))?;
                    crate::play_call_recording(&target).map_err(|e| (-32000, e))?;
                    Ok(json!({ "playing": target.display().to_string() }))
                }
                "delete" => {
                    let raw = args["path"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| (-32602, "Missing required parameter: path".to_string()))?;
                    let target = resolve_recording_path(&rec_dir, raw).map_err(|e| (-32602, e))?;
                    crate::delete_call_recording(&target).map_err(|e| (-32000, e))?;
                    Ok(json!({ "deleted": target.display().to_string() }))
                }
                _ => Err((-32602, format!("Unknown recording action: {action}"))),
            }
        }
        "zagi_call_auto_record" => {
            let action = args["action"].as_str().unwrap_or("get");
            match action {
                "set" => {
                    let enabled = args["enabled"]
                        .as_bool()
                        .ok_or_else(|| (-32602, "Missing required boolean parameter: enabled".to_string()))?;
                    crate::call_engine::set_auto_record_calls_pref(&ctx.data_dir, enabled);
                    Ok(json!({
                        "auto_record_enabled": enabled,
                        "recordings_dir": crate::call_recordings_dir().display().to_string()
                    }))
                }
                _ => Ok(json!({
                    "auto_record_enabled": crate::call_engine::auto_record_calls_pref(&ctx.data_dir),
                    "recordings_dir": crate::call_recordings_dir().display().to_string()
                })),
            }
        }
        "zagi_call_devices" => {
            let action = args["action"].as_str().unwrap_or("list");
            match action {
                "set_camera" => {
                    let cam = args["camera"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| (-32602, "Missing required parameter: camera".to_string()))?;
                    crate::call_engine::save_camera_device_pref(&ctx.data_dir, cam);
                    Ok(json!({ "camera": cam }))
                }
                "set_audio" => {
                    let inp = args["input"].as_str();
                    let out = args["output"].as_str();
                    if inp.is_none() && out.is_none() {
                        return Err((-32602, "Provide at least one of: input, output".to_string()));
                    }
                    crate::call_engine::save_audio_device_pref(&ctx.data_dir, inp, out);
                    let (mic, speaker) = crate::call_engine::saved_audio_device_prefs(&ctx.data_dir);
                    Ok(json!({ "mic": mic, "speaker": speaker }))
                }
                _ => {
                    let (mic, speaker) = crate::call_engine::saved_audio_device_prefs(&ctx.data_dir);
                    let saved_camera = crate::call_engine::saved_camera_device_pref(&ctx.data_dir);
                    let preferred_camera = crate::call_engine::preferred_camera_device(&ctx.data_dir);
                    let cameras: Vec<Value> = crate::call_video::list_video_devices()
                        .into_iter()
                        .map(|d| json!({ "path": d.path, "label": d.label, "is_ir": d.is_ir }))
                        .collect();
                    Ok(json!({
                        "saved_mic": mic,
                        "saved_speaker": speaker,
                        "saved_camera": saved_camera,
                        "preferred_camera": preferred_camera,
                        "auto_record_enabled": crate::call_engine::auto_record_calls_pref(&ctx.data_dir),
                        "cameras": cameras
                    }))
                }
            }
        }
        "zagi_call_ask_ai" => {
            let tid = args["thread_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (-32602, "Missing required parameter: thread_id".to_string()))?;
            let question = args["question"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (-32602, "Missing required parameter: question".to_string()))?;
            let range = args["range"].as_str().unwrap_or("7d");
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            if is_thread_restricted(&db, tid) {
                return Err((-32000, "Refused: conversation is hidden or PIN-locked.".into()));
            }
            let (from_ts, to_ts) = range_window_ms(range);
            let router = load_router(&db);
            let (_tx, rx) = watch::channel(false);
            let res = ai::service::ask_thread(&db, &router, tid, None, from_ts, to_ts, question, rx)
                .await
                .map_err(|e| (-32000, e.to_string()))?;
            Ok(json!({
                "thread_id": tid,
                "question": question,
                "provider": res.provider.as_str(),
                "msg_count": res.msg_count,
                "answer": res.data
            }))
        }
        "zagi_call_list_ai_consent" => {
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            list_consented_threads(&db).map_err(|e| (-32000, e))
        }
        "zagi_call_ai_providers" => {
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            let action = args["action"].as_str().unwrap_or("status");
            if action == "set_primary" {
                let prov_str = args["provider"]
                    .as_str()
                    .ok_or_else(|| (-32602, "Missing required parameter: provider".to_string()))?;
                let kind: ProviderKind = serde_json::from_value(json!(prov_str))
                    .map_err(|_| (-32602, format!("Unknown AI provider: {prov_str}")))?;
                let mut cfg: AiConfig = db
                    .setting("ai_config_json")
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default();
                cfg.priority.retain(|k| *k != kind);
                cfg.priority.insert(0, kind);
                let serialized = serde_json::to_string(&cfg).map_err(|e| (-32000, e.to_string()))?;
                db.set_setting("ai_config_json", &serialized);
                Ok(json!({ "primary": kind.as_str(), "updated": true }))
            } else {
                let router = load_router(&db);
                let probes = router.probe_all().await;
                let primary = router
                    .config
                    .priority
                    .first()
                    .map(|k| k.as_str())
                    .unwrap_or("claude_cli");
                Ok(json!({
                    "primary": primary,
                    "providers": probes
                }))
            }
        }
        "zagi_call_thread_details" => {
            let tid = args["thread_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (-32602, "Missing required parameter: thread_id".to_string()))?;
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            if is_thread_restricted(&db, tid) {
                return Err((-32000, "Refused: conversation is hidden or PIN-locked.".into()));
            }
            build_thread_details(&db, tid).map_err(|e| (-32000, e))
        }
        "zagi_call_auto_sync_tasks" => {
            let (_, db) = ctx.open_db(uid_arg).map_err(|e| (-32000, e))?;
            let action = args["action"].as_str().unwrap_or("get");
            if action == "set" {
                let enabled = args["enabled"]
                    .as_bool()
                    .ok_or_else(|| (-32602, "Missing required boolean parameter: enabled".to_string()))?;
                db.set_setting("ai_auto_sync_tasks", if enabled { "1" } else { "0" });
                Ok(json!({ "auto_sync_tasks_enabled": enabled }))
            } else {
                let enabled = db
                    .setting("ai_auto_sync_tasks")
                    .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                    .unwrap_or(false);
                Ok(json!({ "auto_sync_tasks_enabled": enabled }))
            }
        }
        _ => Err((-32602, format!("Unknown tool: {name}"))),
    }
}

fn load_router(db: &Db) -> ProviderRouter {
    let cfg: AiConfig = db
        .setting("ai_config_json")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let keys: HashMap<ProviderKind, String> = vault::load_or_create_master_key()
        .and_then(|m| {
            let blob = db.setting("ai_api_keys_enc")?;
            ai::http::decrypt_api_keys(&m, &blob).ok()
        })
        .unwrap_or_default();
    ProviderRouter::new(cfg, keys)
}

fn range_window_ms(range: &str) -> (i64, i64) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let days: i64 = match range {
        "today" => 1,
        "30d" => 30,
        _ => 7,
    };
    (now.saturating_sub(days * 24 * 3600 * 1000), now)
}

fn is_thread_restricted(db: &Db, thread_id: &str) -> bool {
    db.with_bg_read(|conn| {
        conn.query_row(
            "SELECT (hidden != 0 OR length(trim(pin_hash)) > 0) FROM conversations WHERE id = ?1",
            params![thread_id],
            |r| r.get::<_, i64>(0),
        )
        .map(|v| v != 0)
        .unwrap_or(false)
    })
    .unwrap_or(false)
}

fn list_restricted_thread_ids(db: &Db) -> std::collections::HashSet<String> {
    db.with_bg_read(|conn| {
        let mut set = std::collections::HashSet::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id FROM conversations WHERE hidden != 0 OR length(trim(pin_hash)) > 0",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for id in rows.flatten() {
                    set.insert(id);
                }
            }
        }
        set
    })
    .unwrap_or_default()
}

fn fold_vi_basic(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.to_lowercase().chars() {
        let mapped = match ch {
            'á' | 'à' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ấ' | 'ầ'
            | 'ẩ' | 'ẫ' | 'ậ' => 'a',
            'đ' => 'd',
            'é' | 'è' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' => 'e',
            'í' | 'ì' | 'ỉ' | 'ĩ' | 'ị' => 'i',
            'ó' | 'ò' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ớ' | 'ờ'
            | 'ở' | 'ỡ' | 'ợ' => 'o',
            'ú' | 'ù' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự' => 'u',
            'ý' | 'ỳ' | 'ỷ' | 'ỹ' | 'ỵ' => 'y',
            other => other,
        };
        out.push(mapped);
    }
    out
}

fn search_conversations(
    db: &Db,
    query: &str,
    groups_only: bool,
    limit: usize,
) -> Result<Value, String> {
    let q_fold = fold_vi_basic(query.trim());
    db.with_bg_read(|conn| {
        let type_cond = if groups_only {
            "c.conv_type = 'group'"
        } else {
            "c.conv_type != 'group'"
        };
        let sql = format!(
            "SELECT c.id, c.name, c.conv_type, c.member_count, c.unread, c.last_ts, c.last_text,
                    COALESCE(ac.enabled, 0)
             FROM conversations c
             LEFT JOIN ai_consent ac ON ac.thread_id = c.id
             WHERE {type_cond}
               AND c.hidden = 0
               AND length(trim(c.pin_hash)) = 0
             ORDER BY c.last_ts DESC"
        );
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let mut results = Vec::new();
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)? != 0,
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            if q_fold.is_empty() || fold_vi_basic(&row.1).contains(&q_fold) || row.0.contains(query.trim()) {
                results.push(json!({
                    "thread_id": row.0,
                    "name": row.1,
                    "conv_type": row.2,
                    "member_count": row.3,
                    "unread": row.4,
                    "last_ts": row.5,
                    "last_text": row.6,
                    "ai_consented": row.7
                }));
                if results.len() >= limit {
                    break;
                }
            }
        }
        Ok(json!({ "count": results.len(), "items": results }))
    })?
}

fn query_unread(db: &Db, limit: usize) -> Result<Value, String> {
    db.with_bg_read(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT c.id, c.name, c.conv_type, c.unread, c.last_ts, c.last_text, COALESCE(ac.enabled, 0)
                 FROM conversations c
                 LEFT JOIN ai_consent ac ON ac.thread_id = c.id
                 WHERE c.unread > 0 AND c.hidden = 0 AND length(trim(c.pin_hash)) = 0
                 ORDER BY c.last_ts DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let items: Vec<Value> = stmt
            .query_map(params![limit as i64], |r| {
                Ok(json!({
                    "thread_id": r.get::<_, String>(0)?,
                    "name": r.get::<_, String>(1)?,
                    "conv_type": r.get::<_, String>(2)?,
                    "unread": r.get::<_, i64>(3)?,
                    "last_ts": r.get::<_, i64>(4)?,
                    "last_text": r.get::<_, String>(5)?,
                    "ai_consented": r.get::<_, i64>(6)? != 0
                }))
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        Ok(json!({ "count": items.len(), "unread": items }))
    })?
}

fn read_thread_messages(
    db: &Db,
    thread_id: &str,
    from_ts: i64,
    to_ts: i64,
    limit: usize,
    redact_pii: bool,
) -> Result<Value, String> {
    let mut redactor = ai::redact::RedactionMap::default();
    db.with_bg_read(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT COALESCE(m.msg_id, CAST(m.id AS TEXT)),
                        COALESCE(m.sender_uid, ''),
                        COALESCE(un.name, m.sender, ''),
                        m.direction,
                        m.text,
                        m.ts
                 FROM messages m
                 LEFT JOIN user_names un ON un.uid = m.sender_uid
                 WHERE m.thread_id = ?1
                   AND m.ts >= ?2 AND m.ts <= ?3
                   AND m.hidden = 0 AND m.trashed = 0
                 ORDER BY m.ts DESC
                 LIMIT ?4",
            )
            .map_err(|e| e.to_string())?;
        let mut items: Vec<Value> = stmt
            .query_map(params![thread_id, from_ts, to_ts, limit as i64], |r| {
                let raw_text: String = r.get(4)?;
                let text = if redact_pii {
                    redactor.redact(&raw_text)
                } else {
                    raw_text
                };
                Ok(json!({
                    "msg_id": r.get::<_, String>(0)?,
                    "sender_uid": r.get::<_, String>(1)?,
                    "sender": r.get::<_, String>(2)?,
                    "direction": r.get::<_, String>(3)?,
                    "text": text,
                    "ts": r.get::<_, i64>(5)?
                }))
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        items.reverse();
        Ok(json!({
            "thread_id": thread_id,
            "redacted": redact_pii,
            "count": items.len(),
            "messages": items
        }))
    })?
}

fn build_recordings_payload(ctx: &McpContext, person_name: Option<&str>, limit: usize) -> Value {
    let rec_dir = crate::call_recordings_dir();
    let mut entries = match person_name {
        Some(name) if !name.trim().is_empty() => crate::list_call_recordings_for_name(name),
        _ => crate::list_call_recordings(),
    };
    entries.truncate(limit);
    let total_size_bytes: u64 = entries.iter().map(|e| e.size_bytes).sum();
    let items: Vec<Value> = entries
        .into_iter()
        .map(|e| {
            let duration_label = e.duration_label();
            json!({
                "filename": e.filename,
                "path": e.path.display().to_string(),
                "zalo_name": e.zalo_name,
                "date": e.date_str,
                "time": e.time_str,
                "duration_secs": e.duration_secs,
                "duration_label": duration_label,
                "size_bytes": e.size_bytes,
                "modified_ms": e.modified_ms
            })
        })
        .collect();
    json!({
        "recordings_dir": rec_dir.display().to_string(),
        "auto_record_enabled": crate::call_engine::auto_record_calls_pref(&ctx.data_dir),
        "playing_path": crate::playing_call_recording_path().map(|p| p.display().to_string()),
        "count": items.len(),
        "total_size_bytes": total_size_bytes,
        "recordings": items
    })
}

/// Resolves a recording path or filename and enforces that it stays strictly inside `rec_dir`.
fn resolve_recording_path(rec_dir: &Path, raw: &str) -> Result<PathBuf, String> {
    let candidate = Path::new(raw);
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        rec_dir.join(candidate)
    };
    let canon_dir = std::fs::canonicalize(rec_dir).unwrap_or_else(|_| rec_dir.to_path_buf());
    let canon_target = std::fs::canonicalize(&joined)
        .map_err(|_| format!("Không tìm thấy file ghi âm: {raw}"))?;
    if !canon_target.starts_with(&canon_dir) {
        return Err("Từ chối thao tác: file nằm ngoài thư mục ZagiCall Recordings.".into());
    }
    Ok(canon_target)
}

fn list_consented_threads(db: &Db) -> Result<Value, String> {
    db.with_bg_read(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT c.id, c.name, c.conv_type, c.member_count, c.unread, c.last_ts, c.last_text
                 FROM conversations c
                 INNER JOIN ai_consent ac ON ac.thread_id = c.id
                 WHERE ac.enabled = 1
                   AND c.hidden = 0
                   AND length(trim(c.pin_hash)) = 0
                 ORDER BY c.last_ts DESC",
            )
            .map_err(|e| e.to_string())?;
        let items: Vec<Value> = stmt
            .query_map([], |r| {
                Ok(json!({
                    "thread_id": r.get::<_, String>(0)?,
                    "name": r.get::<_, String>(1)?,
                    "conv_type": r.get::<_, String>(2)?,
                    "member_count": r.get::<_, i64>(3)?,
                    "unread": r.get::<_, i64>(4)?,
                    "last_ts": r.get::<_, i64>(5)?,
                    "last_text": r.get::<_, String>(6)?
                }))
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        Ok(json!({ "count": items.len(), "threads": items }))
    })?
}

fn build_thread_details(db: &Db, thread_id: &str) -> Result<Value, String> {
    let meta = db.with_bg_read(|conn| {
        conn.query_row(
            "SELECT c.id, c.name, c.conv_type, c.member_count, c.unread, c.last_ts, c.last_text,
                    COALESCE(ac.enabled, 0)
             FROM conversations c
             LEFT JOIN ai_consent ac ON ac.thread_id = c.id
             WHERE c.id = ?1",
            params![thread_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)? != 0,
                ))
            },
        )
        .map_err(|e| format!("Không tìm thấy hội thoại {thread_id}: {e}"))
    })??;

    let person_note = ai::store::get_person_note(db, thread_id).ok().flatten();
    let recordings: Vec<Value> = crate::list_call_recordings_for_name(&meta.1)
        .into_iter()
        .take(20)
        .map(|e| {
            let dur = e.duration_label();
            json!({
                "filename": e.filename,
                "path": e.path.display().to_string(),
                "date": e.date_str,
                "time": e.time_str,
                "duration_secs": e.duration_secs,
                "duration_label": dur,
                "size_bytes": e.size_bytes
            })
        })
        .collect();

    Ok(json!({
        "thread_id": meta.0,
        "name": meta.1,
        "conv_type": meta.2,
        "member_count": meta.3,
        "unread": meta.4,
        "last_ts": meta.5,
        "last_text": meta.6,
        "ai_consented": meta.7,
        "relationship_profile": person_note,
        "recordings_count": recordings.len(),
        "recordings": recordings
    }))
}

/// Helper for packaging/docs: returns default path of `accounts_index.json`.
#[allow(dead_code)]
pub fn accounts_index_exists(dir: &Path) -> bool {
    dir.join("accounts_index.json").is_file()
}
