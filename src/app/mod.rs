//! Lớp ứng dụng (`src/app/`) — quản lý trạng thái GPUI, Tokio runtime,
//! điều phối sự kiện realtime và toàn bộ luồng nghiệp vụ bất đồng bộ.

pub mod ai_actions;
pub mod bank_qr;
pub mod call_actions;
pub mod chat_actions;
pub mod events;
pub mod media_actions;
pub mod media_cache;
pub mod social_actions;
pub mod store;
pub mod types;
pub mod updater_actions;
pub mod video_player;

use std::future::Future;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};

pub use store::AppStore;
pub use types::*;

static TOKIO_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static DISPLAY_INFO: OnceLock<Mutex<DisplayInfo>> = OnceLock::new();
static LAST_MALLOC_TRIM_SECS: AtomicI64 = AtomicI64::new(0);

/// Tokio multi-thread runtime dùng chung cho mọi lệnh `api::*` / HTTP / SQLite / Call.
pub fn tokio_rt() -> &'static tokio::runtime::Runtime {
    TOKIO_RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .max_blocking_threads(12)
            .thread_keep_alive(std::time::Duration::from_secs(15))
            .enable_all()
            .build()
            .expect("khoi tao tokio runtime that bai")
    })
}

/// Chạy future trên Tokio pool (không bao giờ chặn luồng UI GPUI).
pub fn spawn_bg<F>(fut: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    tokio_rt().spawn(fut)
}

pub fn display_info() -> DisplayInfo {
    DISPLAY_INFO
        .get_or_init(|| Mutex::new(DisplayInfo::default()))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn set_display_info(info: DisplayInfo) {
    if let Ok(mut g) = DISPLAY_INFO
        .get_or_init(|| Mutex::new(DisplayInfo::default()))
        .lock()
    {
        *g = info;
    }
}

/// Trả các trang C-heap đã `free()` (libsqlite3/Mesa/Vulkan) về OS, tối đa 1 lần / `min_interval_secs`.
pub fn trim_c_heap_throttled(min_interval_secs: u64) {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let prev = LAST_MALLOC_TRIM_SECS.load(Ordering::Relaxed);
        if now.saturating_sub(prev) < min_interval_secs as i64 {
            return;
        }
        if LAST_MALLOC_TRIM_SECS
            .compare_exchange(prev, now, Ordering::SeqCst, Ordering::Relaxed)
            .is_ok()
        {
            unsafe {
                extern "C" {
                    fn malloc_trim(pad: usize) -> std::ffi::c_int;
                }
                let _ = malloc_trim(0);
            }
        }
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let _ = min_interval_secs;
}

pub fn clear_all_app_caches() {
    crate::api::clear_all_caches();
    media_cache::clear_cache();
    trim_c_heap_throttled(1);
}

pub fn copy_to_clipboard(text: &str) -> bool {
    if let Ok(mut cb) = arboard::Clipboard::new() {
        if cb.set_text(text.to_string()).is_ok() {
            return true;
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};
        for (bin, args) in [
            ("wl-copy", &[][..]),
            ("xclip", &["-selection", "clipboard"][..]),
            ("xsel", &["--clipboard", "--input"][..]),
        ] {
            if let Ok(mut child) = Command::new(bin)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                let owned = text.to_string();
                std::thread::spawn(move || {
                    if let Some(mut stdin) = child.stdin.take() {
                        let _ = stdin.write_all(owned.as_bytes());
                    }
                    let _ = child.wait();
                });
                return true;
            }
        }
    }
    false
}

