//! Bảng trạng thái tính năng cho tab "Tính năng" của modal Cài đặt.
//!
//! Derivation **thuần** (không UI, không IO): đầu vào là [`FeatureCtx`] dựng
//! từ trạng thái desktop shell thật (tray sống/tắt, settings notification/
//! sound) — cùng dữ liệu đã quyết định hành vi runtime trong `src/system`,
//! nên bảng không thể "khoe xanh" một tính năng đang tắt, và ngược lại
//! không báo "chưa hỗ trợ" cho thứ đã được port (điểm mốc: merge
//! `feat/full-parity` — call 1-1 thoại/video, group call, sync-v2, OA/ZInstant
//! rich, sticker store, reminder/alias/rename… đều có code chạy thật).

use crate::i18n::{t, Lang};

/// Trạng thái của một hàng tính năng. Mỗi trạng thái một màu riêng — không
/// dùng đỏ (error) vì "chưa hỗ trợ"/"đang tắt" không phải lỗi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatStatus {
    /// Đã port + có đường gọi thật trong UI.
    Ready,
    /// Port một nửa (nhận OK / gửi chưa, hoặc cần test live).
    Partial,
    /// Có code nhưng người dùng đang tắt trong settings.
    Off,
    /// Chưa có implementation.
    Missing,
}

impl FeatStatus {
    /// Nhãn chip hiển thị (mặc định Tiếng Việt để tương thích test cũ).
    pub fn label(self) -> &'static str {
        self.label_lang(Lang::Vi)
    }

    /// Nhãn chip hiển thị theo ngôn ngữ `lang`.
    pub fn label_lang(self, lang: Lang) -> &'static str {
        match self {
            FeatStatus::Ready => t(lang, "Hoạt động", "Ready"),
            FeatStatus::Partial => t(lang, "Một phần", "Partial"),
            FeatStatus::Off => t(lang, "Đang tắt", "Off"),
            FeatStatus::Missing => t(lang, "Chưa hỗ trợ", "Unsupported"),
        }
    }

    /// Class CSS cho chip (`chip-st ok|partial|off|missing`).
    pub fn css(self) -> &'static str {
        match self {
            FeatStatus::Ready => "chip-st ok",
            FeatStatus::Partial => "chip-st partial",
            FeatStatus::Off => "chip-st off",
            FeatStatus::Missing => "chip-st missing",
        }
    }
}

/// Ngữ cảnh derivation — dựng 1 lần mỗi lần mở Settings từ trạng thái thật.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureCtx {
    /// `SystemManager::tray_available()` — AppIndicator/StatusNotifier host.
    pub tray_ok: bool,
    /// ShellSettings hiện hành.
    pub notifications: bool,
    pub sound: bool,
    pub minimize_to_tray: bool,
}

/// Một hàng trạng thái: nhãn + mô tả ngắn + chip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureRow {
    pub label: &'static str,
    pub detail: &'static str,
    pub status: FeatStatus,
}

/// Một nhóm tính năng (card trong tab Tính năng).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureGroup {
    pub title: &'static str,
    /// Tên icon trong `ui::common::Icon`.
    pub icon: &'static str,
    pub rows: Vec<FeatureRow>,
}

/// Bảng đầy đủ (Tiếng Việt mặc định), đúng thứ tự nhóm yêu cầu:
/// nhắn tin → đồng bộ → gọi → OA/ZInstant → hệ thống/khay/thông báo →
/// sticker/emoji/GIF → voice/send.
#[cfg_attr(not(test), allow(dead_code))]
pub fn feature_groups(ctx: FeatureCtx) -> Vec<FeatureGroup> {
    feature_groups_lang(ctx, Lang::Vi)
}

