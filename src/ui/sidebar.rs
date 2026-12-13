//! Thanh danh sách bên trái (Sidebar 320px, thu gọn 260px khi viewport < 760px) thuần GPUI 120Hz.
//!
//! Cấu trúc các phân vùng trên thanh danh sách:
//! - Tab 0 (`Tin nhắn`): Ô tìm kiếm + biểu tượng kính lúp đổi màu hổ phách (`pal.amber`)
//!   chỉ khi hội thoại ẩn có tin mới, chế độ Tìm kiếm (phạm vi Tất cả / Liên hệ / Nhóm / Tin nhắn,
//!   lọc nhanh Nhắc bạn / Biểu cảm, Tìm gần đây, mở khoá PIN 4 số chuẩn riêng tư Zalo, tải thêm lô 20),
//!   tab `Ưu tiên`/`Khác`, nút `Phân loại` (chip `Chưa đọc` + `conv_labels`), mục gộp
//!   `Tin nhắn từ người lạ` và danh sách hội thoại ảo hoá 120Hz (`uniform_list`, 66px/hàng).
//! - Tab 1 (`Danh bạ`): Điều hướng 4 mục (Bạn bè · Nhóm · Lời mời · Tìm SĐT) + tạo nhóm.
//! - Tab 2 (`Thông báo`): Trung tâm thông báo hợp nhất (Nhắc hẹn · Kết bạn · Cuộc gọi ·
//!   Hoạt động), đánh dấu đã xem tất cả, làm mới, Đồng ý / Từ chối lời mời kết bạn trực tiếp.
//! - Tab 4 (`Thùng rác / Tin ẩn`): Danh sách tin trong Thùng rác và Tin nhắn ẩn, xem trước,
//!   tải/mở tệp đính kèm và nút Khôi phục.
//! - Dải tiến trình đồng bộ lịch sử ở đáy sidebar khi `sync_progress.running`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AsyncApp, BoxShadow, Context, ElementId, Entity, Focusable, FontWeight, Hsla,
    ImageSource, MouseButton, ObjectFit, ScrollStrategy, SharedString, Subscription,
    ScrollHandle, UniformListScrollHandle, WeakEntity, Window, div, img, point, px, relative,
    uniform_list,
};
use gpui_component::Sizable as _;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::tooltip::Tooltip;

use crate::api;
use crate::app::{
    AppEvent, AppStore, MsgPreviewModalState, chat_actions, media_cache, social_actions, spawn_bg,
};
use crate::i18n::{Lang, t};
use crate::ui::common::{
    count_badge, fmt_rel_time, pill_badge, render_avatar, render_group_avatar,
    render_inline_preview_text,
};
use crate::ui::icons::{IconKind, icon};
use crate::ui::theme::{Palette, hex, hexa, palette};

/// Chiều cao cố định mỗi dòng hội thoại trong `uniform_list` (khớp `.thread` + dòng reaction thứ 3).
const THREAD_ROW_HEIGHT_PX: f32 = 66.0;
const SIDEBAR_WIDTH_PX: f32 = 320.0;
const SIDEBAR_COMPACT_WIDTH_PX: f32 = 260.0;

// ---------------------------------------------------------------------------
// Các hàm thuần xử lý danh sách hội thoại, người lạ, xem trước (parity 100%)
// ---------------------------------------------------------------------------

/// Loại dòng xem trước khi tin cuối không phải text: `(icon_key, nhãn_vi)`.
pub fn preview_parts(last: &str) -> Option<(&'static str, &'static str)> {
    match last.trim() {
        "[Sticker]" => Some(("sticker", "Sticker")),
        "[Ảnh]" | "[Hình ảnh]" => Some(("image", "Ảnh")),
        "[GIF]" => Some(("image", "GIF")),
        "[Video]" => Some(("video", "Video")),
        "[Tệp]" => Some(("file", "Tệp")),
        "[Tin nhắn thoại]" => Some(("mic", "Tin nhắn thoại")),
        "[Vị trí]" => Some(("pin-map", "Vị trí")),
        "[Danh thiếp]" => Some(("users", "Danh thiếp")),
        "[Cuộc gọi]" => Some(("phone", "Cuộc gọi")),
        "[Liên kết]" => Some(("link", "Liên kết")),
        "[Tin nhắn]" => Some(("message", "Tin nhắn")),
        _ => None,
    }
}

fn preview_icon_kind(key: &str) -> IconKind {
    match key {
        "sticker" => IconKind::Sticker,
        "image" => IconKind::Image,
        "video" => IconKind::Video,
        "file" => IconKind::File,
        "mic" => IconKind::Mic,
        "pin-map" => IconKind::MapPin,
        "users" => IconKind::Users,
        "phone" => IconKind::Phone,
        "link" => IconKind::Link,
        _ => IconKind::Chat,
    }
}

fn localize_preview(last: &str, lang: Lang) -> Option<&'static str> {
    if !lang.is_en() {
        return None;
    }
    match last.trim() {
        "[Sticker]" => Some("[Sticker]"),
        "[Ảnh]" | "[Hình ảnh]" => Some("[Photo]"),
        "[GIF]" => Some("[GIF]"),
        "[Video]" => Some("[Video]"),
        "[Tệp]" => Some("[File]"),
        "[Tin nhắn thoại]" => Some("[Voice message]"),
        "[Vị trí]" => Some("[Location]"),
        "[Danh thiếp]" => Some("[Contact card]"),
        "[Cuộc gọi]" => Some("[Call]"),
        "[Liên kết]" => Some("[Link]"),
        "[Tin nhắn]" => Some("[Message]"),
        _ => None,
    }
}

/// Phân loại tab danh sách hội thoại: Khác = chỉ các hội thoại đã chuyển sang mục Khác (`archivedchat`).
/// Tắt thông báo (`muted`) vẫn nằm ở tab Ưu tiên (có icon chuông tắt), không bị đẩy sang Khác.
pub fn is_other_thread(t: &api::Thread) -> bool {
    t.archived
}

/// Chuẩn hoá chữ thường + bỏ dấu tiếng Việt cơ bản cho tìm kiếm tên hội thoại trên sidebar/modal.
fn fold_vi_search(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ'
            | 'ặ' | 'ẳ' | 'ẵ' => 'a',
            'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' => 'e',
            'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' => 'i',
            'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ'
            | 'ợ' | 'ở' | 'ỡ' => 'o',
            'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' => 'u',
            'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' => 'y',
            'đ' => 'd',
            other => other,
        })
        .collect()
}

/// Kiểm tra một hội thoại có khớp từ khoá tìm kiếm không:
/// - Khớp trực tiếp tên/tin cuối (có dấu hoặc không dấu tiếng Việt).
/// - Với hội thoại Cloud (`th.cloud`), luôn khớp thêm các bí danh quen thuộc
///   (`My Documents`, `My Document`, `Cloud của tôi`, `My Cloud`, `Truyền File`).
pub fn thread_matches_search_query(th: &api::Thread, q_lower: &str, include_last: bool) -> bool {
    if q_lower.is_empty() {
        return true;
    }
    if th.name.to_lowercase().contains(q_lower)
        || (include_last && th.last.to_lowercase().contains(q_lower))
    {
        return true;
    }
    let q_fold = fold_vi_search(q_lower);
    if fold_vi_search(&th.name).contains(&q_fold)
        || (include_last && fold_vi_search(&th.last).contains(&q_fold))
    {
        return true;
    }
    if th.cloud {
        const CLOUD_ALIASES: &[&str] = &[
            "my documents",
            "my document",
            "cloud cua toi",
            "my cloud",
            "truyen file",
        ];
        if CLOUD_ALIASES.iter().any(|a| a.contains(&q_fold)) {
            return true;
        }
    }
    false
}

/// Hội thoại có hoạt động thực sự để hiển thị trên danh sách Tin nhắn sidebar
/// (không đổ hàng trăm bạn bè / nhóm chưa từng nhắn tin hay dòng ma `last == ""`).
pub fn is_active_conversation(t: &api::Thread, active_id: Option<&str>) -> bool {
    t.pinned
        || t.unread > 0
        || t.cloud
        || !t.last.trim().is_empty()
        || active_id.is_some_and(|aid| aid == t.id)
}

/// Hội thoại 1-1 từ người chưa có trong danh bạ (gom vào mục "Tin nhắn từ người lạ").
pub fn is_stranger_thread(t: &api::Thread) -> bool {
    !t.is_friend && !t.group && !t.oa && !t.cloud && !t.pinned && !t.archived && !t.hidden
}

/// Mục hiển thị trên danh sách hội thoại sidebar (hội thoại lẻ hoặc nhóm Tin nhắn từ người lạ).
#[derive(Clone, PartialEq, Debug)]
pub enum SidebarEntry {
    Thread(api::Thread),
    StrangersGroup {
        count: usize,
        unread: i64,
        last_ts: i64,
    },
}

/// Dựng danh sách mục hiển thị cho tab `Ưu tiên`, `Khác` hoặc bộ lọc `Người lạ`, `Chưa đọc`, `Nhóm`, `Thẻ`.
pub fn build_sidebar_entries(
    visible_pool: &[api::Thread],
    tab_other: bool,
    stranger_mode: bool,
    only_unread: bool,
    only_groups: bool,
    active_label: Option<i64>,
) -> Vec<SidebarEntry> {
    let matches_filters = |t: &api::Thread| -> bool {
        (!only_unread || t.unread > 0)
            && (!only_groups || t.group)
            && active_label
                .map(|lid| t.label_ids.contains(&lid))
                .unwrap_or(true)
    };

    if stranger_mode {
        let mut s_rows: Vec<api::Thread> = visible_pool
            .iter()
            .filter(|t| is_stranger_thread(t) && matches_filters(t))
            .cloned()
            .collect();
        s_rows.sort_by(|a, b| b.last_ts.cmp(&a.last_ts));
        return s_rows.into_iter().map(SidebarEntry::Thread).collect();
    }

    if tab_other {
        return visible_pool
            .iter()
            .filter(|t| is_other_thread(t) && matches_filters(t))
            .cloned()
            .map(SidebarEntry::Thread)
            .collect();
    }

    // Khi lọc theo Nhóm hoặc Thẻ phân loại: quét cả hội thoại Ưu tiên lẫn Khác để không sót nhóm/thẻ.
    if only_groups || active_label.is_some() {
        return visible_pool
            .iter()
            .filter(|t| matches_filters(t))
            .cloned()
            .map(SidebarEntry::Thread)
            .collect();
    }

    if only_unread {
        return visible_pool
            .iter()
            .filter(|t| !is_other_thread(t) && matches_filters(t))
            .cloned()
            .map(SidebarEntry::Thread)
            .collect();
    }

    let mut stranger_rows: Vec<&api::Thread> = Vec::new();
    let mut entries: Vec<SidebarEntry> = Vec::new();
    for t in visible_pool.iter().filter(|t| !is_other_thread(t)) {
        if is_stranger_thread(t) {
            stranger_rows.push(t);
        } else {
            entries.push(SidebarEntry::Thread(t.clone()));
        }
    }

    if !stranger_rows.is_empty() {
        let count = stranger_rows.len();
        let stranger_last_ts = stranger_rows
            .iter()
            .map(|t| t.last_ts)
            .max()
            .unwrap_or(0);
        let stranger_unread: i64 = stranger_rows
            .iter()
            .filter(|t| !t.muted)
            .map(|t| t.unread.max(0))
            .sum();
        let insert_idx = entries
            .iter()
            .position(|e| match e {
                SidebarEntry::Thread(t) => !t.pinned && t.last_ts < stranger_last_ts,
                SidebarEntry::StrangersGroup { .. } => false,
            })
            .unwrap_or(entries.len());
        entries.insert(
            insert_idx,
            SidebarEntry::StrangersGroup {
                count,
                unread: stranger_unread,
                last_ts: stranger_last_ts,
            },
        );
    }

    entries
}

fn resolve_label_colors(label_ids: &[i64], map: &HashMap<i64, String>) -> Vec<String> {
    label_ids
        .iter()
        .filter_map(|lid| map.get(lid).cloned())
        .take(3)
        .collect()
}

fn parse_hex_color(raw: &str, fallback: Hsla) -> Hsla {
    let s = raw.trim().trim_start_matches('#');
    let parsed = if s.len() == 6 {
        u32::from_str_radix(s, 16).ok()
    } else if s.len() == 3 {
        let bytes: Vec<u8> = s.bytes().collect();
        let expanded = format!(
            "{0}{0}{1}{1}{2}{2}",
            bytes[0] as char, bytes[1] as char, bytes[2] as char
        );
        u32::from_str_radix(&expanded, 16).ok()
    } else {
        None
    };
    parsed.map(hex).unwrap_or(fallback)
}

fn short_sender_name(full: &str) -> String {
    let trimmed = full.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .split_whitespace()
        .last()
        .unwrap_or(trimmed)
        .to_string()
}

fn format_unread_pill(n: i64) -> String {
    if n > 99 {
        "99+".to_string()
    } else if n > 5 {
        "5+".to_string()
    } else {
        n.to_string()
    }
}

fn format_tab_unread(n: i64) -> String {
    if n > 99 {
        "99+".to_string()
    } else {
        n.to_string()
    }
}

fn push_recent_search(store: &mut AppStore, tid: String) {
    if tid.is_empty() {
        return;
    }
    store.recent_searches.retain(|x| x != &tid);
    store.recent_searches.insert(0, tid);
    store.recent_searches.truncate(10);
}

fn is_four_digit_pin(q: &str) -> bool {
    q.len() == 4 && q.chars().all(|c| c.is_ascii_digit())
}

// ---------------------------------------------------------------------------
// Thực thể GPUI `SidebarView`
// ---------------------------------------------------------------------------

/// Thực thể GPUI quản lý toàn bộ cột Sidebar (Tìm kiếm, Hội thoại ảo hoá 120Hz,
/// Danh bạ, Thông báo và Thùng rác / Tin ẩn).
pub struct SidebarView {
    store: Entity<AppStore>,
    search_input: Entity<InputState>,
    recalled_search_input: Entity<InputState>,
    ai_qa_input: Entity<InputState>,
    thread_scroll: UniformListScrollHandle,
    trash_scroll: ScrollHandle,
    trash_sub_tab: usize,
    recalled_filter_kind: usize,
    notif_filter: usize,
    search_seq: u64,
    search_loading: bool,
    last_search_sync: String,
    last_search_open: bool,
    last_filter_key: (bool, bool, bool, bool, Option<i64>),
    last_lang: Lang,
    _subscriptions: Vec<Subscription>,
}

