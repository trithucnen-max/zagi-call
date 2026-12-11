# Cross-Platform Build & Packaging Guide (Zagi Call — GPUI)

Zagi Call (`zagi-call`) uses **GPUI** (`gpui-pre` + `gpui-component`) with pure Rust native GPU rendering across **Linux** (Wayland/X11 + Vulkan), **Windows** (Win32 + DirectX), and **macOS** (AppKit + Metal), sharing `crates/zalo-core`, `crates/zalo-app`, and `crates/zalo-media` with zero WebView or GTK dependencies.

## Platform Architecture Summary

| Subsystem | Linux | Windows | macOS |
| :--- | :--- | :--- | :--- |
| UI Engine | GPUI (Wayland / X11 + Vulkan) | GPUI (Win32 + DirectX, `windows_subsystem = "windows"`) | GPUI (AppKit + Metal) |
| System Tray | `ksni` (pure DBus StatusNotifierItem + 32px pixel badge) | Pure Win32 `Shell_NotifyIconW` (`windows-sys` + 32px DIB pixel badge) | App window lifecycle (`NSStatusItem` optional) |
| Autostart | `~/.config/autostart/zagi-call.desktop` | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | `~/Library/LaunchAgents/com.basancorp.ZagiCall.plist` |
| Keyring | `sync-secret-service` (D-Bus) | `windows-native` (Credential Manager) | `apple-native` (Keychain) |
| Data Dir | `$XDG_DATA_HOME/com.basancorp.zagicall` | `%APPDATA%\com.basancorp.zagicall` | `~/Library/Application Support/com.basancorp.zagicall` |
| Camera Capture | `ffmpeg -f v4l2` (auto IR filter via sysfs/v4l2) | `ffmpeg -f dshow` (auto IR filter + UVC resolution scaling) | `ffmpeg -f avfoundation` |
| Screen Share | `xdg-desktop-portal` ScreenCast (PipeWire/GStreamer) + `x11grab` fallback | `ffmpeg -f gdigrab -i desktop` | `ffmpeg -f avfoundation` (`Capture screen 0`) |
| Sound Playback | `gst-play-1.0` / `pw-play` / `paplay` / `aplay` | `ffplay` (`CREATE_NO_WINDOW`) | `afplay` |
| Auto-Updater | Atomic `rename()` on `.AppImage` / portable binary | Atomic `.old` swap + `.zip` extraction (`CREATE_NO_WINDOW`) | `.app.tar.gz` bundle swap + `open -n` |

---

## Local Builds

### Linux (`.rpm`, `.deb`, `.AppImage`)

#### Fedora / RHEL (`.rpm`)
```bash
sudo dnf install -y vulkan-loader-devel wayland-devel libxkbcommon-devel \
  libxkbcommon-x11-devel libxcb-devel fontconfig-devel alsa-lib-devel opus-devel rpm-build
./scripts/package-linux.sh rpm
```
Note: `build.rs` automatically resolves `/usr/lib64/libxkbcommon-x11.so.0` into `OUT_DIR` if `libxkbcommon-x11-devel` is not installed.

#### Debian / Ubuntu (`.deb`)
```bash
sudo apt install -y libvulkan-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libxcb1-dev libfontconfig1-dev libasound2-dev libopus-dev pkg-config dpkg-dev
./scripts/package-linux.sh deb
```

#### Universal Linux (`.AppImage`)
```bash
./scripts/package-linux.sh appimage
```

### Windows (`x86_64-pc-windows-msvc`)
1. Install **Visual Studio Build Tools** (Desktop development with C++), **CMake** (for `opus-sys`), **Strawberry Perl** + **NASM** (for `bundled-sqlcipher-vendored-openssl`), and **Inno Setup 6** (for `ZagiCall-Setup-x64.exe`).
2. Install `ffmpeg` (`winget install Gyan.FFmpeg`) at runtime if using video calls / screen sharing.
3. Build (`build.rs` embeds `assets/zagi-call.ico` into `zagi-call.exe` automatically via `embed-resource`):
   ```powershell
   cargo build --release --bin zagi-call
   & "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" "packaging\windows\zagi-call.iss"
   ```
   CI produces **both** `ZagiCall-Setup-x64.exe` (user-level install into `%LOCALAPPDATA%\Programs\Zagi Call` with Start Menu/Desktop shortcuts & Uninstaller — zero UAC) **and** `zagi-call-windows-x64.zip` (Portable + Auto-Updater payload).

### macOS (`aarch64-apple-darwin` / `x86_64-apple-darwin`)
1. Install **Xcode** (required for `metal` shader compilation in `gpui-pre-apple`) and `brew install cmake opus pkg-config ffmpeg`.
2. Build & sign with Basancorp Developer ID:
   ```bash
   bash scripts/package-macos-basancorp.sh
   ```
   *(CI automatically converts `assets/zagi-call.png` into a Retina `ZagiCall.icns`, bundles `libopus.dylib` into `ZagiCall.app/Contents/Frameworks/`, signs the bundle, and produces both `ZagiCall-macos-<arch>.dmg` with an `/Applications` drag-and-drop shortcut and `ZagiCall-macos-<arch>.app.tar.gz` for in-app Auto-Updates).*

---

## GitHub Actions CI & Auto-Updater Signing

1. Generate your Ed25519 signing keypair once:
   ```bash
   python3 scripts/gen-updater-keys.py
   ```
2. Add `UPDATER_SIGNING_KEY` and `UPDATER_PUBLIC_KEY` under **GitHub → Settings → Secrets and variables → Actions**.
3. **Testing while the repository is still Private:**
   - Go to **Actions → Cross-Platform Release → Run workflow**.
   - Toggle only the targets you want to test (by default `Linux (.deb + .AppImage)` and `Windows (x64 .zip)` are checked while `macOS` 10×-quota runners are unchecked to conserve private Actions minutes).
   - Optionally fill `draft_release_tag` (e.g. `v1.0.1-rc1`) to test generating a Draft GitHub Release + `latest.json` + `SHA256SUMS.txt`.
4. **Official Release:** Push a `v*` tag (e.g. `git tag v1.1.0 && git push origin v1.1.0`) to build all platforms and publish the signed release automatically.
