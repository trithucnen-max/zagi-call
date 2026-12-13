---
name: zagi-call
description: Control and query Zagi Call (macOS/Windows/Linux Zalo desktop & VoIP client) via the native `zagi-call-mcp` MCP server — search Vietnamese groups/people/messages, inspect 360° relationship profiles, run AI summaries & Q&A, manage 16 kHz call recordings, toggle continuous auto-recording, switch audio/video devices, and schedule todos/reminders.
---

# Zagi Call AI Agent Skill

Use this skill whenever the user asks to inspect, summarize, search, organize, or configure **Zagi Call** (messages, groups, contacts, relationship profiles, call recordings, auto-record mode, audio/video devices, AI providers, or todos/reminders) via the `zagi-call` MCP server.

---

## 1. Prerequisites & Connection

The MCP server binary is bundled and signed inside Zagi Call:
- **macOS:** `/Applications/ZagiCall.app/Contents/MacOS/zagi-call-mcp`
- **Source build:** `cargo build --release -p zalo-app --bin zagi-call-mcp`

MCP client config (`~/.gemini/config/mcp_config.json`):
```json
{
  "mcpServers": {
    "zagi-call": {
      "command": "/Applications/ZagiCall.app/Contents/MacOS/zagi-call-mcp",
      "args": []
    }
  }
}
```

---

## 2. Core Workflows (Tool Playbooks)

### A. Find a person or group & get full 360° context
1. Call `zagi_call_search_people` (for 1:1 contacts) or `zagi_call_search_groups` (for groups) — Vietnamese diacritics are optional (`"vo hien"` matches `"Vợ Hiền"`).
2. Call `zagi_call_thread_details(thread_id)` to retrieve metadata, AI consent status, saved relationship profile + manual `user_note`, and all matching call recordings in one call.
3. If needed, call `zagi_call_get_thread_messages(thread_id, limit)` (keep `redact_pii: true` unless the user explicitly asks for unredacted details).

### B. Daily briefing / Unread triage / AI Summaries
1. Call `zagi_call_get_unread` to see all unread non-hidden chats.
2. Call `zagi_call_list_ai_consent` to see which threads are opted into AI summarization.
   - To include a new thread, call `zagi_call_set_ai_consent(thread_id, enabled: true)`.
3. Call `zagi_call_summarize_period(range: "today" | "7d" | "30d")` for a prioritized **Needs-Reply** overview, or `zagi_call_summarize_thread(thread_id, range)` for a single thread.
4. For targeted follow-up questions on a thread, call `zagi_call_ask_ai(thread_id, question, range)`.

### C. Call Recordings & Continuous Auto-Record
- Recordings are saved as 16 kHz mono WAV files in `~/Documents/ZagiCall Recordings/` with naming `<Tên zalo>_<YYYY-MM-DD>_<HH>_<MM>_<SS>.wav`.
- **List all or per-contact recordings:** `zagi_call_list_recordings(person_name?, limit?)` or read resource `zagicall://recordings`.
- **Play / stop / reveal / delete a recording:** `zagi_call_manage_recording(action: "play" | "stop_playback" | "reveal" | "delete", path?)`.
  - Always confirm with the user before calling `action: "delete"`.
- **Enable/disable continuous auto-recording for all calls:** `zagi_call_auto_record(action: "get" | "set", enabled?)`.

### D. Audio / Video Devices & AI Providers
- **Inspect or switch camera/mic/speaker:** `zagi_call_devices(action: "list" | "set_camera" | "set_audio", camera?, input?, output?)`.
- **Inspect or switch primary AI provider:** `zagi_call_ai_providers(action: "status" | "set_primary", provider?)` (`claude_cli`, `agy_cli`, `codex_cli`, `anthropic_api`, `openai_api`, `gemini_api`).

### E. Todos & Follow-up Reminders
- Call `zagi_call_manage_todos(action: "list" | "create" | "toggle" | "delete", ...)` to track commitments extracted from chats or calls.
- Always link `thread_id` when creating a todo related to a specific contact or group.

---

## 3. Privacy & Safety Guardrails (Mandatory)

1. **Hidden & PIN-locked chats are strictly off-limits** — Zagi Call MCP refuses all reads/summaries on them; never attempt to bypass this.
2. **PII redaction by default** — keep `redact_pii: true` when reading messages unless the user explicitly needs a phone number/email/account number.
3. **Confirm destructive actions** — always ask the user before deleting a call recording (`zagi_call_manage_recording(action: "delete")`) or deleting todos.
4. **No spam or bulk automation** — Zagi Call MCP is designed for personal productivity, relationship intelligence, and call management only.
