# AGENTS.md

Chuẩn kỹ thuật và quy ước phát triển cho **Zagi Call** (`zagi-call`). Tài liệu này áp dụng chung cho cả lập trình viên và công cụ hỗ trợ lập trình (AI coding agents) làm việc trên repository.

Chi tiết từng mảng quy chuẩn nằm trong thư mục `.agents/rules/`:
- `.agents/rules/architecture.md` — Kiến trúc Pure Rust + GPUI, tách luồng UI, tối ưu RAM/media và đa nền tảng.
- `.agents/rules/security-and-license.md` — Mã hoá dữ liệu tại chỗ, an toàn auto-updater, giấy phép GPL-3.0-only, nhãn hiệu và chính sách chống lạm dụng.
- `.agents/rules/verification.md` — Cổng kiểm thử bắt buộc và quy ước phát hành.

## Tóm tắt nhanh các nguyên tắc bắt buộc

1. **100% Pure Rust + GPUI:** Không đưa Electron, WebView, Dioxus, GTK, GDK, WebKitGTK hoặc Cairo vào dependency.
2. **Không chặn luồng UI chính:** Mọi thao tác SQLite, HTTP, tệp tin lớn, crypto, media nặng hoặc tải bản cập nhật phải chạy nền trên Tokio (`crate::app::spawn_bg`) rồi đẩy trạng thái về `Entity<AppStore>` với `cx.notify()`.
3. **Sẵn sàng đa nền tảng (Linux · Windows · macOS):** Mọi crate hoặc syscall đặc thù hệ điều hành (`wayland`, `x11`, `ksni`, `zbus`, `v4l2`, Win32, Cocoa) phải được tách bằng `#[cfg(target_os = "...")]` và `[target.'cfg(...)'.dependencies]` trong `Cargo.toml`.
4. **An toàn dữ liệu & cập nhật:** Không lưu secret/cookie dạng rõ trên đĩa; trình cập nhật (`src/system/updater.rs`) chỉ tải qua HTTPS từ GitHub Releases chính thức và xác thực SHA-256 + Ed25519.
5. **Chống lạm dụng (Anti-Abuse):** Không triển khai hoặc tiếp nhận tính năng spam, gửi tin hàng loạt hay tự động hoá nuôi tài khoản.
6. **Kiểm chứng trước khi hoàn tất:**
   ```bash
   cargo check
   cargo test
   cargo test -p zalo-app
   cargo clippy --bin zagi-call -- -D clippy::correctness -D clippy::let_underscore_future
   ```
