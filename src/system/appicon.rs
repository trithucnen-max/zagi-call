//! Nhận diện app cho desktop shell: **desktop entry + icon hicolor**.
//!
//! Badge dock qua `com.canonical.Unity.LauncherEntry` (dock_badge.rs) chỉ gắn
//! được lên icon app khi shell nhận diện được app — Dash-to-Dock map
//! `app_uri` → `Shell.App.id`, mà app **không có .desktop** thì GNOME tạo
//! window-backed app với id `window:<n>` (shell-app.c:913) — không bao giờ
//! khớp. Plasma `SmartLauncherBackend` cũng match theo desktop id từ URI.
//!
//! Module này khởi tạo định danh ứng dụng ở phạm vi người dùng (idempotent,
//! không cần quyền quản trị) theo chuẩn XDG Desktop Entry:
//!
//! - `$XDG_DATA_HOME/icons/hicolor/256x256/apps/zagi-call.png` — logo app
//!   (resize từ `assets/zagi-call.png` nhúng trong binary);
//! - `$XDG_DATA_HOME/applications/zagi-call.desktop` — entry `StartupWMClass=
//!   zagi-call`, trùng binary name (WM_CLASS/app_id GTK lấy từ prgname) → cả X11
//!   (WM_CLASS) lẫn Wayland (app_id) match đúng app.
//!
//! Quản lý state:
//! - file **thiếu** → ghi mới;
//! - file do Zagi Call ghi (mang dòng marker đầu file) → **ghi lại** (cập nhật
//!   `Exec` sau khi đổi chỗ binary);
//! - file có sẵn **không** mang marker (user/tự cài) → giữ nguyên tuyệt đối.
//!
//! Tắt hẳn bằng `ZAGI_NO_DESKTOP_INSTALL=1`.

use std::io;
use std::path::{Path, PathBuf};

/// Trùng `DESKTOP_ID` của dock_badge — desktop id mà Unity LauncherEntry dùng.
pub const APP_ID: &str = "zagi-call";
/// Dòng marker đánh dấu file do module này ghi (được phép ghi lại).
pub const MANAGED_MARKER: &str = "# Managed by Zagi Call";
/// Cỡ icon cài vào hicolor (GNOME/KDE upscale đẹp, downscale chuẩn).
pub const ICON_SIZE: u32 = 256;
/// Env tắt cài đặt identity.
pub const OPT_OUT_ENV: &str = "ZAGI_NO_DESKTOP_INSTALL";

/// XDG data dir từ env — thuần để test. `XDG_DATA_HOME` phải absolute mới
/// tính (spec XDG); thiếu/rớt → `$HOME/.local/share`; không HOME → None.
pub fn data_dir_from(xdg: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    if let Some(x) = xdg.filter(|s| !s.trim().is_empty()) {
        let p = PathBuf::from(x);
        if p.is_absolute() {
            return Some(p);
        }
    }
    home.filter(|s| !s.trim().is_empty())
        .map(|h| PathBuf::from(h).join(".local/share"))
}

fn data_dir() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_DATA_HOME").map(|v| v.to_string_lossy().into_owned());
    let home = std::env::var_os("HOME").map(|v| v.to_string_lossy().into_owned());
    data_dir_from(xdg.as_deref(), home.as_deref())
}

/// Path icon + entry dưới data dir: (hicolor png, applications desktop).
pub fn identity_paths(data_dir: &Path) -> (PathBuf, PathBuf) {
    let size = format!("{ICON_SIZE}x{ICON_SIZE}");
    let icon = data_dir
        .join("icons/hicolor")
        .join(&size)
        .join("apps")
        .join(format!("{APP_ID}.png"));
    let entry = data_dir
        .join("applications")
        .join(format!("{APP_ID}.desktop"));
    (icon, entry)
}

/// Quote `Exec=` khi path có space/quote (spec desktop entry: chuỗi nháy kép).
fn quote_exec(exe: &str) -> String {
    if exe.is_empty()
        || exe
            .chars()
            .any(|c| c.is_whitespace() || c == '"' || c == '\'' || c == '\\')
    {
        format!("\"{exe}\"")
    } else {
        exe.to_string()
    }
}

