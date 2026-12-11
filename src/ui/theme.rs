//! Hệ thống giao diện và bảng màu chủ đề cho Zagi Call (GPUI).
//!
//! Hỗ trợ đầy đủ 2 bảng màu **Obsidian Dark** và **Light**, chuyển đổi tức thì
//! cùng với đồng bộ `gpui_component::ThemeMode`.

use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use gpui::{App, FontFallbacks, Hsla, Window, WindowAppearance};
use gpui_component::{Theme, ThemeMode};

/// Phông chữ hệ thống mặc định sắc nét chuẩn bản địa (giống Chrome / Antigravity):
/// - Windows: `"Segoe UI"` (TrueType hinting gốc cho DirectWrite / ClearType)
/// - macOS: `".AppleSystemUIFont"` (SF Pro)
/// - Linux: `"Inter"`
#[cfg(target_os = "windows")]
pub const NATIVE_UI_FONT_FAMILY: &str = "Segoe UI";
#[cfg(target_os = "macos")]
pub const NATIVE_UI_FONT_FAMILY: &str = ".AppleSystemUIFont";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub const NATIVE_UI_FONT_FAMILY: &str = "Inter";

static SYSTEM_LIGHT_APPEARANCE: AtomicBool = AtomicBool::new(false);
// 0 = unsynced, 1 = dark, 2 = light
static SYNCED_THEME_STATE: AtomicU8 = AtomicU8::new(0);
// 0 = system (native), 1 = Inter, 2 = Be Vietnam Pro
static ACTIVE_FONT_PREF: AtomicU8 = AtomicU8::new(0);

/// Cập nhật lựa chọn phông chữ toàn cục (`"system"` | `"inter"` | `"be_vietnam_pro"`).
pub fn set_ui_font_pref(pref: &str) {
    let code = match pref.trim() {
        "inter" => 1,
        "be_vietnam_pro" => 2,
        _ => 0,
    };
    ACTIVE_FONT_PREF.store(code, Ordering::Relaxed);
}

/// Tên họ phông chữ đang áp dụng cho mọi cửa sổ GPUI.
#[inline]
pub fn current_ui_font_family() -> &'static str {
    match ACTIVE_FONT_PREF.load(Ordering::Relaxed) {
        1 => "Inter",
        2 => "Be Vietnam Pro",
        _ => NATIVE_UI_FONT_FAMILY,
    }
}

/// Nạp sẵn 8 face tĩnh OFL (4 Inter + 4 Be Vietnam Pro) để người dùng đổi phông tức thì
/// trong Cài đặt → Chung mà không phụ thuộc font cài sẵn trên máy.
pub fn bundled_ui_fonts() -> Vec<Cow<'static, [u8]>> {
    vec![
        Cow::Borrowed(include_bytes!("../../assets/fonts/Inter-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/Inter-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/Inter-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/Inter-Bold.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/BeVietnamPro-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/BeVietnamPro-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/BeVietnamPro-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/BeVietnamPro-Bold.ttf")),
    ]
}

/// Shared emoji & symbol fallback chain prioritizing the synthesized Zalo Emoji `sbix` font.
pub fn emoji_font_fallbacks() -> FontFallbacks {
    FontFallbacks::from_fonts(vec![
        "Zalo Emoji".into(),
        "Segoe UI Emoji".into(),
        "Twemoji".into(),
        "Twitter Color Emoji".into(),
        "Apple Color Emoji".into(),
        "Noto Emoji".into(),
        "Noto Sans Symbols 2".into(),
        "Noto Sans Symbols".into(),
        "Symbola".into(),
    ])
}

/// Update the cached OS appearance so `"system"` theme resolves dynamically to light or dark.
pub fn sync_window_appearance(appearance: WindowAppearance) -> bool {
    let is_light = matches!(
        appearance,
        WindowAppearance::Light | WindowAppearance::VibrantLight
    );
    SYSTEM_LIGHT_APPEARANCE.swap(is_light, Ordering::Relaxed) != is_light
}