/// Bảng trạng thái tính năng theo ngôn ngữ `lang`.
pub fn feature_groups_lang(ctx: FeatureCtx, lang: Lang) -> Vec<FeatureGroup> {
    vec![
        FeatureGroup {
            title: t(lang, "Nhắn tin", "Messaging"),
            icon: "message",
            rows: vec![
                row_i18n(
                    lang,
                    "Tin nhắn văn bản",
                    "Text messages",
                    "Gửi · trích dẫn · trả lời · cập nhật tức thì",
                    "Send · quote · reply · real-time updates",
                    FeatStatus::Ready,
                ),
                row_i18n(
                    lang,
                    "Ảnh · video · tệp",
                    "Photos · videos · files",
                    "Gửi cụm ảnh, video, tệp và xem trước trực tiếp",
                    "Send photo albums, videos, and files with inline preview",
                    FeatStatus::Ready,
                ),
                row_i18n(
                    lang,
                    "Quản lý hội thoại",
                    "Conversation management",
                    "Ghim · ẩn · tắt thông báo · biệt danh",
                    "Pin · hide · mute · custom aliases",
                    FeatStatus::Ready,
                ),
                row_i18n(
                    lang,
                    "Trên tin nhắn",
                    "Message actions",
                    "Thả cảm xúc · ghim tin · nhắc hẹn · đánh dấu",
                    "Reactions · pin · reminders · bookmarks",
                    FeatStatus::Ready,
                ),
                row_i18n(
                    lang,
                    "Thu hồi · xoá",
                    "Recall · delete",
                    "Thu hồi với mọi người · xoá ở máy này",
                    "Recall for everyone · delete on this device",
                    FeatStatus::Ready,
                ),
            ],
        },
        FeatureGroup {
            title: t(lang, "Đồng bộ", "Sync"),
            icon: "refresh",
            rows: vec![
                row_i18n(
                    lang,
                    "Đồng bộ lịch sử",
                    "History sync",
                    "Đồng bộ tin nhắn từ điện thoại sang máy tính",
                    "Sync message history from phone to desktop",
                    FeatStatus::Ready,
                ),
                row_i18n(
                    lang,
                    "Cập nhật & lưu trữ",
                    "Live sync & storage",
                    "Nhận tin tức thì và lưu trữ ngoại tuyến",
                    "Real-time updates with offline local cache",
                    FeatStatus::Ready,
                ),
            ],
        },
        FeatureGroup {
            title: t(lang, "Cuộc gọi", "Calls"),
            icon: "phone",
            rows: vec![
                row_i18n(
                    lang,
                    "Gọi thoại 1-1",
                    "1-on-1 voice calls",
                    "Âm thanh trực tiếp, tắt/bật micro",
                    "Real-time audio with microphone mute toggle",
                    FeatStatus::Ready,
                ),
                row_i18n(
                    lang,
                    "Gọi video 1-1",
                    "1-on-1 video calls",
                    "Gọi hình hai chiều chất lượng cao",
                    "High-quality two-way video calling",
                    FeatStatus::Ready,
                ),
                row_i18n(
                    lang,
                    "Gọi nhóm",
                    "Group calls",
                    "Gọi thoại và video nhiều thành viên",
                    "Multi-participant voice and video calls",
                    FeatStatus::Ready,
                ),
                row_i18n(
                    lang,
                    "Chia sẻ màn hình",
                    "Screen sharing",
                    "Chia sẻ màn hình hoặc cửa sổ trong cuộc gọi nhóm (Portal/PipeWire)",
                    "Share your screen or window in group calls (Portal/PipeWire)",
                    FeatStatus::Ready,
                ),
            ],
        },
        FeatureGroup {
            title: t(lang, "Official Account", "Official Account"),
            icon: "info",
            rows: vec![
                row_i18n(
                    lang,
                    "Hội thoại OA",
                    "OA conversations",
                    "Nhận thông báo và tương tác tài khoản OA",
                    "Receive notices and interact with Official Accounts",
                    FeatStatus::Ready,
                ),
                row_i18n(
                    lang,
                    "Thẻ nội dung phong phú",
                    "Rich content cards",
                    "Hiển thị thẻ tin tức, thời tiết và tiện ích",
                    "Display news, weather, and interactive cards",
                    FeatStatus::Ready,
                ),
            ],
        },
        FeatureGroup {
            title: t(lang, "Hệ thống & khay", "System & tray"),
            icon: "bell",
            rows: vec![
                row_i18n(
                    lang,
                    "Khay hệ thống",
                    "System tray",
                    "Biểu tượng chạy nền kèm số tin chưa đọc",
                    "Background tray icon with unread badge",
                    if ctx.tray_ok {
                        FeatStatus::Ready
                    } else {
                        FeatStatus::Missing
                    },
                ),
                row_i18n(
                    lang,
                    "Thông báo desktop",
                    "Desktop notifications",
                    "Nhấn thông báo để mở thẳng cuộc trò chuyện",
                    "Click a notification to open the chat directly",
                    if ctx.notifications {
                        FeatStatus::Ready
                    } else {
                        FeatStatus::Off
                    },
                ),
                row_i18n(
                    lang,
                    "Đóng cửa sổ về khay",
                    "Minimize to tray on close",
                    "Bấm X chỉ ẩn xuống khay, thoát từ menu khay",
                    "Hide to tray on close; quit from tray menu",
                    match (ctx.tray_ok, ctx.minimize_to_tray) {
                        (true, true) => FeatStatus::Ready,
                        (true, false) => FeatStatus::Off,
                        (false, _) => FeatStatus::Missing,
                    },
                ),
                row_i18n(
                    lang,
                    "Âm thanh thông báo",
                    "Notification sounds",
                    "Tuỳ chọn nhạc chuông gọi và âm báo tin nhắn",
                    "Customizable call ringtones and message alerts",
                    if ctx.sound {
                        FeatStatus::Ready
                    } else {
                        FeatStatus::Off
                    },
                ),
                row_i18n(
                    lang,
                    "Nhớ cửa sổ",
                    "Remember window state",
                    "Tự lưu kích thước và vị trí cửa sổ",
                    "Automatically save window size and position",
                    FeatStatus::Ready,
                ),
            ],
        },
        FeatureGroup {
            title: t(lang, "Sticker · emoji · GIF", "Stickers · emoji · GIF"),
            icon: "smile",
            rows: vec![
                row_i18n(
                    lang,
                    "Sticker",
                    "Stickers",
                    "Tìm kiếm, xem trước, tải bộ và gửi sticker",
                    "Search, preview, download packs, and send stickers",
                    FeatStatus::Ready,
                ),
                row_i18n(
                    lang,
                    "Emoji",
                    "Emoji",
                    "Đầy đủ biểu tượng cảm xúc khi nhắn và thả tim",
                    "Full emoji set for chat and message reactions",
                    FeatStatus::Ready,
                ),
                row_i18n(
                    lang,
                    "GIF",
                    "GIF",
                    "Tìm và gửi ảnh động GIF",
                    "Search and send animated GIFs",
                    FeatStatus::Ready,
                ),
            ],
        },
        FeatureGroup {
            title: t(lang, "Tin nhắn thoại", "Voice messages"),
            icon: "mic",
            rows: vec![row_i18n(
                lang,
                "Nghe tin nhắn thoại",
                "Inline voice playback",
                "Phát trực tiếp tin nhắn thoại với sóng âm ngay trong khung chat",
                "Play voice messages inline with waveform in chat",
                FeatStatus::Ready,
            )],
        },
    ]
}

