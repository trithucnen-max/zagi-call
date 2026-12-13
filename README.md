# Zagi Call (`zagi-call`) — Basancorp

> **Ứng dụng nhắn tin & gọi điện máy tính viết thuần Rust trên GPUI.**  
> Không Electron · Không WebView · Gọn nhẹ, bảo mật tại chỗ cho **macOS · Windows · Linux**.  
> **Bản quyền thuộc Basancorp** · Giấy phép mã nguồn mở **GPL-3.0-only**.

[**Kho mã nguồn GitHub**](https://github.com/trithucnen-max/zagi-call) · [**Bản phát hành (Releases)**](https://github.com/trithucnen-max/zagi-call/releases) · [**Hướng dẫn sử dụng & Triển khai**](./docs/USER_GUIDE.md) · [**Hướng dẫn đóng gói**](./docs/PACKAGING.md)

Zagi Call được phát triển bởi **Basancorp** bằng **Rust** và **GPUI** (engine dựng giao diện GPU), biên dịch trực tiếp xuống API đồ họa gốc của từng hệ điều hành (**Metal** trên macOS, **DirectX** trên Windows, **Vulkan** trên Linux) để giữ giao diện 120Hz mượt mà, tiết kiệm RAM và không phụ thuộc trình duyệt nhúng.

---

## Tính năng nổi bật

- **Nhẹ tài nguyên, giao diện 120Hz:** Giao diện thuần GPUI hỗ trợ theme **Sáng**, **Tối** và **Theo hệ thống**, bộ nhớ đệm GPU `RenderImage` tối ưu `O(1)` LRU.
- **Nghe gọi 1:1 & Họp nhóm chất lượng cao:**
  - Engine thoại/video thuần Rust (Opus 16 kHz, H.264/HEVC `libavcodec`, SRTP AES-128-CTR + HMAC-SHA1 có kiểm tra constant-time & chống phát lại replay window 64 gói, Zavi SFU).
  - **Khử vọng (AEC) & Lọc ồn cuộc gọi đa mức độ (`Tắt` / `Nhẹ` / `Vừa` / `Mạnh`):** Bộ xử lý DSP thuần Rust (`CaptureDsp` + `FarEndRef`) hoạt động trên macOS CoreAudio và Windows WASAPI (cùng PipeWire AEC trên Linux). Cho phép bật/tắt và chuyển đổi mức lọc ồn tức thì trong **Cài đặt → Âm thanh** hoặc **ngay trong cửa sổ cuộc gọi**.
  - Hỗ trợ **chia sẻ màn hình**, chọn nóng thiết bị Micro / Loa / Camera ngay trong cuộc gọi và trả lời nhanh khi từ chối cuộc gọi đến.
- **Nhắn tin & làm việc đầy đủ:** Định dạng chữ phong phú (`Aa` / ZStyle, dán HTML/Markdown), gom cụm ảnh/video + Lightbox toàn màn hình, gửi/tải tệp dung lượng lớn, sticker động, emoji đầy đủ, bình chọn nhóm (Poll), nhắc hẹn, thẻ OA và mã QR chuyển khoản ngân hàng sinh 100% offline.
- **Bảo mật & Quyền riêng tư tại chỗ:**
  - **Envelope Encryption:** Lưu duy nhất `master_key` 32-byte trong OS Keyring (Apple Keychain / Windows Credential Manager / Secret Service) → HKDF-SHA256 → AES-256-GCM cho phiên đăng nhập và **SQLCipher AES-256** cho CSDL tin nhắn cục bộ. Nếu Keyring vắng mặt, mặc định giữ phiên trong RAM (không âm thầm ghi plaintext).
  - **Bảo vệ tệp tải về:** Tự động gắn cờ nguồn tải Internet (`com.apple.quarantine` trên macOS, `Zone.Identifier` trên Windows) và chuyển sang mở thư mục chứa tệp (`reveal_in_folder`) đối với tệp thực thi/kịch bản nguy hiểm thay vì chạy trực tiếp.
  - **3 lớp riêng tư & PIN ẩn hội thoại:** Chặn gửi trạng thái *Đang soạn*, *Đã nhận*, *Đã xem*; lưu tin nhắn thu hồi; ẩn hội thoại bảo vệ bằng mã PIN băm **Argon2id**.
  - **Tìm kiếm ngoại tuyến FTS5 tiếng Việt:** Hỗ trợ tìm cả có dấu lẫn không dấu (NFC/NFD) với kết nối SQLite WAL cô lập hoàn toàn khỏi luồng UI.
- **Tự động cập nhật an toàn:** Tải qua HTTPS từ GitHub Releases (`trithucnen-max/zagi-call`), kiểm tra **SHA-256** và chữ ký số **Ed25519** (`ring`).

---

## Tải về & Cài đặt

Tải bộ cài đặt tại [**GitHub Releases**](https://github.com/trithucnen-max/zagi-call/releases):

| Hệ điều hành | Đồ họa GPU | Gói cài đặt | Tự động cập nhật |
|---|---|---|---|
| **macOS** (Apple Silicon & Intel) | Metal GPUI | `ZagiCall-macos-arm64.dmg` · `ZagiCall-macos-x64.dmg` · `.app.tar.gz` | Hỗ trợ trực tiếp |
| **Windows** (10 1903+ / 11 x64) | DirectX GPUI | `ZagiCall-Setup-x64.exe` · `zagi-call-windows-x64.zip` (Portable) | Hỗ trợ trực tiếp |
| **Linux** (x86_64 · Wayland & X11) | Vulkan GPUI | `ZagiCall-*-x86_64.AppImage` · `.deb` · `.rpm` | Hỗ trợ trực tiếp trên `.AppImage` |

---

## Cấu trúc dự án

```text
src/                       Giao diện GPUI, AppStore, tích hợp hệ thống & auto-updater
  src/main.rs              Khởi chạy GPUI + Tokio, quản lý cửa sổ chính & cửa sổ gọi
  src/app/                 AppStore, event pump realtime, actions (chat/social/media/call/updater)
  src/ui/                  Thành phần giao diện thuần GPUI (rail, sidebar, chat, composer, settings…)
  src/system/              System tray, dock badge, thông báo, âm thanh, window_state, updater
crates/
  crates/zalo-core/        Giao thức lõi: login QR, mã hoá, HTTP envelope, WS, sync-v2, ZRTC/SRTP
  crates/zalo-app/         AppCore, SQLCipher + FTS5, realtime, sync, call 1:1 & nhóm, media
  crates/zalo-media/       Codec & DSP âm thanh/hình ảnh (Opus, CaptureDsp AEC/lọc ồn, H.264, cpal)
  crates/xim-ctext-patch/  Bản vá X11 Compound Text cho bộ gõ tiếng Việt trên Linux X11
scripts/                   Đóng gói macOS (ký Basancorp), Linux (.AppImage/.deb/.rpm) & latest.json
docs/                      USER_GUIDE.md, PACKAGING.md & trang giới thiệu (site/)
openwiki/                  Tài liệu kiến trúc chuẩn hoá cho kỹ sư & AI agent
```

---

## Biên dịch, Kiểm thử & Đóng gói

### Yêu cầu môi trường
- **Rust:** `rustc 1.100.1+` (cài kèm `clippy`), `cmake` (cho `opusic-sys`).
- **macOS:** Cài đặt **Xcode** (để có trình biên dịch `metal` shader cho `gpui-pre-apple`), `brew install cmake opus pkg-config ffmpeg`.
- **Windows:** Visual Studio Build Tools (C++), CMake, Strawberry Perl, NASM, Inno Setup 6.

### Lệnh kiểm chứng bắt buộc
```bash
cargo check
cargo test -p zalo-core --lib
cargo test -p zalo-app --lib
cargo test -p zalo-media
cargo clippy --bin zagi-call -- -D clippy::correctness -D clippy::let_underscore_future
```

### Đóng gói & Ký ứng dụng macOS bằng chứng chỉ Basancorp
```bash
sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
bash scripts/package-macos-basancorp.sh
```
Script tự động build `zagi-call`, tạo bundle `dist/ZagiCall.app` (đủ `Info.plist` quyền Micro/Camera và bản quyền Basancorp), ký bằng `Developer ID Application: BASAN CORPORATION (JFT5TLZ3HK)` (`--options runtime --timestamp`) và kiểm tra chữ ký bằng `codesign --verify --deep --strict`.

Xem hướng dẫn chi tiết tại [docs/USER_GUIDE.md](./docs/USER_GUIDE.md) và [docs/PACKAGING.md](./docs/PACKAGING.md).

---

## Bản quyền, Nhãn hiệu & Miễn trừ trách nhiệm

- **Bản quyền:** © 2026 **Basancorp**. Phát hành theo giấy phép **GNU GPL v3.0 (`GPL-3.0-only`)** — xem [LICENSE](LICENSE).
- **Nhãn hiệu:** Tên gọi **"Zagi Call"** và tài nguyên thương hiệu thuộc Basancorp (xem [TRADEMARK.md](TRADEMARK.md)).
- **Độc lập:** Zagi Call là ứng dụng mã nguồn mở độc lập của Basancorp, **không thuộc, không được tài trợ hay liên kết** với Công ty Cổ phần VNG hoặc Zalo. Tên gọi "Zalo" là nhãn hiệu đã đăng ký của VNG và chỉ được nhắc tới để mô tả khả năng tương thích.
- **Bảo mật & An toàn tài khoản:** Xem [SECURITY.md](SECURITY.md) và [CONTRIBUTING.md](CONTRIBUTING.md). Người dùng tự chịu trách nhiệm khi sử dụng ứng dụng khách bên thứ ba.
