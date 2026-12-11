# Security Policy (Chính sách bảo mật)

## Phiên bản được hỗ trợ

Các bản vá bảo mật luôn được ưu tiên cho phiên bản phát hành mới nhất trên [GitHub Releases](https://github.com/basancorp/zagi-call/releases).

## Nguyên tắc bảo vệ dữ liệu của Zagi Call

- **Hạn chế tối đa kết nối bên thứ ba:** Zagi Call kết nối trực tiếp tới hạ tầng Zalo của người dùng và GitHub Releases (khi kiểm tra/tải bản cập nhật).
  - **Mã QR chuyển khoản ngân hàng:** Được sinh **100% cục bộ (offline)** bằng chuẩn EMVCo/NAPAS 247 thuần Rust — không gửi mã BIN, số tài khoản hay tên chủ tài khoản tới bất kỳ máy chủ bên thứ ba nào.
  - **Ảnh bản đồ vị trí:** Ưu tiên hiển thị ảnh bản đồ thu nhỏ đi kèm từ CDN của Zalo; chỉ khi tin nhắn vị trí chỉ có toạ độ mà thiếu ảnh thu nhỏ từ Zalo thì Zagi Call mới tải ô bản đồ công khai từ `tile.openstreetmap.org` để giữ nguyên trải nghiệm xem vị trí trực tiếp (bấm vào thẻ sẽ mở chi tiết trên Google Maps bằng trình duyệt ngoài).
- **Mã hoá tại chỗ & Chế độ an toàn chỉ lưu RAM:** Khoá phiên đăng nhập và cookie được bảo vệ bằng Envelope Encryption (khoá chủ lưu trong OS Keyring → HKDF-SHA256 → AES-256-GCM); cơ sở dữ liệu tin nhắn cục bộ được mã hoá bằng SQLCipher AES-256. Khi OS Keyring không khả dụng, Zagi Call **mặc định không tự động ghi `session.json` hay CSDL dạng rõ xuống đĩa** — phiên chỉ tồn tại trong RAM kèm cảnh báo rõ trên giao diện (chỉ lưu không mã hoá nếu người dùng chủ động bật tuỳ chọn `allow_unencrypted_storage` hoặc biến môi trường `ZAGI_ALLOW_UNENCRYPTED_STORAGE=1`).
- **Xác thực cập nhật:** Trình tự cập nhật chỉ chấp nhận tải qua HTTPS từ `github.com/basancorp/zagi-call/releases/` (và host release-asset chính thức của GitHub), kiểm tra mã băm SHA-256 và chữ ký số Ed25519 khi khoá công khai được nhúng trong bản phát hành.

## Báo cáo lỗ hổng bảo mật

Nếu bạn phát hiện lỗ hổng liên quan tới rò rỉ phiên đăng nhập, mã hoá cục bộ, hoặc cơ chế cập nhật, **vui lòng không mở issue công khai trước khi có bản vá**.

Hãy báo riêng qua một trong hai cách:
1. Mở **Private Vulnerability Report** ngay trong tab **Security → Advisories** trên GitHub của repo này.
2. Mô tả rõ phiên bản Zagi Call, hệ điều hành, các bước tái hiện và tác động dự kiến.

Mọi báo cáo hợp lệ sẽ được phản hồi và ưu tiên khắc phục sớm nhất có thể.