impl SidebarView {
    pub fn new(store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let lang = store.read(cx).lang();
        let initial_search = store.read(cx).search.clone();
        let initial_search_open = store.read(cx).search_open;

        let search_ph = t(lang, "Tìm kiếm", "Search");
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(search_ph));
        if !initial_search.is_empty() {
            search_input.update(cx, |st, cx| st.set_value(initial_search.clone(), window, cx));
        }
        let rec_ph = t(
            lang,
            "Tìm hội thoại, nội dung thu hồi…",
            "Search chat or recalled text…",
        );
        let recalled_search_input = cx.new(|cx| InputState::new(window, cx).placeholder(rec_ph));
        let ai_qa_ph = t(lang, "Hỏi AI về bản tóm tắt…", "Ask AI about this summary…");
        let ai_qa_input = cx.new(|cx| InputState::new(window, cx).placeholder(ai_qa_ph));

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe(&store, |_this, _store, cx| {
            cx.notify();
        }));
        subscriptions.push(cx.subscribe(&store, |this, _store, ev: &AppEvent, cx| {
            if matches!(ev, AppEvent::ScrollSidebarTop) {
                this.thread_scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
        }));
        subscriptions.push(cx.subscribe_in(
            &search_input,
            window,
            Self::on_search_input_event,
        ));
        subscriptions.push(cx.subscribe_in(
            &recalled_search_input,
            window,
            |_this, _state, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change | InputEvent::PressEnter { .. }) {
                    cx.notify();
                }
            },
        ));

        Self {
            store,
            search_input,
            recalled_search_input,
            ai_qa_input,
            thread_scroll: UniformListScrollHandle::new(),
            trash_scroll: ScrollHandle::new(),
            trash_sub_tab: 0,
            recalled_filter_kind: 0,
            notif_filter: 0,
            search_seq: 0,
            search_loading: false,
            last_search_sync: initial_search,
            last_search_open: initial_search_open,
            last_filter_key: (false, false, false, false, None),
            last_lang: lang,
            _subscriptions: subscriptions,
        }
    }

    fn on_search_input_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Focus => {
                let need_contacts = self.store.update(cx, |s, cx| {
                    s.search_open = true;
                    cx.notify();
                    s.friends.is_empty()
                });
                if need_contacts {
                    social_actions::load_contacts_now(self.store.clone(), cx);
                }
            }
            InputEvent::Change => {
                let val = state.read(cx).value().to_string();
                self.last_search_sync = val.clone();
                let trimmed_empty = val.trim().is_empty();
                self.store.update(cx, |s, cx| {
                    s.search = val.clone();
                    if trimmed_empty {
                        s.pin_check_query.clear();
                        s.pin_matched_tids.clear();
                        s.pin_check_gen = s.pin_check_gen.wrapping_add(1);
                    } else {
                        s.search_open = true;
                        s.search_msg_filter = None;
                    }
                    s.global_msg_search_limit = 20;
                    cx.notify();
                });
                crate::app::social_actions::schedule_pin_search_verify(
                    self.store.clone(),
                    val.clone(),
                    cx,
                );
                if trimmed_empty {
                    self.search_seq = self.search_seq.wrapping_add(1);
                    self.search_loading = false;
                    self.store.update(cx, |s, cx| {
                        s.global_msg_search_hits.clear();
                        cx.notify();
                    });
                } else {
                    self.trigger_global_msg_search(val, cx);
                }
            }
            InputEvent::PressEnter { .. } => {
                // Nếu vừa gõ đúng mã PIN 4 chữ số trực tiếp trên thanh tìm kiếm → nhấn Enter mở ngay hội thoại ẩn.
                let q = state.read(cx).value().trim().to_string();
                if is_four_digit_pin(&q) {
                    let pre_matched = {
                        let s = self.store.read(cx);
                        if s.pin_check_query.trim() == q {
                            Some(
                                s.threads
                                    .iter()
                                    .find(|th| {
                                        th.hidden
                                            && th.pin_protected
                                            && !s.unlocked_hidden.contains(&th.id)
                                            && s.pin_matched_tids.contains(&th.id)
                                    })
                                    .map(|th| th.id.clone()),
                            )
                        } else {
                            None
                        }
                    };
                    match pre_matched {
                        Some(Some(tid)) => {
                            self.store.update(cx, |s, cx| {
                                s.unlocked_hidden.insert(tid.clone());
                                cx.notify();
                            });
                            self.close_search(_window, cx);
                            chat_actions::select_thread(self.store.clone(), tid, cx);
                        }
                        Some(None) => {}
                        None => {
                            // Người dùng nhấn Enter trước khi debounce nền kịp xong → xác thực trên spawn_blocking.
                            let (sess_gen, candidates): (u64, Vec<String>) = {
                                let s = self.store.read(cx);
                                (
                                    s.session_gen,
                                    s.threads
                                        .iter()
                                        .filter(|th| {
                                            th.hidden
                                                && th.pin_protected
                                                && !s.unlocked_hidden.contains(&th.id)
                                        })
                                        .map(|th| th.id.clone())
                                        .collect(),
                                )
                            };
                            if !candidates.is_empty() {
                                let store = self.store.clone();
                                cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                                    let q_bg = q.clone();
                                    let found = spawn_bg(async move {
                                        tokio::task::spawn_blocking(move || {
                                            candidates
                                                .into_iter()
                                                .find(|tid| api::verify_thread_pin(tid, &q_bg))
                                        })
                                        .await
                                        .ok()
                                        .flatten()
                                    })
                                    .await
                                    .ok()
                                    .flatten();
                                    if let Some(tid) = found {
                                        let accepted = store.update(cx, |s, cx| {
                                            if !s.logged_in
                                                || s.session_gen != sess_gen
                                                || s.search.trim() != q
                                            {
                                                return false;
                                            }
                                            s.unlocked_hidden.insert(tid.clone());
                                            s.search_open = false;
                                            s.search.clear();
                                            s.pin_check_query.clear();
                                            s.pin_matched_tids.clear();
                                            s.pin_check_gen = s.pin_check_gen.wrapping_add(1);
                                            s.search_scope = 0;
                                            s.search_msg_filter = None;
                                            s.global_msg_search_hits.clear();
                                            s.global_msg_search_limit = 20;
                                            cx.notify();
                                            true
                                        });
                                        if accepted {
                                            let _ = this.update(cx, |view, cx| {
                                                view.search_seq = view.search_seq.wrapping_add(1);
                                                view.search_loading = false;
                                                cx.notify();
                                            });
                                            cx.update(|cx| {
                                                chat_actions::select_thread(store, tid, cx);
                                            });
                                        }
                                    }
                                })
                                .detach();
                            }
                        }
                    }
                }
            }
            InputEvent::Blur => {}
        }
    }

    /// Chạy tìm kiếm tin nhắn toàn cục qua Tokio blocking pool (`spawn_bg`),
    /// tuyệt đối không chặn luồng UI 120Hz của GPUI.
    fn trigger_global_msg_search(&mut self, raw_query: String, cx: &mut Context<Self>) {
        let q = raw_query.trim().to_string();
        self.search_seq = self.search_seq.wrapping_add(1);
        let seq = self.search_seq;
        if q.is_empty() {
            self.search_loading = false;
            self.store.update(cx, |s, cx| {
                s.global_msg_search_hits.clear();
                cx.notify();
            });
            return;
        }

        self.search_loading = true;
        cx.notify();
        let store = self.store.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            // Debounce 160ms để không bắn dồn 8-10 truy vấn SQLite khi người dùng đang gõ cụm từ.
            cx.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            let still_current = this
                .update(cx, |view, _| view.search_seq == seq)
                .unwrap_or(false);
            if !still_current {
                return;
            }
            let q_bg = q.clone();
            let hits = spawn_bg(async move {
                tokio::task::spawn_blocking(move || api::search_messages_global(&q_bg, 80))
                    .await
                    .unwrap_or_default()
            })
            .await
            .unwrap_or_default();

            let still_fresh = this
                .update(cx, |view, cx| {
                    if view.search_seq != seq {
                        return false;
                    }
                    view.search_loading = false;
                    cx.notify();
                    true
                })
                .unwrap_or(false);

            if still_fresh {
                store.update(cx, |s, cx| {
                    s.global_msg_search_hits = hits;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Lọc nhanh toàn bộ tin nhắn cục bộ theo `"mentions"` (Nhắc bạn) hoặc `"reactions"` (Biểu cảm).
    fn trigger_global_msg_filter(&mut self, mode: Option<&'static str>, cx: &mut Context<Self>) {
        self.search_seq = self.search_seq.wrapping_add(1);
        let seq = self.search_seq;
        let (own_uid, own_name) = self.store.update(cx, |s, cx| {
            s.search_msg_filter = mode;
            s.global_msg_search_limit = 20;
            if mode.is_none() {
                s.global_msg_search_hits.clear();
            }
            cx.notify();
            let uid = if !s.me.uid.is_empty() {
                s.me.uid.clone()
            } else {
                s.my_uid.clone()
            };
            (uid, s.me.name.clone())
        });

        let Some(mode_str) = mode else {
            self.search_loading = false;
            cx.notify();
            return;
        };

        self.search_loading = true;
        cx.notify();
        let store = self.store.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let hits = spawn_bg(async move {
                tokio::task::spawn_blocking(move || {
                    api::filter_messages_global(mode_str, &own_uid, &own_name, 60)
                })
                .await
                .unwrap_or_default()
            })
            .await
            .unwrap_or_default();

            let still_fresh = this
                .update(cx, |view, cx| {
                    if view.search_seq != seq {
                        return false;
                    }
                    view.search_loading = false;
                    cx.notify();
                    true
                })
                .unwrap_or(false);

            if still_fresh {
                store.update(cx, |s, cx| {
                    s.global_msg_search_hits = hits;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_seq = self.search_seq.wrapping_add(1);
        self.search_loading = false;
        self.last_search_sync.clear();
        self.search_input.update(cx, |st, cx| {
            st.set_value("", window, cx);
        });
        self.store.update(cx, |s, cx| {
            s.search_open = false;
            s.search.clear();
            s.pin_check_query.clear();
            s.pin_matched_tids.clear();
            s.pin_check_gen = s.pin_check_gen.wrapping_add(1);
            s.search_scope = 0;
            s.search_msg_filter = None;
            s.global_msg_search_hits.clear();
            s.global_msg_search_limit = 20;
            cx.notify();
        });
    }

    fn clear_search_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_seq = self.search_seq.wrapping_add(1);
        self.search_loading = false;
        self.last_search_sync.clear();
        self.search_input.update(cx, |st, cx| {
            st.set_value("", window, cx);
        });
        self.store.update(cx, |s, cx| {
            s.search.clear();
            s.pin_check_query.clear();
            s.pin_matched_tids.clear();
            s.pin_check_gen = s.pin_check_gen.wrapping_add(1);
            s.global_msg_search_hits.clear();
            s.global_msg_search_limit = 20;
            cx.notify();
        });
    }

    // -----------------------------------------------------------------------
    // Rail Tab 0: Tin nhắn + Chế độ Tìm kiếm
    // -----------------------------------------------------------------------

    fn render_threads_pane(
        &mut self,
        pal: Palette,
        lang: Lang,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (
            q_raw,
            search_open,
            search_scope,
            only_unread,
            only_groups,
            active_label,
            stranger_mode,
            filter_open,
            tab_other,
            loading,
            has_hidden_unread,
            active_id,
            labels,
            all_threads,
        ) = {
            let s = self.store.read(cx);
            (
                s.search.clone(),
                s.search_open,
                s.search_scope,
                s.only_unread,
                s.only_groups,
                s.label_filter,
                s.stranger_filter,
                s.side_filter_open,
                s.side_tab == 1,
                s.loading_threads,
                s.has_hidden_unread(),
                s.active.clone(),
                s.conv_labels.clone(),
                s.threads.clone(),
            )
        };

        let q = q_raw.trim().to_lowercase();
        let in_search_mode = search_open || !q.is_empty();

        // Đặt lại cuộn lên đỉnh khi đổi tab / bộ lọc.
        let cur_filter_key = (tab_other, stranger_mode, only_unread, only_groups, active_label);
        if self.last_filter_key != cur_filter_key {
            self.last_filter_key = cur_filter_key;
            self.thread_scroll.scroll_to_item(0, ScrollStrategy::Top);
        }

        let label_color_map: HashMap<i64, String> = labels
            .iter()
            .map(|lb| (lb.id, lb.color.clone()))
            .collect();

        // Chuẩn Zalo gốc: hội thoại đã ẩn KHÔNG BAO GIỜ hiện trong danh sách sidebar,
        // chỉ hiện hội thoại có hoạt động thực sự (ghim / chưa đọc / Cloud / có tin cuối / đang mở).
        let visible_pool: Vec<api::Thread> = all_threads
            .iter()
            .filter(|th| !th.hidden && is_active_conversation(th, active_id.as_deref()))
            .cloned()
            .collect();

        let unread_prior: i64 = visible_pool
            .iter()
            .filter(|th| !th.muted && !is_other_thread(th))
            .map(|th| th.unread.max(0))
            .sum();
        let unread_other: i64 = visible_pool
            .iter()
            .filter(|th| !th.muted && is_other_thread(th))
            .map(|th| th.unread.max(0))
            .sum();

        // --- Thanh tìm kiếm trên cùng (emil-design-eng: 1 khối liền mạch, chỉ quầng sáng nhẹ ở icon kính lúp khi có tin ẩn mới) ---
        let search_icon_el: AnyElement = if has_hidden_unread {
            div()
                .size(px(22.0))
                .rounded_full()
                .bg(hexa(0xf59e0b, if pal.is_dark { 0.16 } else { 0.14 }))
                .shadow(vec![BoxShadow {
                    color: hexa(0xf59e0b, if pal.is_dark { 0.52 } else { 0.38 }),
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(8.0),
                    spread_radius: px(0.0),
                    inset: false,
                }])
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(icon(IconKind::Search, 13.5, pal.amber))
                .into_any_element()
        } else {
            div()
                .size(px(20.0))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(icon(IconKind::Search, 14.0, pal.faint))
                .into_any_element()
        };

        let mut search_box = div()
            .id("sidebar-search-box")
            .flex_1()
            .min_w_0()
            .h(px(32.0))
            .px(px(8.0))
            .rounded(px(7.0))
            .bg(pal.surface2)
            .border_1()
            .border_color(if in_search_mode {
                pal.accent
            } else {
                pal.border
            })
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    let fh = this.search_input.focus_handle(cx);
                    window.focus(&fh, cx);
                }),
            )
            .child(search_icon_el)
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.search_input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .bg(gpui::transparent_black())
                        .px(px(0.0))
                        .small(),
                ),
            );

        if !q_raw.is_empty() {
            search_box = search_box.child(
                div()
                    .id("sidebar-search-clear")
                    .size(px(20.0))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .tooltip(move |window, cx| {
                        Tooltip::new(t(lang, "Xoá từ khoá", "Clear search")).build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.clear_search_query(window, cx);
                    }))
                    .child(icon(IconKind::Close, 12.0, pal.muted)),
            );
        }

        let mut top_row = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(search_box);

        if in_search_mode {
            top_row = top_row.child(
                div()
                    .id("sidebar-search-close")
                    .px(px(9.0))
                    .h(px(32.0))
                    .rounded(px(8.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.text2)
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3).text_color(pal.text))
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_search(window, cx);
                    }))
                    .child(t(lang, "Đóng", "Close")),
            );
        } else {
            let st_add = self.store.clone();
            let add_friend_btn = div()
                .id("sidebar-add-friend")
                .size(px(32.0))
                .rounded(px(8.0))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .cursor_pointer()
                .hover(move |s| s.bg(pal.surface3))
                .tooltip(move |window, cx| {
                    Tooltip::new(t(lang, "Thêm bạn", "Add friend")).build(window, cx)
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    st_add.update(cx, |s, cx| {
                        s.rail_tab = 1;
                        s.contacts_tab = 3;
                        cx.notify();
                    });
                })
                .child(icon(IconKind::UserPlus, 16.0, pal.text2));

            let st_grp = self.store.clone();
            let create_group_btn = div()
                .id("sidebar-create-group")
                .size(px(32.0))
                .rounded(px(8.0))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .cursor_pointer()
                .hover(move |s| s.bg(pal.surface3))
                .tooltip(move |window, cx| {
                    Tooltip::new(t(lang, "Tạo nhóm chat", "Create group")).build(window, cx)
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let need_contacts = st_grp.read(cx).friends.is_empty();
                    if need_contacts {
                        social_actions::load_contacts_now(st_grp.clone(), cx);
                    }
                    st_grp.update(cx, |s, cx| {
                        s.create_group_open = true;
                        cx.notify();
                    });
                })
                .child(icon(IconKind::Users, 16.0, pal.text2));

            top_row = top_row.child(add_friend_btn).child(create_group_btn);
        }

        // --- Header tabs (Search scope hoặc Ưu tiên / Khác + Phân loại) ---
        let mut head = div()
            .w_full()
            .flex_shrink_0()
            .px(px(11.0))
            .pt(px(10.0))
            .pb(px(6.0))
            .border_b_1()
            .border_color(pal.line_soft)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(top_row);

        if in_search_mode {
            if !q.is_empty() {
                let mut scope_bar = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(4.0));
                for (sc_idx, sc_lbl) in [
                    (0usize, t(lang, "Tất cả", "All")),
                    (1, t(lang, "Liên hệ", "Contacts")),
                    (2, t(lang, "Nhóm", "Groups")),
                    (3, t(lang, "Tin nhắn", "Messages")),
                ] {
                    let active = search_scope == sc_idx;
                    let st = self.store.clone();
                    scope_bar = scope_bar.child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "search-scope-{sc_idx}"
                            ))))
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded_full()
                            .bg(if active {
                                pal.accent_soft
                            } else {
                                gpui::transparent_black()
                            })
                            .border_1()
                            .border_color(if active {
                                hexa(0x0b7cff, 0.26)
                            } else {
                                gpui::transparent_black()
                            })
                            .text_size(px(12.0))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active {
                                if pal.is_dark { hex(0xf3f8ff) } else { pal.accent_fg }
                            } else {
                                pal.muted
                            })
                            .cursor_pointer()
                            .hover(move |s| {
                                if active {
                                    s
                                } else {
                                    s.bg(pal.surface2).text_color(pal.text)
                                }
                            })
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                st.update(cx, |s, cx| {
                                    s.search_scope = sc_idx;
                                    cx.notify();
                                });
                            })
                            .child(sc_lbl),
                    );
                }
                head = head.child(scope_bar);
            }
        } else {
            let prior_active = !tab_other && !stranger_mode;
            let other_active = tab_other && !stranger_mode;
            let st_p = self.store.clone();
            let mut tab_prior = div()
                .id("side-tab-prior")
                .h(px(28.0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .px(px(11.0))
                .rounded_full()
                .bg(if prior_active {
                    pal.accent_soft
                } else {
                    gpui::transparent_black()
                })
                .border_1()
                .border_color(if prior_active {
                    hexa(0x0b7cff, 0.26)
                } else {
                    gpui::transparent_black()
                })
                .text_size(px(12.5))
                .font_weight(if prior_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if prior_active {
                    if pal.is_dark { hex(0xf3f8ff) } else { pal.accent_fg }
                } else {
                    pal.muted
                })
                .cursor_pointer()
                .hover(move |s| {
                    if prior_active {
                        s
                    } else {
                        s.bg(pal.surface2).text_color(pal.text)
                    }
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    st_p.update(cx, |s, cx| {
                        s.side_tab = 0;
                        s.stranger_filter = false;
                        cx.notify();
                    });
                })
                .child(t(lang, "Ưu tiên", "Focused"));
            if unread_prior > 0 {
                tab_prior = tab_prior.child(count_badge(
                    format_tab_unread(unread_prior),
                    pal.badge,
                    hex(0xffffff),
                    true,
                ));
            }

            let st_o = self.store.clone();
            let mut tab_other_btn = div()
                .id("side-tab-other")
                .h(px(28.0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .px(px(11.0))
                .rounded_full()
                .bg(if other_active {
                    pal.accent_soft
                } else {
                    gpui::transparent_black()
                })
                .border_1()
                .border_color(if other_active {
                    hexa(0x0b7cff, 0.26)
                } else {
                    gpui::transparent_black()
                })
                .text_size(px(12.5))
                .font_weight(if other_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if other_active {
                    if pal.is_dark { hex(0xf3f8ff) } else { pal.accent_fg }
                } else {
                    pal.muted
                })
                .cursor_pointer()
                .hover(move |s| {
                    if other_active {
                        s
                    } else {
                        s.bg(pal.surface2).text_color(pal.text)
                    }
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    st_o.update(cx, |s, cx| {
                        s.side_tab = 1;
                        s.stranger_filter = false;
                        cx.notify();
                    });
                })
                .child(t(lang, "Khác", "Other"));
            if unread_other > 0 {
                tab_other_btn = tab_other_btn.child(count_badge(
                    format_tab_unread(unread_other),
                    pal.badge,
                    hex(0xffffff),
                    true,
                ));
            }

            let filter_lit = filter_open || only_unread || only_groups || active_label.is_some();
            let st_f = self.store.clone();
            let filter_btn = div()
                .id("side-filter-toggle")
                .h(px(28.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(9.0))
                .rounded_full()
                .tooltip(move |window, cx| {
                    Tooltip::new(t(lang, "Phân loại & lọc hội thoại", "Filter & labels"))
                        .build(window, cx)
                })
                .bg(if filter_lit {
                    pal.accent_soft
                } else {
                    gpui::transparent_black()
                })
                .border_1()
                .border_color(if filter_lit {
                    hexa(0x0b7cff, 0.26)
                } else {
                    gpui::transparent_black()
                })
                .text_size(px(12.0))
                .font_weight(if filter_lit {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if filter_lit { pal.accent_fg } else { pal.muted })
                .cursor_pointer()
                .hover(move |s| s.bg(pal.surface2).text_color(pal.text))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    st_f.update(cx, |s, cx| {
                        s.side_filter_open = !s.side_filter_open;
                        cx.notify();
                    });
                })
                .child(icon(
                    IconKind::Filter,
                    13.0,
                    if filter_lit { pal.accent_fg } else { pal.muted },
                ))
                .child(t(lang, "Phân loại", "Filter"));

            let mut tabs_row = div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(tab_prior)
                .child(tab_other_btn);

            if stranger_mode {
                let st_back = self.store.clone();
                tabs_row = tabs_row.child(
                    div()
                        .id("side-stranger-pill")
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded_full()
                        .bg(hexa(0xf59e0b, 0.16))
                        .border_1()
                        .border_color(hexa(0xf59e0b, 0.36))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.amber)
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            st_back.update(cx, |s, cx| {
                                s.stranger_filter = false;
                                cx.notify();
                            });
                        })
                        .child(t(lang, "Người lạ", "Strangers"))
                        .child("×"),
                );
            }

            tabs_row = tabs_row.child(div().flex_1()).child(filter_btn);
            head = head.child(tabs_row);

            // Thanh chip lọc (Tất cả + Chưa đọc + Nhóm + Thẻ phân loại + Quản lý thẻ)
            if filter_open || only_unread || only_groups || active_label.is_some() {
                let st_all = self.store.clone();
                let all_on = !only_unread && !only_groups && active_label.is_none();
                let mut filter_chips = div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(5.0))
                    .pt(px(2.0))
                    .child(filter_chip_el(
                        "filter-chip-all",
                        t(lang, "Tất cả", "All"),
                        None,
                        all_on,
                        pal,
                        move |_, cx| {
                            st_all.update(cx, |s, cx| {
                                s.only_unread = false;
                                s.only_groups = false;
                                s.label_filter = None;
                                cx.notify();
                            });
                        },
                    ));

                let st_unr = self.store.clone();
                filter_chips = filter_chips.child(filter_chip_el(
                    "filter-chip-unread",
                    t(lang, "Chưa đọc", "Unread"),
                    None,
                    only_unread,
                    pal,
                    move |_, cx| {
                        st_unr.update(cx, |s, cx| {
                            s.only_unread = !s.only_unread;
                            cx.notify();
                        });
                    },
                ));

                let st_grp_f = self.store.clone();
                filter_chips = filter_chips.child(filter_chip_el(
                    "filter-chip-groups",
                    t(lang, "Nhóm", "Groups"),
                    None,
                    only_groups,
                    pal,
                    move |_, cx| {
                        st_grp_f.update(cx, |s, cx| {
                            s.only_groups = !s.only_groups;
                            cx.notify();
                        });
                    },
                ));

                for lb in &labels {
                    let lid = lb.id;
                    let lb_on = active_label == Some(lid);
                    let dot_color = parse_hex_color(&lb.color, pal.accent);
                    let st_lb = self.store.clone();
                    filter_chips = filter_chips.child(filter_chip_el(
                        ElementId::Name(SharedString::from(format!("filter-chip-lb-{lid}"))),
                        lb.text.clone(),
                        Some(dot_color),
                        lb_on,
                        pal,
                        move |_, cx| {
                            st_lb.update(cx, |s, cx| {
                                s.label_filter = if s.label_filter == Some(lid) {
                                    None
                                } else {
                                    Some(lid)
                                };
                                cx.notify();
                            });
                        },
                    ));
                }

                // Nút Quản lý phân loại (Tạo / Đổi tên / Đổi màu / Xoá thẻ theo API gốc Zalo)
                let st_mgr = self.store.clone();
                filter_chips = filter_chips.child(
                    div()
                        .id("filter-chip-manage-labels")
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(8.0))
                        .py(px(3.5))
                        .rounded_full()
                        .bg(pal.surface2)
                        .border_1()
                        .border_color(pal.border)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.accent_fg)
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.accent_soft).border_color(pal.accent))
                        .tooltip(move |window, cx| {
                            Tooltip::new(t(
                                lang,
                                "Quản lý thẻ phân loại (Thêm / Sửa / Xoá)",
                                "Manage labels (Create / Rename / Delete)",
                            ))
                            .build(window, cx)
                        })
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            st_mgr.update(cx, |s, cx| {
                                s.label_manager_open = true;
                                cx.notify();
                            });
                        })
                        .child(icon(IconKind::Edit, 11.0, pal.accent_fg))
                        .child(t(lang, "Quản lý", "Manage")),
                );
                head = head.child(filter_chips);
            }
        }

        // --- Thân danh sách: Search Mode HOẶC danh sách hội thoại ảo hoá ---
        let body: AnyElement = if in_search_mode {
            self.render_search_results(q, search_scope, &all_threads, &label_color_map, pal, lang, cx)
        } else {
            let entries = build_sidebar_entries(
                &visible_pool,
                tab_other,
                stranger_mode,
                only_unread,
                only_groups,
                active_label,
            );

            let mut list_col = div().flex_1().min_h_0().w_full().flex().flex_col();

            // Header quay lại khi đang ở bên trong "Tin nhắn từ người lạ"
            if stranger_mode {
                let st_back = self.store.clone();
                let stranger_count = entries.len();
                list_col = list_col.child(
                    div()
                        .id("stranger-back-header")
                        .w_full()
                        .px(px(12.0))
                        .py(px(8.0))
                        .bg(pal.surface)
                        .border_b_1()
                        .border_color(pal.border)
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.surface2))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            st_back.update(cx, |s, cx| {
                                s.stranger_filter = false;
                                cx.notify();
                            });
                        })
                        .child(icon(IconKind::ChevronLeft, 16.0, pal.accent_fg))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text)
                                .child(format!(
                                    "{} ({stranger_count})",
                                    t(lang, "Tin nhắn từ người lạ", "Stranger messages")
                                )),
                        ),
                );
            }

            if entries.is_empty() {
                let empty_el = if loading && visible_pool.is_empty() {
                    render_skeleton_rows(7, pal)
                } else {
                    render_threads_empty_state(
                        stranger_mode,
                        tab_other,
                        visible_pool.is_empty(),
                        pal,
                        lang,
                    )
                };
                list_col = list_col.child(empty_el);
            } else {
                let item_count = entries.len();
                let entries_rc = Rc::new(entries);
                let labels_rc = Rc::new(label_color_map);
                let store_for_list = self.store.clone();
                let active_for_list = active_id.clone();

                let vlist = uniform_list(
                    "sidebar-threads-uniform-list",
                    item_count,
                    move |range, _window, cx| {
                        let mut out = Vec::with_capacity(range.len());
                        for idx in range {
                            let Some(entry) = entries_rc.get(idx) else {
                                continue;
                            };
                            match entry {
                                SidebarEntry::Thread(th) => {
                                    let is_active =
                                        active_for_list.as_deref() == Some(th.id.as_str());
                                    let t_labels =
                                        resolve_label_colors(&th.label_ids, &labels_rc);
                                    out.push(render_thread_row(
                                        &store_for_list,
                                        th,
                                        is_active,
                                        &t_labels,
                                        "th",
                                        false,
                                        pal,
                                        lang,
                                        cx,
                                    ));
                                }
                                SidebarEntry::StrangersGroup {
                                    count,
                                    unread,
                                    last_ts,
                                } => {
                                    out.push(render_strangers_group_row(
                                        &store_for_list,
                                        *count,
                                        *unread,
                                        *last_ts,
                                        pal,
                                        lang,
                                    ));
                                }
                            }
                        }
                        out
                    },
                )
                .track_scroll(&self.thread_scroll)
                .flex_1()
                .w_full()
                .h_full();

                list_col = list_col.child(vlist);
            }

            list_col.into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(head)
            .child(body)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_search_results(
        &mut self,
        q: String,
        scope: usize,
        all: &[api::Thread],
        label_color_map: &HashMap<i64, String>,
        pal: Palette,
        lang: Lang,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (
            friends,
            active_msg_filter,
            recent_ids,
            unlocked_hidden,
            active_id,
            global_hits,
            global_limit,
            pin_query_matches,
            pin_matched_tids,
        ) = {
            let s = self.store.read(cx);
            let pq_ok = is_four_digit_pin(&q) && s.pin_check_query.trim() == q;
            (
                s.friends.clone(),
                s.search_msg_filter,
                s.recent_searches.clone(),
                s.unlocked_hidden.clone(),
                s.active.clone(),
                s.global_msg_search_hits.clone(),
                s.global_msg_search_limit.max(20),
                pq_ok,
                if pq_ok {
                    s.pin_matched_tids.clone()
                } else {
                    HashSet::new()
                },
            )
        };

        let is_unlocked = |tid: &str| unlocked_hidden.contains(tid);
        let hidden_uids: HashSet<String> = all
            .iter()
            .filter(|th| th.hidden && !is_unlocked(&th.id))
            .map(|th| th.id.clone())
            .collect();

        let mut scroll = div()
            .id("sidebar-search-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .pb(px(14.0));

        // --- Trường hợp 1: Chưa nhập từ khoá -> Lọc nhanh (Nhắc bạn / Biểu cảm) & Tìm gần đây ---
        if q.is_empty() {
            let mentions_on = active_msg_filter == Some("mentions");
            let reacts_on = active_msg_filter == Some("reactions");

            let filter_section = div()
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .border_b_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(section_title(t(lang, "Lọc tin nhắn", "Filter messages"), pal))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("search-quick-mentions")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded_full()
                                .bg(if mentions_on {
                                    pal.accent_soft
                                } else {
                                    pal.surface2
                                })
                                .border_1()
                                .border_color(if mentions_on {
                                    pal.accent
                                } else {
                                    pal.border
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if mentions_on {
                                    pal.accent_fg
                                } else {
                                    pal.text2
                                })
                                .cursor_pointer()
                                .hover(move |s| s.bg(pal.surface3))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    let cur = this.store.read(cx).search_msg_filter;
                                    let next = if cur == Some("mentions") {
                                        None
                                    } else {
                                        Some("mentions")
                                    };
                                    this.trigger_global_msg_filter(next, cx);
                                }))
                                .child(t(lang, "Nhắc bạn", "Mentions")),
                        )
                        .child(
                            div()
                                .id("search-quick-reactions")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded_full()
                                .bg(if reacts_on {
                                    pal.accent_soft
                                } else {
                                    pal.surface2
                                })
                                .border_1()
                                .border_color(if reacts_on {
                                    pal.accent
                                } else {
                                    pal.border
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if reacts_on {
                                    pal.accent_fg
                                } else {
                                    pal.text2
                                })
                                .cursor_pointer()
                                .hover(move |s| s.bg(pal.surface3))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    let cur = this.store.read(cx).search_msg_filter;
                                    let next = if cur == Some("reactions") {
                                        None
                                    } else {
                                        Some("reactions")
                                    };
                                    this.trigger_global_msg_filter(next, cx);
                                }))
                                .child(t(lang, "Biểu cảm", "Reactions")),
                        ),
                );

            if let Some(mode) = active_msg_filter {
                scroll = scroll.child(filter_section);
                let visible_filtered: Vec<&(String, api::Message)> = global_hits
                    .iter()
                    .filter(|(tid, _)| is_unlocked(tid) || !hidden_uids.contains(tid))
                    .collect();
                let title_lbl = if mode == "mentions" {
                    format!(
                        "{} ({})",
                        t(lang, "Tin nhắn nhắc bạn", "Messages mentioning you"),
                        visible_filtered.len()
                    )
                } else {
                    format!(
                        "{} ({})",
                        t(lang, "Tin nhắn có biểu cảm", "Messages with reactions"),
                        visible_filtered.len()
                    )
                };
                scroll = scroll.child(div().px(px(12.0)).pt(px(10.0)).pb(px(4.0)).child(section_title(title_lbl, pal)));

                if self.search_loading && visible_filtered.is_empty() {
                    scroll = scroll.child(render_skeleton_rows(4, pal));
                } else if visible_filtered.is_empty() {
                    scroll = scroll.child(centered_note(
                        t(
                            lang,
                            "Chưa có tin nhắn phù hợp trong bộ nhớ cục bộ",
                            "No matching messages in local cache",
                        ),
                        pal,
                    ));
                } else {
                    let shown_n = global_limit.min(visible_filtered.len());
                    for (i, (tid, msg)) in visible_filtered.iter().take(shown_n).enumerate() {
                        scroll = scroll.child(self.render_msg_search_hit_row(
                            i,
                            tid,
                            msg,
                            all,
                            true,
                            pal,
                            lang,
                            cx,
                        ));
                    }
                    if shown_n < visible_filtered.len() {
                        let remain = visible_filtered.len() - shown_n;
                        scroll = scroll.child(self.render_load_more_hits_btn(
                            shown_n,
                            visible_filtered.len(),
                            remain,
                            pal,
                            lang,
                        ));
                    }
                }
                return scroll.into_any_element();
            }

            // Tìm gần đây (ẩn hoàn toàn hội thoại ẩn chưa mở khoá).
            let mut recents: Vec<&api::Thread> = Vec::new();
            for rid in &recent_ids {
                if let Some(th) = all.iter().find(|x| &x.id == rid && !x.hidden) {
                    recents.push(th);
                }
            }
            for th in all.iter().filter(|x| !x.hidden) {
                if recents.len() >= 10 {
                    break;
                }
                if !recents.iter().any(|r| r.id == th.id) {
                    recents.push(th);
                }
            }

            scroll = scroll.child(
                div()
                    .px(px(12.0))
                    .pt(px(10.0))
                    .pb(px(4.0))
                    .child(section_title(t(lang, "Tìm gần đây", "Recent"), pal)),
            );

            if recents.is_empty() {
                scroll = scroll.child(centered_note(
                    t(
                        lang,
                        "Nhập tên, SĐT hoặc nội dung tin nhắn để tìm",
                        "Enter a name, phone number, or message text to search",
                    ),
                    pal,
                ));
            } else {
                for th in recents {
                    let tid = th.id.clone();
                    let mcount = th.member;
                    let av = render_avatar(
                        &self.store,
                        &th.avatar,
                        &th.name,
                        34.0,
                        false,
                        pal,
                        cx,
                    );
                    let mut av_box = div().relative().flex_shrink_0().child(av);
                    if th.group && mcount > 0 {
                        av_box = av_box.child(
                            div()
                                .absolute()
                                .bottom(px(-2.0))
                                .right(px(-3.0))
                                .px(px(4.0))
                                .py(px(1.0))
                                .rounded_full()
                                .bg(pal.surface3)
                                .border_1()
                                .border_color(pal.bg2)
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.text2)
                                .child(mcount.to_string()),
                        );
                    }

                    scroll = scroll.child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "sr-recent-{}",
                                th.id
                            ))))
                            .w_full()
                            .px(px(12.0))
                            .py(px(7.0))
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface2))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                let tid_sel = tid.clone();
                                this.store.update(cx, |s, _| {
                                    push_recent_search(s, tid_sel.clone());
                                });
                                this.close_search(window, cx);
                                chat_actions::select_thread(this.store.clone(), tid_sel, cx);
                            }))
                            .child(av_box)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.text)
                                    .truncate()
                                    .child(th.name.clone()),
                            ),
                    );
                }
            }

            scroll = scroll.child(filter_section);
            return scroll.into_any_element();
        }

        // --- Trường hợp 2: Có từ khoá tìm kiếm ---
        // QUY TẮC RIÊNG TƯ ZALO:
        // - Hội thoại ẩn KHÔNG BAO GIỜ hiện trong tìm kiếm hội thoại / bạn bè / tin nhắn
        //   trừ khi đã nằm trong `store.unlocked_hidden`.
        // - Gõ đúng mã PIN 4 chữ số → kết quả Argon2id chạy nền (`schedule_pin_search_verify`)
        //   được đọc tức thì ở 120Hz qua `s.pin_check_query` & `s.pin_matched_tids` → hiện mục riêng `Hội thoại ẩn (N)`.
        let pin_unlock_matches: Vec<&api::Thread> = if pin_query_matches {
            all.iter()
                .filter(|th| {
                    th.hidden
                        && th.pin_protected
                        && !is_unlocked(&th.id)
                        && pin_matched_tids.contains(&th.id)
                })
                .collect()
        } else {
            Vec::new()
        };

        let matched_threads: Vec<&api::Thread> = if scope != 3 {
            all.iter()
                .filter(|th| thread_matches_search_query(th, &q, true))
                .filter(|th| match scope {
                    1 => !th.group,
                    2 => th.group,
                    _ => true,
                })
                .filter(|th| !th.hidden || is_unlocked(&th.id))
                .collect()
        } else {
            Vec::new()
        };

        let matched_friends: Vec<&api::FriendItem> = if scope == 0 || scope == 1 {
            friends
                .iter()
                .filter(|f| {
                    (f.name.to_lowercase().contains(&q)
                        || f.zalo_name.to_lowercase().contains(&q)
                        || f.uid.contains(&q))
                        && !matched_threads.iter().any(|th| th.id == f.uid)
                        && !hidden_uids.contains(&f.uid)
                })
                .take(10)
                .collect()
        } else {
            Vec::new()
        };

        let matched_msgs: Vec<&(String, api::Message)> = if scope == 0 || scope == 3 {
            global_hits
                .iter()
                .filter(|(tid, _)| is_unlocked(tid) || !hidden_uids.contains(tid))
                .collect()
        } else {
            Vec::new()
        };

        let msg_total = matched_msgs.len();
        let msg_shown = global_limit.min(msg_total);
        let has_more_msgs = msg_shown < msg_total;

        let nothing = matched_threads.is_empty()
            && matched_friends.is_empty()
            && matched_msgs.is_empty()
            && pin_unlock_matches.is_empty()
            && !self.search_loading;

        // 1) Mục ưu tiên nếu vừa nhập đúng PIN 4 số: Hội thoại ẩn (N)
        if !pin_unlock_matches.is_empty() {
            scroll = scroll.child(
                div()
                    .flex_shrink_0()
                    .px(px(12.0))
                    .pt(px(10.0))
                    .pb(px(4.0))
                    .child(section_title(
                        format!(
                            "{} ({})",
                            t(lang, "Hội thoại ẩn", "Hidden conversations"),
                            pin_unlock_matches.len()
                        ),
                        pal,
                    )),
            );

            for th in pin_unlock_matches {
                let tid = th.id.clone();
                let av = render_avatar(
                    &self.store,
                    &th.avatar,
                    &th.name,
                    40.0,
                    false,
                    pal,
                    cx,
                );
                scroll = scroll.child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "sr-pin-{}",
                            th.id
                        ))))
                        .w_full()
                        .flex_shrink_0()
                        .px(px(12.0))
                        .py(px(9.0))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .bg(hexa(0xf59e0b, if pal.is_dark { 0.08 } else { 0.07 }))
                        .border_b_1()
                        .border_color(pal.border)
                        .cursor_pointer()
                        .hover(move |s| {
                            s.bg(hexa(0xf59e0b, if pal.is_dark { 0.16 } else { 0.14 }))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            let tid_unlock = tid.clone();
                            this.store.update(cx, |s, cx| {
                                s.unlocked_hidden.insert(tid_unlock.clone());
                                cx.notify();
                            });
                            this.close_search(window, cx);
                            chat_actions::select_thread(this.store.clone(), tid_unlock, cx);
                        }))
                        .child(av)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(pal.text)
                                                .truncate()
                                                .child(th.name.clone()),
                                        )
                                        .child(pill_badge(
                                            t(lang, "Đã ẩn", "Hidden"),
                                            hexa(0xf59e0b, 0.22),
                                            pal.amber,
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(pal.muted)
                                        .truncate()
                                        .child(t(
                                            lang,
                                            "Đang xem — rời hội thoại là phải nhập mã lại",
                                            "Unlocked temporarily — PIN required again after leaving",
                                        )),
                                ),
                        ),
                );
            }
        }

        if nothing {
            let msg = if lang.is_en() {
                format!("No results found for \"{q}\"")
            } else {
                format!("Không tìm thấy kết quả cho \"{q}\"")
            };
            scroll = scroll.child(centered_note(msg, pal));
            return scroll.into_any_element();
        }

        // 2) Hội thoại khớp
        if !matched_threads.is_empty() {
            scroll = scroll.child(
                div()
                    .flex_shrink_0()
                    .px(px(12.0))
                    .pt(px(10.0))
                    .pb(px(4.0))
                    .child(section_title(
                        format!(
                            "{} ({})",
                            t(lang, "Hội thoại", "Conversations"),
                            matched_threads.len()
                        ),
                        pal,
                    )),
            );
            for th in matched_threads.iter().take(30) {
                let is_active = active_id.as_deref() == Some(th.id.as_str());
                let t_labels = resolve_label_colors(&th.label_ids, label_color_map);
                let row = render_thread_row(
                    &self.store,
                    th,
                    is_active,
                    &t_labels,
                    "sr-th",
                    true,
                    pal,
                    lang,
                    cx,
                );
                scroll = scroll.child(row);
            }
        }

        // 3) Bạn bè khớp
        if !matched_friends.is_empty() {
            scroll = scroll.child(
                div()
                    .flex_shrink_0()
                    .px(px(12.0))
                    .pt(px(10.0))
                    .pb(px(4.0))
                    .child(section_title(
                        format!(
                            "{} ({})",
                            t(lang, "Bạn bè", "Friends"),
                            matched_friends.len()
                        ),
                        pal,
                    )),
            );
            for f in matched_friends {
                let uid = f.uid.clone();
                let av = render_avatar(
                    &self.store,
                    &f.avatar,
                    &f.name,
                    38.0,
                    f.online,
                    pal,
                    cx,
                );
                let sub = if f.status.trim().is_empty() {
                    t(lang, "Bạn bè", "Friend").to_string()
                } else {
                    f.status.clone()
                };
                scroll = scroll.child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "sr-friend-{}",
                            f.uid
                        ))))
                        .w_full()
                        .flex_shrink_0()
                        .px(px(12.0))
                        .py(px(8.0))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.surface2))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            let uid_open = uid.clone();
                            this.store.update(cx, |s, _| {
                                push_recent_search(s, uid_open.clone());
                            });
                            this.close_search(window, cx);
                            social_actions::open_direct_chat(this.store.clone(), uid_open, cx);
                        }))
                        .child(av)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pal.text)
                                        .truncate()
                                        .child(f.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(pal.muted)
                                        .truncate()
                                        .child(sub),
                                ),
                        ),
                );
            }
        }

        // 4) Tin nhắn toàn cục khớp (tải nền + phân lô 20)
        if scope == 0 || scope == 3 {
            if self.search_loading && matched_msgs.is_empty() {
                scroll = scroll.child(
                    div()
                        .flex_shrink_0()
                        .px(px(12.0))
                        .pt(px(10.0))
                        .pb(px(4.0))
                        .child(section_title(
                            t(lang, "Đang tìm tin nhắn…", "Searching messages…"),
                            pal,
                        )),
                );
            } else if !matched_msgs.is_empty() {
                scroll = scroll.child(
                    div()
                        .flex_shrink_0()
                        .px(px(12.0))
                        .pt(px(10.0))
                        .pb(px(4.0))
                        .child(section_title(
                            format!("{} ({msg_total})", t(lang, "Tin nhắn", "Messages")),
                            pal,
                        )),
                );
                for (i, (tid, msg)) in matched_msgs.iter().take(msg_shown).enumerate() {
                    scroll = scroll.child(self.render_msg_search_hit_row(
                        i,
                        tid,
                        msg,
                        all,
                        false,
                        pal,
                        lang,
                        cx,
                    ));
                }
                if has_more_msgs {
                    let remain = msg_total - msg_shown;
                    scroll = scroll.child(self.render_load_more_hits_btn(
                        msg_shown,
                        msg_total,
                        remain,
                        pal,
                        lang,
                    ));
                }
            }
        }

        scroll.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_msg_search_hit_row(
        &self,
        idx: usize,
        tid: &str,
        msg: &api::Message,
        all: &[api::Thread],
        include_reacts: bool,
        pal: Palette,
        lang: Lang,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tinfo = all.iter().find(|x| x.id == tid);
        let tname = tinfo
            .map(|x| x.name.clone())
            .unwrap_or_else(|| tid.to_string());
        let tavatar = tinfo.map(|x| x.avatar.clone()).unwrap_or_default();
        let ttime = fmt_rel_time(msg.ts, lang);

        let react_prefix = if include_reacts {
            msg.reactions
                .iter()
                .take(3)
                .map(|r| r.emoji.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            String::new()
        };
        let body_text = if msg.text.trim().is_empty() {
            t(lang, "[Nội dung]", "[Content]").to_string()
        } else {
            msg.text.clone()
        };
        let snippet = if !react_prefix.is_empty() {
            format!("{react_prefix} · {body_text}")
        } else {
            body_text
        };

        let av = render_avatar(&self.store, &tavatar, &tname, 38.0, false, pal, cx);
        let tid_owned = tid.to_string();
        let mid = msg.id.clone();
        let cid = msg.cli_id.clone();
        let ts = msg.ts;

        div()
            .id(ElementId::Name(SharedString::from(format!(
                "sr-msg-{idx}-{tid}-{ts}"
            ))))
            .w_full()
            .flex_shrink_0()
            .px(px(12.0))
            .py(px(8.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .cursor_pointer()
            .hover(move |s| s.bg(pal.surface2))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                let tid_sel = tid_owned.clone();
                let mid2 = mid.clone();
                let cid2 = cid.clone();
                this.store.update(cx, |s, _| {
                    push_recent_search(s, tid_sel.clone());
                });
                this.close_search(window, cx);
                chat_actions::select_thread_for_jump(this.store.clone(), tid_sel, cx);
                let st_jump = this.store.clone();
                cx.spawn(async move |_this, cx: &mut AsyncApp| {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    cx.update(|cx| {
                        chat_actions::jump_to(st_jump, mid2, cid2, ts, cx);
                    });
                })
                .detach();
            }))
            .child(av)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.text)
                                    .truncate()
                                    .child(tname),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(11.0))
                                    .text_color(pal.faint)
                                    .child(ttime),
                            ),
                    )
                    .child(
                        div().w_full().flex().items_center().child(
                            render_inline_preview_text(
                                &self.store,
                                &snippet,
                                12.0,
                                pal.muted,
                                FontWeight::NORMAL,
                                cx,
                            ),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn render_load_more_hits_btn(
        &self,
        shown: usize,
        total: usize,
        remain: usize,
        pal: Palette,
        lang: Lang,
    ) -> AnyElement {
        let lbl = if lang.is_en() {
            format!("Load more ({remain} left · {shown}/{total})")
        } else {
            format!("Tải thêm ({remain} còn lại · {shown}/{total})")
        };
        let st = self.store.clone();
        div()
            .flex_shrink_0()
            .px(px(12.0))
            .py(px(8.0))
            .child(
                div()
                    .id("search-load-more-msgs")
                    .w_full()
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .bg(pal.surface2)
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.accent_fg)
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        st.update(cx, |s, cx| {
                            s.global_msg_search_limit = s.global_msg_search_limit.saturating_add(20);
                            cx.notify();
                        });
                    })
                    .child(lbl),
            )
            .into_any_element()
    }

    // -----------------------------------------------------------------------
    // Rail Tab 1: Danh bạ / Bạn bè (Contacts Sidebar)
    // -----------------------------------------------------------------------

    fn render_contacts_sidebar(
        &self,
        pal: Palette,
        lang: Lang,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (tab, friends_count, groups_count, incoming_count, sent_count, loading) = {
            let s = self.store.read(cx);
            (
                s.contacts_tab,
                s.friends.len(),
                s.threads.iter().filter(|th| th.group).count(),
                s.incoming_reqs.iter().filter(|r| r.incoming).count(),
                s.sent_reqs.len(),
                s.friends_loading || s.reqs_loading,
            )
        };

        let st_ref = self.store.clone();
        let header = div()
            .w_full()
            .px(px(14.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(pal.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .min_w_0()
                    .child(icon(IconKind::Users, 18.0, pal.accent_fg))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.text)
                                    .child(t(lang, "Danh bạ", "Contacts")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.muted)
                                    .child(format!(
                                        "{friends_count} {} · {groups_count} {}",
                                        t(lang, "bạn bè", "friends"),
                                        t(lang, "nhóm", "groups")
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .id("contacts-side-refresh")
                    .size(px(30.0))
                    .rounded(px(8.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        if !loading {
                            social_actions::load_contacts_force(st_ref.clone(), cx);
                        }
                    })
                    .child(icon(
                        IconKind::Refresh,
                        15.0,
                        if loading { pal.accent_fg } else { pal.text2 },
                    )),
            );

        let nav_item = |id: &'static str,
                        idx: usize,
                        kind: IconKind,
                        label: &'static str,
                        badge: Option<(String, bool)>| {
            let active = tab == idx;
            let st = self.store.clone();
            let mut row = div()
                .id(id)
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(9.0))
                .bg(if active {
                    pal.accent_soft
                } else {
                    gpui::transparent_black()
                })
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(move |s| {
                    if active {
                        s
                    } else {
                        s.bg(pal.surface2)
                    }
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    st.update(cx, |s, cx| {
                        s.contacts_tab = idx;
                        if s.compact_layout {
                            s.compact_sidebar_open = false;
                        }
                        cx.notify();
                    });
                    if idx == 0 {
                        social_actions::load_contacts_now(st.clone(), cx);
                    } else if idx == 2 {
                        social_actions::load_friend_requests_now(st.clone(), cx);
                    }
                })
                .child(icon(
                    kind,
                    17.0,
                    if active { pal.accent_fg } else { pal.text2 },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { pal.accent_fg } else { pal.text })
                        .truncate()
                        .child(label),
                );
            if let Some((txt, is_red)) = badge {
                row = row.child(count_badge(
                    txt,
                    if is_red { pal.badge } else { pal.surface3 },
                    if is_red { hex(0xffffff) } else { pal.muted },
                    is_red,
                ));
            }
            row
        };

        let req_badge = if incoming_count > 0 {
            Some((incoming_count.to_string(), true))
        } else if sent_count > 0 {
            Some((sent_count.to_string(), false))
        } else {
            None
        };

        let st_grp = self.store.clone();
        let create_group_btn = div()
            .id("contacts-side-create-group")
            .w_full()
            .py(px(9.0))
            .rounded(px(9.0))
            .bg(pal.accent)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .text_size(px(13.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(pal.accent_ink)
            .cursor_pointer()
            .hover(move |s| s.bg(pal.accent2))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if st_grp.read(cx).friends.is_empty() {
                    social_actions::load_contacts_now(st_grp.clone(), cx);
                }
                st_grp.update(cx, |s, cx| {
                    s.create_group_open = true;
                    cx.notify();
                });
            })
            .child(icon(IconKind::Plus, 15.0, pal.accent_ink))
            .child(t(lang, "Tạo nhóm mới", "Create new group"));

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .p(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(nav_item(
                        "cnav-friends",
                        0,
                        IconKind::Users,
                        t(lang, "Danh sách bạn bè", "Friends list"),
                        (friends_count > 0).then(|| (friends_count.to_string(), false)),
                    ))
                    .child(nav_item(
                        "cnav-groups",
                        1,
                        IconKind::Chat,
                        t(lang, "Danh sách nhóm", "Groups list"),
                        (groups_count > 0).then(|| (groups_count.to_string(), false)),
                    ))
                    .child(nav_item(
                        "cnav-requests",
                        2,
                        IconKind::UserPlus,
                        t(lang, "Lời mời kết bạn", "Friend requests"),
                        req_badge,
                    ))
                    .child(nav_item(
                        "cnav-search-phone",
                        3,
                        IconKind::Search,
                        t(lang, "Tìm & Thêm bạn (SĐT)", "Find & Add friend (Phone)"),
                        None,
                    )),
            )
            .child(div().p(px(12.0)).border_t_1().border_color(pal.border).child(create_group_btn))
            .into_any_element()
    }

    // -----------------------------------------------------------------------
    // Rail Tab 2: Trung tâm Thông báo (Notification Center)
    // -----------------------------------------------------------------------

    fn render_notifications_pane(
        &mut self,
        pal: Palette,
        lang: Lang,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (loading, all, unread_cnt) = {
            let s = self.store.read(cx);
            (
                s.notifs_loading,
                s.notifications.clone(),
                s.unread_notifications_count(),
            )
        };
        let active_f = self.notif_filter;

        let rows: Vec<&api::NotificationItem> = all
            .iter()
            .filter(|n| match active_f {
                1 => n.kind == "reminder",
                2 => n.kind == "friend_req" || n.kind == "friend",
                3 => n.kind == "call",
                4 => n.kind == "activity" || n.kind == "unread",
                _ => true,
            })
            .collect();

        let count_rem = all.iter().filter(|n| n.kind == "reminder").count();
        let count_fr = all
            .iter()
            .filter(|n| n.kind == "friend_req" || n.kind == "friend")
            .count();
        let count_call = all.iter().filter(|n| n.kind == "call").count();
        let count_act = all
            .iter()
            .filter(|n| n.kind == "activity" || n.kind == "unread")
            .count();

        let st_mark = self.store.clone();
        let st_ref = self.store.clone();
        let mut head = div()
            .w_full()
            .flex_shrink_0()
            .px(px(12.0))
            .py(px(11.0))
            .border_b_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(px(9.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(9.0))
                            .child(icon(IconKind::Bell, 18.0, pal.accent_fg))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(pal.text)
                                            .child(t(lang, "Thông báo", "Notifications")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(if unread_cnt > 0 {
                                                pal.accent_fg
                                            } else {
                                                pal.muted
                                            })
                                            .child(if unread_cnt > 0 {
                                                format!(
                                                    "{} {} · {} {}",
                                                    unread_cnt,
                                                    t(lang, "chưa xem", "unread"),
                                                    all.len(),
                                                    t(lang, "sự kiện", "events")
                                                )
                                            } else {
                                                format!(
                                                    "{} · {} {}",
                                                    t(lang, "Đã xem tất cả", "All caught up"),
                                                    all.len(),
                                                    t(lang, "sự kiện", "events")
                                                )
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("notifs-mark-all-read")
                                    .size(px(30.0))
                                    .rounded(px(8.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(pal.surface3))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        st_mark.update(cx, |s, cx| {
                                            let l = s.lang();
                                            s.mark_all_notifs_read();
                                            s.show_toast(
                                                t(
                                                    l,
                                                    "Đã đánh dấu tất cả thông báo là đã xem",
                                                    "Marked all notifications as read",
                                                ),
                                                false,
                                                cx,
                                            );
                                            cx.notify();
                                        });
                                    })
                                    .child(icon(IconKind::CheckDouble, 15.0, pal.text2)),
                            )
                            .child(
                                div()
                                    .id("notifs-refresh")
                                    .size(px(30.0))
                                    .rounded(px(8.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(pal.surface3))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        if !loading {
                                            social_actions::load_notifications_now(
                                                st_ref.clone(),
                                                cx,
                                            );
                                        }
                                    })
                                    .child(icon(
                                        IconKind::Refresh,
                                        15.0,
                                        if loading { pal.accent_fg } else { pal.text2 },
                                    )),
                            ),
                    ),
            );

        let chips: [(usize, &str, usize); 5] = [
            (0, t(lang, "Tất cả", "All"), all.len()),
            (1, t(lang, "Nhắc hẹn", "Reminders"), count_rem),
            (2, t(lang, "Kết bạn", "Friends"), count_fr),
            (3, t(lang, "Cuộc gọi", "Calls"), count_call),
            (4, t(lang, "Hoạt động", "Activity"), count_act),
        ];

        let mut chip_bar = div().w_full().flex().flex_wrap().items_center().gap(px(5.0));
        for (idx, lbl, cnt) in chips {
            let active = active_f == idx;
            let text = if cnt > 0 && idx > 0 {
                format!("{lbl} ({cnt})")
            } else {
                lbl.to_string()
            };
            chip_bar = chip_bar.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!("nf-chip-{idx}"))))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded_full()
                    .bg(if active {
                        pal.accent_soft
                    } else {
                        pal.surface2
                    })
                    .border_1()
                    .border_color(if active { pal.accent } else { pal.border })
                    .text_size(px(11.5))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { pal.accent_fg } else { pal.text2 })
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.notif_filter = idx;
                        cx.notify();
                    }))
                    .child(text),
            );
        }
        head = head.child(chip_bar);

        let mut list = div()
            .id("sidebar-notifs-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(8.0))
            .gap(px(6.0));

        if loading && rows.is_empty() {
            list = list.child(render_skeleton_rows(5, pal));
        } else if rows.is_empty() {
            let empty_title = match active_f {
                1 => t(lang, "Chưa có nhắc hẹn nào", "No reminders yet"),
                2 => t(
                    lang,
                    "Chưa có lời mời hoặc hoạt động kết bạn",
                    "No friend requests or updates",
                ),
                3 => t(
                    lang,
                    "Chưa có lịch sử cuộc gọi gần đây",
                    "No recent call history",
                ),
                4 => t(
                    lang,
                    "Chưa có bình chọn hay nhắc tên mới",
                    "No new polls or mentions",
                ),
                _ => t(lang, "Chưa có thông báo mới", "No new notifications"),
            };
            list = list.child(render_icon_empty_state(
                IconKind::Bell,
                empty_title,
                t(
                    lang,
                    "Nhắc hẹn, lời mời kết bạn, cuộc gọi nhỡ, bình chọn nhóm và tin nhắc tên sẽ tự tổng hợp tại đây.",
                    "Reminders, friend requests, missed calls, group polls, and mentions will appear here.",
                ),
                pal,
            ));
        } else {
            for item in rows {
                let is_unread = self.store.read(cx).is_notif_unread(item);
                list = list.child(self.render_notif_card(item, is_unread, pal, lang, cx));
            }
        }

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(head)
            .child(list)
            .into_any_element()
    }

    fn render_notif_card(
        &self,
        item: &api::NotificationItem,
        is_unread: bool,
        pal: Palette,
        lang: Lang,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind_icon = match item.kind.as_str() {
            "friend_req" | "friend" => IconKind::UserPlus,
            "reminder" => IconKind::Clock,
            "call" => IconKind::Phone,
            "unread" => IconKind::Chat,
            _ => IconKind::Info,
        };
        let (tag_bg, tag_fg) = if !is_unread {
            (pal.surface2, pal.muted)
        } else {
            match item.kind.as_str() {
                "call" if item.missed => (hexa(0xf05d67, 0.18), pal.danger),
                "friend_req" | "unread" => (pal.accent_soft, pal.accent_fg),
                "reminder" => (hexa(0xf59e0b, 0.18), pal.amber),
                _ => (pal.surface3, pal.text2),
            }
        };
        let badge_lbl = match item.kind.as_str() {
            "friend_req" => t(lang, "Lời mời", "Request"),
            "friend" => t(lang, "Bạn mới", "New friend"),
            "reminder" => t(lang, "Nhắc hẹn", "Reminder"),
            "call" if item.missed => t(lang, "Gọi nhỡ", "Missed call"),
            "call" => t(lang, "Cuộc gọi", "Call"),
            "unread" => t(lang, "Chưa đọc", "Unread"),
            _ => t(lang, "Hoạt động", "Activity"),
        };
        let is_fresh = is_unread;
        let when = fmt_rel_time(
            if item.due_ts > 0 {
                item.due_ts
            } else {
                item.ts
            },
            lang,
        );

        let left_av: AnyElement = if !item.avatar.is_empty() || !item.thread_name.is_empty() {
            render_avatar(
                &self.store,
                &item.avatar,
                &item.thread_name,
                38.0,
                false,
                pal,
                cx,
            )
        } else {
            div()
                .size(px(38.0))
                .rounded_full()
                .bg(pal.surface3)
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(icon(kind_icon, 16.0, pal.accent_fg))
                .into_any_element()
        };

        let left_wrap = div()
            .relative()
            .flex_shrink_0()
            .child(left_av)
            .child(
                div()
                    .absolute()
                    .bottom(px(-2.0))
                    .right(px(-2.0))
                    .size(px(16.0))
                    .rounded_full()
                    .bg(pal.surface2)
                    .border_1()
                    .border_color(pal.bg2)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(kind_icon, 9.5, tag_fg)),
            );

        let mut top_row = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(5.0))
            .child(pill_badge(badge_lbl, tag_bg, tag_fg));

        if !item.thread_name.is_empty() && item.kind != "unread" && item.kind != "friend_req" {
            top_row = top_row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.muted)
                    .truncate()
                    .child(item.thread_name.clone()),
            );
        } else {
            top_row = top_row.child(div().flex_1());
        }
        if !when.is_empty() {
            top_row = top_row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(10.5))
                    .text_color(if is_fresh { pal.accent_fg } else { pal.faint })
                    .child(when),
            );
        }
        if is_fresh {
            top_row = top_row.child(
                div()
                    .size(px(7.5))
                    .rounded(px(3.75))
                    .flex_shrink_0()
                    .bg(pal.accent),
            );
        }

        let mut main_col = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(top_row)
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(if is_fresh {
                        FontWeight::BOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if is_fresh { pal.text } else { pal.muted })
                    .truncate()
                    .child(item.title.clone()),
            );

        if !item.body.trim().is_empty() {
            main_col = main_col.child(
                div()
                    .text_size(px(12.0))
                    .text_color(if is_fresh { pal.text2 } else { pal.faint })
                    .truncate()
                    .child(item.body.clone()),
            );
        }

        if item.kind == "friend_req" && !item.action_uid.is_empty() {
            let st_acc = self.store.clone();
            let uid_acc = item.action_uid.clone();
            let name_acc = item.thread_name.clone();
            let st_rej = self.store.clone();
            let uid_rej = item.action_uid.clone();

            main_col = main_col.child(
                div()
                    .pt(px(4.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "nf-acc-{}",
                                item.id
                            ))))
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(7.0))
                            .bg(pal.accent)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.accent_ink)
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.accent2))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                social_actions::accept_friend_now(
                                    st_acc.clone(),
                                    uid_acc.clone(),
                                    name_acc.clone(),
                                    cx,
                                );
                            })
                            .child(t(lang, "Đồng ý", "Accept")),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "nf-rej-{}",
                                item.id
                            ))))
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(7.0))
                            .bg(pal.surface3)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text2)
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface2))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                social_actions::reject_friend_now(
                                    st_rej.clone(),
                                    uid_rej.clone(),
                                    cx,
                                );
                            })
                            .child(t(lang, "Từ chối", "Decline")),
                    ),
            );
        }

        let item_click = item.clone();
        let st_click = self.store.clone();
        div()
            .id(ElementId::Name(SharedString::from(format!(
                "notif-card-{}",
                item.id
            ))))
            .w_full()
            .p(px(10.0))
            .rounded(px(10.0))
            .bg(if is_fresh {
                if pal.is_dark {
                    hexa(0x0b7cff, 0.13)
                } else {
                    hexa(0x0068ff, 0.08)
                }
            } else {
                pal.surface
            })
            .border_1()
            .border_color(if is_fresh {
                if pal.is_dark {
                    hexa(0x3b9eff, 0.40)
                } else {
                    hexa(0x0068ff, 0.28)
                }
            } else {
                pal.line_soft
            })
            .when(!is_fresh, |el| el.opacity(0.76))
            .flex()
            .items_start()
            .gap(px(10.0))
            .cursor_pointer()
            .hover(move |s| s.bg(pal.surface2))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                st_click.update(cx, |s, cx| {
                    s.mark_notif_read(&item_click.id);
                    if !item_click.thread_id.is_empty() {
                        s.mark_thread_notifs_read(&item_click.thread_id);
                    }
                    cx.notify();
                });
                if item_click.kind == "friend_req" {
                    st_click.update(cx, |s, cx| {
                        s.rail_tab = 1;
                        s.contacts_tab = 2;
                        cx.notify();
                    });
                    social_actions::load_friend_requests_now(st_click.clone(), cx);
                } else if !item_click.thread_id.is_empty() {
                    let tid = item_click.thread_id.clone();
                    let mid = item_click.msg_id.clone();
                    let cid = item_click.cli_id.clone();
                    let ts = item_click.ts;
                    let is_rem = item_click.kind == "reminder";
                    let has_jump = !mid.is_empty() || !cid.is_empty() || ts > 0;
                    st_click.update(cx, |s, cx| {
                        s.rail_tab = 0;
                        cx.notify();
                    });
                    if is_rem {
                        chat_actions::select_thread(st_click.clone(), tid, cx);
                        st_click.update(cx, |s, cx| {
                            s.show_info = true;
                            s.info_tab = 2;
                            cx.notify();
                        });
                    } else if has_jump {
                        chat_actions::select_thread_for_jump(st_click.clone(), tid, cx);
                        let fb = MsgPreviewModalState {
                            title: item_click.title.clone(),
                            sender: item_click.thread_name.clone(),
                            body: item_click.body.clone(),
                            url: item_click
                                .body
                                .split_whitespace()
                                .find(|w| w.starts_with("http://") || w.starts_with("https://"))
                                .unwrap_or("")
                                .to_string(),
                            ts,
                            hint: t(
                                lang,
                                "Thông báo nằm ngoài trang lịch sử đã tải của hội thoại",
                                "Notification is outside loaded conversation history",
                            )
                            .to_string(),
                            restore_item: None,
                        };
                        let st_j = st_click.clone();
                        cx.spawn(async move |cx: &mut AsyncApp| {
                            cx.background_executor()
                                .timer(Duration::from_millis(140))
                                .await;
                            cx.update(|cx| {
                                chat_actions::jump_to_with_preview(
                                    st_j,
                                    mid,
                                    cid,
                                    ts,
                                    Some(fb),
                                    cx,
                                );
                            });
                        })
                        .detach();
                    } else {
                        chat_actions::select_thread(st_click.clone(), tid, cx);
                    }
                }
            })
            .child(left_wrap)
            .child(main_col)
            .into_any_element()
    }

    // -----------------------------------------------------------------------
    // Rail Tab 4: Thùng rác / Tin nhắn ẩn
    // -----------------------------------------------------------------------

    fn render_trash_pane(
        &mut self,
        pal: Palette,
        lang: Lang,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (
            all_threads,
            cache,
            recalled_all,
            recalled_total,
            recalled_has_more,
            recalled_loading,
            saved_files,
            unlocked_hidden,
        ) = {
            let s = self.store.read(cx);
            (
                s.threads.clone(),
                s.hidden_msgs_cache.clone(),
                s.recalled_msgs.clone(),
                s.recalled_total,
                s.recalled_has_more,
                s.recalled_loading,
                s.saved_files.clone(),
                s.unlocked_hidden.clone(),
            )
        };
        let rec_query = self
            .recalled_search_input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let rec_filter = self.recalled_filter_kind;
        let locked_hidden_tids: HashSet<&str> = all_threads
            .iter()
            .filter(|th| th.hidden && !unlocked_hidden.contains(&th.id))
            .map(|th| th.id.as_str())
            .collect();
        let hidden_recalled_n = recalled_all
            .iter()
            .filter(|x| locked_hidden_tids.contains(x.thread_id.as_str()))
            .count();
        let recalled_msgs: Vec<api::HiddenMsgItem> = recalled_all
            .iter()
            .filter(|x| {
                if locked_hidden_tids.contains(x.thread_id.as_str()) {
                    return false;
                }
                let kind_ok = match rec_filter {
                    1 => x.file_url.is_empty() && x.media_url.is_empty(),
                    2 => {
                        !x.media_url.is_empty()
                            || matches!(x.orig_type.as_str(), "chat.photo" | "chat.video.msg")
                    }
                    3 => {
                        !x.file_url.is_empty()
                            || matches!(x.orig_type.as_str(), "share.file" | "chat.file")
                    }
                    _ => true,
                };
                if !kind_ok {
                    return false;
                }
                if rec_query.is_empty() {
                    return true;
                }
                let tname = all_threads
                    .iter()
                    .find(|t| t.id == x.thread_id)
                    .map(|t| t.name.as_str())
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| x.thread_name.trim());
                tname.to_lowercase().contains(&rec_query)
                    || x.sender.to_lowercase().contains(&rec_query)
                    || x.text.to_lowercase().contains(&rec_query)
                    || x.file_title.to_lowercase().contains(&rec_query)
            })
            .cloned()
            .collect();
        let trashed_msgs: Vec<api::HiddenMsgItem> = cache
            .iter()
            .filter(|x| {
                (x.trashed || x.hidden) && !locked_hidden_tids.contains(x.thread_id.as_str())
            })
            .cloned()
            .collect();
        let mut hidden_threads: Vec<api::Thread> = all_threads
            .iter()
            .filter(|th| th.hidden)
            .cloned()
            .collect();
        hidden_threads.sort_by(|a, b| b.last_ts.cmp(&a.last_ts));
        let trash_total = trashed_msgs.len() + hidden_threads.len();
        let cur_sub = self.trash_sub_tab;
        let showing = if cur_sub == 0 {
            &recalled_msgs
        } else {
            &trashed_msgs
        };
        let visible_recalled_loaded = recalled_all.len().saturating_sub(hidden_recalled_n);
        let recalled_badge_n = recalled_total
            .saturating_sub(hidden_recalled_n)
            .max(visible_recalled_loaded);

        let count_lbl = format!(
            "{} {} · {} {}",
            recalled_badge_n,
            t(lang, "thu hồi", "recalled"),
            trash_total,
            t(lang, "rác", "trash")
        );

        let st_ref = self.store.clone();
        let header = div()
            .w_full()
            .flex_shrink_0()
            .px(px(12.0))
            .py(px(11.0))
            .border_b_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(px(9.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(9.0))
                            .child(icon(
                                if cur_sub == 0 {
                                    IconKind::History
                                } else {
                                    IconKind::Trash
                                },
                                18.0,
                                pal.accent_fg,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(pal.text)
                                            .child(if cur_sub == 0 {
                                                t(lang, "Tin nhắn thu hồi", "Recalled messages")
                                            } else {
                                                t(lang, "Thùng rác", "Trash")
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(pal.muted)
                                            .child(count_lbl),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("trash-refresh-btn")
                            .size(px(30.0))
                            .rounded(px(8.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .tooltip(move |window, cx| {
                                Tooltip::new(t(
                                    lang,
                                    "Quét lại tin thu hồi & thùng rác",
                                    "Rescan recalled & trash",
                                ))
                                .build(window, cx)
                            })
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                chat_actions::refresh_hidden_msgs_now(st_ref.clone(), cx);
                            })
                            .child(icon(IconKind::Refresh, 15.0, pal.text2)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("trash-sub-0")
                            .flex_1()
                            .py(px(6.0))
                            .px(px(6.0))
                            .rounded(px(8.0))
                            .bg(if cur_sub == 0 {
                                pal.accent_soft
                            } else {
                                pal.surface2
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(5.0))
                            .text_size(px(12.0))
                            .font_weight(if cur_sub == 0 {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if cur_sub == 0 {
                                pal.accent_fg
                            } else {
                                pal.muted
                            })
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.trash_sub_tab = 0;
                                cx.notify();
                            }))
                            .child(icon(
                                IconKind::History,
                                13.0,
                                if cur_sub == 0 { pal.accent_fg } else { pal.muted },
                            ))
                            .child(format!(
                                "{} ({})",
                                t(lang, "Thu hồi", "Recalled"),
                                recalled_badge_n
                            )),
                    )
                    .child(
                        div()
                            .id("trash-sub-1")
                            .flex_1()
                            .py(px(6.0))
                            .px(px(6.0))
                            .rounded(px(8.0))
                            .bg(if cur_sub == 1 {
                                pal.accent_soft
                            } else {
                                pal.surface2
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(5.0))
                            .text_size(px(12.0))
                            .font_weight(if cur_sub == 1 {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if cur_sub == 1 {
                                pal.accent_fg
                            } else {
                                pal.muted
                            })
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.trash_sub_tab = 1;
                                cx.notify();
                            }))
                            .child(icon(
                                IconKind::Trash,
                                13.0,
                                if cur_sub == 1 { pal.accent_fg } else { pal.muted },
                            ))
                            .child(format!(
                                "{} ({})",
                                t(lang, "Thùng rác", "Trash"),
                                trash_total
                            )),
                    ),
            )
            .when(cur_sub == 0, |el| {
                let chip = |id: &'static str, lbl: &'static str, kind: usize| {
                    let active = rec_filter == kind;
                    div()
                        .id(id)
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded_full()
                        .bg(if active { pal.accent_soft } else { pal.surface2 })
                        .border_1()
                        .border_color(if active { pal.accent } else { pal.border })
                        .text_size(px(11.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { pal.accent_fg } else { pal.muted })
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.surface3))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.recalled_filter_kind = kind;
                            cx.notify();
                        }))
                        .child(lbl)
                };
                el.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(8.0))
                        .bg(pal.surface2)
                        .border_1()
                        .border_color(pal.border)
                        .child(icon(IconKind::Search, 13.0, pal.muted))
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(&self.recalled_search_input)
                                    .appearance(false)
                                    .bordered(false)
                                    .cleanable(true),
                            ),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(5.0))
                        .child(chip("rec-flt-all", t(lang, "Tất cả", "All"), 0))
                        .child(chip("rec-flt-txt", t(lang, "Văn bản", "Text"), 1))
                        .child(chip("rec-flt-med", t(lang, "Ảnh/Video", "Media"), 2))
                        .child(chip("rec-flt-file", t(lang, "Tệp", "Files"), 3)),
                )
            });

        let scroll_handle_chk = self.trash_scroll.clone();
        let st_lazy = self.store.clone();
        let mut list = div()
            .id("sidebar-trash-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.trash_scroll)
            .on_scroll(move |_ev, _window, cx| {
                if cur_sub != 0 {
                    return;
                }
                let max_y = f32::from(scroll_handle_chk.max_offset().y);
                let cur_y = (-f32::from(scroll_handle_chk.offset().y)).max(0.0);
                if max_y > 0.0 && (max_y - cur_y) < 180.0 {
                    let should = {
                        let s = st_lazy.read(cx);
                        s.recalled_has_more && !s.recalled_loading
                    };
                    if should {
                        chat_actions::load_recalled_page(st_lazy.clone(), false, cx);
                    }
                }
            })
            .flex()
            .flex_col()
            .p(px(8.0))
            .gap(px(6.0));

        let is_empty = if cur_sub == 0 {
            showing.is_empty()
        } else {
            showing.is_empty() && hidden_threads.is_empty()
        };

        if is_empty {
            let (ico, title, sub) = if cur_sub == 0 {
                (
                    IconKind::History,
                    t(lang, "Chưa có tin nhắn thu hồi", "No recalled messages"),
                    t(
                        lang,
                        "Các tin nhắn đã thu hồi có lưu nội dung gốc từ capture sẽ tự động hiển thị tại đây. Bấm để mở thẳng hội thoại gốc.",
                        "Recalled messages with locally captured content appear here. Click any item to jump to its conversation.",
                    ),
                )
            } else {
                (
                    IconKind::Trash,
                    t(lang, "Thùng rác trống", "Trash is empty"),
                    t(
                        lang,
                        "Chuột phải tin nhắn → Tuỳ chọn khác → Chuyển vào Thùng rác hoặc Ẩn tin nhắn.",
                        "Right-click a message → More options → Move to Trash or Hide message.",
                    ),
                )
            };
            list = list.child(render_icon_empty_state(ico, title, sub, pal));
        } else {
            // Hội thoại đã ẩn (nằm trong tab Thùng rác & Ẩn để vẫn mở lại được khi cần)
            if cur_sub == 1 && !hidden_threads.is_empty() {
                list = list.child(
                    div()
                        .px(px(4.0))
                        .pt(px(2.0))
                        .pb(px(2.0))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.muted)
                        .child(format!(
                            "{} ({})",
                            t(lang, "Hội thoại đã ẩn", "Hidden conversations"),
                            hidden_threads.len()
                        )),
                );
                for (hidx, th) in hidden_threads.iter().enumerate() {
                    let is_locked = th.pin_protected && !unlocked_hidden.contains(&th.id);
                    let tid_open = th.id.clone();
                    let st_open = self.store.clone();
                    let av = if th.group {
                        render_group_avatar(
                            &self.store,
                            &th.avatar,
                            &th.name,
                            &th.member_avatars,
                            th.member,
                            34.0,
                            pal.surface,
                            pal,
                            cx,
                        )
                    } else {
                        render_avatar(&self.store, &th.avatar, &th.name, 34.0, false, pal, cx)
                    };
                    let sub_line = if is_locked {
                        t(
                            lang,
                            "Bảo vệ bằng mã PIN · Bấm để nhập PIN tìm mở",
                            "PIN protected · Click to enter PIN in search",
                        )
                        .to_string()
                    } else if th.last.trim().is_empty() {
                        t(lang, "Bấm để mở hội thoại gốc", "Click to open original chat")
                            .to_string()
                    } else {
                        th.last.chars().take(72).collect()
                    };

                    list = list.child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "hidden-thread-card-{hidx}-{}",
                                th.id
                            ))))
                            .w_full()
                            .p(px(9.0))
                            .rounded(px(10.0))
                            .bg(pal.surface)
                            .border_1()
                            .border_color(pal.border)
                            .flex()
                            .items_center()
                            .gap(px(9.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface2))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                if is_locked {
                                    st_open.update(cx, |s, cx| {
                                        s.rail_tab = 0;
                                        s.search_open = true;
                                        s.show_toast(
                                            t(
                                                lang,
                                                "Nhập mã PIN 4 số vào ô Tìm kiếm để mở hội thoại ẩn",
                                                "Enter your 4-digit PIN in Search to open this hidden chat",
                                            ),
                                            false,
                                            cx,
                                        );
                                        cx.notify();
                                    });
                                } else {
                                    st_open.update(cx, |s, cx| {
                                        s.rail_tab = 0;
                                        s.compact_sidebar_open = false;
                                        cx.notify();
                                    });
                                    chat_actions::select_thread(st_open.clone(), tid_open.clone(), cx);
                                }
                            })
                            .child(av)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(pal.text)
                                                    .truncate()
                                                    .child(th.name.clone()),
                                            )
                                            .child(pill_badge(
                                                if is_locked {
                                                    t(lang, "Khoá PIN", "PIN")
                                                } else {
                                                    t(lang, "Hội thoại ẩn", "Hidden")
                                                },
                                                pal.surface3,
                                                pal.muted,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(pal.muted)
                                            .truncate()
                                            .child(sub_line),
                                    ),
                            ),
                    );
                }
                if !showing.is_empty() {
                    list = list.child(
                        div()
                            .px(px(4.0))
                            .pt(px(6.0))
                            .pb(px(2.0))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.muted)
                            .child(format!(
                                "{} ({})",
                                t(lang, "Tin nhắn trong thùng rác", "Trashed messages"),
                                showing.len()
                            )),
                    );
                }
            }

            for (idx, item) in showing.iter().enumerate() {
                if locked_hidden_tids.contains(item.thread_id.as_str()) {
                    continue;
                }
                let tname = all_threads
                    .iter()
                    .find(|x| x.id == item.thread_id)
                    .map(|x| x.name.trim())
                    .filter(|n| !n.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        let tn = item.thread_name.trim();
                        (!tn.is_empty()).then(|| tn.to_string())
                    })
                    .unwrap_or_else(|| item.thread_id.clone());
                let snippet: String = if !item.file_title.is_empty() {
                    format!("[Tệp] {}", item.file_title)
                } else if !item.text.trim().is_empty() {
                    item.text.chars().take(110).collect()
                } else if !item.media_url.is_empty() {
                    if item.media_is_video {
                        t(lang, "[Video đã thu hồi]", "[Recalled video]").to_string()
                    } else {
                        t(lang, "[Ảnh đã thu hồi]", "[Recalled photo]").to_string()
                    }
                } else {
                    match item.orig_type.as_str() {
                        "chat.photo" => t(lang, "[Ảnh đã thu hồi]", "[Recalled photo]").to_string(),
                        "chat.video.msg" => t(lang, "[Video đã thu hồi]", "[Recalled video]").to_string(),
                        "chat.voice" => t(lang, "[Tin thoại đã thu hồi]", "[Recalled voice]").to_string(),
                        "chat.sticker" => t(lang, "[Sticker đã thu hồi]", "[Recalled sticker]").to_string(),
                        "share.file" | "chat.file" => t(lang, "[Tệp đã thu hồi]", "[Recalled file]").to_string(),
                        _ => t(lang, "[Nội dung]", "[Content]").to_string(),
                    }
                };
                let who_fb = if item.sender.is_empty() {
                    tname.clone()
                } else {
                    item.sender.clone()
                };
                let body_fb = if item.text.trim().is_empty() {
                    snippet.clone()
                } else {
                    item.text.clone()
                };

                let item_jump = item.clone();
                let item_restore = item.clone();
                let st_main = self.store.clone();
                let st_restore = self.store.clone();

                let mut col_main = div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "trash-item-main-{cur_sub}-{idx}-{}",
                        item.ts
                    ))))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let locked = {
                            let s = st_main.read(cx);
                            s.threads.iter().any(|th| {
                                th.id == item_jump.thread_id
                                    && th.hidden
                                    && !s.unlocked_hidden.contains(&th.id)
                            })
                        };
                        if locked {
                            return;
                        }
                        let mid = item_jump.msg_id.clone();
                        let cid = item_jump.cli_id.clone();
                        let ts = item_jump.ts;
                        let fb = MsgPreviewModalState {
                            title: if cur_sub == 0 {
                                t(lang, "Tin nhắn đã thu hồi (capture)", "Recalled message (captured)")
                                    .to_string()
                            } else if item_jump.trashed {
                                t(lang, "Tin trong Thùng rác", "Trashed message").to_string()
                            } else {
                                t(lang, "Tin nhắn đã ẩn", "Hidden message").to_string()
                            },
                            sender: who_fb.clone(),
                            body: body_fb.clone(),
                            url: item_jump.media_url.clone(),
                            ts,
                            hint: if cur_sub == 0 {
                                t(
                                    lang,
                                    "Nội dung gốc được lưu cục bộ trước khi tin nhắn bị thu hồi",
                                    "Original content captured locally before the message was recalled",
                                )
                                .to_string()
                            } else {
                                t(
                                    lang,
                                    "Bấm Khôi phục để đưa tin nhắn hiển thị trở lại và cuộn tới đúng vị trí trong hội thoại",
                                    "Click Restore to bring this message back and jump to it in chat",
                                )
                                .to_string()
                            },
                            restore_item: if cur_sub == 1 {
                                Some(item_jump.clone())
                            } else {
                                None
                            },
                        };
                        if cur_sub == 1 && item_jump.trashed {
                            st_main.update(cx, |s, cx| {
                                s.msg_preview_modal = Some(fb);
                                cx.notify();
                            });
                        } else {
                            // Trỏ thẳng về hội thoại gốc và nhảy + nháy sáng đúng tin nhắn đã thu hồi / ẩn.
                            st_main.update(cx, |s, cx| {
                                s.rail_tab = 0;
                                s.compact_sidebar_open = false;
                                if item_jump.hidden {
                                    s.reveal_hidden_msgs = true;
                                }
                                cx.notify();
                            });
                            chat_actions::select_thread_for_jump(
                                st_main.clone(),
                                item_jump.thread_id.clone(),
                                cx,
                            );
                            let st_j = st_main.clone();
                            cx.spawn(async move |cx: &mut AsyncApp| {
                                cx.background_executor()
                                    .timer(Duration::from_millis(160))
                                    .await;
                                cx.update(|cx| {
                                    chat_actions::jump_to_with_preview(
                                        st_j,
                                        mid,
                                        cid,
                                        ts,
                                        Some(fb),
                                        cx,
                                    );
                                });
                            })
                            .detach();
                        }
                    })
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.text)
                                    .truncate()
                                    .child(tname),
                            )
                            .child(if cur_sub == 0 {
                                pill_badge(
                                    t(lang, "Thu hồi", "Recalled"),
                                    hexa(0xf59e0b, 0.16),
                                    hex(0xf59e0b),
                                )
                            } else if item.trashed {
                                pill_badge(
                                    t(lang, "Thùng rác", "Trash"),
                                    hexa(0xf05d67, 0.16),
                                    pal.danger,
                                )
                            } else {
                                pill_badge(
                                    t(lang, "Đã ẩn", "Hidden"),
                                    pal.surface3,
                                    pal.muted,
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(pal.text2)
                            .truncate()
                            .child(snippet),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(11.0))
                            .text_color(pal.faint)
                            .when(!item.sender.trim().is_empty() && !item.mine, |el| {
                                el.child(item.sender.clone()).child("·")
                            })
                            .when(item.mine, |el| el.child(t(lang, "Bạn", "You")).child("·"))
                            .child(fmt_rel_time(item.ts, lang)),
                    );

                if !item.media_url.is_empty() {
                    let m_url = item.media_url.clone();
                    let m_thumb = item.media_thumb.clone();
                    let m_vid = item.media_is_video;
                    let m_tid = item.thread_id.clone();
                    let m_mid = item.msg_id.clone();
                    let m_cid = item.cli_id.clone();
                    let st_lb = self.store.clone();
                    col_main = col_main.child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "trash-media-{cur_sub}-{idx}"
                            ))))
                            .mt(px(2.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(7.0))
                            .bg(pal.surface2)
                            .border_1()
                            .border_color(pal.border)
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let locked = {
                                    let s = st_lb.read(cx);
                                    s.threads.iter().any(|th| {
                                        th.id == m_tid
                                            && th.hidden
                                            && !s.unlocked_hidden.contains(&th.id)
                                    })
                                };
                                if locked {
                                    return;
                                }
                                let mut lb_item = crate::app::LightboxItem::media(
                                    m_url.clone(),
                                    m_thumb.clone(),
                                    m_vid,
                                );
                                lb_item.thread_id = m_tid.clone();
                                lb_item.msg_id = m_mid.clone();
                                lb_item.cli_id = m_cid.clone();
                                chat_actions::open_media_lightbox(st_lb.clone(), lb_item, cx);
                            })
                            .child(icon(
                                if m_vid { IconKind::Play } else { IconKind::Image },
                                12.0,
                                pal.accent_fg,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .text_color(pal.accent_fg)
                                    .truncate()
                                    .child(if m_vid {
                                        t(lang, "Mở video đã thu hồi", "Open recalled video")
                                    } else {
                                        t(lang, "Mở ảnh đã thu hồi", "Open recalled photo")
                                    }),
                            ),
                    );
                }

                if !item.file_url.is_empty() {
                    let f_url = item.file_url.clone();
                    let f_title = item.file_title.clone();
                    let saved_local = saved_files.get(&f_url).cloned().unwrap_or_default();
                    let has_local = !saved_local.is_empty();
                    let st_dl = self.store.clone();
                    col_main = col_main.child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "trash-file-{cur_sub}-{idx}"
                            ))))
                            .mt(px(2.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(7.0))
                            .bg(pal.surface2)
                            .border_1()
                            .border_color(pal.border)
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                chat_actions::open_or_download_file(
                                    st_dl.clone(),
                                    f_url.clone(),
                                    f_title.clone(),
                                    saved_local.clone(),
                                    true,
                                    cx,
                                );
                            })
                            .child(icon(
                                if has_local {
                                    IconKind::File
                                } else {
                                    IconKind::Download
                                },
                                12.0,
                                pal.accent_fg,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .text_color(pal.accent_fg)
                                    .truncate()
                                    .child(item.file_title.clone()),
                            ),
                    );
                }

                let mut card = div()
                    .w_full()
                    .p(px(10.0))
                    .rounded(px(10.0))
                    .bg(pal.surface)
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .hover(move |s| s.bg(pal.surface2))
                    .child(col_main);

                if cur_sub == 1 {
                    let restore_btn = div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "trash-restore-{cur_sub}-{idx}-{}",
                            item.ts
                        ))))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(7.0))
                        .bg(pal.accent_soft)
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .flex_shrink_0()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.accent_fg)
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.surface3))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let locked = {
                                let s = st_restore.read(cx);
                                s.threads.iter().any(|th| {
                                    th.id == item_restore.thread_id
                                        && th.hidden
                                        && !s.unlocked_hidden.contains(&th.id)
                                })
                            };
                            if locked {
                                return;
                            }
                            chat_actions::restore_hidden_msg_now(
                                st_restore.clone(),
                                item_restore.clone(),
                                cx,
                            );
                        })
                        .child(icon(IconKind::RotateCw, 12.0, pal.accent_fg))
                        .child(t(lang, "Khôi phục", "Restore"));
                    card = card.child(restore_btn);
                }

                list = list.child(card);
            }

            // Lazy-load footer ở cuối danh sách tin nhắn thu hồi
            if cur_sub == 0 && (recalled_has_more || recalled_loading) {
                let st_more = self.store.clone();
                let loaded_cnt = recalled_all.len();
                let more_lbl = if recalled_loading {
                    t(lang, "Đang tải thêm tin thu hồi…", "Loading more recalled…").to_string()
                } else {
                    format!(
                        "{} ({loaded_cnt}/{recalled_badge_n})",
                        t(lang, "Tải thêm tin thu hồi", "Load more recalled")
                    )
                };
                list = list.child(
                    div()
                        .id("recalled-load-more-btn")
                        .w_full()
                        .mt(px(2.0))
                        .py(px(8.0))
                        .rounded(px(9.0))
                        .bg(pal.surface2)
                        .border_1()
                        .border_color(pal.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if recalled_loading { pal.muted } else { pal.accent_fg })
                        .when(!recalled_loading, |el| {
                            el.cursor_pointer()
                                .hover(move |s| s.bg(pal.surface3))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    chat_actions::load_recalled_page(st_more.clone(), false, cx);
                                })
                        })
                        .child(more_lbl),
                );
            }
        }

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .into_any_element()
    }
}

