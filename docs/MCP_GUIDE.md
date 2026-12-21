# Zagi Call MCP Server (`zagi-call-mcp`)

Máy chủ **Model Context Protocol (MCP)** viết thuần Rust (JSON-RPC 2.0 qua `stdio`), đóng gói và ký chữ ký sẵn cùng **Zagi Call** để kết nối trực tiếp với **Antigravity**, **Claude Code**, **Claude Desktop**, **Cursor** hoặc bất kỳ AI Agent nào hỗ trợ MCP.

---

## 1. Vị trí tệp thực thi

- **macOS (đã đóng gói & ký chữ ký):** `/Applications/ZagiCall.app/Contents/MacOS/zagi-call-mcp`
- **Biên dịch từ mã nguồn:**
  ```bash
  cargo build --release -p zalo-app --bin zagi-call-mcp
  # -> target/release/zagi-call-mcp
  ```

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

### Cài đặt Skill cho AI Agent
Sao chép thư mục `skills/zagi-call/` vào thư mục skills của AI Agent (ví dụ `~/.gemini/config/skills/zagi-call/` trên Antigravity) để Agent hiểu rõ toàn bộ 20 công cụ, quy trình làm việc và quy tắc bảo mật của Zagi Call.

---

## 3. Danh sách 20 công cụ (Tools)

### Tài khoản & Trạng thái
| Công cụ | Mục đích |
|---|---|
| `zagi_call_status` | Kiểm tra tài khoản đang dùng, số hội thoại, trạng thái ghi âm tự động, số file ghi âm & trạng thái AI CLI/API |
| `zagi_call_list_accounts` | Liệt kê các tài khoản Zalo đã lưu trên máy |

### Tìm kiếm & Đọc hội thoại
| Công cụ | Mục đích |
|---|---|
| `zagi_call_search_groups` | Tìm kiếm **nhóm** theo tên tiếng Việt (có dấu / không dấu) |
| `zagi_call_search_people` | Tìm kiếm **người dùng** theo tên tiếng Việt |
| `zagi_call_search_messages` | Tìm kiếm toàn văn FTS5 tiếng Việt trong lịch sử tin nhắn cục bộ |
| `zagi_call_get_thread_messages` | Đọc tin nhắn gần đây của hội thoại/nhóm (mặc định che SĐT/email/OTP/STK) |
| `zagi_call_get_unread` | Liệt kê các hội thoại/nhóm chưa đọc |
| `zagi_call_thread_details` | Xem **hồ sơ 360°** của 1 người/nhóm: metadata, quyền AI, hồ sơ quan hệ, ghi chú và toàn bộ file ghi âm cuộc gọi liên quan |

### Trí tuệ AI & Quản lý quan hệ
| Công cụ | Mục đích |
|---|---|
| `zagi_call_list_ai_consent` | Liệt kê tất cả hội thoại/nhóm đã bật quyền tổng hợp AI |
| `zagi_call_set_ai_consent` | Bật/tắt quyền tổng hợp AI cho từng hội thoại (từ chối hội thoại ẩn/PIN) |
| `zagi_call_summarize_thread` | Tóm tắt AI một hội thoại/nhóm (`today` / `7d` / `30d`) kèm cache SQLCipher |
| `zagi_call_summarize_period` | Tổng quan AI & danh sách **Cần hồi đáp** cho toàn bộ hội thoại đã bật AI |
| `zagi_call_ask_ai` | Hỏi đáp tự nhiên về nội dung của 1 hội thoại/nhóm (dựa trên bản tóm tắt + tin nhắn đã che PII) |
| `zagi_call_person_profile` | Đọc/làm mới **Hồ sơ quan hệ** của 1 người hoặc lưu ghi chú tay (`user_note`) |
| `zagi_call_ai_providers` | Kiểm tra trạng thái AI CLI (`claude`, `agy`, `codex`) & BYOK API, hoặc đổi AI mặc định (`set_primary`) |

### Ghi âm cuộc gọi & Thiết bị (Audio / Video)
| Công cụ | Mục đích |
|---|---|
| `zagi_call_list_recordings` | Liệt kê file ghi âm cuộc gọi WAV 16 kHz trong `~/Documents/ZagiCall Recordings` (mới nhất trước, lọc được theo tên Zalo) |
| `zagi_call_manage_recording` | Nghe lại (`play`), dừng phát (`stop_playback`), mở trong Finder/Explorer (`reveal`), hoặc xoá (`delete` — chỉ cho phép trong thư mục ghi âm) |
| `zagi_call_auto_record` | Xem (`get`) hoặc bật/tắt (`set`) chế độ **Tự động ghi âm cuộc gọi** liên tục |
| `zagi_call_devices` | Liệt kê camera/mic/loa hiện có (`list`), hoặc đặt camera (`set_camera`) và mic/loa (`set_audio`) ưu tiên |

### Công việc & Lịch hẹn
| Công cụ | Mục đích |
|---|---|
| `zagi_call_manage_todos` | Liệt kê, tạo mới, đánh dấu xong, xoá việc cần làm & xem nhắc hẹn trong chat (`local_todos`) |
| `zagi_call_auto_sync_tasks` | Xem (`get`) hoặc bật/tắt (`set`) chế độ tự động gán việc AI bóc từ luồng chat lên Zalo Task / Nhắc hẹn |

---

## 4. MCP Resources

- `zagicall://accounts` — Danh sách tài khoản Zalo đã lưu.
- `zagicall://unread` — Danh sách hội thoại/nhóm chưa đọc.
- `zagicall://todos` — Danh sách việc cần làm & nhắc hẹn cục bộ.
- `zagicall://recordings` — Danh mục toàn bộ file ghi âm cuộc gọi & trạng thái tự động ghi âm.

---

## 5. Nguyên tắc bảo mật
- Mở trực tiếp cơ sở dữ liệu SQLCipher mã hoá AES-256 qua OS Keyring trên máy cục bộ.
- **Luôn loại trừ** hội thoại ẩn hoặc khóa PIN; mặc định che SĐT, email, OTP, số tài khoản ngân hàng.
- Thao tác xoá/mở file ghi âm bị ràng buộc chặt trong `~/Documents/ZagiCall Recordings` (chống path traversal).
- Không bao giờ trả về API key thô và không hỗ trợ gửi tin hàng loạt/spam.