/// Nội dung desktop entry. `StartupWMClass` + id trùng binary name
/// (`zagi-call`) nên WM_CLASS X11 / app_id Wayland (từ prgname GTK) match ngay.
pub fn desktop_entry(exe: &str) -> String {
    format!(
        "{MANAGED_MARKER} — ghi lại mỗi lần chạy; xoá file này để tắt.\n\
[Desktop Entry]\n\
Type=Application\n\
Name=Zagi Call\n\
GenericName=Zalo Client\n\
Comment=Nhắn tin Zalo trên Linux (Zagi Call)\n\
Exec={}\n\
Icon={APP_ID}\n\
Terminal=false\n\
Categories=Network;InstantMessaging;\n\
StartupWMClass={APP_ID}\n\
StartupNotify=true\n",
        quote_exec(exe)
    )
}

/// Cài identity vào `data_dir`. Lỗi I/O decode/ghi chỉ trả Err — caller log,
/// app phải vẫn chạy (badge chỉ mất, không chặn shell).
pub fn install_into(data_dir: &Path, exe: &str, icon_png: &[u8]) -> io::Result<()> {
    let (icon_path, entry_path) = identity_paths(data_dir);

    // 1) Icon hicolor — chỉ ghi khi chưa có (không đè icon user đã đổi).
    if !icon_path.exists() {
        let resized = resize_png(icon_png, ICON_SIZE)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        if let Some(parent) = icon_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&icon_path, resized)?;
    }

    // 2) Desktop entry — thiếu → ghi; có marker (file do ta ghi) → ghi lại để
    //    cập nhật Exec; không marker → giữ nguyên (không đè file người khác).
    let existing = std::fs::read_to_string(&entry_path).ok();
    let needs_write = match existing.as_deref() {
        None => true,
        Some(s) => s.starts_with(MANAGED_MARKER) && s != desktop_entry(exe),
    };
    if needs_write {
        if let Some(parent) = entry_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&entry_path, desktop_entry(exe))?;
    }
    Ok(())
}

/// Decode PNG + resize vuông (Triangle, như bake trong tray.rs) → bytes PNG.
fn resize_png(png: &[u8], size: u32) -> Result<Vec<u8>, image::ImageError> {
    let img = image::load_from_memory(png)?;
    let out = image::imageops::resize(
        &img.to_rgba8(),
        size,
        size,
        image::imageops::FilterType::Triangle,
    );
    let mut buf = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(out).write_to(&mut buf, image::ImageFormat::Png)?;
    Ok(buf.into_inner())
}