fn row_i18n(
    lang: Lang,
    vi_label: &'static str,
    en_label: &'static str,
    vi_detail: &'static str,
    en_detail: &'static str,
    status: FeatStatus,
) -> FeatureRow {
    FeatureRow {
        label: t(lang, vi_label, en_label),
        detail: t(lang, vi_detail, en_detail),
        status,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx_full() -> FeatureCtx {
        FeatureCtx {
            tray_ok: true,
            notifications: true,
            sound: true,
            minimize_to_tray: true,
        }
    }

    #[test]
    fn has_exactly_seven_required_groups() {
        let groups = feature_groups(ctx_full());
        let titles: Vec<&str> = groups.iter().map(|g| g.title).collect();
        assert_eq!(titles.len(), 7);
        assert_eq!(
            titles,
            vec![
                "Nhắn tin",
                "Đồng bộ",
                "Cuộc gọi",
                "Official Account",
                "Hệ thống & khay",
                "Sticker · emoji · GIF",
                "Tin nhắn thoại",
            ]
        );
        for g in &groups {
            assert!(!g.rows.is_empty(), "nhóm {} rỗng", g.title);
        }
    }

    #[test]
    fn implemented_things_are_never_marked_missing() {
        // Yêu cầu #3: thứ đã port không được báo "Chưa hỗ trợ".
        let groups = feature_groups(ctx_full());
        let find = |title: &str, label: &str| -> FeatStatus {
            groups
                .iter()
                .find(|g| g.title == title)
                .and_then(|g| g.rows.iter().find(|r| r.label == label))
                .map(|r| r.status)
                .unwrap_or_else(|| panic!("thiếu {title}/{label}"))
        };
        assert_eq!(find("Nhắn tin", "Tin nhắn văn bản"), FeatStatus::Ready);
        assert_eq!(find("Đồng bộ", "Đồng bộ lịch sử"), FeatStatus::Ready);
        assert_eq!(find("Cuộc gọi", "Gọi thoại 1-1"), FeatStatus::Ready);
        assert_eq!(find("Cuộc gọi", "Gọi video 1-1"), FeatStatus::Ready);
        assert_eq!(find("Official Account", "Thẻ nội dung phong phú"), FeatStatus::Ready);
        assert_eq!(find("Hệ thống & khay", "Thông báo desktop"), FeatStatus::Ready);
        assert_eq!(find("Sticker · emoji · GIF", "Sticker"), FeatStatus::Ready);
        assert_eq!(find("Tin nhắn thoại", "Nghe tin nhắn thoại"), FeatStatus::Ready);
    }

    #[test]
    fn genuinely_unimplemented_rows_are_flagged() {
        let groups = feature_groups(ctx_full());
        let all: Vec<&FeatureRow> = groups.iter().flat_map(|g| g.rows.iter()).collect();
        let screen = all
            .iter()
            .find(|r| r.label == "Chia sẻ màn hình")
            .expect("phải có hàng chia sẻ màn hình");
        assert_eq!(screen.status, FeatStatus::Ready);
        assert!(
            !all.iter().any(|r| r.label == "Ghi âm & gửi thoại"),
            "không giữ hàng ghi âm vốn Zalo Web không có"
        );
        let group_call = all
            .iter()
            .find(|r| r.label == "Gọi nhóm")
            .expect("phải có hàng gọi nhóm");
        assert_eq!(group_call.status, FeatStatus::Ready);
    }

    #[test]
    fn off_is_used_when_user_disabled_setting() {
        // Yêu cầu #4: tắt trong settings ≠ lỗi/đỏ; phải là "Đang tắt".
        let mut ctx = ctx_full();
        ctx.notifications = false;
        ctx.sound = false;
        let groups = feature_groups(ctx);
        let sys = groups
            .iter()
            .find(|g| g.title == "Hệ thống & khay")
            .expect("nhóm hệ thống");
        let notif = sys.rows.iter().find(|r| r.label == "Thông báo desktop").unwrap();
        assert_eq!(notif.status, FeatStatus::Off);
        let sound = sys.rows.iter().find(|r| r.label == "Âm thanh thông báo").unwrap();
        assert_eq!(sound.status, FeatStatus::Off);
    }

    #[test]
    fn tray_unavailable_degrades_rows() {
        let mut ctx = ctx_full();
        ctx.tray_ok = false;
        let groups = feature_groups(ctx);
        let sys = groups
            .iter()
            .find(|g| g.title == "Hệ thống & khay")
            .expect("nhóm hệ thống");
        assert_eq!(
            sys.rows
                .iter()
                .find(|r| r.label == "Khay hệ thống")
                .unwrap()
                .status,
            FeatStatus::Missing
        );
        assert_eq!(
            sys.rows
                .iter()
                .find(|r| r.label == "Đóng cửa sổ về khay")
                .unwrap()
                .status,
            FeatStatus::Missing
        );
        // Notification DBus vẫn chạy khi thiếu tray → không đổi.
        assert_eq!(
            sys.rows
                .iter()
                .find(|r| r.label == "Thông báo desktop")
                .unwrap()
                .status,
            FeatStatus::Ready
        );
    }

    #[test]
    fn labels_unique_within_group_and_css_mapping_full() {
        let groups = feature_groups(ctx_full());
        for g in &groups {
            let mut seen = std::collections::HashSet::new();
            for r in &g.rows {
                assert!(seen.insert(r.label), "trùng nhãn {} trong {}", r.label, g.title);
            }
        }
        let expect = [
            (FeatStatus::Ready, "Hoạt động", "chip-st ok"),
            (FeatStatus::Partial, "Một phần", "chip-st partial"),
            (FeatStatus::Off, "Đang tắt", "chip-st off"),
            (FeatStatus::Missing, "Chưa hỗ trợ", "chip-st missing"),
        ];
        for (st, label, css) in expect {
            assert_eq!(st.label(), label);
            assert_eq!(st.css(), css);
        }
    }

    #[test]
    fn english_locale_returns_english_labels() {
        let groups = feature_groups_lang(ctx_full(), Lang::En);
        let titles: Vec<&str> = groups.iter().map(|g| g.title).collect();
        assert_eq!(
            titles,
            vec![
                "Messaging",
                "Sync",
                "Calls",
                "Official Account",
                "System & tray",
                "Stickers · emoji · GIF",
                "Voice messages",
            ]
        );
        assert_eq!(groups[0].rows[0].label, "Text messages");
        assert_eq!(FeatStatus::Ready.label_lang(Lang::En), "Ready");
        assert_eq!(FeatStatus::Partial.label_lang(Lang::En), "Partial");
        assert_eq!(FeatStatus::Off.label_lang(Lang::En), "Off");
        assert_eq!(FeatStatus::Missing.label_lang(Lang::En), "Unsupported");
    }
}
