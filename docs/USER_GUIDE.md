# Hướng dẫn Sử dụng & Triển khai Zagi Call (Basancorp)

Tài liệu hướng dẫn chi tiết cách cài đặt, sử dụng các tính năng bảo mật/lọc ồn cuộc gọi và quy trình biên dịch, ký số, phát hành **Zagi Call** (`zagi-call`) trên **macOS** và **Windows**.

---

## 1. Hướng dẫn sử dụng nhanh

### 1.1 Đăng nhập & Bảo mật phiên
1. Mở **Zagi Call** và quét mã QR bằng ứng dụng Zalo trên điện thoại.
2. Zagi Call tự động lưu khoá chủ vào **OS Keyring** (Apple Keychain trên macOS, Credential Manager trên Windows) và mã hoá toàn bộ cơ sở dữ liệu tin nhắn bằng **SQLCipher AES-256**.
3. Nếu hệ điều hành khoá Keyring, ứng dụng sẽ chạy ở chế độ **chỉ lưu trong RAM** (không ghi dữ liệu rõ xuống đĩa) và hiển thị cảnh báo trên giao diện.

### 1.2 Bật/tắt & điều chỉnh Lọc ồn cuộc gọi (Noise Suppression)
Zagi Call tích hợp bộ xử lý DSP thuần Rust (`CaptureDsp`) giúp khử tiếng vọng (AEC) và lọc tiếng ồn nền theo 4 mức độ:
- **Tắt (`off`):** Không áp dụng lọc ồn (vẫn giữ khử vọng AEC để đối phương không nghe tiếng loa dội lại).
- **Nhẹ (`light`):** Lọc thông cao ~80 Hz và giảm ồn nhẹ, giữ tối đa chất giọng tự nhiên.
- **Vừa (`balanced` — mặc định):** Cân bằng tốt cho gọi thoại văn phòng/nhà riêng.
- **Mạnh (`strong`):** Lọc thông cao ~135 Hz và cắt mạnh tiếng quạt, bàn phím, xe cộ.

**Cách điều chỉnh:**
- **Trong Cài đặt:** Mở **Thiết lập → Âm thanh → Lọc ồn cuộc gọi**, bật/tắt công tắc và chọn mức **Nhẹ / Vừa / Mạnh**.
- **Ngay khi đang gọi:** Bấm nút **Thiết bị** trên thanh điều khiển cuộc gọi, chọn trực tiếp mức **Tắt / Nhẹ / Vừa / Mạnh** ở mục **Lọc ồn micro** (thay đổi có hiệu lực ngay lập tức, không cần ngắt cuộc gọi).

### 1.3 An toàn khi mở tệp tải từ tin nhắn
- Mọi tệp tải xuống từ chat đều được gắn cờ nguồn Internet (`com.apple.quarantine` trên macOS và `Zone.Identifier` trên Windows).
- Với các tệp có khả năng thực thi (`.exe`, `.bat`, `.ps1`, `.sh`, `.command`, `.app`, `.dmg`, `.pkg`, v.v.), khi bấm vào sẽ mở thư mục chứa tệp (`Reveal in Finder / Explorer`) thay vì thực thi trực tiếp để đảm bảo an toàn.

---

## 2. Quy trình Build & Ký ứng dụng trên macOS (Basancorp)

### 2.1 Chuẩn bị môi trường
1. Cài đặt **Xcode** từ App Store (bắt buộc để có trình biên dịch `metal` shader cho GPUI) và chọn đường dẫn developer:
   ```bash
   sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
   ```
2. Cài đặt công cụ phụ trợ qua Homebrew & Rustup:
   ```bash
   brew install cmake opus pkg-config ffmpeg
   rustup update stable
   rustup component add clippy
   ```
3. Đảm bảo Keychain có chứng chỉ ký của Basancorp (`Developer ID Application: BASAN CORPORATION (JFT5TLZ3HK)`):
   ```bash
   security find-identity -v -p codesigning
   ```

### 2.2 Đóng gói & Ký `ZagiCall.app`
Chạy script đóng gói tự động:
```bash
bash scripts/package-macos-basancorp.sh
```
Script sẽ:
1. Build release binary `target/aarch64-apple-darwin/release/zagi-call`.
2. Tạo bundle `dist/ZagiCall.app` kèm icon `ZagiCall.icns`, `libopus.dylib` (nếu có) và `Info.plist` đầy đủ quyền `NSMicrophoneUsageDescription` / `NSCameraUsageDescription` và bản quyền Basancorp.
3. Ký bằng `codesign --force --deep --options runtime --timestamp --sign "Developer ID Application: BASAN CORPORATION (JFT5TLZ3HK)"` và xác thực lại với `codesign --verify --deep --strict`.

---

## 3. Quy trình Build & Đóng gói trên Windows (x64)

1. Cài **Visual Studio Build Tools** (Desktop development with C++), **CMake**, **Strawberry Perl**, **NASM** và **Inno Setup 6**.
2. Build binary release:
   ```powershell
   cargo build --release --bin zagi-call
   ```
3. Tạo bộ cài đặt `dist\ZagiCall-Setup-x64.exe` bằng Inno Setup:
   ```powershell
   & "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" "packaging\windows\zagi-call.iss"
   ```

---

## 4. Quy trình Phát hành & Triển khai CI/CD (Deployment Procedures)

Tuân thủ quy trình 5 bước trước khi phát hành phiên bản mới lên GitHub `trithucnen-max/zagi-call`:

1. **Chuẩn bị (Prepare):**
   - Chạy đầy đủ kiểm chứng:
     ```bash
     cargo check
     cargo test -p zalo-core --lib
     cargo test -p zalo-app --lib
     cargo test -p zalo-media
     cargo clippy --bin zagi-call -- -D clippy::correctness -D clippy::let_underscore_future
     ```
2. **Sao lưu & Đánh dấu phiên bản (Backup & Tag):**
   - Cập nhật `version` trong `Cargo.toml` và `packaging/windows/zagi-call.iss`.
   - Đảm bảo khoá ký Ed25519 (`UPDATER_SIGNING_KEY` & `UPDATER_PUBLIC_KEY`) đã được cấu hình trong GitHub Secrets.
3. **Triển khai (Deploy):**
   - Push commit lên nhánh `main` và đẩy tag phát hành `vX.Y.Z`:
     ```bash
     git tag v1.1.1
     git push origin main --tags
     ```
   - Workflow [.github/workflows/release.yml](../.github/workflows/release.yml) sẽ tự động build cho macOS, Windows, Linux, sinh `latest.json` + `SHA256SUMS.txt` và tạo GitHub Release.
4. **Xác minh sau phát hành (Verify):**
   - Kiểm tra các gói tải về trên Release khớp `SHA256SUMS.txt` và chữ ký Ed25519.
   - Kiểm tra tính năng tự cập nhật trong app (**Thiết lập → Hệ thống → Kiểm tra cập nhật**).
5. **Khôi phục khi có sự cố (Rollback):**
   - Nếu phát hiện lỗi nghiêm trọng sau khi phát hành, chuyển Release lỗi sang trạng thái `Draft` hoặc xoá `latest.json` của tag lỗi và phát hành bản vá `vX.Y.(Z+1)` thay thế ngay lập tức.
