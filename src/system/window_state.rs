//! Lưu trữ hình học cửa sổ và tuỳ chọn giao diện (`shell-settings.json`) trong thư mục dữ liệu ứng dụng
//! (chỉ gồm kích thước cửa sổ và cờ cấu hình, **không chứa khoá bí mật hay token**).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Hình học cửa sổ. Lưu **pixel vật lý** + scale factor lúc ghi để khôi phục
/// chính xác trên cùng màn hình; đổi DPI thì xấp xỉ chấp nhận được (giới hạn
/// có chủ đích, đã ghi chú ở báo cáo).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub scale: f64,
}

impl WindowState {
    /// Kích thước hợp lệ để restore.
    pub fn is_valid(&self) -> bool {
        self.width >= 200 && self.height >= 200
    }

    /// Chỉ restore layout "chat" (3 pane). Cửa sổ login 400×640 **không**
    /// được restore/ghi đè — giữ nguyên flow resize login hiện hữu.
    /// So theo kích thước LOGICAL để đúng trên cả màn HiDPI.
    pub fn is_chat_layout(&self) -> bool {
        // Ngưỡng theo effect trong App: logged-in scale lên 1180×780 khi
        // width < 1000; state chỉ được coi là chat khi đủ rộng.
        let (w, h) = self.logical_size();
        w >= 1000.0 && h >= 560.0
    }

    /// Quy đổi về logical size/position để đưa vào tao.
    pub fn logical_size(&self) -> (f64, f64) {
        let s = if self.scale > 0.0 { self.scale } else { 1.0 };
        (self.width as f64 / s, self.height as f64 / s)
    }

    pub fn logical_position(&self) -> (f64, f64) {
        let s = if self.scale > 0.0 { self.scale } else { 1.0 };
        (self.x as f64 / s, self.y as f64 / s)
    }

    /// Kẹp kích thước logical trong vùng hiển thị hợp lệ của màn hình (chống
    /// cửa sổ phình vượt màn hình sau nhiều phiên Wayland CSD).
    pub fn clamped_logical_size(&self, max_w: f64, max_h: f64) -> (f64, f64) {
        let (w, h) = self.logical_size();
        let hi_w = max_w.max(500.0);
        let hi_h = max_h.max(560.0);
        (w.clamp(500.0, hi_w), h.clamp(560.0, hi_h))
    }
}

/// Monitor hình chữ nhật (x, y, w, h — pixel logic như tao MonitorHandle).
pub type Rect = (i32, i32, u32, u32);

/// Vị trí restore phải nằm trong (kéo dãn 1/3 màn hình của monitor nào đó),
/// tránh trường hợp window "rơi" ra ngoài màn hình khi cắm/rút monitor.
/// Thuật toán giống clamp trong các app desktop thông dụng.
pub fn position_is_sane(x: i32, y: i32, monitors: &[Rect]) -> bool {
    if monitors.is_empty() {
        return true; // không query được monitor → tin tưởng, avoid mất state
    }
    monitors.iter().any(|(mx, my, mw, mh)| {
        let (mw, mh) = (*mw as i32, *mh as i32);
        let margin_x = (mw / 3).max(40);
        let margin_y = (mh / 3).max(40);
        x >= mx - margin_x + 8 && x <= mx + mw - margin_x && y >= my - 8 && y <= my + mh - margin_y
    })
}

/// 4 câu phản hồi nhanh mặc định khi từ chối cuộc gọi (giống Zagi Call Studio).
pub fn default_quick_replies() -> Vec<String> {
    vec![
        "Anh/em đang bận chút, lát gọi lại nhé!".into(),
        "Đang trong cuộc họp, nhắn tin giúp mình nhé.".into(),
        "Hiện không tiện nghe máy, có việc gì gấp không ạ?".into(),
        "Đang ngoài đường ồn quá, lát về mình gọi lại nha.".into(),
    ]
}

