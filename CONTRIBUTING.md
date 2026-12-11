# Đóng góp cho Zagi Call (`zagi-call`)

Cảm ơn bạn đã quan tâm và muốn cải thiện Zagi Call. Mọi báo lỗi, góp ý trải nghiệm và Pull Request giúp ứng dụng nhanh, gọn và ổn định hơn đều rất được hoan nghênh.

## Quy trình nhanh trước khi gửi PR

1. Fork repo và tạo nhánh riêng từ nhánh chính cho từng thay đổi rõ ràng.
2. Đảm bảo toàn bộ cổng kiểm tra chạy xanh trên máy của bạn:

```bash
cargo check
cargo test
cargo test -p zalo-app
cargo clippy --bin zagi-call -- -D clippy::correctness -D clippy::let_underscore_future
```

3. Mô tả ngắn gọn vấn đề, cách sửa và kết quả đã kiểm thử trong phần mô tả PR (nếu sửa giao diện, hãy đính kèm ảnh chụp trước/sau).

## Nguyên tắc kỹ thuật chung

- **Thuần Rust + GPUI:** không đưa Electron, WebView, GTK hay WebKitGTK quay lại dự án.
- **Giữ mượt giao diện:** mọi thao tác SQLite, mạng, đọc/ghi tệp lớn, giải mã media hoặc tải cập nhật phải chạy nền trên Tokio (`crate::app::spawn_bg`), không chặn luồng UI chính.
- **Sẵn sàng đa nền tảng:** các phụ thuộc hoặc syscall riêng của Linux/Windows/macOS phải được tách rõ bằng `#[cfg(target_os = "...")]` và `[target.'cfg(...)'.dependencies]` trong `Cargo.toml`.
- **An toàn dữ liệu:** không lưu secret/cookie dạng rõ trên đĩa; giữ nguyên kiểm tra HTTPS + SHA-256/Ed25519 của trình cập nhật.

## Phạm vi không tiếp nhận (Anti-Abuse)

Zagi Call được xây dựng cho nhu cầu nhắn tin và làm việc hằng ngày của người dùng máy tính. Dự án **không tiếp nhận** các thay đổi phục vụ gửi tin rác (spam), tự động hoá nuôi tài khoản hàng loạt, hoặc vượt qua giới hạn an toàn tài khoản.

## Giấy phép & Nhãn hiệu

Bằng việc gửi đóng góp, bạn đồng ý mã đóng góp của mình được phát hành theo giấy phép **GPL-3.0-only** ([LICENSE](LICENSE)) và tôn trọng chính sách nhãn hiệu tại [TRADEMARK.md](TRADEMARK.md).
