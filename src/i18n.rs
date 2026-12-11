//! Hạ tầng đa ngôn ngữ (i18n) cho Zagi Call: hỗ trợ Tiếng Việt (`vi`) và Tiếng Anh (`en`).
//!
//! - Trong giao diện GPUI: đọc qua `store.read(cx).lang()` rồi dùng `i18n::t(lang, "…", "…")`
//!   để toàn bộ giao diện cập nhật tức thì khi đổi ngôn ngữ trong Thiết lập (không cần restart).
//! - Trong lớp tích hợp hệ thống (Tray menu, Desktop Notification): dùng `i18n::current()`
//!   hoặc `i18n::tr("…", "…")` đọc từ `ShellSettings.lang`.

/// Ngôn ngữ hiển thị của ứng dụng.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Vi,
    En,
}

impl Lang {
    pub fn from_code(code: &str) -> Self {
        match code.trim().to_ascii_lowercase().as_str() {
            "en" | "en-us" | "en-gb" | "english" => Self::En,
            _ => Self::Vi,
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::Vi => "vi",
            Self::En => "en",
        }
    }

    pub const fn is_en(self) -> bool {
        matches!(self, Self::En)
    }
}

/// Ngôn ngữ hiện hành đọc từ cấu hình `ShellSettings` (dùng cho GTK/Tray/Notification).
pub fn current() -> Lang {
    Lang::from_code(&crate::system::window_state::settings().lang)
}

/// Chọn chuỗi theo ngôn ngữ `lang` (zero-allocation, compile-time safe).
#[inline]
pub const fn t<'a>(lang: Lang, vi: &'a str, en: &'a str) -> &'a str {
    match lang {
        Lang::Vi => vi,
        Lang::En => en,
    }
}

/// Chọn chuỗi theo ngôn ngữ hiện hành (`current()`) cho các module nền ngoài cây UI.
#[inline]
pub fn tr<'a>(vi: &'a str, en: &'a str) -> &'a str {
    t(current(), vi, en)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lang_code_roundtrip_and_fallback() {
        assert_eq!(Lang::from_code("vi"), Lang::Vi);
        assert_eq!(Lang::from_code("en"), Lang::En);
        assert_eq!(Lang::from_code("EN-US"), Lang::En);
        assert_eq!(Lang::from_code(""), Lang::Vi);
        assert_eq!(Lang::from_code("fr"), Lang::Vi);
        assert_eq!(Lang::Vi.code(), "vi");
        assert_eq!(Lang::En.code(), "en");
    }

    #[test]
    fn t_picks_matching_locale() {
        assert_eq!(t(Lang::Vi, "Thiết lập", "Settings"), "Thiết lập");
        assert_eq!(t(Lang::En, "Thiết lập", "Settings"), "Settings");
    }
}