impl Render for SidebarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (lang, pal, rail_tab, sync_prog, store_search, store_search_open, viewport, compact_layout) = {
            let s = self.store.read(cx);
            (
                s.lang(),
                palette(&s.shell_settings.theme),
                s.rail_tab,
                s.sync_progress.clone(),
                s.search.clone(),
                s.search_open,
                s.viewport,
                s.compact_layout,
            )
        };

        if store_search_open && !self.last_search_open {
            let fh = self.search_input.focus_handle(cx);
            window.focus(&fh, cx);
        }
        self.last_search_open = store_search_open;

        // Đồng bộ placeholder khi người dùng đổi ngôn ngữ VI/EN.
        if self.last_lang != lang {
            self.last_lang = lang;
            let search_ph = t(lang, "Tìm kiếm", "Search");
            self.search_input
                .update(cx, |st, cx| st.set_placeholder(search_ph, window, cx));
        }

        // Đồng bộ ngược nếu `store.search` bị xoá từ bên ngoài (vd đăng xuất / reset).
        if store_search != self.last_search_sync {
            self.last_search_sync = store_search.clone();
            self.search_input
                .update(cx, |st, cx| st.set_value(store_search, window, cx));
        }

        let main_pane: AnyElement = match rail_tab {
            1 => self.render_contacts_sidebar(pal, lang, cx),
            2 => self.render_notifications_pane(pal, lang, cx),
            4 => self.render_trash_pane(pal, lang, cx),
            5 => crate::ui::ai_digest::render_ai_digest_pane(
                &self.store,
                &self.ai_qa_input,
                pal,
                lang,
                window,
                cx,
            ),
            _ => self.render_threads_pane(pal, lang, window, cx),
        };

        let live_vw = f64::from(window.viewport_size().width);
        let effective_vw = if live_vw > 100.0 { live_vw } else { viewport.0 };
        let sidebar_w = if compact_layout {
            (effective_vw as f32 - 64.0 - 44.0).clamp(SIDEBAR_COMPACT_WIDTH_PX, 324.0)
        } else if effective_vw < 1060.0 {
            286.0
        } else {
            SIDEBAR_WIDTH_PX
        };

        let mut root = div()
            .id("main-sidebar")
            .w(px(sidebar_w))
            .h_full()
            .flex_shrink_0()
            .bg(pal.bg2)
            .border_r_1()
            .border_color(if compact_layout {
                pal.border_strong
            } else {
                pal.line_soft
            })
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(main_pane);

        // Dải tiến trình đồng bộ lịch sử ở mép dưới cột danh sách hội thoại.
        if sync_prog.running {
            let strip_lbl = if sync_prog.messages > 0 {
                if lang.is_en() {
                    format!(
                        "Syncing · {} msgs ({}%)",
                        sync_prog.messages, sync_prog.percent
                    )
                } else {
                    format!(
                        "Đang đồng bộ · {} tin ({}%)",
                        sync_prog.messages, sync_prog.percent
                    )
                }
            } else if !sync_prog.status.trim().is_empty() {
                sync_prog.status.clone()
            } else {
                t(lang, "Đang đồng bộ tin nhắn…", "Syncing messages…").to_string()
            };
            let pct = (sync_prog.percent as f32 / 100.0).clamp(0.04, 1.0);
            let st_sync = self.store.clone();
            root = root.child(
                div()
                    .id("sidebar-sync-strip")
                    .w_full()
                    .flex_shrink_0()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(pal.surface)
                    .border_t_1()
                    .border_color(pal.border)
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface2))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        st_sync.update(cx, |s, cx| {
                            s.sync_open = true;
                            cx.notify();
                        });
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(icon(IconKind::Sync, 13.0, pal.accent_fg))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.text2)
                                    .truncate()
                                    .child(strip_lbl),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(4.0))
                            .rounded_full()
                            .bg(pal.surface3)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(pct))
                                    .rounded_full()
                                    .bg(pal.accent),
                            ),
                    ),
            );
        }

        root
    }
}