/// Gọi một lần khi install (main thread). Mọi lỗi im lặng — identity là
/// best-effort; tắt bằng `ZAGI_NO_DESKTOP_INSTALL=1`. Chỉ áp dụng trên Linux (XDG).
pub fn ensure_installed() {
    #[cfg(not(target_os = "linux"))]
    {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        use tracing::{debug, info};

        if std::env::var(OPT_OUT_ENV).is_ok_and(|v| !v.is_empty()) {
            debug!("[shell] appicon: tắt cài desktop entry ({OPT_OUT_ENV})");
            return;
        }
        let Some(data_dir) = data_dir() else {
            debug!("[shell] appicon: không có XDG_DATA_HOME/HOME — bỏ qua identity");
            return;
        };
        let exe = std::env::current_exe()
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| APP_ID.to_string());
        match install_into(&data_dir, &exe, include_bytes!("../../assets/zagi-call.png")) {
            Ok(()) => {
                let (_, entry) = identity_paths(&data_dir);
                info!("[shell] appicon: identity sẵn sàng ({})", entry.display());
            }
            Err(e) => debug!("[shell] appicon: không cài được identity ({e}) — chạy tiếp"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "zagi-call-appicon-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn data_dir_respects_xdg_and_home() {
        // XDG absolute thắng.
        assert_eq!(
            data_dir_from(Some("/opt/data"), Some("/home/u")),
            Some(PathBuf::from("/opt/data"))
        );
        // XDG relative → bỏ, rớt về HOME.
        assert_eq!(
            data_dir_from(Some("relative"), Some("/home/u")),
            Some(PathBuf::from("/home/u/.local/share"))
        );
        // XDG rỗng → HOME.
        assert_eq!(
            data_dir_from(Some("   "), Some("/home/u")),
            Some(PathBuf::from("/home/u/.local/share"))
        );
        // Không HOME → None (bỏ qua cài, không panic).
        assert_eq!(data_dir_from(None, None), None);
        assert_eq!(
            data_dir_from(Some("/opt/data"), None),
            Some(PathBuf::from("/opt/data"))
        );
    }

    #[test]
    fn identity_paths_use_app_id() {
        let base = PathBuf::from("/xdg");
        let (icon, entry) = identity_paths(&base);
        assert_eq!(
            icon,
            PathBuf::from("/xdg/icons/hicolor/256x256/apps/zagi-call.png")
        );
        assert_eq!(entry, PathBuf::from("/xdg/applications/zagi-call.desktop"));
    }

    /// Appicon size: resize PNG nhúng đúng 256×256, PNG hợp lệ, không rỗng.
    #[test]
    fn icon_resizes_to_hicolor_size() {
        let bytes = resize_png(include_bytes!("../../assets/zagi-call.png"), ICON_SIZE).unwrap();
        assert!(bytes.len() > 32);
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!((img.width(), img.height()), (ICON_SIZE, ICON_SIZE));
        assert!(img.to_rgba8().pixels().any(|p| p.0[3] > 0));
    }

    #[test]
    fn desktop_entry_declares_identity() {
        let text = desktop_entry("/usr/local/bin/zagi-call");
        assert!(text.starts_with(MANAGED_MARKER), "marker phải là dòng đầu");
        assert!(text.contains("[Desktop Entry]"));
        assert!(text.contains("Exec=/usr/local/bin/zagi-call"));
        assert!(text.contains("Icon=zagi-call"));
        assert!(text.contains("StartupWMClass=zagi-call"));
        assert!(text.contains("Type=Application"));
        assert!(text.contains("Terminal=false"));
    }

    #[test]
    fn exec_with_spaces_is_quoted() {
        assert_eq!(quote_exec("/opt/my app/zagi-call"), "\"/opt/my app/zagi-call\"");
        assert_eq!(quote_exec("/plain/path"), "/plain/path");
        assert_eq!(quote_exec(""), "\"\"");
    }

    #[test]
    fn install_creates_both_files_idempotent() {
        let dir = temp_dir("fresh");
        let png = include_bytes!("../../assets/zagi-call.png");
        install_into(&dir, "/bin/zagi-call", png).unwrap();
        let (icon, entry) = identity_paths(&dir);
        assert!(icon.exists());
        assert!(entry.exists());
        let first = std::fs::read_to_string(&entry).unwrap();
        assert_eq!(first, desktop_entry("/bin/zagi-call"));

        // Chạy lại cùng Exec → file không đổi (idempotent).
        install_into(&dir, "/bin/zagi-call", png).unwrap();
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), first);

        // Đổi chỗ binary + file mang marker → ghi lại đúng Exec mới.
        install_into(&dir, "/new/place/zagi-call", png).unwrap();
        let second = std::fs::read_to_string(&entry).unwrap();
        assert!(second.contains("Exec=/new/place/zagi-call"));
        assert!(second.starts_with(MANAGED_MARKER));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// File desktop **không** mang marker (của user/khác) không bị đè.
    #[test]
    fn install_respects_unmanaged_entry() {
        let dir = temp_dir("unmanaged");
        let (_, entry) = identity_paths(&dir);
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "[Desktop Entry]\nName=Custom\n").unwrap();
        install_into(
            &dir,
            "/bin/zagi-call",
            include_bytes!("../../assets/zagi-call.png"),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&entry).unwrap(),
            "[Desktop Entry]\nName=Custom\n"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Icon có sẵn (user tự đổi) không bị ghi đè.
    #[test]
    fn install_respects_existing_icon() {
        let dir = temp_dir("iconkeep");
        let (icon, _) = identity_paths(&dir);
        std::fs::create_dir_all(icon.parent().unwrap()).unwrap();
        std::fs::write(&icon, b"user icon bytes").unwrap();
        install_into(
            &dir,
            "/bin/zagi-call",
            include_bytes!("../../assets/zagi-call.png"),
        )
        .unwrap();
        assert_eq!(std::fs::read(&icon).unwrap(), b"user icon bytes");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