/// Chuyển mã màu RGB 24-bit (vd `0x070a10`) thành `gpui::Hsla` (alpha = 1.0).
#[inline]
pub fn hex(v: u32) -> Hsla {
    gpui::rgb(v).into()
}

/// Chuyển mã màu RGB 24-bit kèm độ mờ `a` (`0.0..=1.0`) thành `gpui::Hsla`.
#[inline]
pub fn hexa(v: u32, a: f32) -> Hsla {
    let mut c = gpui::rgb(v);
    c.a = a.clamp(0.0, 1.0);
    c.into()
}

/// Bảng màu toàn cục Zagi Call (Obsidian Dark & Light).
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub is_dark: bool,
    pub bg: Hsla,
    pub bg2: Hsla,
    pub rail: Hsla,
    pub rail_fg: Hsla,
    pub rail_hover: Hsla,
    pub rail_active: Hsla,
    pub panel2: Hsla,
    pub chat_bg: Hsla,
    pub surface: Hsla,
    pub surface2: Hsla,
    pub surface3: Hsla,
    pub glass: Hsla,
    pub border: Hsla,
    pub line_soft: Hsla,
    pub border_strong: Hsla,
    pub pinned_bg: Hsla,
    pub composer_bg: Hsla,
    pub hover_subtle: Hsla,
    pub text: Hsla,
    pub text2: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub accent: Hsla,
    pub accent2: Hsla,
    pub accent_fg: Hsla,
    pub accent_soft: Hsla,
    pub accent_ink: Hsla,
    pub badge: Hsla,
    pub green: Hsla,
    pub mine: Hsla,
    pub mine_border: Hsla,
    pub danger: Hsla,
    pub star: Hsla,
    pub amber: Hsla,
    pub overlay: Hsla,
}

/// Alias tương thích cho các module tham chiếu `ThemePalette`.
#[allow(dead_code)]
pub type ThemePalette = Palette;

/// Returns whether the configured theme (`"light"`, `"dark"`, or `"system"`) resolves to light mode.
#[inline]
pub fn is_light_theme(theme: &str) -> bool {
    let t = theme.trim();
    t.eq_ignore_ascii_case("light")
        || (t.eq_ignore_ascii_case("system") && SYSTEM_LIGHT_APPEARANCE.load(Ordering::Relaxed))
}

/// Bảng màu Obsidian Dark (mặc định).
pub fn dark_palette() -> Palette {
    Palette {
        is_dark: true,
        bg: hex(0x070a10),
        bg2: hex(0x0b0f17),
        rail: hex(0x07090f),
        rail_fg: hex(0x8a97ad),
        rail_hover: hexa(0xffffff, 0.07),
        rail_active: hexa(0x0b7cff, 0.16),
        panel2: hex(0x121826),
        chat_bg: hex(0x080c13),
        surface: hex(0x111622),
        surface2: hex(0x161d2b),
        surface3: hex(0x1e283b),
        glass: hexa(0x0e131e, 0.96),
        border: hexa(0xffffff, 0.085),
        line_soft: hexa(0xffffff, 0.055),
        border_strong: hexa(0xffffff, 0.16),
        pinned_bg: hexa(0x101724, 0.82),
        composer_bg: hexa(0x121927, 0.86),
        hover_subtle: hexa(0xffffff, 0.065),
        text: hex(0xeef3fb),
        text2: hex(0xbcc7d9),
        muted: hex(0x8a97ad),
        faint: hex(0x6f7c93),
        accent: hex(0x0b7cff),
        accent2: hex(0x3f9bff),
        accent_fg: hex(0x7cb9ff),
        accent_soft: hexa(0x0b7cff, 0.16),
        accent_ink: hex(0xffffff),
        badge: hex(0xff3b3b),
        green: hex(0x22c55e),
        mine: hex(0x173e73),
        mine_border: hexa(0x60a8ff, 0.30),
        danger: hex(0xf05d67),
        star: hex(0xeab954),
        amber: hex(0xf59e0b),
        overlay: hexa(0x03060c, 0.68),
    }
}

