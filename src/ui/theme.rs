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

/// Thang cỡ chữ chuẩn desktop theo Apple HIG (`typography.md`, sàn tối thiểu 11 px).
#[allow(dead_code)]
pub struct TypeScale;

#[allow(dead_code)]
impl TypeScale {
    pub const CAPTION2: f32 = 11.0;
    pub const CAPTION: f32 = 12.0;
    pub const BODY: f32 = 13.0;
    pub const MESSAGE: f32 = 14.0;
    pub const SUBHEAD: f32 = 15.0;
    pub const TITLE: f32 = 18.0;
    pub const DISPLAY: f32 = 22.0;
}

/// Lưới khoảng cách 4 px thống nhất toàn giao diện.
#[allow(dead_code)]
pub struct Space;

#[allow(dead_code)]
impl Space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

/// Bán kính bo góc phân cấp theo kích thước thành phần.
#[allow(dead_code)]
pub struct Radius;

#[allow(dead_code)]
impl Radius {
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 10.0;
    pub const LG: f32 = 14.0;
    pub const XL: f32 = 18.0;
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
    /// Lớp màu ngữ nghĩa dành riêng cho AI (tách biệt với xanh thương hiệu Zalo).
    pub ai_accent: Hsla,
    pub ai_fg: Hsla,
    pub ai_soft: Hsla,
    pub ai_border: Hsla,
    pub ai_ink: Hsla,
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

/// Bảng màu Apple macOS Dark Vibrancy (đã kiểm định WCAG ≥ 4,5:1).
pub fn dark_palette() -> Palette {
    Palette {
        is_dark: true,
        bg: hex(0x111318),
        bg2: hex(0x161922),
        rail: hex(0x12151d),
        rail_fg: hex(0x9aa7bd),
        rail_hover: hexa(0xffffff, 0.07),
        rail_active: hexa(0x1a6ce8, 0.22),
        panel2: hex(0x191d28),
        chat_bg: hex(0x0f1117),
        surface: hex(0x1c202b),
        surface2: hex(0x232836),
        surface3: hex(0x2c3244),
        glass: hexa(0x161922, 0.94),
        border: hexa(0xffffff, 0.09),
        line_soft: hexa(0xffffff, 0.055),
        border_strong: hexa(0xffffff, 0.16),
        pinned_bg: hexa(0x1a1e2a, 0.90),
        composer_bg: hexa(0x1c202b, 0.96),
        hover_subtle: hexa(0xffffff, 0.06),
        text: hex(0xf2f5fa),
        text2: hex(0xc2ccdc),
        muted: hex(0x9aa7bd),
        faint: hex(0x8d9bb2),
        accent: hex(0x1a6ce8),
        accent2: hex(0x3b82f6),
        accent_fg: hex(0x7cb9ff),
        accent_soft: hexa(0x1a6ce8, 0.18),
        accent_ink: hex(0xffffff),
        ai_accent: hex(0x6344e6),
        ai_fg: hex(0xb8aaff),
        ai_soft: hexa(0x7c5cff, 0.18),
        ai_border: hexa(0x9d86ff, 0.36),
        ai_ink: hex(0xffffff),
        badge: hex(0xc81e1e),
        green: hex(0x22c55e),
        mine: hex(0x193f75),
        mine_border: hexa(0x60a8ff, 0.28),
        danger: hex(0xf87171),
        star: hex(0xeab954),
        amber: hex(0xf59e0b),
        overlay: hexa(0x05070c, 0.66),
    }
}

/// Bảng màu Apple macOS Light Neutral (đã kiểm định WCAG ≥ 4,5:1).
pub fn light_palette() -> Palette {
    Palette {
        is_dark: false,
        bg: hex(0xf5f5f7),
        bg2: hex(0xffffff),
        rail: hex(0xf2f2f7),
        rail_fg: hex(0x4b5563),
        rail_hover: hexa(0x0f172a, 0.06),
        rail_active: hex(0xe1ecff),
        panel2: hex(0xf5f5f7),
        chat_bg: hex(0xf5f5f7),
        surface: hex(0xffffff),
        surface2: hex(0xf2f2f7),
        surface3: hex(0xe5e5ea),
        glass: hexa(0xffffff, 0.94),
        border: hexa(0x0f172a, 0.09),
        line_soft: hexa(0x0f172a, 0.055),
        border_strong: hexa(0x0f172a, 0.16),
        pinned_bg: hex(0xf2f2f7),
        composer_bg: hex(0xffffff),
        hover_subtle: hexa(0x0f172a, 0.05),
        text: hex(0x111827),
        text2: hex(0x374151),
        muted: hex(0x4b5563),
        faint: hex(0x5b6472),
        accent: hex(0x0058d6),
        accent2: hex(0x146be6),
        accent_fg: hex(0x0055d4),
        accent_soft: hexa(0x0058d6, 0.10),
        accent_ink: hex(0xffffff),
        ai_accent: hex(0x5b3fd9),
        ai_fg: hex(0x5b3fd9),
        ai_soft: hex(0xf1edfd),
        ai_border: hexa(0x5b3fd9, 0.28),
        ai_ink: hex(0xffffff),
        badge: hex(0xc81e1e),
        green: hex(0x15803d),
        mine: hex(0xe1ecff),
        mine_border: hexa(0x0058d6, 0.16),
        danger: hex(0xc81e1e),
        star: hex(0xb45309),
        amber: hex(0xb45309),
        overlay: hexa(0x0f172a, 0.38),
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

    fn hsla_to_luminance(c: Hsla) -> f64 {
        let rgba: gpui::Rgba = c.into();
        let lin = |ch: f32| -> f64 {
            let v = ch as f64;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(rgba.r) + 0.7152 * lin(rgba.g) + 0.0722 * lin(rgba.b)
    }

    fn wcag_contrast(fg: Hsla, bg: Hsla) -> f64 {
        let l1 = hsla_to_luminance(fg);
        let l2 = hsla_to_luminance(bg);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn palettes_meet_wcag_aa_contrast() {
        for (name, p) in [("light", light_palette()), ("dark", dark_palette())] {
            let pairs = [
                ("text/bg2", p.text, p.bg2),
                ("text2/bg2", p.text2, p.bg2),
                ("muted/bg2", p.muted, p.bg2),
                ("faint/bg2", p.faint, p.bg2),
                ("faint/chat_bg", p.faint, p.chat_bg),
                ("faint/surface", p.faint, p.surface),
                ("accent_fg/bg2", p.accent_fg, p.bg2),
                ("accent_ink/accent", p.accent_ink, p.accent),
                ("accent_ink/badge", p.accent_ink, p.badge),
                ("rail_fg/rail", p.rail_fg, p.rail),
                ("danger/surface", p.danger, p.surface),
                ("ai_fg/surface", p.ai_fg, p.surface),
                ("ai_ink/ai_accent", p.ai_ink, p.ai_accent),
            ];
            for (pair, fg, bg) in pairs {
                let ratio = wcag_contrast(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{name} palette {pair} contrast {ratio:.2}:1 < 4.5:1"
                );
            }
        }
    }
}