// ---------------------------------------------------------------------------
// Các thành phần con tái sử dụng cho dòng hội thoại & trạng thái rỗng
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn render_thread_row(
    store: &Entity<AppStore>,
    thread: &api::Thread,
    active: bool,
    label_colors: &[String],
    id_prefix: &'static str,
    from_search: bool,
    pal: Palette,
    lang: Lang,
    cx: &mut App,
) -> AnyElement {
    let tid = thread.id.clone();
    let time = fmt_rel_time(thread.last_ts, lang);

    let sender_prefix = if thread.last.is_empty() || thread.oa {
        String::new()
    } else if thread.last_mine {
        t(lang, "Bạn: ", "You: ").to_string()
    } else if thread.group && !thread.last_sender.is_empty() {
        format!("{}: ", short_sender_name(&thread.last_sender))
    } else {
        String::new()
    };

    // Chống trùng lặp tiền tố người gửi (vd "Bạn: Bạn: ..." ở My Documents / 1-1
    // hoặc "Vinh: Võ Như Vinh: ..." ở nhóm) — gọt sạch TRƯỚC khi nhận diện `preview_parts`
    // để icon loại tin (`[Ảnh]`, `[Tệp]`...) luôn đồng nhất trước và sau khi bấm chọn hội thoại.
    let stripped_last = {
        let mut p = thread.last.clone();
        if !sender_prefix.is_empty() {
            loop {
                let mut stripped = false;
                for pat in ["Bạn: ", "You: ", "Bạn:", "You:"] {
                    if let Some(rest) = p.strip_prefix(pat) {
                        p = rest.trim_start().to_string();
                        stripped = true;
                        break;
                    }
                }
                if !stripped && thread.group && !thread.last_sender.is_empty() {
                    let full_s = thread.last_sender.trim();
                    let short_s = short_sender_name(full_s);
                    for name in [full_s, short_s.as_str()] {
                        if !name.is_empty() {
                            let pref_sp = format!("{name}: ");
                            let pref_raw = format!("{name}:");
                            if let Some(rest) = p
                                .strip_prefix(&pref_sp)
                                .or_else(|| p.strip_prefix(&pref_raw))
                            {
                                p = rest.trim_start().to_string();
                                stripped = true;
                                break;
                            }
                        }
                    }
                }
                if !stripped {
                    break;
                }
            }
        }
        p
    };

    let preview_icon = preview_parts(&stripped_last).map(|(ic, _)| preview_icon_kind(ic));
    let preview = if stripped_last.is_empty() {
        if thread.group {
            t(lang, "Nhóm", "Group").to_string()
        } else {
            t(lang, "Chưa có tin nhắn", "No messages yet").to_string()
        }
    } else if let Some(loc) = localize_preview(&stripped_last, lang) {
        loc.to_string()
    } else {
        stripped_last
    };

    let is_online = !thread.group
        && !thread.oa
        && !thread.cloud
        && matches!(thread.presence.as_str(), "online" | "1");
    let has_unread = thread.unread > 0 && !active;

    let avatar_el = render_thread_avatar(store, thread, is_online, pal, cx);
    let st_profile = store.clone();
    let tid_av = tid.clone();
    let avatar_btn = div()
        .id(ElementId::Name(SharedString::from(format!(
            "{id_prefix}-av-{tid}"
        ))))
        .flex_shrink_0()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            social_actions::open_thread_profile(st_profile.clone(), tid_av.clone(), cx);
        })
        .child(avatar_el);

    // Hàng 1: Tên (13.5px) + OA/Ghim + Thời gian (10.5px faint) khớp 1:1 `.tname`/`.ttime` trên `main`
    let name_color = if (active || has_unread) && pal.is_dark {
        hex(0xffffff)
    } else if pal.is_dark {
        hex(0xdde6f5)
    } else {
        pal.text
    };
    let mut name_row = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(5.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(13.5))
                .font_weight(if has_unread {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(name_color)
                .truncate()
                .child(thread.name.clone()),
        );

    if thread.oa {
        name_row = name_row.child(
            div()
                .px(px(4.0))
                .py(px(1.0))
                .rounded(px(4.0))
                .bg(hexa(0xf59e0b, 0.16))
                .text_size(px(10.5))
                .font_weight(FontWeight::BOLD)
                .text_color(pal.amber)
                .flex_shrink_0()
                .child("OA"),
        );
    }
    if thread.pinned {
        name_row = name_row.child(icon(IconKind::Pin, 11.5, pal.accent_fg));
    }
    if !time.is_empty() {
        name_row = name_row.child(
            div()
                .flex_shrink_0()
                .text_size(px(10.5))
                .text_color(if has_unread { pal.accent_fg } else { pal.faint })
                .child(time),
        );
    }

    // Hàng 2: Chấm nhãn phân loại + Icon loại tin + Nội dung xem trước (12.5px) + Mute/Hidden + Huy hiệu chưa đọc
    let mut sub_row = div().w_full().flex().items_center().gap(px(5.0));

    for col in label_colors {
        sub_row = sub_row.child(
            div()
                .size(px(7.0))
                .rounded_full()
                .flex_shrink_0()
                .bg(parse_hex_color(col, pal.accent)),
        );
    }

    if let Some(ico) = preview_icon {
        sub_row = sub_row.child(icon(ico, 12.0, pal.muted));
    }

    let preview_full = if sender_prefix.is_empty() {
        preview
    } else {
        format!("{sender_prefix}{preview}")
    };
    sub_row = sub_row.child(render_inline_preview_text(
        store,
        &preview_full,
        12.5,
        if has_unread { pal.text2 } else { pal.muted },
        if has_unread {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        },
        cx,
    ));

    if thread.muted {
        sub_row = sub_row.child(icon(IconKind::Mute, 12.0, pal.faint));
    }
    if thread.hidden {
        sub_row = sub_row.child(icon(IconKind::EyeOff, 12.0, pal.amber));
    }
    if has_unread {
        let unread_label = format_unread_pill(thread.unread);
        let (bg, fg) = if thread.muted {
            (pal.surface3, pal.muted)
        } else {
            (pal.badge, hex(0xffffff))
        };
        sub_row = sub_row.child(count_badge(unread_label, bg, fg, !thread.muted));
    }

    let mut meta_col = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.0))
        .child(name_row)
        .child(sub_row);

    // Hàng 3 (tùy chọn): Reaction mới nhất (chỉ hiện khi chưa mở xem hội thoại đó)
    if let Some((ricon, rwho)) = thread.last_reaction.as_ref().filter(|_| !active) {
        meta_col = meta_col.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(render_mini_reaction_glyph(store, ricon, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.0))
                        .text_color(pal.muted)
                        .truncate()
                        .child(rwho.clone()),
                ),
        );
    }

    let row_bg = if active {
        pal.accent_soft
    } else {
        gpui::transparent_black()
    };
    let row_border = if active {
        if pal.is_dark {
            hexa(0x3f9bff, 0.28)
        } else {
            hexa(0x0068ff, 0.24)
        }
    } else {
        gpui::transparent_black()
    };
    let hover_bg = if active {
        pal.accent_soft
    } else if pal.is_dark {
        hexa(0xffffff, 0.045)
    } else {
        pal.surface2
    };

    let st_left = store.clone();
    let tid_left = tid.clone();
    let st_right = store.clone();
    let tid_right = tid.clone();

    div()
        .w_full()
        .h(px(THREAD_ROW_HEIGHT_PX))
        .flex_shrink_0()
        .overflow_hidden()
        .px(px(7.0))
        .py(px(1.0))
        .child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{id_prefix}-{tid}"
                ))))
                .w_full()
                .h_full()
                .overflow_hidden()
                .px(px(9.0))
                .rounded(px(11.0))
                .bg(row_bg)
                .border_1()
                .border_color(row_border)
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    st_left.update(cx, |s, cx| {
                        s.thread_menu = None;
                        if from_search {
                            push_recent_search(s, tid_left.clone());
                            s.search_open = false;
                            s.search.clear();
                            s.pin_check_query.clear();
                            s.pin_matched_tids.clear();
                            s.pin_check_gen = s.pin_check_gen.wrapping_add(1);
                            s.search_scope = 0;
                            s.search_msg_filter = None;
                            s.global_msg_search_hits.clear();
                            s.global_msg_search_limit = 20;
                            cx.notify();
                        }
                    });
                    chat_actions::select_thread(st_left.clone(), tid_left.clone(), cx);
                })
                .on_mouse_down(MouseButton::Right, move |ev, _, cx| {
                    cx.stop_propagation();
                    let x = f64::from(ev.position.x);
                    let y = f64::from(ev.position.y);
                    st_right.update(cx, |s, cx| {
                        s.thread_mute_sub = false;
                        s.thread_menu = Some((tid_right.clone(), x, y));
                        cx.notify();
                    });
                })
                .child(avatar_btn)
                .child(meta_col),
        )
        .into_any_element()
}