/// Ghi hình ảnh (`image/png` + RGBA) vào clipboard hệ thống để dán sang ứng dụng khác.
/// Trên Linux ưu tiên `wl-copy --type image/png` (Wayland) / `xclip -t image/png` (X11) vì giữ
/// quyền sở hữu clipboard ngay cả sau khi trả về; fallback `arboard` giữ kết nối sống trong process.
pub fn copy_image_to_clipboard(
    png_bytes: &[u8],
    width: usize,
    height: usize,
    rgba: Vec<u8>,
) -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let on_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let candidates: &[(&str, &[&str])] = if on_wayland {
            &[
                ("wl-copy", &["--type", "image/png"]),
                ("xclip", &["-selection", "clipboard", "-t", "image/png", "-i"]),
            ]
        } else {
            &[
                ("xclip", &["-selection", "clipboard", "-t", "image/png", "-i"]),
                ("wl-copy", &["--type", "image/png"]),
            ]
        };
        for &(bin, args) in candidates {
            if let Ok(mut child) = Command::new(bin)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                let data = png_bytes.to_vec();
                std::thread::spawn(move || {
                    if let Some(mut stdin) = child.stdin.take() {
                        let _ = stdin.write_all(&data);
                    }
                    let _ = child.wait();
                });
                return true;
            }
        }
    }

    static PERSISTENT_CB: std::sync::OnceLock<std::sync::Mutex<Option<arboard::Clipboard>>> =
        std::sync::OnceLock::new();
    let slot = PERSISTENT_CB.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut g) = slot.lock() {
        if g.is_none() {
            *g = arboard::Clipboard::new().ok();
        }
        if let Some(cb) = g.as_mut() {
            let img_data = arboard::ImageData {
                width,
                height,
                bytes: std::borrow::Cow::Owned(rgba),
            };
            if cb.set_image(img_data).is_ok() {
                return true;
            }
        }
    }
    false
}

/// Ảnh dán từ clipboard cũ hơn ngưỡng này bị dọn khi dán ảnh mới.
const PASTE_FILE_TTL: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// Thư mục chứa ảnh dán tạm: `<data_dir>/paste` (nằm trong thư mục dữ liệu 0700
/// của app) thay vì temp dir dùng chung — trên Linux `/tmp` cho mọi user đọc được.
fn paste_dir() -> Option<std::path::PathBuf> {
    let dir = crate::api::paste_dir();
    std::fs::create_dir_all(&dir).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Some(dir)
}