/// Tuỳ chọn shell + Thiết lập Zagi Call — file `shell-settings.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShellSettings {
    /// Giao diện: `"dark"` | `"light"` | `"system"`.
    pub theme: String,
    /// Ngôn ngữ hiển thị: `"vi"` | `"en"`.
    pub lang: String,
    /// Cỡ chữ tin nhắn: `"sm"` | `"md"` | `"lg"`.
    pub font_size: String,
    /// Phông chữ giao diện: `"system"` (mặc định OS sắc nét như Chrome) | `"inter"` | `"be_vietnam_pro"`.
    pub font_family: String,
    /// Nhấn Enter để gửi (`false` → Ctrl+Enter gửi, Enter xuống dòng).
    pub send_on_enter: bool,
    /// Bắn desktop notification khi có tin nhắn mới.
    pub notifications: bool,
    /// Ẩn nội dung tin nhắn trên thông báo hệ thống (chỉ hiện "Bạn có tin nhắn mới").
    pub notify_hide_preview: bool,
    /// Hiện thông báo desktop ngay cả khi cửa sổ Zagi Call đang mở/focus.
    pub notify_when_focused: bool,
    /// Bấm X thì ẩn xuống tray thay vì thoát (chỉ áp dụng khi tray khả dụng).
    pub minimize_to_tray: bool,
    /// Tự khởi động Zagi Call cùng phiên đăng nhập Linux (XDG autostart).
    pub autostart: bool,
    /// Tự động kiểm tra bản cập nhật mới từ GitHub Releases ở nền.
    pub auto_check_updates: bool,
    /// Giới hạn render về 60Hz (`false` = mở khoá Full Hz theo màn hình).
    pub cap_60fps: bool,
    /// Phát âm thanh cho notification mới.
    pub sound: bool,
    /// Tên file (trong sounds dir) hoặc rỗng = mặc định/placeholder.
    pub noti_sound: String,
    /// Tên file ringtone trong sounds dir ("" = ringtone mặc định).
    pub ringtone: String,
    /// Zagi Call Studio · Riêng tư: chặn gửi tín hiệu "Đang nhập…".
    pub hide_typing: bool,
    /// Zagi Call Studio · Riêng tư: chặn gửi tín hiệu "Đã nhận".
    pub hide_delivered: bool,
    /// Zagi Call Studio · Riêng tư: chặn gửi tín hiệu "Đã xem".
    pub hide_seen: bool,
    /// Zagi Call Studio · Phản hồi nhanh khi từ chối cuộc gọi đến.
    pub quick_reply_enabled: bool,
    /// Tối đa 5 câu trả lời mẫu.
    pub quick_replies: Vec<String>,
    /// Cảm xúc mặc định khi click trái nút thả nhanh góc bong bóng.
    pub quick_react_default: String,
    /// Thanh cảm xúc cá nhân (1..=8 icon) khi chuột phải / bấm nút cảm xúc.
    pub quick_react_bar: Vec<String>,
    /// Thư mục tải xuống mặc định do người dùng chọn (rỗng = tự nhận diện thư mục Downloads của OS).
    pub download_dir: String,
    /// Cho phép lưu phiên/CSDL dạng không mã hoá khi OS Keyring không khả dụng (mặc định `false`:
    /// chỉ giữ phiên trong RAM và cảnh báo rõ cho người dùng).
    pub allow_unencrypted_storage: bool,
    /// Bật hiển thị trạng thái "Đã xem" trên tài khoản để đồng bộ trạng thái đã xem với đối phương (mặc định `true`).
    pub account_display_seen: bool,
    /// Mức độ lọc ồn cuộc gọi ("off" | "light" | "balanced" | "strong").
    pub call_noise_filter: String,
}

pub fn default_quick_react_bar() -> Vec<String> {
    vec![
        "/-heart".to_string(),
        "/-strong".to_string(),
        ":>".to_string(),
        ":o".to_string(),
        ":-((".to_string(),
        ":-h".to_string(),
    ]
}