fn render_thread_avatar(
    store: &Entity<AppStore>,
    thread: &api::Thread,
    is_online: bool,
    pal: Palette,
    cx: &mut App,
) -> AnyElement {
    let avatar_src = thread.avatar.trim();
    let has_group_stack = thread.group
        && avatar_src.is_empty()
        && thread.member_avatars.iter().any(|u| !u.trim().is_empty());

    let core_el: AnyElement = if thread.cloud && avatar_src.is_empty() {
        div()
            .size(px(44.0))
            .rounded_full()
            .bg(pal.accent)
            .flex()
            .items_center()
            .justify_center()
            .child(icon(IconKind::Cloud, 22.0, hex(0xffffff)))
            .into_any_element()
    } else if has_group_stack {
        render_group_avatar(
            store,
            avatar_src,
            &thread.name,
            &thread.member_avatars,
            thread.member,
            44.0,
            pal.bg2,
            pal,
            cx,
        )
    } else {
        render_avatar(
            store,
            avatar_src,
            if thread.oa && avatar_src.is_empty() {
                "OA"
            } else {
                &thread.name
            },
            44.0,
            is_online,
            pal,
            cx,
        )
    };

    let mut wrap = div()
        .relative()
        .size(px(44.0))
        .flex_shrink_0()
        .child(core_el);

    if !is_online {
        if thread.oa {
            wrap = wrap.child(
                div()
                    .absolute()
                    .bottom(px(-1.0))
                    .right(px(-1.0))
                    .size(px(16.0))
                    .rounded_full()
                    .bg(pal.amber)
                    .border_2()
                    .border_color(pal.bg2)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(IconKind::Check, 9.0, hex(0xffffff))),
            );
        } else if thread.group && !has_group_stack {
            wrap = wrap.child(
                div()
                    .absolute()
                    .bottom(px(-1.0))
                    .right(px(-1.0))
                    .size(px(16.0))
                    .rounded_full()
                    .bg(pal.surface3)
                    .border_2()
                    .border_color(pal.bg2)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(IconKind::Users, 9.0, pal.text2)),
            );
        } else if thread.cloud && !avatar_src.is_empty() {
            wrap = wrap.child(
                div()
                    .absolute()
                    .bottom(px(-1.0))
                    .right(px(-1.0))
                    .size(px(16.0))
                    .rounded_full()
                    .bg(pal.accent)
                    .border_2()
                    .border_color(pal.bg2)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(IconKind::Cloud, 9.0, hex(0xffffff))),
            );
        }
    }

    wrap.into_any_element()
}