/// Ghi ảnh dán ra file mới (tạo độc quyền, quyền 0600 trên Unix) và dọn ảnh dán cũ.
fn write_paste_file(png: &[u8]) -> Option<std::path::PathBuf> {
    use std::io::Write as _;
    let dir = paste_dir()?;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let stale = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > PASTE_FILE_TTL);
            if stale {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let ts = crate::system::unix_ms();
    for n in 0..16u32 {
        let name = if n == 0 {
            format!("zagi-call-paste-{ts}.png")
        } else {
            format!("zagi-call-paste-{ts}-{n}.png")
        };
        let path = dir.join(name);
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(mut f) => {
                if f.write_all(png).is_ok() {
                    return Some(path);
                }
                let _ = std::fs::remove_file(&path);
                return None;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

/// Đọc ảnh hoặc danh sách file từ clipboard (hỗ trợ Wayland `wl-paste` / `arboard`).
pub fn read_clipboard_media() -> Option<Vec<String>> {
    // 1. Thử đọc ảnh qua arboard trước (đa nền tảng).
    if let Ok(mut cb) = arboard::Clipboard::new() {
        if let Ok(img) = cb.get_image() {
            if let Some(rgba) =
                image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
            {
                let mut png = std::io::Cursor::new(Vec::new());
                if rgba.write_to(&mut png, image::ImageFormat::Png).is_ok() {
                    if let Some(path) = write_paste_file(png.get_ref()) {
                        return Some(vec![path.to_string_lossy().into_owned()]);
                    }
                }
            }
        }
    }
    // 2. Linux Wayland/X11: kiểm tra `text/uri-list` hoặc `image/png` từ `wl-paste` / `xclip`.
    #[cfg(target_os = "linux")]
    {
        use std::process::Command;
        let on_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        if on_wayland {
            if let Ok(out) = Command::new("wl-paste").args(["--list-types"]).output() {
                if out.status.success() {
                    let types = String::from_utf8_lossy(&out.stdout);
                    if types.lines().any(|l| l.trim() == "text/uri-list") {
                        if let Ok(uri_out) =
                            Command::new("wl-paste").args(["--type", "text/uri-list"]).output()
                        {
                            let paths = parse_uri_list(&String::from_utf8_lossy(&uri_out.stdout));
                            if !paths.is_empty() {
                                return Some(paths);
                            }
                        }
                    }
                    if types.lines().any(|l| l.trim() == "image/png") {
                        if let Ok(img_out) =
                            Command::new("wl-paste").args(["--type", "image/png"]).output()
                        {
                            if !img_out.stdout.is_empty() {
                                if let Some(path) = write_paste_file(&img_out.stdout) {
                                    return Some(vec![path.to_string_lossy().into_owned()]);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Đọc dữ liệu HTML có định dạng (`text/html`) từ clipboard hệ thống để hỗ trợ dán văn bản
/// giàu định dạng (từ trình duyệt, trình soạn thảo văn bản, tài liệu trực tuyến…) vào chế độ Rich Text (`Aa`).
pub fn read_clipboard_html() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        use std::process::Command;
        let on_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        if on_wayland {
            if let Ok(out) = Command::new("wl-paste").args(["--list-types"]).output() {
                if out.status.success() {
                    let types = String::from_utf8_lossy(&out.stdout);
                    let html_mime = types
                        .lines()
                        .map(str::trim)
                        .find(|t| *t == "text/html" || t.starts_with("text/html;"));
                    if let Some(mime) = html_mime {
                        if let Ok(html_out) = Command::new("wl-paste")
                            .args(["--no-newline", "--type", mime])
                            .output()
                        {
                            if html_out.status.success() && !html_out.stdout.is_empty() {
                                let s = String::from_utf8_lossy(&html_out.stdout).into_owned();
                                if !s.trim().is_empty() {
                                    return Some(s);
                                }
                            }
                        }
                    }
                }
            }
        }
        // Fallback X11 / XWayland qua `xclip`.
        if let Ok(out) = Command::new("xclip")
            .args(["-selection", "clipboard", "-o", "-t", "text/html"])
            .output()
        {
            if out.status.success() && !out.stdout.is_empty() {
                let s = String::from_utf8_lossy(&out.stdout).into_owned();
                if !s.trim().is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn parse_uri_list(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        if let Some(rest) = s.strip_prefix("file://") {
            let decoded = percent_decode_path(rest);
            if Path::new(&decoded).exists() {
                out.push(decoded);
            }
        }
    }
    out
}

pub fn percent_decode_path(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(s) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(s, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn is_image_path(path: &str) -> bool {
    let low = path.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".heic", ".avif"]
        .iter()
        .any(|ext| low.ends_with(ext))
}

pub async fn pick_files_native(title: &str, images_only: bool, multiple: bool) -> Vec<String> {
    let mut dlg = rfd::AsyncFileDialog::new().set_title(title);
    if images_only {
        dlg = dlg.add_filter(
            "Images",
            &["png", "jpg", "jpeg", "webp", "gif", "bmp", "avif"],
        );
    }
    if multiple {
        dlg.pick_files()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|f| f.path().to_string_lossy().into_owned())
            .collect()
    } else {
        dlg.pick_file()
            .await
            .map(|f| vec![f.path().to_string_lossy().into_owned()])
            .unwrap_or_default()
    }
}

/// Mở hộp thoại chọn thư mục gốc của hệ điều hành (dùng cho chọn thư mục tải xuống mặc định).
pub async fn pick_folder_native(title: &str, initial_dir: Option<&Path>) -> Option<String> {
    let mut dlg = rfd::AsyncFileDialog::new().set_title(title);
    if let Some(dir) = initial_dir.filter(|d| d.is_dir()) {
        dlg = dlg.set_directory(dir);
    }
    dlg.pick_folder()
        .await
        .map(|h| h.path().to_string_lossy().into_owned())
}

/// Mở hộp thoại Lưu tệp (Save As) trỏ sẵn vào thư mục tải xuống mặc định với tên gợi ý
/// (đã tự gắn `(1)`, `(2)`… nếu trùng tên).
pub async fn save_file_dialog_native(
    title: &str,
    initial_dir: &Path,
    suggested_name: &str,
) -> Option<std::path::PathBuf> {
    let _ = std::fs::create_dir_all(initial_dir);
    let mut dlg = rfd::AsyncFileDialog::new()
        .set_title(title)
        .set_file_name(suggested_name);
    if initial_dir.is_dir() {
        dlg = dlg.set_directory(initial_dir);
    }
    dlg.save_file().await.map(|h| h.path().to_path_buf())
}

pub fn open_external(url: &str) {
    let u = url.trim();
    let low = u.to_ascii_lowercase();
    if !low.starts_with("http://") && !low.starts_with("https://") {
        return;
    }
    let _ = open::that_detached(u);
}

/// Kiểm tra phần mở rộng tệp có thể thực thi hoặc kịch bản nguy hiểm khi mở trực tiếp từ chat.
pub fn is_potentially_dangerous_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "exe"
            | "msi"
            | "msp"
            | "bat"
            | "cmd"
            | "ps1"
            | "psm1"
            | "vbs"
            | "vbe"
            | "js"
            | "jse"
            | "wsf"
            | "wsh"
            | "scr"
            | "pif"
            | "com"
            | "hta"
            | "cpl"
            | "msc"
            | "lnk"
            | "reg"
            | "sh"
            | "bash"
            | "zsh"
            | "command"
            | "app"
            | "dmg"
            | "pkg"
            | "mpkg"
            | "action"
            | "workflow"
            | "desktop"
            | "appimage"
            | "run"
            | "bin"
    )
}

pub fn open_local(path: &str) {
    let p = path.trim();
    if p.is_empty() {
        return;
    }
    if is_potentially_dangerous_file(Path::new(p)) {
        // Không thực thi trực tiếp tệp nhị phân/script tải từ mạng: chỉ mở thư mục chứa tệp
        // để người dùng tự kiểm tra và kích hoạt qua lớp bảo vệ Gatekeeper/SmartScreen của OS.
        reveal_in_folder(p);
        return;
    }
    let _ = open::that_detached(p);
}

/// Mở thư mục chứa tệp trên trình quản lý tệp hệ thống (ưu tiên highlight đúng tệp qua DBus FileManager1 trên Linux).
pub fn reveal_in_folder(path: &str) {
    let p = path.trim();
    if p.is_empty() {
        return;
    }
    let pb = Path::new(p);
    #[cfg(target_os = "linux")]
    {
        if pb.exists() {
            let abs = std::fs::canonicalize(pb).unwrap_or_else(|_| pb.to_path_buf());
            let uri = format!("file://{}", abs.to_string_lossy());
            let dbus_ok = std::process::Command::new("dbus-send")
                .args([
                    "--session",
                    "--dest=org.freedesktop.FileManager1",
                    "--type=method_call",
                    "/org/freedesktop/FileManager1",
                    "org.freedesktop.FileManager1.ShowItems",
                    &format!("array:string:{uri}"),
                    "string:",
                ])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .is_ok();
            if dbus_ok {
                return;
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if pb.is_file() {
            use std::os::windows::process::CommandExt as _;
            let mut cmd = std::process::Command::new("explorer");
            cmd.creation_flags(0x0800_0000)
                .arg("/select,")
                .arg(pb);
            if cmd.spawn().is_ok() {
                return;
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if pb.is_file()
            && std::process::Command::new("open")
                .arg("-R")
                .arg(pb)
                .spawn()
                .is_ok()
        {
            return;
        }
    }
    let target = if pb.is_dir() {
        pb.to_path_buf()
    } else {
        pb.parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| pb.to_path_buf())
    };
    let _ = open::that_detached(target);
}

pub fn is_openable_local(path: &str) -> bool {
    !path.trim().is_empty() && Path::new(path.trim()).exists()
}