impl Default for ShellSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            lang: "vi".into(),
            font_size: "md".into(),
            font_family: "system".into(),
            send_on_enter: true,
            notifications: true,
            notify_hide_preview: false,
            notify_when_focused: false,
            minimize_to_tray: true,
            autostart: false,
            auto_check_updates: true,
            cap_60fps: false,
            sound: true,
            noti_sound: String::new(),
            ringtone: String::new(),
            hide_typing: false,
            hide_delivered: false,
            hide_seen: false,
            quick_reply_enabled: true,
            quick_replies: default_quick_replies(),
            quick_react_default: "/-heart".to_string(),
            quick_react_bar: default_quick_react_bar(),
            download_dir: String::new(),
            allow_unencrypted_storage: false,
            account_display_seen: true,
            call_noise_filter: "balanced".to_string(),
        }
    }
}

impl ShellSettings {
    /// Đếm số lớp bảo vệ riêng tư đang bật (0..=3).
    pub fn privacy_count(&self) -> usize {
        [self.hide_typing, self.hide_delivered, self.hide_seen]
            .into_iter()
            .filter(|&x| x)
            .count()
    }

    /// Merge một patch JSON vào settings hiện tại (chỉ nhận key đã biết,
    /// sai kiểu thì bỏ qua) — giống whitelist `zalo:set-shell-settings`.
    pub fn merged_with_patch(&self, patch: &serde_json::Value) -> Self {
        let mut out = self.clone();
        let Some(obj) = patch.as_object() else {
            return out;
        };
        for (k, v) in obj {
            match k.as_str() {
                "send_on_enter"
                | "notifications"
                | "notify_hide_preview"
                | "notify_when_focused"
                | "minimize_to_tray"
                | "autostart"
                | "auto_check_updates"
                | "cap_60fps"
                | "sound"
                | "hide_typing"
                | "hide_delivered"
                | "hide_seen"
                | "quick_reply_enabled"
                | "allow_unencrypted_storage"
                | "account_display_seen" => {
                    let Some(b) = v.as_bool() else { continue };
                    match k.as_str() {
                        "send_on_enter" => out.send_on_enter = b,
                        "notifications" => out.notifications = b,
                        "notify_hide_preview" => out.notify_hide_preview = b,
                        "notify_when_focused" => out.notify_when_focused = b,
                        "minimize_to_tray" => out.minimize_to_tray = b,
                        "autostart" => out.autostart = b,
                        "auto_check_updates" => out.auto_check_updates = b,
                        "cap_60fps" => out.cap_60fps = b,
                        "sound" => out.sound = b,
                        "hide_typing" => out.hide_typing = b,
                        "hide_delivered" => out.hide_delivered = b,
                        "hide_seen" => out.hide_seen = b,
                        "allow_unencrypted_storage" => out.allow_unencrypted_storage = b,
                        "account_display_seen" => out.account_display_seen = b,
                        _ => out.quick_reply_enabled = b,
                    }
                }
                "theme" => {
                    if let Some(s) = v.as_str() {
                        if matches!(s, "dark" | "light" | "system") {
                            out.theme = s.to_string();
                        }
                    }
                }
                "lang" => {
                    if let Some(s) = v.as_str() {
                        if matches!(s, "vi" | "en") {
                            out.lang = s.to_string();
                        }
                    }
                }
                "call_noise_filter" => {
                    if let Some(s) = v.as_str() {
                        if matches!(s, "off" | "light" | "balanced" | "strong") {
                            out.call_noise_filter = s.to_string();
                        }
                    }
                }
                "font_size" => {
                    if let Some(s) = v.as_str() {
                        if matches!(s, "sm" | "md" | "lg") {
                            out.font_size = s.to_string();
                        }
                    }
                }
                "font_family" => {
                    if let Some(s) = v.as_str() {
                        if matches!(s, "system" | "inter" | "be_vietnam_pro") {
                            out.font_family = s.to_string();
                        }
                    }
                }
                "noti_sound" => {
                    if let Some(s) = v.as_str() {
                        out.noti_sound = sanitize_file_name(s);
                    }
                }
                "ringtone" => {
                    if let Some(s) = v.as_str() {
                        out.ringtone = sanitize_file_name(s);
                    }
                }
                "download_dir" => {
                    if let Some(s) = v.as_str() {
                        let clean = s.trim().trim_end_matches(['/', '\\']).to_string();
                        out.download_dir = clean;
                    }
                }
                "quick_replies" => {
                    if let Some(arr) = v.as_array() {
                        out.quick_replies = arr
                            .iter()
                            .filter_map(|x| x.as_str())
                            .map(|s| s.trim().chars().take(160).collect::<String>())
                            .filter(|s| !s.is_empty())
                            .take(5)
                            .collect();
                    }
                }
                "quick_react_default" => {
                    if let Some(s) = v.as_str() {
                        let s = s.trim();
                        if !s.is_empty() && s.len() <= 24 {
                            out.quick_react_default = s.to_string();
                        }
                    }
                }
                "quick_react_bar" => {
                    if let Some(arr) = v.as_array() {
                        let next: Vec<String> = arr
                            .iter()
                            .filter_map(|x| x.as_str())
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty() && s.len() <= 24)
                            .take(8)
                            .collect();
                        if !next.is_empty() {
                            out.quick_react_bar = next;
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }
}

/// Chỉ giữ tên file trần, chặn path traversal (giống `safeMp3` bên tham chiếu).
// API cho UI/settings ở slice sau — chưa có call-site trong binary.
#[allow(dead_code)]
pub fn sanitize_file_name(raw: &str) -> String {
    let base = Path::new(raw.trim())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if base.is_empty() {
        return String::new();
    }
    let ok = base
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '));
    let has_ext = {
        let lower = base.to_ascii_lowercase();
        lower.ends_with(".mp3") || lower.ends_with(".wav") || lower.ends_with(".ogg")
    };
    if ok && has_ext && !base.starts_with('.') {
        base.to_string()
    } else {
        String::new()
    }
}

// ---------------------------------------------------------------------------
// Đường dẫn + I/O
// ---------------------------------------------------------------------------

/// Thư mục dữ liệu app — cùng chỗ `api.rs` đặt session của zalo-app
/// (`default_data_dir`). Không chứa secret ở lớp này.
pub fn shell_data_dir() -> PathBuf {
    zalo_app::default_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("zagi-call"))
}

pub fn window_state_path(dir: &Path) -> PathBuf {
    dir.join("window-state.json")
}

pub fn shell_settings_path(dir: &Path) -> PathBuf {
    dir.join("shell-settings.json")
}

/// Đọc state; file hỏng/thiếu → default (không panic, app phải mở được).
pub fn load_window_state(dir: &Path) -> WindowState {
    fs::read_to_string(window_state_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str::<WindowState>(&s).ok())
        .filter(|w| w.is_valid())
        .unwrap_or_default()
}

/// Ghi state best-effort (tmp + rename để không hỏng file khi crash giữa
/// chừng); lỗi I/O chỉ log trace.
pub fn save_window_state(dir: &Path, state: &WindowState) {
    if !state.is_valid() {
        return;
    }
    let path = window_state_path(dir);
    let tmp = format!("{}.tmp", path.display());
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_string(state) {
        if fs::write(&tmp, json).is_ok() {
            let _ = fs::rename(&tmp, &path);
        }
    }
}

pub fn load_shell_settings(dir: &Path) -> ShellSettings {
    fs::read_to_string(shell_settings_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str::<ShellSettings>(&s).ok())
        .unwrap_or_default()
}

// API cho UI/settings ở slice sau — chưa có call-site trong binary.
#[allow(dead_code)]
pub fn save_shell_settings(dir: &Path, settings: &ShellSettings) {
    let path = shell_settings_path(dir);
    let tmp = format!("{}.tmp", path.display());
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        if fs::write(&tmp, json).is_ok() {
            let _ = fs::rename(&tmp, &path);
        }
    }
}

/// Điểm truy cập settings dạng cache cho các module khác (notification,
/// tray). Lazy load một lần; `update_settings` ghi đè + persist.
static SETTINGS: std::sync::OnceLock<std::sync::Mutex<ShellSettings>> = std::sync::OnceLock::new();

fn settings_mutex() -> &'static std::sync::Mutex<ShellSettings> {
    SETTINGS.get_or_init(|| {
        let dir = shell_data_dir();
        let mut st = load_shell_settings(&dir);
        #[cfg(target_os = "linux")]
        {
            if let Some(base) = std::env::var_os("XDG_CONFIG_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            {
                let exists = base.join("autostart").join("zagi-call.desktop").is_file();
                if st.autostart != exists {
                    st.autostart = exists;
                }
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(exists) = query_windows_autostart_enabled() {
                if st.autostart != exists {
                    st.autostart = exists;
                } else if exists {
                    // Nếu người dùng di chuyển thư mục Portable .exe, tự cập nhật lại đường dẫn Run key.
                    sync_autostart(true);
                }
            }
        }
        std::sync::Mutex::new(st)
    })
}

pub fn settings() -> ShellSettings {
    settings_mutex()
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default()
}

/// Đồng bộ file XDG autostart (`~/.config/autostart/zagi-call.desktop`) trên Linux.
#[cfg(target_os = "linux")]
pub fn sync_autostart(enabled: bool) {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    let Some(cfg_dir) = base else { return };
    let dir = cfg_dir.join("autostart");
    let path = dir.join("zagi-call.desktop");
    if !enabled {
        let _ = fs::remove_file(&path);
        return;
    }
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(str::to_string))
        .unwrap_or_else(|| "zagi-call".to_string());
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=Zagi Call\nComment=Zalo Desktop Client\nExec=\"{exe}\"\nTerminal=false\nCategories=Network;InstantMessaging;\nX-GNOME-Autostart-enabled=true\n"
    );
    if fs::create_dir_all(&dir).is_ok() {
        let _ = fs::write(&path, content);
    }
}