fn render_strangers_group_row(
    store: &Entity<AppStore>,
    count: usize,
    unread: i64,
    last_ts: i64,
    pal: Palette,
    lang: Lang,
) -> AnyElement {
    let time = fmt_rel_time(last_ts, lang);
    let st = store.clone();

    let mut sub_row = div().w_full().flex().items_center().gap(px(6.0)).child(
        div()
            .flex_1()
            .min_w_0()
            .text_size(px(12.0))
            .text_color(if unread > 0 { pal.text2 } else { pal.muted })
            .truncate()
            .child(format!(
                "{count} · {}",
                t(lang, "Chưa có trong danh bạ", "Not in contacts")
            )),
    );
    if unread > 0 {
        sub_row = sub_row.child(count_badge(
            format_unread_pill(unread),
            pal.badge,
            hex(0xffffff),
            true,
        ));
    }

    let hover_bg = if pal.is_dark {
        hexa(0xffffff, 0.045)
    } else {
        pal.surface2
    };

    div()
        .w_full()
        .h(px(THREAD_ROW_HEIGHT_PX))
        .px(px(7.0))
        .py(px(1.0))
        .child(
            div()
                .id("sidebar-strangers-group-row")
                .w_full()
                .h_full()
                .px(px(9.0))
                .rounded(px(11.0))
                .border_1()
                .border_color(gpui::transparent_black())
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    st.update(cx, |s, cx| {
                        s.thread_menu = None;
                        s.stranger_filter = true;
                        cx.notify();
                    });
                })
                .child(
                    div()
                        .size(px(44.0))
                        .rounded_full()
                        .bg(hexa(0xf59e0b, 0.16))
                        .border_1()
                        .border_color(hexa(0xf59e0b, 0.35))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(icon(IconKind::Users, 20.0, pal.amber)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.text)
                                        .truncate()
                                        .child(t(lang, "Tin nhắn từ người lạ", "Stranger messages")),
                                )
                                .children((!time.is_empty()).then(|| {
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(11.0))
                                        .text_color(pal.muted)
                                        .child(time)
                                })),
                        )
                        .child(sub_row),
                ),
        )
        .into_any_element()
}