/// Bảng màu giao diện Sáng (Light Theme).
pub fn light_palette() -> Palette {
    Palette {
        is_dark: false,
        bg: hex(0xf4f4f2),
        bg2: hex(0xffffff),
        rail: hex(0x0068ff),
        rail_fg: hexa(0xffffff, 0.85),
        rail_hover: hexa(0xffffff, 0.16),
        rail_active: hexa(0xffffff, 0.24),
        panel2: hex(0xf7f7f5),
        chat_bg: hex(0xecebe7),
        surface: hex(0xffffff),
        surface2: hex(0xf4f4f2),
        surface3: hex(0xe8e8e5),
        glass: hexa(0xffffff, 0.96),
        border: hexa(0x0f172a, 0.10),
        line_soft: hexa(0x0f172a, 0.06),
        border_strong: hexa(0x0f172a, 0.18),
        pinned_bg: hex(0xf1f5f9),
        composer_bg: hex(0xffffff),
        hover_subtle: hexa(0x0f172a, 0.06),
        text: hex(0x111827),
        text2: hex(0x374151),
        muted: hex(0x6b7280),
        faint: hex(0x8c95a3),
        accent: hex(0x0068ff),
        accent2: hex(0x1877ff),
        accent_fg: hex(0x005ae0),
        accent_soft: hexa(0x0068ff, 0.10),
        accent_ink: hex(0xffffff),
        badge: hex(0xff3b3b),
        green: hex(0x16a34a),
        mine: hex(0xe5f1ff),
        mine_border: hexa(0x0068ff, 0.18),
        danger: hex(0xd92d20),
        star: hex(0xd97706),
        amber: hex(0xd97706),
        overlay: hexa(0x0f172a, 0.42),
    }
}

/// Trả về bảng màu ứng với `shell_settings.theme` (`"light"` | `"dark"` | `"system"`).
pub fn palette(theme: &str) -> Palette {
    if is_light_theme(theme) {
        light_palette()
    } else {
        dark_palette()
    }
}

/// Cỡ chữ tin nhắn (px) theo `shell_settings.font_size` (`"small"` | `"medium"` | `"large"`).
#[inline]
pub fn msg_font_px(size: &str) -> f32 {
    match size.trim().to_ascii_lowercase().as_str() {
        "sm" | "small" => 13.0,
        "lg" | "large" => 16.0,
        _ => 14.0,
    }
}