/// Kiểm tra khóa Registry user-scope `HKCU\...\Run\Zagi Call` có đang tồn tại không.
#[cfg(target_os = "windows")]
fn query_windows_autostart_enabled() -> Option<bool> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let status = std::process::Command::new("reg")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["query", RUN_KEY, "/v", "Zagi Call"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    Some(status.success())
}

/// Đồng bộ tự khởi động trên Windows qua Registry user-scope (`HKCU\...\Run`, không cần UAC).
#[cfg(target_os = "windows")]
pub fn sync_autostart(enabled: bool) {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

    let mut cmd = std::process::Command::new("reg");
    cmd.creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());

    if enabled {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let quoted = format!("\"{}\"", exe.to_string_lossy());
        cmd.args(["add", RUN_KEY, "/v", "Zagi Call", "/t", "REG_SZ", "/d", &quoted, "/f"]);
    } else {
        cmd.args(["delete", RUN_KEY, "/v", "Zagi Call", "/f"]);
    }
    let _ = cmd.status();
}

/// Đồng bộ tự khởi động trên macOS qua `~/Library/LaunchAgents/com.basancorp.ZagiCall.plist`.
#[cfg(target_os = "macos")]
pub fn sync_autostart(enabled: bool) {
    let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()).map(PathBuf::from) else {
        return;
    };
    let dir = home.join("Library").join("LaunchAgents");
    let plist_path = dir.join("com.basancorp.ZagiCall.plist");
    if !enabled {
        let _ = fs::remove_file(&plist_path);
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe_escaped = xml_escape_plist(&exe.to_string_lossy());
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
  <key>Label</key><string>com.basancorp.ZagiCall</string>\n\
  <key>ProgramArguments</key>\n\
  <array><string>{exe_escaped}</string></array>\n\
  <key>RunAtLoad</key><true/>\n\
</dict>\n\
</plist>\n"
    );
    if fs::create_dir_all(&dir).is_ok() {
        let _ = fs::write(&plist_path, plist);
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub fn sync_autostart(_enabled: bool) {}

#[allow(dead_code)]
fn xml_escape_plist(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Áp patch JSON (`{"notifications": false, ...}`), persist; trả về settings
/// sau merge.
pub fn update_settings(patch: &serde_json::Value) -> ShellSettings {
    let merged = {
        let current = settings();
        current.merged_with_patch(patch)
    };
    save_shell_settings(&shell_data_dir(), &merged);
    if let Ok(mut s) = settings_mutex().lock() {
        *s = merged.clone();
    }
    // Nhạc chuông thay đổi → đồng bộ sang `za-setup.json`.
    if patch.get("ringtone").is_some() {
        crate::system::sound::sync_ringtone_setting(&merged.ringtone);
    }
    if patch.get("sound").is_some() && !merged.sound {
        crate::system::sound::stop_ringtone_loop();
    }
    if patch.get("lang").is_some() {
        crate::system::tray::request_rebuild_menu();
    }
    if patch.get("autostart").is_some() {
        sync_autostart(merged.autostart);
    }
    merged
}

/// Tự nhận diện thư mục Downloads mặc định theo hệ điều hành:
/// - Linux: đọc `XDG_DOWNLOAD_DIR` từ `~/.config/user-dirs.dirs`, fallback `$HOME/Downloads`.
/// - macOS: `$HOME/Downloads`.
/// - Windows: `%USERPROFILE%\Downloads`.
pub fn default_downloads_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return PathBuf::from(profile).join("Downloads");
        }
        return PathBuf::from("Downloads");
    }
    #[cfg(not(target_os = "windows"))]
    {
        let home = std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        #[cfg(target_os = "linux")]
        {
            let cfg_root = std::env::var_os("XDG_CONFIG_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".config"));
            if let Ok(raw) = std::fs::read_to_string(cfg_root.join("user-dirs.dirs")) {
                for line in raw.lines() {
                    let l = line.trim();
                    if let Some(rest) = l.strip_prefix("XDG_DOWNLOAD_DIR=") {
                        let unquoted = rest.trim().trim_matches('"');
                        let expanded = if let Some(sub) = unquoted.strip_prefix("$HOME/") {
                            home.join(sub)
                        } else if unquoted == "$HOME" {
                            home.clone()
                        } else {
                            PathBuf::from(unquoted)
                        };
                        if !expanded.as_os_str().is_empty() {
                            return expanded;
                        }
                    }
                }
            }
        }
        home.join("Downloads")
    }
}