fn render_mini_reaction_glyph(
    store: &Entity<AppStore>,
    code: &str,
    cx: &mut App,
) -> AnyElement {
    crate::ui::reaction::render_reaction_glyph_for_store(store, code, 14.0, cx)
}

fn filter_chip_el(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    dot_color: Option<Hsla>,
    active: bool,
    pal: Palette,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut chip = div()
        .id(id)
        .px(px(8.0))
        .py(px(4.0))
        .rounded_full()
        .bg(if active {
            pal.accent_soft
        } else {
            pal.surface2
        })
        .border_1()
        .border_color(if active { pal.accent } else { pal.border })
        .flex()
        .items_center()
        .gap(px(5.0))
        .text_size(px(11.5))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if active { pal.accent_fg } else { pal.text2 })
        .cursor_pointer()
        .hover(move |s| s.bg(pal.surface3))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        });

    if let Some(c) = dot_color {
        chip = chip.child(div().size(px(7.0)).rounded_full().bg(c).flex_shrink_0());
    }
    chip.child(label.into()).into_any_element()
}

fn section_title(label: impl Into<SharedString>, pal: Palette) -> AnyElement {
    div()
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(pal.muted)
        .child(label.into())
        .into_any_element()
}

fn centered_note(label: impl Into<SharedString>, pal: Palette) -> AnyElement {
    div()
        .w_full()
        .px(px(16.0))
        .py(px(28.0))
        .text_size(px(12.5))
        .text_color(pal.muted)
        .text_center()
        .child(label.into())
        .into_any_element()
}

