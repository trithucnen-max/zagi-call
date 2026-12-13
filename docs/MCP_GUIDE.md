# Zagi Call MCP Server (`zagi-call-mcp`)

Máy chủ **Model Context Protocol (MCP)** viết thuần Rust (JSON-RPC 2.0 qua `stdio`), đóng gói cùng **Zagi Call** để kết nối trực tiếp với **Antigravity**, **Claude Code**, **Claude Desktop** hoặc **Hermes**.

---

## 1. Biên dịch

```bash
cargo build --release -p zalo-app --bin zagi-call-mcp
```

Tệp thực thi nằm tại: `target/release/zagi-call-mcp` (hoặc bên trong `ZagiCall.app/Contents/MacOS/zagi-call-mcp` sau khi chạy `scripts/package-macos-basancorp.sh`).

---

## 2. Cấu hình kết nối

### Antigravity (`~/.gemini/config/mcp_config.json`)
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

### Claude Code
```bash
claude mcp add zagi-call -- /Applications/ZagiCall.app/Contents/MacOS/zagi-call-mcp
```

---

## 3. Danh sách 12 công cụ (Tools)

| Công cụ | Mục đích |
|---|---|
| `zagi_call_status` | Kiểm tra tài khoản đang dùng, số hội thoại, trạng thái AI CLI (`claude`, `agy`, `codex`) & API key |
| `zagi_call_list_accounts` | Liệt kê các tài khoản Zalo đã lưu trên máy |
| `zagi_call_search_groups` | Tìm kiếm **nhóm** theo tên tiếng Việt (có dấu / không dấu) |
| `zagi_call_search_people` | Tìm kiếm **người dùng** theo tên tiếng Việt |
| `zagi_call_search_messages` | Tìm kiếm toàn văn FTS5 tiếng Việt trong lịch sử tin nhắn cục bộ |
| `zagi_call_get_thread_messages` | Đọc tin nhắn gần đây của hội thoại/nhóm (mặc định che SĐT/email/OTP/STK) |
| `zagi_call_get_unread` | Liệt kê các hội thoại/nhóm chưa đọc |
| `zagi_call_set_ai_consent` | Bật/tắt quyền tổng hợp AI cho từng hội thoại (từ chối hội thoại ẩn/PIN) |
| `zagi_call_summarize_thread` | Tóm tắt AI một hội thoại/nhóm (`today` / `7d` / `30d`) kèm cache SQLCipher |
| `zagi_call_summarize_period` | Tổng quan AI & danh sách **Cần hồi đáp** cho toàn bộ hội thoại đã bật AI |
| `zagi_call_person_profile` | Đọc/làm mới **Hồ sơ quan hệ** của 1 người hoặc lưu ghi chú tay (`user_note`) |
| `zagi_call_manage_todos` | Liệt kê, tạo mới, đánh dấu xong, xoá việc cần làm & lịch hẹn (`local_todos`) |

**Bảo mật:** Mọi công cụ đều mở trực tiếp DB SQLCipher mã hoá AES-256 qua OS Keyring, **luôn loại trừ hội thoại ẩn hoặc khóa PIN**, và không bao giờ thực hiện gửi tin hàng loạt/spam.