/// Thư mục tải xuống hiệu lực: dùng `download_dir` người dùng chọn nếu hợp lệ,
/// ngược lại fallback về `default_downloads_dir()` của hệ điều hành.
pub fn effective_download_dir() -> PathBuf {
    let custom = settings().download_dir;
    let trimmed = custom.trim();
    if !trimmed.is_empty() {
        return PathBuf::from(trimmed);
    }
    default_downloads_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "zagi-call-shell-ws-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn window_state_roundtrip() {
        let dir = temp_dir("rt");
        let st = WindowState {
            width: 1366,
            height: 800,
            x: 120,
            y: 60,
            maximized: false,
            scale: 1.25,
        };
        save_window_state(&dir, &st);
        let back = load_window_state(&dir);
        assert_eq!(back, st);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupted_file_falls_back_to_default() {
        let dir = temp_dir("bad");
        fs::write(window_state_path(&dir), "{ not json !!").unwrap();
        assert_eq!(load_window_state(&dir), WindowState::default());
        fs::write(shell_settings_path(&dir), "{{{").unwrap();
        assert_eq!(load_shell_settings(&dir), ShellSettings::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_size_not_saved_or_restored() {
        let dir = temp_dir("inv");
        save_window_state(
            &dir,
            &WindowState {
                width: 50,
                height: 10,
                ..Default::default()
            },
        );
        assert!(!window_state_path(&dir).exists());
        // state hợp lệ nhưng width nhỏ → không được coi là chat layout
        let login = WindowState {
            width: 400,
            height: 640,
            x: 10,
            y: 10,
            ..Default::default()
        };
        assert!(login.is_valid());
        assert!(!login.is_chat_layout());
        let chat = WindowState {
            width: 1180,
            height: 780,
            x: 10,
            y: 10,
            ..Default::default()
        };
        assert!(chat.is_chat_layout());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn chat_layout_gate_is_dpi_aware() {
        // HiDPI 2×: login 400×640 logical = 800×1280 physical → KHÔNG restore
        let login_hidpi = WindowState {
            width: 800,
            height: 1280,
            x: 10,
            y: 10,
            scale: 2.0,
            ..Default::default()
        };
        assert!(!login_hidpi.is_chat_layout());
        // chat 1180×780 logical = 2360×1560 physical → restore
        let chat_hidpi = WindowState {
            width: 2360,
            height: 1560,
            x: 10,
            y: 10,
            scale: 2.0,
            ..Default::default()
        };
        assert!(chat_hidpi.is_chat_layout());
    }

    #[test]
    fn position_sanity() {
        let monitors = vec![(0, 0, 1920, 1080), (1920, 0, 1280, 1024)];
        assert!(position_is_sane(100, 50, &monitors));
        assert!(position_is_sane(1930, 10, &monitors));
        assert!(!position_is_sane(50_000, 50, &monitors));
        assert!(!position_is_sane(-800, 400, &monitors));
        // không query được monitor → mặc định tin
        assert!(position_is_sane(9999, 9999, &[]));
    }

    #[test]
    fn logical_conversion_uses_scale() {
        let st = WindowState {
            width: 2000,
            height: 1200,
            x: 200,
            y: 100,
            scale: 2.0,
            maximized: false,
        };
        assert_eq!(st.logical_size(), (1000.0, 600.0));
        assert_eq!(st.logical_position(), (100.0, 50.0));
    }

    #[test]
    fn settings_patch_merge_whitelists_keys() {
        let base = ShellSettings::default();
        let patch = serde_json::json!({
            "notifications": false,
            "unknown_key": 123,
            "sound": "yes",           // sai kiểu bool → bỏ qua
            "minimize_to_tray": true,
            "noti_sound": "../../etc/passwd.mp3", // path traversal → bị strip
            "ringtone": "my ring.mp3"
        });
        let merged = base.merged_with_patch(&patch);
        assert!(!merged.notifications);
        assert!(merged.sound); // vẫn default vì patch sai kiểu
        assert!(merged.minimize_to_tray);
        assert_eq!(merged.noti_sound, "passwd.mp3"); // file_name basename
                                                     // hmm: "../..etc" → basename "passwd.mp3", ký tự hợp lệ → giữ
        assert_eq!(merged.ringtone, "my ring.mp3");
    }

    #[test]
    fn sanitize_file_name_rules() {
        assert_eq!(sanitize_file_name("noti-x.mp3"), "noti-x.mp3");
        assert_eq!(sanitize_file_name("/a/b/ringtone z.ogg"), "ringtone z.ogg");
        assert_eq!(sanitize_file_name("evil.sh"), "");
        assert_eq!(sanitize_file_name("..mp3"), "");
        assert_eq!(sanitize_file_name(""), "");
        assert_eq!(sanitize_file_name("weird;rm.mp3"), "");
    }

    #[test]
    fn save_shell_settings_roundtrip() {
        let dir = temp_dir("set");
        let s = ShellSettings {
            notifications: false,
            minimize_to_tray: false,
            sound: true,
            noti_sound: "a.wav".into(),
            ringtone: String::new(),
            ..Default::default()
        };
        save_shell_settings(&dir, &s);
        assert_eq!(load_shell_settings(&dir), s);
        let _ = fs::remove_dir_all(&dir);
    }

    // --- Yêu cầu slice settings: test serialize đúng hình dạng file JSON ---
    #[test]
    fn shell_settings_serde_json_roundtrip_keeps_keys() {
        let s = ShellSettings {
            theme: "light".into(),
            lang: "en".into(),
            font_size: "lg".into(),
            font_family: "inter".into(),
            send_on_enter: false,
            notifications: false,
            notify_hide_preview: true,
            notify_when_focused: true,
            minimize_to_tray: true,
            autostart: true,
            auto_check_updates: false,
            cap_60fps: true,
            sound: false,
            noti_sound: "noti-pop.mp3".into(),
            ringtone: "ringtone-a.mp3".into(),
            hide_typing: true,
            hide_delivered: false,
            hide_seen: true,
            quick_reply_enabled: true,
            quick_replies: vec!["Đang bận".into()],
            quick_react_default: "/-heart".into(),
            quick_react_bar: default_quick_react_bar(),
            download_dir: String::new(),
            allow_unencrypted_storage: false,
            account_display_seen: true,
            call_noise_filter: "balanced".to_string(),
        };
        let json = serde_json::to_string(&s).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let obj = v.as_object().unwrap();
        assert_eq!(obj.len(), 25);
        assert_eq!(v["allow_unencrypted_storage"], false);
        assert_eq!(v["account_display_seen"], true);
        assert_eq!(v["theme"], "light");
        assert_eq!(v["lang"], "en");
        assert_eq!(v["font_size"], "lg");
        assert_eq!(v["font_family"], "inter");
        assert_eq!(v["send_on_enter"], false);
        assert_eq!(v["notifications"], false);
        assert_eq!(v["notify_hide_preview"], true);
        assert_eq!(v["notify_when_focused"], true);
        assert_eq!(v["minimize_to_tray"], true);
        assert_eq!(v["autostart"], true);
        assert_eq!(v["cap_60fps"], true);
        assert_eq!(v["sound"], false);
        assert_eq!(v["noti_sound"], "noti-pop.mp3");
        assert_eq!(v["ringtone"], "ringtone-a.mp3");
        assert_eq!(v["hide_typing"], true);
        assert_eq!(v["hide_seen"], true);
        assert_eq!(v["quick_reply_enabled"], true);
        let back: ShellSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn settings_patch_validates_theme_and_font_size() {
        let base = ShellSettings::default();
        let merged = base.merged_with_patch(&serde_json::json!({
            "theme": "light",
            "font_size": "lg",
            "send_on_enter": false,
            "notify_hide_preview": true,
            "notify_when_focused": true,
            "cap_60fps": true,
        }));
        assert_eq!(merged.theme, "light");
        assert_eq!(merged.font_size, "lg");
        assert!(!merged.send_on_enter);
        assert!(merged.notify_hide_preview);
        assert!(merged.notify_when_focused);
        assert!(merged.cap_60fps);

        // Giá trị lạ bị từ chối, giữ nguyên bản cũ.
        let rejected = merged.merged_with_patch(&serde_json::json!({
            "theme": "neon-rainbow",
            "font_size": "huge",
        }));
        assert_eq!(rejected.theme, "light");
        assert_eq!(rejected.font_size, "lg");
    }

    #[test]
    fn clamped_logical_size_prevents_overscan_creep() {
        let bloated = WindowState {
            width: 4184,
            height: 3382,
            x: 0,
            y: 0,
            maximized: false,
            scale: 2.0,
        };
        assert_eq!(bloated.clamped_logical_size(1440.0, 860.0), (1440.0, 860.0));
        let tiny = WindowState {
            width: 360,
            height: 400,
            scale: 1.0,
            ..Default::default()
        };
        assert_eq!(tiny.clamped_logical_size(1440.0, 860.0), (500.0, 560.0));
    }

    #[test]
    fn shell_settings_missing_fields_fall_back_to_defaults() {
        // File cũ/thiếu key (nâng cấp từ bản trước) → vẫn mở được, field
        // thiếu dùng default (serde(default) trên struct).
        let v: ShellSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(v, ShellSettings::default());
        assert!(v.notifications && v.minimize_to_tray && v.sound);
        let v2: ShellSettings = serde_json::from_str(r#"{"sound": false}"#).unwrap();
        assert!(!v2.sound);
        assert!(v2.notifications && v2.minimize_to_tray);
        // Kiểu sai → serde từ chối cả file → load_shell_settings (bọc .ok())
        // rơi về default, không panic: đúng đường của file settings hỏng.
        let dir = temp_dir("badtype");
        fs::write(shell_settings_path(&dir), r#"{"notifications": "on"}"#).unwrap();
        assert_eq!(load_shell_settings(&dir), ShellSettings::default());
        let _ = fs::remove_dir_all(&dir);
    }
}
