# Zagi Call (`v2.0.2`) — Basancorp

> **Ứng dụng Zalo máy tính & Trí tuệ Quan hệ AI viết thuần Rust + GPUI.**  
> Không Electron · Không WebView · Giao diện 120Hz chuẩn Apple HIG · Bảo mật SQLCipher AES-256 tại chỗ cho **macOS · Windows · Linux**.  
> **Bản quyền thuộc Basancorp** · Giấy phép mã nguồn mở **GPL-3.0-only**.

[**Trang giới thiệu (Landing Page)**](https://trithucnen-max.github.io/zagi-call/) · [**Tải bản v2.0.2**](https://github.com/trithucnen-max/zagi-call/releases/tag/v2.0.2) · [**Hướng dẫn MCP (20 Tools)**](./docs/MCP_GUIDE.md) · [**AI Agent Skill**](./skills/zagi-call/SKILL.md) · [**Hướng dẫn sử dụng**](./docs/USER_GUIDE.md)

---

## Tải về v2.0.2 (Cài đặt ngay)

Tất cả gói cài đặt chính thức đều được phát hành tại [**GitHub Releases v2.0.2**](https://github.com/trithucnen-max/zagi-call/releases/tag/v2.0.2):

| Hệ điều hành | Kiến trúc / GPU | Liên kết tải trực tiếp (`v2.0.2`) | Ghi chú |
|---|---|---|---|
| **macOS (Apple Silicon M1–M4)** | `arm64` · Metal GPUI | [**ZagiCall-2.0.2-macos-arm64-signed.zip**](https://github.com/trithucnen-max/zagi-call/releases/download/v2.0.2/ZagiCall-2.0.2-macos-arm64-signed.zip) (Khuyên dùng · Đã ký Basancorp)<br>[ZagiCall-macos-arm64.dmg](https://github.com/trithucnen-max/zagi-call/releases/download/v2.0.2/ZagiCall-macos-arm64.dmg) · [`.app.tar.gz`](https://github.com/trithucnen-max/zagi-call/releases/download/v2.0.2/ZagiCall-macos-arm64.app.tar.gz) | Kèm sẵn `zagi-call-mcp`, ký `Developer ID Application: BASAN CORPORATION` |
| **macOS (Intel)** | `x86_64` · Metal GPUI | [**ZagiCall-macos-x64.dmg**](https://github.com/trithucnen-max/zagi-call/releases/download/v2.0.2/ZagiCall-macos-x64.dmg) · [`.app.tar.gz`](https://github.com/trithucnen-max/zagi-call/releases/download/v2.0.2/ZagiCall-macos-x64.app.tar.gz) | Hỗ trợ tự động cập nhật |
| **Windows 10 / 11** | `x64` · DirectX GPUI | [**ZagiCall-Setup-x64.exe**](https://github.com/trithucnen-max/zagi-call/releases/download/v2.0.2/ZagiCall-Setup-x64.exe) | Bộ cài đặt Inno Setup, tích hợp sẵn FFmpeg |
| **Linux (Universal)** | `x86_64` · Vulkan GPUI | [**Zagi.Call-2.0.2-x86_64.AppImage**](https://github.com/trithucnen-max/zagi-call/releases/download/v2.0.2/Zagi.Call-2.0.2-x86_64.AppImage) | Chạy ngay trên Wayland & X11, hỗ trợ tự động cập nhật |
| **Linux (Ubuntu / Debian)** | `amd64` · Vulkan GPUI | [**zagi-call_2.0.2_amd64.deb**](https://github.com/trithucnen-max/zagi-call/releases/download/v2.0.2/zagi-call_2.0.2_amd64.deb) | `sudo apt install ./zagi-call_2.0.2_amd64.deb` |
| **Linux (Fedora / RHEL)** | `x86_64` · Vulkan GPUI | [**zagi-call-2.0.2-1.fc42.x86_64.rpm**](https://github.com/trithucnen-max/zagi-call/releases/download/v2.0.2/zagi-call-2.0.2-1.fc42.x86_64.rpm) | `sudo dnf install ./zagi-call-2.0.2-1.fc42.x86_64.rpm` |

> **Kiểm tra toàn vẹn tệp:** [SHA256SUMS.txt](https://github.com/trithucnen-max/zagi-call/releases/download/v2.0.2/SHA256SUMS.txt) · [latest.json](https://github.com/trithucnen-max/zagi-call/releases/download/v2.0.2/latest.json)

---

## Có gì mới ở v2.0.2?

- **Sửa triệt để Camera & Chia sẻ màn hình trên macOS:**
  - Khắc phục lỗi khung hình xám 952 byte do timebase 1 MHz của `AVFoundation` với `libx264` — hiển thị rõ nét cả camera và chia sẻ màn hình `1280px @15fps`.
  - Hỗ trợ chuyển nóng toàn bộ camera (FaceTime HD, Continuity Camera iPhone, Desk View) ngay trong cuộc gọi.
  - Chủ động bật hộp thoại xin quyền **Ghi màn hình (Screen Recording)** của macOS (`CGRequestScreenCaptureAccess` + `NSScreenCaptureUsageDescription`).
- **Tự động ghi âm cuộc gọi liên tục (Auto-Record):**
  - Bật/tắt nhanh ngay tại **Tab `🎙 Ghi âm` (`⌘2`)** hoặc **Thiết lập → Âm thanh**.
  - Tự động ghi âm WAV 16 kHz mono chống vọng (có Echo Gate `-28 dB` & Soft-knee Limiter) ngay khi cuộc gọi 1:1 hoặc nhóm kết nối, lưu theo quy tắc `<Tên zalo>_<YYYY-MM-DD>_<HH>_<MM>_<SS>.wav` vào `~/Documents/ZagiCall Recordings`.
- **MCP Server nâng cấp lên 20 công cụ + 4 Resources & AI Agent Skill:**
  - Bổ sung quản lý file ghi âm, bật/tắt tự động ghi âm, chuyển đổi camera/mic/loa, hỏi đáp AI (`zagi_call_ask_ai`), quản lý AI provider và hồ sơ 360° (`zagi_call_thread_details`).
  - Đóng gói sẵn [skills/zagi-call/SKILL.md](./skills/zagi-call/SKILL.md) giúp Antigravity, Claude Code và các AI Agent vận hành Zagi Call chính xác ngay lập tức.

---

## Tính năng cốt lõi

1. **Giao diện thuần GPUI 120Hz chuẩn Apple HIG:**
   - Thanh điều hướng macOS Neutral Rail, cửa sổ Thiết lập 2 cột chuẩn macOS System Settings, bảng màu **Sáng** & **Tối** đạt chuẩn tương phản WCAG AA (`≥ 4,5:1`).
   - Hỗ trợ đầy đủ phím tắt: `⌘1` Tin nhắn · `⌘2` Tổng quan AI & Ghi âm · `⌘3` Danh bạ · `⌘4` Công việc · `⌘I` Hồ sơ chi tiết · `⌘⇧S` Tóm tắt AI.
2. **Trí tuệ Quan hệ AI (Local CLI + BYOK API):**
   - Tận dụng trực tiếp gói AI sẵn có trên máy: **Claude Code CLI (`claude`)**, **Antigravity CLI (`agy`)**, **Codex CLI (`codex`)**, hoặc dự phòng qua API Key (Anthropic, OpenAI, Gemini — mã hoá bằng OS Keyring).
   - Tổng hợp tin nhắn theo khoảng thời gian (`Hôm nay` / `7 ngày` / `30 ngày`), phát hiện hội thoại **Cần hồi đáp**, hỏi đáp tự nhiên (Q&A), và xây dựng **Hồ sơ quan hệ** theo từng người.
   - Luôn loại trừ hội thoại ẩn/khóa PIN và tự động che SĐT, email, OTP, số tài khoản trước khi gửi AI.
3. **Nghe gọi 1:1 & Họp nhóm chuyên nghiệp:**
   - Engine thoại/video thuần Rust (Opus 16 kHz, H.264/HEVC, SRTP AES-128-CTR + HMAC-SHA1).
   - Khử vọng (AEC) & Lọc ồn đa mức (`Tắt` / `Nhẹ` / `Vừa` / `Mạnh`).
   - **Ghi âm cuộc gọi chủ động & tự động**, kèm **Trình quản lý file ghi âm** tập trung và lịch sử ghi âm theo từng người dùng (nghe lại, mở thư mục, xoá).
4. **Kết nối AI Agent qua Native MCP (`zagi-call-mcp`):**
   - Máy chủ MCP JSON-RPC 2.0 (`stdio`) viết thuần Rust, đóng gói sẵn trong ứng dụng với **20 công cụ** và **4 resources**.
   - Xem hướng dẫn kết nối Antigravity & Claude Code tại [docs/MCP_GUIDE.md](./docs/MCP_GUIDE.md).
5. **Bảo mật & Quyền riêng tư tuyệt đối tại chỗ:**
   - 100% dữ liệu lưu cục bộ trên máy tính cá nhân, không đồng bộ lên máy chủ trung gian.
   - `master_key` 32-byte lưu trong OS Keyring → HKDF-SHA256 → **SQLCipher AES-256** + tìm kiếm toàn văn FTS5 tiếng Việt không dấu/có dấu.
   - Khoá hội thoại ẩn bằng **Argon2id**, chặn gửi trạng thái Đang soạn / Đã xem / Đã nhận.

---

## Kết nối AI Agent (MCP) trong 10 giây

**Antigravity** (`~/.gemini/config/mcp_config.json`):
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

**Claude Code:**
```bash
claude mcp add zagi-call -- /Applications/ZagiCall.app/Contents/MacOS/zagi-call-mcp
```

---

## Biên dịch, Kiểm thử & Đóng gói từ mã nguồn

```bash
# Kiểm tra biên dịch & chạy bộ test
cargo check --bin zagi-call
cargo test -p zalo-media
cargo test -p zalo-app --lib
cargo clippy --bin zagi-call -- -D clippy::correctness -D clippy::let_underscore_future

# Đóng gói & ký chữ ký macOS (Developer ID Application: BASAN CORPORATION)
bash scripts/package-macos-basancorp.sh
```

---

## Bản quyền & Miễn trừ trách nhiệm

- **Bản quyền:** © 2026 **Basancorp**. Phát hành theo giấy phép **GNU GPL v3.0 (`GPL-3.0-only`)** — xem [LICENSE](LICENSE).
- **Độc lập:** Zagi Call là ứng dụng mã nguồn mở độc lập của Basancorp, **không thuộc, không được tài trợ hay liên kết** với Công ty Cổ phần VNG hoặc Zalo. Tên gọi "Zalo" là nhãn hiệu đã đăng ký của VNG và chỉ được nhắc tới để mô tả khả năng tương thích.