/// Đồng bộ chế độ sáng/tối của `gpui_component::Theme` khớp với `shell_settings.theme`.
///
/// An toàn để gọi nhiều lần: chỉ gọi `Theme::change` khi `mode` thực sự thay đổi
/// nhằm tránh làm mới cửa sổ thừa mỗi frame.
pub fn sync_gpui_component_theme(theme: &str, window: Option<&mut Window>, cx: &mut App) {
    if let Some(win) = window.as_deref() {
        sync_window_appearance(win.appearance());
    }
    let light = is_light_theme(theme);
    let target = if light {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    let target_tag: u8 = if light { 2 } else { 1 };
    let mode_changed = cx
        .try_global::<Theme>()
        .map(|t| t.mode != target)
        .unwrap_or(true);
    if mode_changed {
        Theme::change(target, window, cx);
    }
    let active_font = current_ui_font_family();
    if cx.has_global::<Theme>()
        && (mode_changed
            || SYNCED_THEME_STATE.load(Ordering::Relaxed) != target_tag
            || Theme::global(cx).font_family.as_ref() != active_font)
    {
        let pal = if light {
            light_palette()
        } else {
            dark_palette()
        };
        Theme::update(cx, |th| {
            th.font_family = active_font.into();
            apply_component_palette(th, pal);
        });
        SYNCED_THEME_STATE.store(target_tag, Ordering::Relaxed);
    }
}

fn apply_component_palette(th: &mut Theme, pal: Palette) {
    let c = &mut th.colors;
    c.background = pal.bg;
    c.foreground = pal.text;
    c.border = pal.border;
    c.input = pal.border_strong;
    c.ring = pal.accent;
    c.caret = pal.accent_fg;
    c.selection = pal.accent_soft;
    c.accent = pal.surface3;
    c.accent_foreground = pal.text;
    c.muted = pal.surface2;
    c.muted_foreground = pal.muted;
    c.popover = pal.surface;
    c.popover_foreground = pal.text;
    c.primary = pal.accent;
    c.primary_hover = pal.accent2;
    c.primary_active = pal.accent;
    c.primary_foreground = pal.accent_ink;
    c.secondary = pal.surface2;
    c.secondary_hover = pal.surface3;
    c.secondary_active = pal.surface3;
    c.secondary_foreground = pal.text2;
    c.danger = pal.danger;
    c.danger_hover = pal.danger;
    c.danger_active = pal.danger;
    c.danger_foreground = pal.accent_ink;
    c.link = pal.accent_fg;
    c.link_hover = pal.accent2;
    c.link_active = pal.accent;
    c.list = pal.bg2;
    c.list_hover = pal.hover_subtle;
    c.list_active = pal.accent_soft;
    c.list_active_border = pal.accent;
    c.sidebar = pal.bg2;
    c.sidebar_foreground = pal.text;
    c.sidebar_border = pal.border;
    c.sidebar_accent = pal.surface2;
    c.sidebar_accent_foreground = pal.text;
    c.scrollbar = gpui::transparent_black();
    c.scrollbar_thumb = if pal.is_dark {
        hexa(0x94a3b8, 0.28)
    } else {
        hexa(0x0f172a, 0.22)
    };
    c.scrollbar_thumb_hover = if pal.is_dark {
        hexa(0xb8c5d9, 0.44)
    } else {
        hexa(0x0f172a, 0.38)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_switches_dark_and_light() {
        let d = palette("dark");
        let l = palette("light");
        assert!(d.is_dark);
        assert!(!l.is_dark);
        assert_ne!(d.bg, l.bg);
        assert_ne!(d.chat_bg, l.chat_bg);
        assert_ne!(d.mine, l.mine);
    }

    #[test]
    fn msg_font_px_maps_sizes() {
        assert_eq!(msg_font_px("small"), 13.0);
        assert_eq!(msg_font_px("medium"), 14.0);
        assert_eq!(msg_font_px("large"), 16.0);
        assert_eq!(msg_font_px(""), 14.0);
    }

    #[test]
    fn hex_and_hexa_preserve_alpha() {
        let opaque = hex(0x0b7cff);
        assert!((opaque.a - 1.0).abs() < 1e-4);
        let soft = hexa(0x0b7cff, 0.16);
        assert!((soft.a - 0.16).abs() < 1e-4);
    }

    #[test]
    fn system_theme_follows_window_appearance() {
        sync_window_appearance(WindowAppearance::Light);
        assert!(is_light_theme("system"));
        assert!(!palette("system").is_dark);

        sync_window_appearance(WindowAppearance::Dark);
        assert!(!is_light_theme("system"));
        assert!(palette("system").is_dark);
    }

    #[test]
    fn bundled_ui_fonts_are_valid_ttf_faces() {
        set_ui_font_pref("system");
        assert_eq!(current_ui_font_family(), NATIVE_UI_FONT_FAMILY);
        set_ui_font_pref("inter");
        assert_eq!(current_ui_font_family(), "Inter");
        set_ui_font_pref("be_vietnam_pro");
        assert_eq!(current_ui_font_family(), "Be Vietnam Pro");
        set_ui_font_pref("system");
        let fonts = bundled_ui_fonts();
        assert_eq!(fonts.len(), 8);
        for data in fonts {
            assert!(data.len() > 32_768);
            assert!(data.starts_with(&[0x00, 0x01, 0x00, 0x00]));
        }
    }
}