fn render_skeleton_rows(count: usize, pal: Palette) -> AnyElement {
    let mut col = div().w_full().flex().flex_col().p(px(10.0)).gap(px(10.0));
    for _ in 0..count {
        col = col.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(div().size(px(42.0)).rounded_full().bg(pal.surface2).flex_shrink_0())
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(div().w(px(130.0)).h(px(11.0)).rounded(px(5.0)).bg(pal.surface2))
                        .child(div().w_full().h(px(9.0)).rounded(px(5.0)).bg(pal.surface)),
                ),
        );
    }
    col.into_any_element()
}

fn render_threads_empty_state(
    stranger_mode: bool,
    tab_other: bool,
    no_threads_at_all: bool,
    pal: Palette,
    lang: Lang,
) -> AnyElement {
    let title = if stranger_mode {
        t(lang, "Không có tin nhắn từ người lạ", "No stranger messages")
    } else if no_threads_at_all {
        t(lang, "Chưa có hội thoại", "No conversations yet")
    } else if tab_other {
        t(lang, "Không có tin nhắn khác", "No other messages")
    } else {
        t(lang, "Không có hội thoại khớp", "No matching conversations")
    };
    let sub = if stranger_mode {
        t(
            lang,
            "Tin nhắn từ người chưa có trong danh bạ sẽ xuất hiện ở đây.",
            "Messages from people not in your contacts will appear here.",
        )
    } else if tab_other {
        t(
            lang,
            "Hội thoại chuyển sang Khác sẽ xuất hiện ở đây.",
            "Archived conversations will appear here.",
        )
    } else if no_threads_at_all {
        t(
            lang,
            "Bắt đầu trò chuyện mới hoặc đồng bộ lịch sử từ điện thoại.",
            "Start a new chat or sync history from your phone.",
        )
    } else {
        t(
            lang,
            "Thử xoá bộ lọc chưa đọc hoặc thẻ phân loại hiện tại.",
            "Try clearing the unread or label filter.",
        )
    };

    let logo_el: AnyElement = if let Some(logo) = media_cache::zagi_logo() {
        img(ImageSource::Render(logo))
            .size(px(44.0))
            .rounded(px(11.0))
            .object_fit(ObjectFit::Cover)
            .opacity(0.8)
            .into_any_element()
    } else {
        div()
            .size(px(44.0))
            .rounded(px(11.0))
            .bg(pal.surface2)
            .flex()
            .items_center()
            .justify_center()
            .child(icon(IconKind::Chat, 22.0, pal.faint))
            .into_any_element()
    };

    div()
        .w_full()
        .flex_1()
        .px(px(22.0))
        .py(px(36.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .child(logo_el)
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.text2)
                .text_center()
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.muted)
                .text_center()
                .child(sub),
        )
        .into_any_element()
}

fn render_icon_empty_state(
    kind: IconKind,
    title: &'static str,
    sub: &'static str,
    pal: Palette,
) -> AnyElement {
    div()
        .w_full()
        .px(px(20.0))
        .py(px(42.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .child(
            div()
                .size(px(46.0))
                .rounded_full()
                .bg(pal.surface2)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(kind, 22.0, pal.faint)),
        )
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.text2)
                .text_center()
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.muted)
                .text_center()
                .child(sub),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Kiểm thử đơn vị bộ lọc hội thoại & mã PIN ẩn trò chuyện
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(hidden: bool, muted: bool, archived: bool) -> api::Thread {
        api::Thread {
            hidden,
            muted,
            archived,
            ..Default::default()
        }
    }

    #[test]
    fn uu_tien_khac_phan_loai_dung() {
        assert!(!is_other_thread(&thread(false, false, false)));
        // Tắt thông báo KHÔNG đẩy sang Khác — chỉ archived mới vào Khác.
        assert!(!is_other_thread(&thread(false, true, false)));
        assert!(is_other_thread(&thread(false, false, true)));
        assert!(is_other_thread(&thread(true, true, true)));
    }

    #[test]
    fn sidebar_chi_hien_hoi_thoai_co_hoat_dong_hoac_ghim() {
        let idle_friend = api::Thread {
            id: "u1".into(),
            name: "Bạn chưa nhắn".into(),
            ..Default::default()
        };
        assert!(!is_active_conversation(&idle_friend, None));
        assert!(is_active_conversation(&idle_friend, Some("u1")));

        let pinned_only = api::Thread {
            id: "u2".into(),
            pinned: true,
            ..Default::default()
        };
        assert!(is_active_conversation(&pinned_only, None));

        let phantom = api::Thread {
            id: "u3".into(),
            last_ts: 1700000000000,
            last: "   ".into(),
            ..Default::default()
        };
        assert!(!is_active_conversation(&phantom, None));
        assert!(is_active_conversation(&phantom, Some("u3")));

        let real_msg = api::Thread {
            id: "u3b".into(),
            last_ts: 1700000000000,
            last: "Xin chào".into(),
            ..Default::default()
        };
        assert!(is_active_conversation(&real_msg, None));

        let unread_only = api::Thread {
            id: "u3c".into(),
            unread: 2,
            ..Default::default()
        };
        assert!(is_active_conversation(&unread_only, None));

        let cloud = api::Thread {
            id: "u4".into(),
            cloud: true,
            ..Default::default()
        };
        assert!(is_active_conversation(&cloud, None));
        assert!(thread_matches_search_query(&cloud, "my document", true));
        assert!(thread_matches_search_query(&cloud, "my documents", true));
        assert!(thread_matches_search_query(&cloud, "cloud cua toi", true));
        assert!(thread_matches_search_query(&cloud, "truyen file", true));
        assert!(!thread_matches_search_query(&cloud, "nguyen van a", true));
    }

    #[test]
    fn phan_loai_nguoi_la_chinh_xac() {
        let stranger = api::Thread {
            id: "s1".into(),
            last: "Chào bạn".into(),
            ..Default::default()
        };
        assert!(is_stranger_thread(&stranger));

        assert!(!is_stranger_thread(&api::Thread {
            is_friend: true,
            ..stranger.clone()
        }));
        assert!(!is_stranger_thread(&api::Thread {
            group: true,
            ..stranger.clone()
        }));
        assert!(!is_stranger_thread(&api::Thread {
            oa: true,
            ..stranger.clone()
        }));
        assert!(!is_stranger_thread(&api::Thread {
            cloud: true,
            ..stranger.clone()
        }));
        assert!(!is_stranger_thread(&api::Thread {
            pinned: true,
            ..stranger.clone()
        }));
        assert!(!is_stranger_thread(&api::Thread {
            archived: true,
            ..stranger.clone()
        }));
        assert!(!is_stranger_thread(&api::Thread {
            hidden: true,
            ..stranger.clone()
        }));
    }

    #[test]
    fn nhom_nguoi_la_chen_dung_vi_tri_sau_ghim_theo_thoi_gian() {
        let pinned_old = api::Thread {
            id: "p1".into(),
            is_friend: true,
            pinned: true,
            last: "Ghim".into(),
            last_ts: 100,
            ..Default::default()
        };
        let friend_new = api::Thread {
            id: "f1".into(),
            is_friend: true,
            last: "Mới".into(),
            last_ts: 500,
            ..Default::default()
        };
        let stranger_a = api::Thread {
            id: "s1".into(),
            is_friend: false,
            last: "Lạ 1".into(),
            last_ts: 400,
            unread: 2,
            ..Default::default()
        };
        let stranger_b = api::Thread {
            id: "s2".into(),
            is_friend: false,
            last: "Lạ 2".into(),
            last_ts: 250,
            unread: 1,
            ..Default::default()
        };
        let friend_old = api::Thread {
            id: "f2".into(),
            is_friend: true,
            last: "Cũ".into(),
            last_ts: 200,
            ..Default::default()
        };

        let pool = vec![
            pinned_old.clone(),
            friend_new.clone(),
            stranger_a.clone(),
            stranger_b.clone(),
            friend_old.clone(),
        ];

        let entries = build_sidebar_entries(&pool, false, false, false, false, None);
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0], SidebarEntry::Thread(pinned_old.clone()));
        assert_eq!(entries[1], SidebarEntry::Thread(friend_new.clone()));
        assert_eq!(
            entries[2],
            SidebarEntry::StrangersGroup {
                count: 2,
                unread: 3,
                last_ts: 400,
            }
        );
        assert_eq!(entries[3], SidebarEntry::Thread(friend_old.clone()));

        let unsorted_pool = vec![
            pinned_old.clone(),
            stranger_b.clone(),
            friend_new.clone(),
            stranger_a.clone(),
        ];
        let stranger_only = build_sidebar_entries(&unsorted_pool, false, true, false, false, None);
        assert_eq!(
            stranger_only,
            vec![
                SidebarEntry::Thread(stranger_a.clone()),
                SidebarEntry::Thread(stranger_b.clone()),
            ]
        );

        let newest_stranger = api::Thread {
            id: "s3".into(),
            is_friend: false,
            last: "Mới nhất".into(),
            last_ts: 999,
            unread: 1,
            ..Default::default()
        };
        let top_entries = build_sidebar_entries(
            &[pinned_old.clone(), friend_new.clone(), newest_stranger],
            false,
            false,
            false,
            false,
            None,
        );
        assert_eq!(top_entries.len(), 3);
        assert_eq!(top_entries[0], SidebarEntry::Thread(pinned_old));
        assert_eq!(
            top_entries[1],
            SidebarEntry::StrangersGroup {
                count: 1,
                unread: 1,
                last_ts: 999,
            }
        );
        assert_eq!(top_entries[2], SidebarEntry::Thread(friend_new));

        let unread_entries = build_sidebar_entries(&pool, false, false, true, false, None);
        assert_eq!(
            unread_entries,
            vec![
                SidebarEntry::Thread(stranger_a),
                SidebarEntry::Thread(stranger_b),
            ]
        );

        let grp_thread = api::Thread {
            id: "g1".into(),
            group: true,
            last: "Hello group".into(),
            last_ts: 500,
            label_ids: vec![2],
            ..Default::default()
        };
        let dm_thread = api::Thread {
            id: "u1".into(),
            is_friend: true,
            last: "Hi".into(),
            last_ts: 600,
            label_ids: vec![1],
            ..Default::default()
        };
        let grp_only = build_sidebar_entries(
            &[dm_thread.clone(), grp_thread.clone()],
            false,
            false,
            false,
            true,
            None,
        );
        assert_eq!(grp_only, vec![SidebarEntry::Thread(grp_thread.clone())]);
        let label_only = build_sidebar_entries(
            &[dm_thread, grp_thread.clone()],
            false,
            false,
            false,
            false,
            Some(2),
        );
        assert_eq!(label_only, vec![SidebarEntry::Thread(grp_thread)]);
    }

    #[test]
    fn preview_placeholder_co_icon_dung_loai() {
        assert_eq!(preview_parts("[Sticker]"), Some(("sticker", "Sticker")));
        assert_eq!(preview_parts("[Ảnh]"), Some(("image", "Ảnh")));
        assert_eq!(preview_parts(" [GIF] "), Some(("image", "GIF")));
        assert_eq!(preview_parts("[Tệp]"), Some(("file", "Tệp")));
        assert_eq!(
            preview_parts("[Tin nhắn thoại]"),
            Some(("mic", "Tin nhắn thoại"))
        );
        assert_eq!(preview_parts("Xin chào"), None);
        assert_eq!(preview_parts(""), None);
    }

    #[test]
    fn muted_strangers_do_not_add_to_stranger_unread_count() {
        let s_muted = api::Thread {
            id: "sm1".into(),
            is_friend: false,
            last: "Hi".into(),
            last_ts: 200,
            unread: 4,
            muted: true,
            ..Default::default()
        };
        let s_normal = api::Thread {
            id: "sn1".into(),
            is_friend: false,
            last: "Yo".into(),
            last_ts: 100,
            unread: 2,
            muted: false,
            ..Default::default()
        };

        let entries = build_sidebar_entries(&[s_muted, s_normal], false, false, false, false, None);
        assert!(matches!(
            entries[0],
            SidebarEntry::StrangersGroup {
                count: 2,
                unread: 2,
                last_ts: 200,
            }
        ));
    }

    #[test]
    fn pin_format_validation_strict_four_digits() {
        assert!(is_four_digit_pin("1234"));
        assert!(is_four_digit_pin("0000"));
        assert!(!is_four_digit_pin("123"));
        assert!(!is_four_digit_pin("12345"));
        assert!(!is_four_digit_pin("12a4"));
    }
}
