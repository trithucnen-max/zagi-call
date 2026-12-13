//! Panel Thông tin hội thoại (300px bên phải) & Popup Hồ sơ Cá nhân / Nhóm thuần GPUI.
//!
//! Exports:
//! - `InfoPanelView` (`Entity` implementing `Render`, sở hữu `InputState` cho biệt danh,
//!   đổi tên nhóm, nhắc hẹn, giao việc & tìm kiếm kho lưu trữ).
//! - `render_info_panel(&Entity<InfoPanelView>) -> AnyElement`
//! - `render_person_card(&Entity<AppStore>, &api::GroupMember, &mut Window, &mut App) -> AnyElement`
//! - `render_group_card(&Entity<AppStore>, &mut Window, &mut App) -> AnyElement`

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AsyncApp, Context, Entity, FontWeight, Hsla, MouseButton, MouseDownEvent,
    SharedString, Subscription, Window, div, linear_color_stop, linear_gradient, px,
};
use gpui_component::input::{Input, InputEvent, InputState};

use crate::api;
use crate::app::{
    AppStore, LightboxItem, MsgPreviewModalState, ReminderDetailState, SideCtxMenu, SideCtxTarget,
    SideMediaKind, call_actions, chat_actions, social_actions, spawn_bg,
};
use crate::i18n::{Lang, t};
use crate::ui::common::{
    action_btn, fmt_rel_time, fmt_size, fmt_time, modal_backdrop, pill_badge,
    render_async_img, render_avatar, render_group_avatar,
};
use crate::ui::icons::{IconKind, icon};
use crate::ui::media as m;
use crate::ui::profile;
use crate::ui::theme::{Palette, hex, hexa, palette};

// ---------------------------------------------------------------------------
// Hỗ trợ thuần dùng chung giữa InfoPanelView, GroupCard & PersonCard
// ---------------------------------------------------------------------------

fn current_uid(s: &AppStore) -> String {
    if !s.me.uid.is_empty() {
        s.me.uid.clone()
    } else {
        s.my_uid.clone()
    }
}

fn group_roles(s: &AppStore, group: &api::GroupInfo) -> (bool, bool) {
    let me_uid = current_uid(s);
    if me_uid.is_empty() {
        return (false, false);
    }
    let is_leader = !group.creator_id.is_empty() && group.creator_id == me_uid;
    let is_admin = is_leader
        || group.admin_ids.iter().any(|a| a == &me_uid)
        || group.members.iter().any(|m| m.uid == me_uid && m.admin);
    (is_leader, is_admin)
}

fn same_group_id(a: &str, b: &str) -> bool {
    let na = a.trim().strip_prefix("group/").unwrap_or(a.trim());
    let nb = b.trim().strip_prefix("group/").unwrap_or(b.trim());
    !na.is_empty() && na == nb
}

fn sorted_members(group: &api::GroupInfo) -> Vec<api::GroupMember> {
    let mut seen = std::collections::HashSet::new();
    let mut list: Vec<api::GroupMember> = group
        .members
        .iter()
        .filter(|m| {
            let uid = m.uid.trim();
            (!uid.is_empty() && uid != "0" && seen.insert(uid.to_string()))
                || (uid.is_empty() && !m.name.trim().is_empty())
        })
        .map(|m| {
            let mut gm = m.clone();
            if api::looks_unresolved_uid_name(&gm.name, &gm.uid) || gm.avatar.is_empty() {
                if let Some(mini) = api::cached_user_mini(&gm.uid)
                    .or_else(|| (!gm.global.is_empty()).then(|| api::cached_user_mini(&gm.global)).flatten())
                {
                    if api::looks_unresolved_uid_name(&gm.name, &gm.uid) && !mini.name.is_empty() {
                        gm.name = mini.name;
                    }
                    if gm.avatar.is_empty() && !mini.avatar.is_empty() {
                        gm.avatar = mini.avatar;
                    }
                }
            }
            gm
        })
        .collect();
    list.sort_by(|a, b| {
        let rank = |m: &api::GroupMember| -> u8 {
            if !group.creator_id.is_empty() && m.uid == group.creator_id {
                0
            } else if m.admin || group.admin_ids.iter().any(|id| id == &m.uid) {
                1
            } else if api::looks_unresolved_uid_name(&m.name, &m.uid) {
                3
            } else {
                2
            }
        };
        rank(a).cmp(&rank(b)).then_with(|| a.name.cmp(&b.name))
    });
    list
}

fn ext_badge_color(ext: &str) -> Hsla {
    match ext.to_ascii_uppercase().as_str() {
        "PDF" => hex(0xef4444),
        "DOC" | "DOCX" | "TXT" | "MD" => hex(0x3b82f6),
        "XLS" | "XLSX" | "CSV" => hex(0x22c55e),
        "PPT" | "PPTX" => hex(0xf97316),
        "ZIP" | "RAR" | "7Z" | "TAR" | "GZ" => hex(0xa855f7),
        _ => hex(0x06b6d4),
    }
}

fn ttl_label(ttl_ms: i64, lang: Lang) -> &'static str {
    match ttl_ms {
        0 => t(lang, "Không bao giờ", "Never"),
        1..=86_400_000 => t(lang, "1 ngày", "1 day"),
        86_400_001..=604_800_000 => t(lang, "7 ngày", "7 days"),
        _ => t(lang, "30 ngày", "30 days"),
    }
}

fn photo_hint(kind: &str) -> &'static str {
    let low = kind.to_ascii_lowercase();
    if low == "video" || low == "chat.video.msg" || low == "chat.video" || low.contains("video") {
        "video"
    } else if low == "gif" || low == "chat.gif" {
        "gif"
    } else {
        "image"
    }
}

fn is_video_media(kind: &str, url: &str, href: &str, ms_video: bool) -> bool {
    if ms_video || photo_hint(kind) == "video" {
        return true;
    }
    let check = |s: &str| {
        let base = s.split('?').next().unwrap_or(s).to_ascii_lowercase();
        base.ends_with(".mp4")
            || base.ends_with(".mov")
            || base.ends_with(".webm")
            || base.ends_with(".mkv")
            || base.ends_with(".m4v")
    };
    check(url) || check(href)
}

fn collect_all_links(media: &api::Media, messages: &[api::Message]) -> Vec<api::MediaLink> {
    let mut out: Vec<api::MediaLink> = media
        .links
        .iter()
        .filter(|l| profile::is_user_shared_link(&l.url))
        .cloned()
        .collect();
    for l in profile::extract_links(messages, 64) {
        if !out.iter().any(|x| x.url == l.url) {
            let host = l
                .url
                .trim()
                .split("://")
                .nth(1)
                .unwrap_or(l.url.trim())
                .split('/')
                .next()
                .unwrap_or("")
                .trim_start_matches("www.")
                .to_string();
            let host = if host.is_empty() {
                l.label.clone()
            } else {
                host
            };
            out.push(api::MediaLink {
                url: l.url,
                title: l.label,
                host,
                thumb: String::new(),
                ts: 0,
                msg_id: String::new(),
                cli_id: String::new(),
            });
        }
    }
    out
}

#[derive(Clone, Copy)]
enum CardBtnStyle {
    Primary,
    AccentSoft,
    Ghost,
    Danger,
}

/// Nút hành động chuẩn thẻ Hồ sơ / Nhóm / Sidebar: luôn có icon rõ nét + 1 dòng cân đối.
fn card_icon_btn(
    id: impl Into<gpui::ElementId>,
    ico: IconKind,
    label: &'static str,
    style: CardBtnStyle,
    pal: Palette,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let (bg, hover_bg, fg, border) = match style {
        CardBtnStyle::Primary => (pal.accent, pal.accent2, pal.accent_ink, pal.accent),
        CardBtnStyle::AccentSoft => (
            pal.accent_soft,
            hexa(0x0b7cff, if pal.is_dark { 0.24 } else { 0.16 }),
            pal.accent_fg,
            hexa(0x3f9bff, 0.30),
        ),
        CardBtnStyle::Ghost => (pal.surface2, pal.surface3, pal.text, pal.border),
        CardBtnStyle::Danger => (
            hexa(0xf05d67, if pal.is_dark { 0.12 } else { 0.08 }),
            hexa(0xf05d67, 0.22),
            pal.danger,
            hexa(0xf05d67, 0.28),
        ),
    };
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .h(px(36.0))
        .px(px(11.0))
        .rounded(px(10.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(icon(ico, 14.5, fg))
        .child(label)
        .into_any_element()
}

/// Lớp phủ gradient mịn GPU (smooth linear_gradient) tập trung ở ~50% phần đáy ảnh bìa
/// để phần ảnh phía trên & giữa luôn sắc nét, còn chân ảnh hoà êm vào nền thẻ sau avatar.
fn render_cover_scrim(pal: Palette) -> AnyElement {
    let mid_clear = hexa(0x000000, 0.0);
    div()
        .absolute()
        .top(gpui::relative(0.48))
        .left_0()
        .right_0()
        .bottom_0()
        .bg(linear_gradient(
            180.0,
            linear_color_stop(mid_clear, 0.0),
            linear_color_stop(pal.glass, 1.0),
        ))
        .into_any_element()
}

/// Nền gradient êm dịu khi không có ảnh bìa (hoặc dùng cho thẻ Nhóm — không lấy avatar làm nền).
fn render_clean_header_gradient(pal: Palette, h_px: f32) -> gpui::Div {
    let top_col = if pal.is_dark {
        hex(0x162640)
    } else {
        hex(0xdcebff)
    };
    div()
        .relative()
        .w_full()
        .h(px(h_px))
        .flex_shrink_0()
        .rounded_t(px(13.0))
        .overflow_hidden()
        .bg(linear_gradient(
            180.0,
            linear_color_stop(top_col, 0.0),
            linear_color_stop(pal.glass, 1.0),
        ))
}

fn render_toggle_switch(on: bool, enabled: bool, pal: Palette) -> AnyElement {
    let track_bg = if on { pal.accent } else { pal.surface3 };
    div()
        .w(px(36.0))
        .h(px(20.0))
        .p(px(2.0))
        .rounded_full()
        .bg(track_bg)
        .flex()
        .items_center()
        .when(on, |el| el.justify_end())
        .when(!on, |el| el.justify_start())
        .opacity(if enabled { 1.0 } else { 0.45 })
        .flex_shrink_0()
        .child(div().size(px(16.0)).rounded_full().bg(hex(0xffffff)))
        .into_any_element()
}

fn render_checkbox(checked: bool, enabled: bool, pal: Palette) -> AnyElement {
    div()
        .size(px(18.0))
        .rounded(px(5.0))
        .bg(if checked { pal.accent } else { pal.surface2 })
        .border_1()
        .border_color(if checked { pal.accent } else { pal.border_strong })
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .opacity(if enabled { 1.0 } else { 0.45 })
        .when(checked, |el| {
            el.child(icon(IconKind::Check, 12.0, pal.accent_ink))
        })
        .into_any_element()
}

// ---------------------------------------------------------------------------
// InfoPanelView (300px right collapsible panel)
// ---------------------------------------------------------------------------

pub struct InfoPanelView {
    store: Entity<AppStore>,
    alias_input: Entity<InputState>,
    group_name_input: Entity<InputState>,
    reminder_input: Entity<InputState>,
    todo_input: Entity<InputState>,
    archive_search_input: Entity<InputState>,
    archive_tab: Option<usize>,
    archive_photo_limit: usize,
    collapsed: HashSet<&'static str>,
    editing_name: bool,
    auto_del_ttl: i64,
    auto_del_open: bool,
    auto_del_tid: String,
    group_link: String,
    group_link_busy: bool,
    group_link_tid: String,
    poll_hyd_key: String,
    last_tid: String,
    last_lang: Lang,
    _subs: Vec<Subscription>,
}

impl InfoPanelView {
    pub fn new(store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let lang = store.read(cx).lang();
        let alias_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(lang, "Nhập biệt danh…", "Enter alias…"))
        });
        let group_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(lang, "Tên nhóm mới…", "New group name…"))
        });
        let reminder_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(lang, "Nội dung nhắc hẹn…", "Reminder content…"))
        });
        let todo_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(lang, "Thêm việc cần làm…", "Add a to-do…"))
        });
        let archive_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(lang, "Tìm kiếm…", "Search…"))
        });

        let mut subs = Vec::new();
        subs.push(cx.observe(&store, |this, store, cx| {
            let cur_tid = store.read(cx).active.clone().unwrap_or_default();
            if this.last_tid != cur_tid {
                this.last_tid = cur_tid;
                this.archive_tab = None;
                this.archive_photo_limit = 120;
                this.editing_name = false;
                this.auto_del_open = false;
                this.group_link.clear();
                this.group_link_tid.clear();
            }
            cx.notify();
        }));

        // Đồng bộ input -> AppStore & hỗ trợ Enter submit
        subs.push(cx.subscribe_in(
            &alias_input,
            window,
            |this, state, ev: &InputEvent, _, cx| {
                let val = state.read(cx).value().to_string();
                this.store.update(cx, |s, _| s.alias = val);
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    social_actions::alias_now(this.store.clone(), cx);
                    this.editing_name = false;
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &group_name_input,
            window,
            |this, state, ev: &InputEvent, _, cx| {
                let val = state.read(cx).value().to_string();
                this.store.update(cx, |s, _| s.group_name_draft = val);
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    social_actions::rename_group_now(this.store.clone(), cx);
                    this.editing_name = false;
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &reminder_input,
            window,
            |this, state, ev: &InputEvent, window, cx| {
                let val = state.read(cx).value().to_string();
                this.store.update(cx, |s, _| s.reminder_title = val);
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    social_actions::reminder_now(this.store.clone(), cx);
                    state.update(cx, |inp, cx| inp.set_value("", window, cx));
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &todo_input,
            window,
            |this, state, ev: &InputEvent, window, cx| {
                let val = state.read(cx).value().to_string();
                this.store.update(cx, |s, _| s.todo_draft = val);
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.submit_todo(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &archive_search_input,
            window,
            |_this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));

        let mut collapsed = HashSet::new();
        collapsed.insert("reminders");
        collapsed.insert("todos");

        Self {
            store,
            alias_input,
            group_name_input,
            reminder_input,
            todo_input,
            archive_search_input,
            archive_tab: None,
            archive_photo_limit: 120,
            collapsed,
            editing_name: false,
            auto_del_ttl: 0,
            auto_del_open: false,
            auto_del_tid: String::new(),
            group_link: String::new(),
            group_link_busy: false,
            group_link_tid: String::new(),
            poll_hyd_key: String::new(),
            last_tid: String::new(),
            last_lang: lang,
            _subs: subs,
        }
    }

    fn sync_placeholders(&mut self, lang: Lang, window: &mut Window, cx: &mut Context<Self>) {
        if self.last_lang == lang {
            return;
        }
        self.last_lang = lang;
        self.alias_input.update(cx, |st, cx| {
            st.set_placeholder(t(lang, "Nhập biệt danh…", "Enter alias…"), window, cx);
        });
        self.group_name_input.update(cx, |st, cx| {
            st.set_placeholder(t(lang, "Tên nhóm mới…", "New group name…"), window, cx);
        });
        self.reminder_input.update(cx, |st, cx| {
            st.set_placeholder(
                t(lang, "Nội dung nhắc hẹn…", "Reminder content…"),
                window,
                cx,
            );
        });
        self.todo_input.update(cx, |st, cx| {
            st.set_placeholder(t(lang, "Thêm việc cần làm…", "Add a to-do…"), window, cx);
        });
        self.archive_search_input.update(cx, |st, cx| {
            st.set_placeholder(t(lang, "Tìm kiếm…", "Search…"), window, cx);
        });
    }

    fn submit_todo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let content = self.todo_input.read(cx).value().trim().to_string();
        if content.is_empty() {
            return;
        }
        let tid = self.store.read(cx).active.clone();
        social_actions::todo_create_now(self.store.clone(), content, tid, cx);
        self.todo_input
            .update(cx, |inp, cx| inp.set_value("", window, cx));
    }

    fn fetch_auto_delete_if_needed(&mut self, tid: &str, cx: &mut Context<Self>) {
        if tid.is_empty() || self.auto_del_tid == tid {
            return;
        }
        self.auto_del_tid = tid.to_string();
        let tid_bg = tid.to_string();
        let tid_check = tid.to_string();
        cx.spawn(async move |this, cx| {
            let ttl = spawn_bg(async move { api::get_auto_delete_ttl(&tid_bg).await })
                .await
                .unwrap_or(0);
            let _ = this.update(cx, |view, cx| {
                if view.auto_del_tid == tid_check {
                    view.auto_del_ttl = ttl;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn run_group_link_action(&mut self, gid: String, action: &'static str, cx: &mut Context<Self>) {
        if self.group_link_busy || gid.is_empty() {
            return;
        }
        self.group_link_busy = true;
        self.group_link_tid = gid.clone();
        cx.notify();
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let gid_bg = gid.clone();
            let res = spawn_bg(async move { api::group_link(&gid_bg, action).await })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |view, cx| {
                view.group_link_busy = false;
                let lang = store.read(cx).lang();
                match res {
                    Ok(link) => match action {
                        "disable" => {
                            view.group_link.clear();
                            store.update(cx, |s, cx| {
                                s.show_toast(
                                    t(
                                        lang,
                                        "Đã tắt link tham gia nhóm",
                                        "Disabled group invite link",
                                    ),
                                    false,
                                    cx,
                                );
                            });
                        }
                        "new" => {
                            view.group_link = link;
                            store.update(cx, |s, cx| {
                                s.show_toast(
                                    t(
                                        lang,
                                        "Đã tạo link tham gia mới",
                                        "Created new group invite link",
                                    ),
                                    false,
                                    cx,
                                );
                            });
                        }
                        _ => {
                            if link.is_empty() {
                                store.update(cx, |s, cx| {
                                    s.show_toast(
                                        t(
                                            lang,
                                            "Nhóm chưa bật link tham gia",
                                            "Group invite link is not enabled",
                                        ),
                                        false,
                                        cx,
                                    );
                                });
                            } else {
                                view.group_link = link;
                            }
                        }
                    },
                    Err(e) => {
                        store.update(cx, |s, cx| s.show_toast(e, true, cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_photo_grid_3col(
        &self,
        photos: &[api::MediaPhoto],
        limit: usize,
        pal: Palette,
        cx: &mut App,
    ) -> AnyElement {
        let slice = &photos[..photos.len().min(limit)];
        let mut col = div().flex().flex_col().gap(px(5.0));
        for (row_i, chunk) in slice.chunks(3).enumerate() {
            let mut row = div().flex().items_center().gap(px(5.0));
            for (ci, p) in chunk.iter().enumerate() {
                let idx = row_i * 3 + ci;
                let hint = photo_hint(&p.kind);
                let ms = m::media_src(hint, &p.thumb, &p.url, &p.href);
                let preview = if ms.preview.is_empty() {
                    ms.full.clone()
                } else {
                    ms.preview.clone()
                };
                let is_vid = is_video_media(&p.kind, &p.url, &p.href, ms.video);
                let mut clicked = LightboxItem::media(ms.full.clone(), preview.clone(), is_vid);
                clicked.msg_id = p.msg_id.clone();
                clicked.cli_id = p.cli_id.clone();
                clicked.ts = p.ts;
                let st_lb = self.store.clone();
                let st_rctx = self.store.clone();
                let ctx_url = ms.full;
                let ctx_thumb = preview.clone();
                let ctx_mid = p.msg_id.clone();
                let ctx_cid = p.cli_id.clone();
                let ctx_ts = p.ts;

                let mut cell = div()
                    .id(SharedString::from(format!("info-ph-{idx}")))
                    .relative()
                    .w(px(86.0))
                    .h(px(86.0))
                    .rounded(px(8.0))
                    .overflow_hidden()
                    .bg(pal.surface2)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Right, move |ev, _, cx| {
                        cx.stop_propagation();
                        let x = f32::from(ev.position.x) as f64;
                        let y = f32::from(ev.position.y) as f64;
                        let u = ctx_url.clone();
                        let th = ctx_thumb.clone();
                        let mid = ctx_mid.clone();
                        let cid = ctx_cid.clone();
                        st_rctx.update(cx, |s, cx| {
                            let tid = s.active.clone().unwrap_or_default();
                            s.close_popovers();
                            s.side_ctx = Some(SideCtxMenu {
                                target: SideCtxTarget::MediaItem {
                                    kind: if is_vid {
                                        SideMediaKind::Video
                                    } else {
                                        SideMediaKind::Photo
                                    },
                                    url: u,
                                    thumb: th,
                                    title: String::new(),
                                    local_path: String::new(),
                                    thread_id: tid,
                                    msg_id: mid,
                                    cli_id: cid,
                                    ts: ctx_ts,
                                    from_lightbox: false,
                                },
                                x,
                                y,
                            });
                            cx.notify();
                        });
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        chat_actions::open_media_lightbox(st_lb.clone(), clicked.clone(), cx);
                    })
                    .child(render_async_img(
                        &self.store,
                        &preview,
                        160,
                        0,
                        86.0,
                        86.0,
                        8.0,
                        pal,
                        cx,
                    ));

                if is_vid {
                    cell = cell.child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(hexa(0x000000, 0.16))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .size(px(32.0))
                                    .rounded_full()
                                    .bg(hexa(0x000000, 0.62))
                                    .border_1()
                                    .border_color(hexa(0xffffff, 0.85))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .pl(px(2.0))
                                    .child(icon(IconKind::Play, 14.0, hex(0xffffff))),
                            ),
                    );
                } else if hint == "gif" {
                    cell = cell.child(
                        div()
                            .absolute()
                            .bottom(px(4.0))
                            .right(px(4.0))
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(hexa(0x000000, 0.70))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(hex(0xffffff))
                            .child("GIF"),
                    );
                }
                row = row.child(cell);
            }
            col = col.child(row);
        }
        col.into_any_element()
    }

    fn render_file_row(
        &self,
        idx: usize,
        f: &api::MediaFile,
        saved_files: &HashMap<String, String>,
        downloading: &HashSet<String>,
        lang: Lang,
        pal: Palette,
    ) -> AnyElement {
        let ext = if f.ext.is_empty() {
            "FILE"
        } else {
            f.ext.as_str()
        };
        let badge_bg = ext_badge_color(ext);
        let date_lbl = fmt_rel_time(f.ts, lang);
        let name_hint = m::file_name_hint("file", &f.title, &f.href);
        let local_p = saved_files
            .get(&f.href)
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| f.local_path.clone());
        let is_saved = f.synced || !local_p.is_empty();
        let is_dl = downloading.contains(&f.href);

        let st_open = self.store.clone();
        let url_open = f.href.clone();
        let name_open = name_hint.clone();
        let local_open = local_p.clone();

        let st_cloud = self.store.clone();
        let url_cloud = f.href.clone();
        let name_cloud = name_hint.clone();
        let mid_cloud = f.msg_id.clone();
        let cid_cloud = f.cli_id.clone();

        let st_dl = self.store.clone();
        let url_dl = f.href.clone();
        let name_dl = name_hint.clone();

        let st_rctx = self.store.clone();
        let url_rctx = f.href.clone();
        let title_rctx = name_hint;
        let local_rctx = local_p;
        let mid_rctx = f.msg_id.clone();
        let cid_rctx = f.cli_id.clone();
        let ts_rctx = f.ts;

        let mut meta_sub = div()
            .flex()
            .items_center()
            .gap(px(5.0))
            .text_size(px(11.0))
            .text_color(pal.muted);

        let sz = fmt_size(f.size);
        if !sz.is_empty() {
            meta_sub = meta_sub.child(sz);
        }
        if is_dl {
            meta_sub = meta_sub.child(t(lang, "Đang tải…", "Downloading…"));
        } else if is_saved {
            meta_sub = meta_sub.child(icon(IconKind::Check, 11.0, pal.green));
        }
        if !date_lbl.is_empty() {
            meta_sub = meta_sub.child(format!("· {date_lbl}"));
        }

        let mut acts = div().flex().items_center().gap(px(3.0)).flex_shrink_0();
        if !url_cloud.is_empty() {
            acts = acts.child(
                div()
                    .id(SharedString::from(format!("info-fcloud-{idx}")))
                    .size(px(24.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        chat_actions::save_media_item_to_cloud_now(
                            st_cloud.clone(),
                            String::new(),
                            mid_cloud.clone(),
                            cid_cloud.clone(),
                            url_cloud.clone(),
                            name_cloud.clone(),
                            cx,
                        );
                    })
                    .child(icon(IconKind::Cloud, 12.0, pal.muted)),
            );
        }
        if !url_dl.is_empty() && !is_dl {
            acts = acts.child(
                div()
                    .id(SharedString::from(format!("info-fdl-{idx}")))
                    .size(px(24.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(t(
                            lang,
                            "Lưu về máy…",
                            "Save as…",
                        ))
                        .build(window, cx)
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        chat_actions::download_file_save_as(
                            st_dl.clone(),
                            url_dl.clone(),
                            name_dl.clone(),
                            cx,
                        );
                    })
                    .child(icon(IconKind::Download, 12.0, pal.muted)),
            );
        }

        div()
            .id(SharedString::from(format!("info-file-{idx}")))
            .w_full()
            .px(px(8.0))
            .py(px(7.0))
            .rounded(px(9.0))
            .bg(pal.surface2)
            .border_1()
            .border_color(pal.border)
            .flex()
            .items_center()
            .gap(px(9.0))
            .cursor_pointer()
            .hover(move |s| s.bg(pal.surface3))
            .on_mouse_down(MouseButton::Right, move |ev, _, cx| {
                cx.stop_propagation();
                let x = f32::from(ev.position.x) as f64;
                let y = f32::from(ev.position.y) as f64;
                let u = url_rctx.clone();
                let ti = title_rctx.clone();
                let lp = local_rctx.clone();
                let mid = mid_rctx.clone();
                let cid = cid_rctx.clone();
                st_rctx.update(cx, |s, cx| {
                    let tid = s.active.clone().unwrap_or_default();
                    s.close_popovers();
                    s.side_ctx = Some(SideCtxMenu {
                        target: SideCtxTarget::MediaItem {
                            kind: SideMediaKind::File,
                            url: u,
                            thumb: String::new(),
                            title: ti,
                            local_path: lp,
                            thread_id: tid,
                            msg_id: mid,
                            cli_id: cid,
                            ts: ts_rctx,
                            from_lightbox: false,
                        },
                        x,
                        y,
                    });
                    cx.notify();
                });
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if is_saved || !url_open.is_empty() {
                    chat_actions::open_or_download_file(
                        st_open.clone(),
                        url_open.clone(),
                        name_open.clone(),
                        local_open.clone(),
                        true,
                        cx,
                    );
                }
            })
            .child(
                div()
                    .w(px(34.0))
                    .h(px(34.0))
                    .rounded(px(8.0))
                    .bg(badge_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(hex(0xffffff))
                    .child(ext.chars().take(4).collect::<String>()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text)
                            .truncate()
                            .child(f.title.clone()),
                    )
                    .child(meta_sub),
            )
            .child(acts)
            .into_any_element()
    }

    fn render_link_row(
        &self,
        idx: usize,
        l: &api::MediaLink,
        lang: Lang,
        pal: Palette,
        cx: &mut App,
    ) -> AnyElement {
        let url_open = l.url.clone();
        let st_rctx = self.store.clone();
        let url_rctx = l.url.clone();
        let title_rctx = l.title.clone();
        let thumb_rctx = l.thumb.clone();
        let mid_rctx = l.msg_id.clone();
        let cid_rctx = l.cli_id.clone();
        let ts_rctx = l.ts;
        let host = if l.host.is_empty() {
            l.url.clone()
        } else {
            l.host.clone()
        };
        let date_lbl = fmt_rel_time(l.ts, lang);

        let leading: AnyElement = if !l.thumb.is_empty() {
            render_async_img(&self.store, &l.thumb, 64, 0, 32.0, 32.0, 7.0, pal, cx)
        } else {
            div()
                .size(px(32.0))
                .rounded(px(7.0))
                .bg(pal.accent_soft)
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(icon(IconKind::Link, 14.0, pal.accent_fg))
                .into_any_element()
        };

        div()
            .id(SharedString::from(format!("info-link-{idx}")))
            .w_full()
            .px(px(8.0))
            .py(px(7.0))
            .rounded(px(9.0))
            .bg(pal.surface2)
            .border_1()
            .border_color(pal.border)
            .flex()
            .items_center()
            .gap(px(9.0))
            .cursor_pointer()
            .hover(move |s| s.bg(pal.surface3))
            .on_mouse_down(MouseButton::Right, move |ev, _, cx| {
                cx.stop_propagation();
                let x = f32::from(ev.position.x) as f64;
                let y = f32::from(ev.position.y) as f64;
                let u = url_rctx.clone();
                let ti = title_rctx.clone();
                let th = thumb_rctx.clone();
                let mid = mid_rctx.clone();
                let cid = cid_rctx.clone();
                st_rctx.update(cx, |s, cx| {
                    let tid = s.active.clone().unwrap_or_default();
                    s.close_popovers();
                    s.side_ctx = Some(SideCtxMenu {
                        target: SideCtxTarget::MediaItem {
                            kind: SideMediaKind::Link,
                            url: u,
                            thumb: th,
                            title: ti,
                            local_path: String::new(),
                            thread_id: tid,
                            msg_id: mid,
                            cli_id: cid,
                            ts: ts_rctx,
                            from_lightbox: false,
                        },
                        x,
                        y,
                    });
                    cx.notify();
                });
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                crate::app::open_external(&url_open);
            })
            .child(leading)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text)
                            .truncate()
                            .child(l.title.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(px(11.0))
                            .child(
                                div()
                                    .text_color(pal.accent_fg)
                                    .truncate()
                                    .child(host),
                            )
                            .when(!date_lbl.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_color(pal.muted)
                                        .flex_shrink_0()
                                        .child(format!("· {date_lbl}")),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_archive_view(
        &mut self,
        atab: usize,
        media: &api::Media,
        all_links: &[api::MediaLink],
        saved_files: &HashMap<String, String>,
        downloading: &HashSet<String>,
        lang: Lang,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let q = self.archive_search_input.read(cx).value().trim().to_lowercase();
        let st_close = self.store.clone();
        let view_back = cx.entity().clone();

        let header = div()
            .w_full()
            .h(px(58.0))
            .px(px(12.0))
            .border_b_1()
            .border_color(pal.border)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .id("info-arch-back")
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(6.0))
                    .py(px(4.0))
                    .rounded(px(7.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_click(move |_, _, cx| {
                        view_back.update(cx, |this, cx| {
                            this.archive_tab = None;
                            cx.notify();
                        });
                    })
                    .child(icon(IconKind::ChevronLeft, 15.0, pal.text2))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text)
                            .child(t(lang, "Kho lưu trữ", "Shared storage")),
                    ),
            )
            .child(
                div()
                    .id("info-arch-close")
                    .size(px(28.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_click(move |_, _, cx| {
                        st_close.update(cx, |s, cx| {
                            s.show_info = false;
                            cx.notify();
                        });
                    })
                    .child(icon(IconKind::Close, 15.0, pal.muted)),
            );

        let mut tabs_row = div()
            .w_full()
            .px(px(10.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(pal.border)
            .flex()
            .items_center()
            .gap(px(6.0));

        for (ti, lbl, cnt) in [
            (0usize, t(lang, "Ảnh/Video", "Media"), media.photos.len()),
            (1usize, t(lang, "File", "Files"), media.files.len()),
            (2usize, t(lang, "Link", "Links"), all_links.len()),
        ] {
            let on = atab == ti;
            let view_t = cx.entity().clone();
            tabs_row = tabs_row.child(
                div()
                    .id(SharedString::from(format!("info-atab-{ti}")))
                    .flex_1()
                    .py(px(5.0))
                    .rounded(px(8.0))
                    .bg(if on { pal.accent_soft } else { pal.surface2 })
                    .border_1()
                    .border_color(if on { pal.accent } else { pal.border })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if on { pal.accent_fg } else { pal.text2 })
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        view_t.update(cx, |this, cx| {
                            this.archive_tab = Some(ti);
                            cx.notify();
                        });
                    })
                    .child(format!("{lbl} ({cnt})")),
            );
        }

        let mut body = div()
            .id("info-arch-scroll")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(8.0));

        if atab != 0 {
            body = body.child(Input::new(&self.archive_search_input).cleanable(true));
        }

        match atab {
            0 => {
                if media.photos.is_empty() {
                    body = body.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.muted)
                            .child(t(lang, "Chưa có ảnh/video", "No photos/videos yet")),
                    );
                } else {
                    let vis_limit = self.archive_photo_limit.max(120);
                    body = body.child(self.render_photo_grid_3col(&media.photos, vis_limit, pal, cx));
                    if media.photos.len() > vis_limit {
                        let remaining = media.photos.len() - vis_limit;
                        let view_more = cx.entity().clone();
                        let lbl = if lang.is_en() {
                            format!("Load more (+120) · {remaining} left")
                        } else {
                            format!("Xem thêm (+120) · Còn {remaining} mục")
                        };
                        body = body.child(
                            div()
                                .id("info-arch-load-more-photos")
                                .w_full()
                                .mt(px(4.0))
                                .py(px(8.0))
                                .rounded(px(9.0))
                                .bg(pal.surface2)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.accent_fg)
                                .cursor_pointer()
                                .hover(move |s| s.bg(pal.surface3))
                                .on_click(move |_, _, cx| {
                                    view_more.update(cx, |this, cx| {
                                        this.archive_photo_limit =
                                            this.archive_photo_limit.saturating_add(120);
                                        cx.notify();
                                    });
                                })
                                .child(lbl),
                        );
                    }
                }
            }
            1 => {
                let filt: Vec<&api::MediaFile> = media
                    .files
                    .iter()
                    .filter(|f| q.is_empty() || f.title.to_lowercase().contains(&q))
                    .collect();
                if filt.is_empty() {
                    body = body.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.muted)
                            .child(t(lang, "Không có tệp phù hợp", "No matching files")),
                    );
                } else {
                    for (i, f) in filt.iter().enumerate() {
                        body = body.child(self.render_file_row(
                            i,
                            f,
                            saved_files,
                            downloading,
                            lang,
                            pal,
                        ));
                    }
                }
            }
            _ => {
                let filt: Vec<&api::MediaLink> = all_links
                    .iter()
                    .filter(|l| {
                        q.is_empty()
                            || l.title.to_lowercase().contains(&q)
                            || l.url.to_lowercase().contains(&q)
                            || l.host.to_lowercase().contains(&q)
                    })
                    .collect();
                if filt.is_empty() {
                    body = body.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.muted)
                            .child(t(lang, "Không có liên kết phù hợp", "No matching links")),
                    );
                } else {
                    for (i, l) in filt.iter().enumerate() {
                        body = body.child(self.render_link_row(i, l, lang, pal, cx));
                    }
                }
            }
        }

        div()
            .w(px(300.0))
            .h_full()
            .flex_shrink_0()
            .bg(pal.bg2)
            .border_l_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .child(header)
            .child(tabs_row)
            .child(body)
            .into_any_element()
    }
}

impl Render for InfoPanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (
            show_info,
            lang,
            pal,
            tid,
            thread,
            media,
            group,
            pinned,
            reminders,
            reminder_delay,
            todos,
            todo_loading,
            messages,
            info_tab,
            poll_cache,
            saved_files,
            downloading_files,
            is_leader,
            is_admin,
            my_uid,
        ) = {
            let s = self.store.read(cx);
            if !s.show_info {
                return div().into_any_element();
            }
            let Some(tid) = s.active.clone() else {
                return div().into_any_element();
            };
            let thread = s
                .threads
                .iter()
                .find(|t| t.id == tid)
                .cloned()
                .unwrap_or_default();
            let (is_leader, is_admin) = if same_group_id(&s.group_info.id, &tid) {
                group_roles(s, &s.group_info)
            } else {
                (false, false)
            };
            (
                s.show_info,
                s.lang(),
                palette(&s.shell_settings.theme),
                tid,
                thread,
                s.media.clone(),
                s.group_info.clone(),
                s.pinned.clone(),
                s.reminders.clone(),
                s.reminder_delay_mins,
                s.todos.clone(),
                s.todo_loading,
                s.messages.clone(),
                s.info_tab,
                s.poll_cache.clone(),
                s.saved_files.clone(),
                s.downloading_files.clone(),
                is_leader,
                is_admin,
                current_uid(s),
            )
        };

        if !show_info {
            return div().into_any_element();
        }

        self.sync_placeholders(lang, window, cx);
        self.fetch_auto_delete_if_needed(&tid, cx);

        let all_links = collect_all_links(&media, &messages);

        if let Some(atab) = self.archive_tab {
            return self.render_archive_view(
                atab,
                &media,
                &all_links,
                &saved_files,
                &downloading_files,
                lang,
                pal,
                cx,
            );
        }

        let is_group = thread.group;
        let is_oa = thread.oa;
        let is_cloud = thread.cloud;
        let group_matched = is_group && same_group_id(&group.id, &tid);
        let group_total = if group_matched {
            group
                .total
                .max(thread.member)
                .max(group.members.len() as i64)
        } else {
            thread.member
        };
        let avatar_url = if group_matched && !group.avatar.is_empty() {
            group.avatar.clone()
        } else {
            thread.avatar.clone()
        };
        let can_edit_group = !group_matched || is_admin || !group.settings.block_name;

        // --- Header trên cùng (58px khớp chiều cao Chat header) ---
        let st_close = self.store.clone();
        let top_header = div()
            .w_full()
            .h(px(58.0))
            .flex_shrink_0()
            .px(px(14.0))
            .border_b_1()
            .border_color(pal.border)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.text)
                    .child(if is_group {
                        t(lang, "Thông tin nhóm", "Group info")
                    } else {
                        t(lang, "Thông tin hội thoại", "Conversation info")
                    }),
            )
            .child(
                div()
                    .id("info-close-btn")
                    .size(px(28.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_click(move |_, _, cx| {
                        st_close.update(cx, |s, cx| {
                            s.show_info = false;
                            cx.notify();
                        });
                    })
                    .child(icon(IconKind::Close, 15.0, pal.muted)),
            );

        // --- Khối nhận diện (Avatar 58px căn giữa + Tên + Đổi biệt danh / Đổi tên nhóm inline) ---
        let hero_av: AnyElement = if is_group {
            let mavs = if group.id == tid && !group.member_avatars.is_empty() {
                group.member_avatars.as_slice()
            } else {
                thread.member_avatars.as_slice()
            };
            let mcnt = group.total.max(thread.member);
            render_group_avatar(
                &self.store,
                &avatar_url,
                &thread.name,
                mavs,
                mcnt,
                58.0,
                pal.bg2,
                pal,
                cx,
            )
        } else {
            render_avatar(
                &self.store,
                &avatar_url,
                &thread.name,
                58.0,
                !is_oa && thread.presence == "online",
                pal,
                cx,
            )
        };
        let mut av_box = div().relative().child(hero_av);
        if is_group && can_edit_group {
            let st_up = self.store.clone();
            let gid_up = tid.clone();
            av_box = av_box.child(
                div()
                    .id("info-grp-av-upload")
                    .absolute()
                    .bottom(px(-2.0))
                    .right(px(-2.0))
                    .size(px(22.0))
                    .rounded_full()
                    .bg(pal.accent)
                    .border_2()
                    .border_color(pal.bg2)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        social_actions::pick_and_upload_group_avatar(
                            st_up.clone(),
                            gid_up.clone(),
                            cx,
                        );
                    })
                    .child(icon(IconKind::Camera, 11.0, pal.accent_ink)),
            );
        }

        let name_block: AnyElement = if self.editing_name {
            let input_el = if is_group {
                Input::new(&self.group_name_input).w_full()
            } else {
                Input::new(&self.alias_input).w_full()
            };
            let st_save = self.store.clone();
            let view_save = cx.entity().clone();
            let view_cancel = cx.entity().clone();
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(input_el)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .child(action_btn(
                            "info-name-cancel",
                            t(lang, "Huỷ", "Cancel"),
                            false,
                            false,
                            pal,
                            move |_, cx| {
                                view_cancel.update(cx, |this, cx| {
                                    this.editing_name = false;
                                    cx.notify();
                                });
                            },
                        ))
                        .child(action_btn(
                            "info-name-save",
                            t(lang, "Lưu", "Save"),
                            true,
                            false,
                            pal,
                            move |_, cx| {
                                if is_group {
                                    social_actions::rename_group_now(st_save.clone(), cx);
                                } else {
                                    social_actions::alias_now(st_save.clone(), cx);
                                }
                                view_save.update(cx, |this, cx| {
                                    this.editing_name = false;
                                    cx.notify();
                                });
                            },
                        )),
                )
                .into_any_element()
        } else {
            let can_edit_name = (is_group && can_edit_group) || (!is_group && !is_oa && !is_cloud);
            let cur_name = thread.name.clone();
            let view_ed = cx.entity().clone();
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .max_w_full()
                .child(
                    div()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .truncate()
                        .child(thread.name.clone()),
                )
                .when(can_edit_name, |el| {
                    el.child(
                        div()
                            .id("info-edit-name-btn")
                            .size(px(24.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .on_click(move |_, window, cx| {
                                let nm = cur_name.clone();
                                view_ed.update(cx, |this, cx| {
                                    if is_group {
                                        this.group_name_input.update(cx, |inp, cx| {
                                            inp.set_value(nm.clone(), window, cx);
                                        });
                                        this.store.update(cx, |s, _| s.group_name_draft = nm);
                                    } else {
                                        this.alias_input.update(cx, |inp, cx| {
                                            inp.set_value(nm.clone(), window, cx);
                                        });
                                        this.store.update(cx, |s, _| s.alias = nm);
                                    }
                                    this.editing_name = true;
                                    cx.notify();
                                });
                            })
                            .child(icon(IconKind::Edit, 13.0, pal.muted)),
                    )
                })
                .into_any_element()
        };

        let mut identity = div()
            .w_full()
            .px(px(14.0))
            .pt(px(14.0))
            .pb(px(10.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.0))
            .child(av_box)
            .child(name_block);

        if is_group && group_total > 0 {
            identity = identity.child(
                div()
                    .text_size(px(11.5))
                    .text_color(pal.muted)
                    .child(format!(
                        "{group_total} {}",
                        t(lang, "thành viên", "members")
                    )),
            );
        }

        // --- Hàng 4 nút nhanh tròn 38px chuẩn Zalo: Tắt thông báo, Ghim, Ẩn trò chuyện, Tạo nhóm / Quản lý nhóm ---
        let quick_btn = |id: &'static str,
                         kind: IconKind,
                         label: &'static str,
                         active: bool,
                         on_click: Box<dyn Fn(&mut Window, &mut App) + 'static>|
         -> AnyElement {
            div()
                .id(id)
                .flex_1()
                .py(px(4.0))
                .px(px(2.0))
                .rounded(px(9.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .hover(move |s| s.bg(pal.surface2))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_click(window, cx);
                })
                .child(
                    div()
                        .size(px(38.0))
                        .rounded_full()
                        .bg(if active { pal.accent_soft } else { pal.surface2 })
                        .border_1()
                        .border_color(if active { pal.accent } else { pal.border })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(
                            kind,
                            16.0,
                            if active { pal.accent_fg } else { pal.text2 },
                        )),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .line_height(px(13.0))
                        .text_color(if active { pal.accent_fg } else { pal.muted })
                        .text_center()
                        .max_w(px(68.0))
                        .child(label),
                )
                .into_any_element()
        };

        let st_mute = self.store.clone();
        let muted = thread.muted;
        let st_pin = self.store.clone();
        let pinned_t = thread.pinned;
        let st_hide = self.store.clone();
        let hidden_t = thread.hidden;
        let tid_hide = tid.clone();
        let name_hide = thread.name.clone();
        let st_fourth = self.store.clone();
        let tid_fourth = tid.clone();

        let quick_row = div()
            .w_full()
            .flex_shrink_0()
            .px(px(10.0))
            .pt(px(4.0))
            .pb(px(12.0))
            .border_b_1()
            .border_color(pal.border)
            .flex()
            .items_start()
            .gap(px(4.0))
            .child(quick_btn(
                "info-q-mute",
                if muted { IconKind::Unmute } else { IconKind::Mute },
                if muted {
                    t(lang, "Bật thông báo", "Unmute")
                } else {
                    t(lang, "Tắt thông báo", "Mute")
                },
                muted,
                Box::new(move |_, cx| {
                    social_actions::conv_now(st_mute.clone(), "mute", !muted, cx);
                }),
            ))
            .child(quick_btn(
                "info-q-pin",
                if pinned_t {
                    IconKind::PinOff
                } else {
                    IconKind::Pin
                },
                if pinned_t {
                    t(lang, "Bỏ ghim", "Unpin")
                } else {
                    t(lang, "Ghim", "Pin")
                },
                pinned_t,
                Box::new(move |_, cx| {
                    social_actions::conv_now(st_pin.clone(), "pin", !pinned_t, cx);
                }),
            ))
            .child(quick_btn(
                "info-q-hide",
                if hidden_t {
                    IconKind::Eye
                } else {
                    IconKind::EyeOff
                },
                if hidden_t {
                    t(lang, "Bỏ ẩn", "Unhide")
                } else {
                    t(lang, "Ẩn trò chuyện", "Hide")
                },
                hidden_t,
                Box::new(move |_, cx| {
                    if hidden_t {
                        social_actions::unhide_conv_now(st_hide.clone(), tid_hide.clone(), cx);
                    } else {
                        st_hide.update(cx, |s, cx| {
                            s.hide_conv_for = Some((tid_hide.clone(), name_hide.clone()));
                            cx.notify();
                        });
                    }
                }),
            ))
            .child(if is_group {
                quick_btn(
                    "info-q-gset",
                    IconKind::Settings,
                    t(lang, "Quản lý nhóm", "Manage group"),
                    false,
                    Box::new(move |_, cx| {
                        social_actions::open_group_settings_popup(
                            st_fourth.clone(),
                            tid_fourth.clone(),
                            cx,
                        );
                    }),
                )
            } else {
                quick_btn(
                    "info-q-mkgrp",
                    IconKind::UserPlus,
                    t(lang, "Tạo nhóm", "New group"),
                    false,
                    Box::new(move |_, cx| {
                        if st_fourth.read(cx).friends.is_empty() {
                            social_actions::load_contacts_now(st_fourth.clone(), cx);
                        }
                        st_fourth.update(cx, |s, cx| {
                            s.create_group_open = true;
                            cx.notify();
                        });
                    }),
                )
            });

        // Mở sẵn mục Nhắc hẹn nếu `info_tab == 2` (từ phím tắt hoặc nút nhắc hẹn ở header chat).
        if info_tab == 2 {
            self.collapsed.remove("reminders");
        } else if info_tab == 1 {
            self.collapsed.remove("pinned");
        }

        let is_closed = |k: &'static str| self.collapsed.contains(k);
        let make_sec_head = |key: &'static str,
                             title: String,
                             right_el: Option<AnyElement>,
                             load_todos_on_open: bool,
                             cx: &mut Context<Self>|
         -> AnyElement {
            let closed = self.collapsed.contains(key);
            let view_tog = cx.entity().clone();
            let st_td = self.store.clone();
            div()
                .id(SharedString::from(format!("info-sec-hd-{key}")))
                .w_full()
                .py(px(4.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let mut opened = false;
                    view_tog.update(cx, |this, cx| {
                        if !this.collapsed.remove(key) {
                            this.collapsed.insert(key);
                        } else {
                            opened = true;
                        }
                        cx.notify();
                    });
                    if opened && load_todos_on_open {
                        social_actions::load_todos_now(st_td.clone(), cx);
                    }
                })
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .child(title),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when_some(right_el, |el, r| el.child(r))
                        .child(icon(
                            if closed {
                                IconKind::ChevronRight
                            } else {
                                IconKind::ChevronDown
                            },
                            12.0,
                            pal.muted,
                        )),
                )
                .into_any_element()
        };

        // --- Thân cuộn thống nhất dạng các mục đóng/mở (accordion) ---
        let mut body = div()
            .id("info-body-scroll")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .flex_col()
            .gap(px(12.0));

        // 0) TÓM TẮT & HỒ SƠ QUAN HỆ AI (opt-in theo hội thoại, tuân thủ HIG generative-ai.md)
        {
            let consented = api::ai_is_thread_consented(&tid);
            let (selected_range, busy_this_thread, busy_this_person, digest_opt, profile_opt) = {
                let s = self.store.read(cx);
                (
                    s.ai.selected_range,
                    s.ai.busy_thread.as_deref() == Some(tid.as_str()),
                    s.ai.busy_person.as_deref() == Some(tid.as_str()),
                    s.ai.thread_digests.get(&tid).cloned(),
                    if !is_group {
                        s.ai.person_profiles.get(&tid).cloned()
                    } else {
                        None
                    },
                )
            };
            let st_ai_c = self.store.clone();
            let tid_ai_c = tid.clone();
            let st_ai_s = self.store.clone();
            let tid_ai_s = tid.clone();
            let st_ai_p = self.store.clone();
            let tid_ai_p = tid.clone();

            let mut ai_card = div()
                .p(px(10.0))
                .rounded(px(12.0))
                .bg(pal.surface)
                .border_1()
                .border_color(if consented { pal.ai_border } else { pal.border })
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.ai_fg)
                                .child(if is_group {
                                    t(lang, "✦ Tóm tắt nhóm AI", "✦ AI Group Digest")
                                } else {
                                    t(lang, "✦ AI & Hồ sơ quan hệ", "✦ AI & Relationship")
                                }),
                        )
                        .child(
                            div()
                                .id("info-ai-consent")
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(6.0))
                                .bg(if consented { pal.ai_soft } else { pal.surface2 })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if consented { pal.ai_fg } else { pal.muted })
                                .cursor_pointer()
                                .child(if consented {
                                    t(lang, "✓ Đang bật", "✓ Enabled")
                                } else {
                                    t(lang, "Bật AI", "Enable AI")
                                })
                                .on_click(move |_, _, cx| {
                                    crate::app::ai_actions::toggle_thread_consent_now(
                                        st_ai_c.clone(),
                                        tid_ai_c.clone(),
                                        !consented,
                                        cx,
                                    );
                                }),
                        ),
                );

            if consented {
                let mut btn_row = div().flex().items_center().gap(px(6.0)).child(
                    div()
                        .id("info-ai-summarize")
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(8.0))
                        .bg(pal.ai_accent)
                        .text_color(pal.ai_ink)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .child(if busy_this_thread {
                            t(lang, "Đang tóm tắt…", "Summarizing…")
                        } else {
                            t(lang, "✦ Tóm tắt", "✦ Summarize")
                        })
                        .on_click(move |_, _, cx| {
                            if !busy_this_thread {
                                crate::app::ai_actions::summarize_thread_now(
                                    st_ai_s.clone(),
                                    tid_ai_s.clone(),
                                    selected_range,
                                    false,
                                    cx,
                                );
                            }
                        }),
                );

                if !is_group {
                    btn_row = btn_row.child(
                        div()
                            .id("info-ai-person-profile")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .bg(pal.ai_soft)
                            .border_1()
                            .border_color(pal.ai_border)
                            .text_color(pal.ai_fg)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .child(if busy_this_person {
                                t(lang, "Đang phân tích…", "Analyzing…")
                            } else {
                                t(lang, "Hồ sơ quan hệ", "Relationship")
                            })
                            .on_click(move |_, _, cx| {
                                if !busy_this_person {
                                    crate::app::ai_actions::summarize_person_now(
                                        st_ai_p.clone(),
                                        tid_ai_p.clone(),
                                        selected_range,
                                        cx,
                                    );
                                }
                            }),
                    );
                }
                ai_card = ai_card.child(btn_row);
            }

            if let Some(d) = digest_opt {
                if !d.data.summary.trim().is_empty() {
                    ai_card = ai_card.child(
                        div()
                            .text_size(px(12.5))
                            .text_color(pal.text)
                            .child(d.data.summary),
                    );
                }
                for pt in d.data.key_points.into_iter().take(5) {
                    ai_card = ai_card.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.text2)
                            .child(format!("• {pt}")),
                    );
                }
                ai_card = ai_card.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.faint)
                        .child(format!("✦ {} · {} tin", d.provider, d.msg_count)),
                );
            }

            if let Some(p) = profile_opt {
                ai_card = ai_card
                    .child(
                        div()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(pal.line_soft)
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.ai_fg)
                                    .child(format!(
                                        "{}: {}",
                                        t(lang, "Sắc thái quan hệ", "Tone"),
                                        p.data.relationship_tone
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.text2)
                                    .child(p.data.relationship_summary),
                            )
                            .when(!p.data.suggested_followup.trim().is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(pal.accent_fg)
                                        .child(format!(
                                            "→ {}",
                                            p.data.suggested_followup
                                        )),
                                )
                            }),
                    );
            }

            body = body.child(ai_card);
        }

        // 0b) GHI ÂM CUỘC GỌI CỦA NGƯỜI DÙNG / NHÓM NÀY (theo trình tự thời gian mới nhất trước)
        let peer_display = thread.name.as_str();
        if !peer_display.trim().is_empty() {
            let user_recs = zalo_app::list_call_recordings_for_name(peer_display);
            if !user_recs.is_empty() {
                let playing_path = zalo_app::playing_call_recording_path();
                let mut rec_card = div()
                    .p(px(10.0))
                    .rounded(px(12.0))
                    .bg(pal.surface)
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.text)
                                    .child(format!(
                                        "{} ({})",
                                        t(lang, "🎙 Ghi âm cuộc gọi", "🎙 Call Recordings"),
                                        user_recs.len()
                                    )),
                            )
                            .child(
                                div()
                                    .id("info-rec-open-dir")
                                    .text_size(px(11.0))
                                    .text_color(pal.accent_fg)
                                    .cursor_pointer()
                                    .child(t(lang, "Mở thư mục", "Open folder"))
                                    .on_click(move |_, _, _| {
                                        zalo_app::reveal_call_recording(
                                            &zalo_app::call_recordings_dir(),
                                        );
                                    }),
                            ),
                    );
                for (ridx, rec) in user_recs.into_iter().take(8).enumerate() {
                    let is_playing = playing_path.as_deref() == Some(rec.path.as_path());
                    let p_play = rec.path.clone();
                    let p_rev = rec.path.clone();
                    let st_p = self.store.clone();
                    let label = if rec.date_str.is_empty() {
                        rec.duration_label()
                    } else {
                        format!("{} {} · {}", rec.date_str, rec.time_str, rec.duration_label())
                    };
                    rec_card = rec_card.child(
                        div()
                            .id(SharedString::from(format!("info-rec-row-{ridx}")))
                            .p(px(6.0))
                            .rounded(px(8.0))
                            .bg(pal.surface2)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .text_color(pal.text2)
                                    .truncate()
                                    .child(label),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("info-rec-play-{ridx}")))
                                            .px(px(7.0))
                                            .py(px(3.0))
                                            .rounded(px(6.0))
                                            .bg(if is_playing { pal.danger } else { pal.accent })
                                            .text_color(pal.accent_ink)
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .cursor_pointer()
                                            .child(if is_playing { "⏹" } else { "▶" })
                                            .on_click(move |_, _, cx| {
                                                if is_playing {
                                                    zalo_app::stop_call_recording_playback();
                                                } else if let Err(e) =
                                                    zalo_app::play_call_recording(&p_play)
                                                {
                                                    st_p.update(cx, |s, cx| {
                                                        s.show_toast(e, true, cx);
                                                    });
                                                    return;
                                                }
                                                st_p.update(cx, |_, cx| cx.notify());
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("info-rec-rev-{ridx}")))
                                            .px(px(6.0))
                                            .py(px(3.0))
                                            .rounded(px(6.0))
                                            .bg(pal.surface3)
                                            .text_color(pal.text2)
                                            .text_size(px(11.0))
                                            .cursor_pointer()
                                            .child("⬇")
                                            .on_click(move |_, _, _| {
                                                zalo_app::reveal_call_recording(&p_rev);
                                            }),
                                    ),
                            ),
                    );
                }
                body = body.child(rec_card);
            }
        }

        // 1) THÀNH VIÊN NHÓM + QUẢN LÝ NHÓM + LINK THAM GIA (Group only)
        if is_group {
            let st_open_m = self.store.clone();
            let st_open_s = self.store.clone();
            let tid_s = tid.clone();
            let st_inv = self.store.clone();
            let view_l1 = cx.entity().clone();
            let view_l2 = cx.entity().clone();
            let view_l3 = cx.entity().clone();
            let gid_l1 = tid.clone();
            let gid_l2 = tid.clone();
            let gid_l3 = tid.clone();
            let st_ltog = self.store.clone();
            let gid_ltog = tid.clone();
            let link_enabled = group.settings.enable_link;
            let cur_link = self.group_link.clone();
            let st_copy = self.store.clone();
            let copy_link = cur_link.clone();

            let mut grp_sec = div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .id("info-members-entry")
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(9.0))
                        .bg(pal.surface2)
                        .border_1()
                        .border_color(pal.border)
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.surface3))
                        .on_click(move |_, _, cx| {
                            st_open_m.update(cx, |s, cx| {
                                s.group_popup_settings = false;
                                s.group_popup_members = true;
                                s.group_popup_open = true;
                                cx.notify();
                            });
                        })
                        .child(icon(IconKind::Users, 15.0, pal.accent_fg))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pal.text)
                                .child(t(lang, "Thành viên nhóm", "Group members")),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.muted)
                                .child(group_total.to_string()),
                        )
                        .child(icon(IconKind::ChevronRight, 12.0, pal.muted)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("info-grp-invite-inline")
                                .flex_1()
                                .py(px(6.0))
                                .px(px(8.0))
                                .rounded(px(8.0))
                                .bg(pal.accent_soft)
                                .border_1()
                                .border_color(pal.accent)
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(5.0))
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.accent_fg)
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    if st_inv.read(cx).friends.is_empty() {
                                        social_actions::load_contacts_now(st_inv.clone(), cx);
                                    }
                                    st_inv.update(cx, |s, cx| {
                                        s.invite_group_open = true;
                                        cx.notify();
                                    });
                                })
                                .child(icon(IconKind::UserPlus, 12.0, pal.accent_fg))
                                .child(t(lang, "Thêm thành viên", "Add members")),
                        )
                        .child(
                            div()
                                .id("info-grp-settings-inline")
                                .flex_1()
                                .py(px(6.0))
                                .px(px(8.0))
                                .rounded(px(8.0))
                                .bg(pal.surface2)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(5.0))
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pal.text2)
                                .cursor_pointer()
                                .hover(move |s| s.bg(pal.surface3))
                                .on_click(move |_, _, cx| {
                                    social_actions::open_group_settings_popup(
                                        st_open_s.clone(),
                                        tid_s.clone(),
                                        cx,
                                    );
                                })
                                .child(icon(IconKind::Settings, 12.0, pal.muted))
                                .child(t(lang, "Quản lý nhóm", "Manage group")),
                        ),
                )
                .child(
                    div()
                        .id("info-grp-link-toggle")
                        .flex()
                        .items_center()
                        .justify_between()
                        .when(is_admin, |el| {
                            el.cursor_pointer().on_click(move |_, _, cx| {
                                social_actions::toggle_group_link_now(
                                    st_ltog.clone(),
                                    gid_ltog.clone(),
                                    !link_enabled,
                                    cx,
                                );
                            })
                        })
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.muted)
                                .child(t(lang, "Link tham gia nhóm", "Group invite link")),
                        )
                        .child(render_toggle_switch(link_enabled, is_admin, pal)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(action_btn(
                            "info-glink-view",
                            t(lang, "Xem link", "View link"),
                            false,
                            false,
                            pal,
                            move |_, cx| {
                                view_l1.update(cx, |this, cx| {
                                    this.run_group_link_action(gid_l1.clone(), "detail", cx);
                                });
                            },
                        ))
                        .child(action_btn(
                            "info-glink-new",
                            t(lang, "Tạo mới", "Reset"),
                            false,
                            false,
                            pal,
                            move |_, cx| {
                                view_l2.update(cx, |this, cx| {
                                    this.run_group_link_action(gid_l2.clone(), "new", cx);
                                });
                            },
                        ))
                        .when(!cur_link.is_empty(), |el| {
                            el.child(action_btn(
                                "info-glink-off",
                                t(lang, "Tắt", "Disable"),
                                false,
                                true,
                                pal,
                                move |_, cx| {
                                    view_l3.update(cx, |this, cx| {
                                        this.run_group_link_action(
                                            gid_l3.clone(),
                                            "disable",
                                            cx,
                                        );
                                    });
                                },
                            ))
                        }),
                );

            if !cur_link.is_empty() {
                grp_sec = grp_sec.child(
                    div()
                        .p(px(7.0))
                        .rounded(px(8.0))
                        .bg(pal.surface2)
                        .border_1()
                        .border_color(pal.border)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_size(px(11.5))
                                .text_color(pal.accent_fg)
                                .truncate()
                                .child(cur_link),
                        )
                        .child(action_btn(
                            "info-glink-copy",
                            t(lang, "Sao chép", "Copy"),
                            true,
                            false,
                            pal,
                            move |_, cx| {
                                chat_actions::copy_text(st_copy.clone(), copy_link.clone(), cx);
                            },
                        )),
                );
            }
            body = body.child(grp_sec);
        }

        // 2) ẢNH / VIDEO (lưới 3 cột + nút "Xem tất cả" mở kho lưu trữ)
        {
            let mut sec_media = div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(make_sec_head(
                    "media",
                    t(lang, "Ảnh/Video", "Photos/Videos").to_string(),
                    None,
                    false,
                    cx,
                ));

            if !is_closed("media") {
                if media.photos.is_empty() {
                    sec_media = sec_media.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.muted)
                            .child(t(
                                lang,
                                "Chưa có ảnh/video được chia sẻ trong hội thoại này",
                                "No photos/videos shared in this conversation",
                            )),
                    );
                } else {
                    let view_all_ph = cx.entity().clone();
                    sec_media = sec_media
                        .child(self.render_photo_grid_3col(&media.photos, 6, pal, cx))
                        .child(
                            div()
                                .id("info-see-all-ph")
                                .w_full()
                                .h(px(30.0))
                                .rounded(px(7.0))
                                .bg(pal.surface2)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text)
                                .cursor_pointer()
                                .hover(move |s| s.bg(pal.surface3))
                                .on_click(move |_, _, cx| {
                                    view_all_ph.update(cx, |this, cx| {
                                        this.archive_tab = Some(0);
                                        cx.notify();
                                    });
                                })
                                .child(if media.photos.len() > 6 {
                                    format!(
                                        "{} ({})",
                                        t(lang, "Xem tất cả", "View all"),
                                        media.photos.len()
                                    )
                                } else {
                                    t(lang, "Xem tất cả", "View all").to_string()
                                }),
                        );
                }
            }
            body = body.child(sec_media);
        }

        // 3) TỆP (FILE)
        {
            let mut sec_files = div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(7.0))
                .child(make_sec_head(
                    "files",
                    t(lang, "File", "Files").to_string(),
                    None,
                    false,
                    cx,
                ));

            if !is_closed("files") {
                if media.files.is_empty() {
                    sec_files = sec_files.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.muted)
                            .child(t(
                                lang,
                                "Chưa có file được chia sẻ trong hội thoại này",
                                "No files shared in this conversation",
                            )),
                    );
                } else {
                    for (i, f) in media.files.iter().take(3).enumerate() {
                        sec_files = sec_files.child(self.render_file_row(
                            i,
                            f,
                            &saved_files,
                            &downloading_files,
                            lang,
                            pal,
                        ));
                    }
                    let view_all_fi = cx.entity().clone();
                    sec_files = sec_files.child(
                        div()
                            .id("info-see-all-fi")
                            .w_full()
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(pal.surface2)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text)
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .on_click(move |_, _, cx| {
                                view_all_fi.update(cx, |this, cx| {
                                    this.archive_tab = Some(1);
                                    cx.notify();
                                });
                            })
                            .child(if media.files.len() > 3 {
                                format!(
                                    "{} ({})",
                                    t(lang, "Xem tất cả", "View all"),
                                    media.files.len()
                                )
                            } else {
                                t(lang, "Xem tất cả", "View all").to_string()
                            }),
                    );
                }
            }
            body = body.child(sec_files);
        }

        // 4) LINK
        {
            let mut sec_links = div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(7.0))
                .child(make_sec_head(
                    "links",
                    t(lang, "Link", "Links").to_string(),
                    None,
                    false,
                    cx,
                ));

            if !is_closed("links") {
                if all_links.is_empty() {
                    sec_links = sec_links.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.muted)
                            .child(t(
                                lang,
                                "Chưa có liên kết được chia sẻ trong hội thoại này",
                                "No links shared in this conversation",
                            )),
                    );
                } else {
                    for (i, l) in all_links.iter().take(3).enumerate() {
                        sec_links = sec_links.child(self.render_link_row(i, l, lang, pal, cx));
                    }
                    let view_all_lk = cx.entity().clone();
                    sec_links = sec_links.child(
                        div()
                            .id("info-see-all-lk")
                            .w_full()
                            .h(px(30.0))
                            .rounded(px(7.0))
                            .bg(pal.surface2)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text)
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .on_click(move |_, _, cx| {
                                view_all_lk.update(cx, |this, cx| {
                                    this.archive_tab = Some(2);
                                    cx.notify();
                                });
                            })
                            .child(if all_links.len() > 3 {
                                format!(
                                    "{} ({})",
                                    t(lang, "Xem tất cả", "View all"),
                                    all_links.len()
                                )
                            } else {
                                t(lang, "Xem tất cả", "View all").to_string()
                            }),
                    );
                }
            }
            body = body.child(sec_links);
        }

        // 5) TIN GHIM
        {
            let mut pin_sec = div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(7.0))
                .child(make_sec_head(
                    "pinned",
                    format!(
                        "{} ({})",
                        t(lang, "Tin nhắn đã ghim", "Pinned messages"),
                        pinned.len()
                    ),
                    None,
                    false,
                    cx,
                ));

            if !is_closed("pinned") {
                if pinned.is_empty() {
                    pin_sec = pin_sec.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.muted)
                            .child(t(lang, "Chưa có tin nhắn ghim", "No pinned messages")),
                    );
                } else {
                    for (pi, pin_it) in pinned.iter().enumerate() {
                        let st_jump = self.store.clone();
                        let st_ctx = self.store.clone();
                        let st_unpin = self.store.clone();
                        let p_jump = pin_it.clone();
                        let p_ctx = pin_it.clone();
                        let pin_id = pin_it.id.clone();

                        pin_sec = pin_sec.child(
                            div()
                                .id(SharedString::from(format!("info-pin-{pi}")))
                                .w_full()
                                .px(px(9.0))
                                .py(px(7.0))
                                .rounded(px(9.0))
                                .bg(pal.surface2)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(pal.surface3))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    move |ev: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        st_ctx.update(cx, |s, cx| {
                                            s.close_popovers();
                                            s.side_ctx = Some(SideCtxMenu {
                                                target: SideCtxTarget::Pinned {
                                                    id: p_ctx.id.clone(),
                                                    msg_id: p_ctx.msg_id.clone(),
                                                    cli_id: p_ctx.cli_id.clone(),
                                                    ts: p_ctx.ts,
                                                    sender: p_ctx.sender.clone(),
                                                    title: p_ctx.title.clone(),
                                                },
                                                x: f32::from(ev.position.x) as f64,
                                                y: f32::from(ev.position.y) as f64,
                                            });
                                            cx.notify();
                                        });
                                    },
                                )
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    let url_fb = p_jump
                                        .title
                                        .split_whitespace()
                                        .find(|w| {
                                            w.starts_with("http://") || w.starts_with("https://")
                                        })
                                        .unwrap_or("")
                                        .to_string();
                                    let fb = MsgPreviewModalState {
                                        title: t(lang, "Tin nhắn đã ghim", "Pinned message")
                                            .to_string(),
                                        sender: p_jump.sender.clone(),
                                        body: p_jump.title.clone(),
                                        url: url_fb,
                                        ts: p_jump.ts,
                                        hint: t(
                                            lang,
                                            "Tin ghim nằm trước mốc lịch sử đã đồng bộ trên máy",
                                            "Pinned message is older than locally synced history",
                                        )
                                        .to_string(),
                                        restore_item: None,
                                    };
                                    chat_actions::jump_to_with_preview(
                                        st_jump.clone(),
                                        p_jump.msg_id.clone(),
                                        p_jump.cli_id.clone(),
                                        p_jump.ts,
                                        Some(fb),
                                        cx,
                                    );
                                })
                                .child(icon(IconKind::Pin, 14.0, pal.accent_fg))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(pal.text)
                                                .truncate()
                                                .child(pin_it.title.clone()),
                                        )
                                        .when(!pin_it.sender.is_empty(), |el| {
                                            el.child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(pal.muted)
                                                    .truncate()
                                                    .child(pin_it.sender.clone()),
                                            )
                                        }),
                                )
                                .when(!pin_id.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .id(SharedString::from(format!("info-unpin-{pi}")))
                                            .size(px(22.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hexa(0xf05d67, 0.18)))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                social_actions::unpin_msg_now(
                                                    st_unpin.clone(),
                                                    pin_id.clone(),
                                                    cx,
                                                );
                                            })
                                            .child(icon(IconKind::PinOff, 12.0, pal.danger)),
                                    )
                                }),
                        );
                    }
                }
            }
            body = body.child(pin_sec);
        }

        // 6) BÌNH CHỌN (Group only)
        if is_group {
            let raw_polls = api::polls_for_thread(&tid);
            let mut need_hyd = Vec::new();
            let polls: Vec<(api::PollInfo, i64)> = raw_polls
                .into_iter()
                .map(|e| {
                    let p = if let Some(cached) = poll_cache.get(&e.poll.poll_id) {
                        let mut merged = cached.clone();
                        if merged.question.trim().is_empty() {
                            merged.question = e.poll.question.clone();
                        }
                        let opt_sum: i64 = merged.options.iter().map(|o| o.votes).sum();
                        merged.total_votes = merged.total_votes.max(opt_sum);
                        merged
                    } else {
                        if e.poll.poll_id > 0
                            && (e.poll.question.trim().is_empty()
                                || e.poll.options.is_empty()
                                || e.poll.total_votes == 0)
                        {
                            need_hyd.push(e.poll.poll_id);
                        }
                        e.poll
                    };
                    (p, e.ts)
                })
                .collect();

            if !need_hyd.is_empty() {
                let hkey = format!("{tid}:{}", need_hyd.len());
                if self.poll_hyd_key != hkey {
                    self.poll_hyd_key = hkey;
                    let st_hyd = self.store.clone();
                    cx.spawn(async move |_, cx| {
                        let fresh_list = spawn_bg(async move {
                            let mut out = Vec::new();
                            for pid in need_hyd.into_iter().take(12) {
                                if let Ok(fresh) = api::poll_detail(pid).await {
                                    out.push((pid, fresh));
                                }
                            }
                            out
                        })
                        .await
                        .unwrap_or_default();
                        if !fresh_list.is_empty() {
                            st_hyd.update(cx, |s, cx| {
                                for (pid, p) in fresh_list {
                                    s.poll_cache.insert(pid, p);
                                }
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                }
            }

            let st_cpoll = self.store.clone();
            let create_poll_btn = div()
                .id("info-create-poll-btn")
                .px(px(7.0))
                .py(px(2.0))
                .rounded(px(6.0))
                .bg(pal.accent_soft)
                .border_1()
                .border_color(pal.accent)
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.accent_fg)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    st_cpoll.update(cx, |s, cx| {
                        s.poll_prefill = None;
                        s.poll_modal_open = true;
                        cx.notify();
                    });
                })
                .child(t(lang, "+ Tạo", "+ New"))
                .into_any_element();

            let mut poll_sec = div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(7.0))
                .child(make_sec_head(
                    "polls",
                    format!("{} ({})", t(lang, "Bình chọn", "Polls"), polls.len()),
                    Some(create_poll_btn),
                    false,
                    cx,
                ));

            if !is_closed("polls") {
                if polls.is_empty() {
                    poll_sec = poll_sec.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.muted)
                            .child(t(
                                lang,
                                "Chưa có bình chọn nào trong nhóm.",
                                "No polls in this group yet.",
                            )),
                    );
                } else {
                    for (pi, (p, p_ts)) in polls.iter().enumerate() {
                        let st_open = self.store.clone();
                        let st_ctx = self.store.clone();
                        let p_click = p.clone();
                        let p_ctx = p.clone();
                        let ts_v = *p_ts;
                        let votes = p
                            .total_votes
                            .max(p.options.iter().map(|o| o.votes).sum::<i64>());
                        let q_disp = if p.question.trim().is_empty() {
                            format!("{} #{}", t(lang, "Bình chọn", "Poll"), p.poll_id)
                        } else {
                            p.question.clone()
                        };

                        poll_sec = poll_sec.child(
                            div()
                                .id(SharedString::from(format!("info-poll-{pi}")))
                                .w_full()
                                .px(px(9.0))
                                .py(px(7.0))
                                .rounded(px(9.0))
                                .bg(pal.surface2)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(pal.surface3))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    move |ev: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        st_ctx.update(cx, |s, cx| {
                                            s.close_popovers();
                                            s.side_ctx = Some(SideCtxMenu {
                                                target: SideCtxTarget::Poll {
                                                    poll: p_ctx.clone(),
                                                    ts: ts_v,
                                                },
                                                x: f32::from(ev.position.x) as f64,
                                                y: f32::from(ev.position.y) as f64,
                                            });
                                            cx.notify();
                                        });
                                    },
                                )
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    social_actions::open_poll_detail(
                                        st_open.clone(),
                                        api::PollModalState {
                                            poll: p_click.clone(),
                                            msg: api::Message::default(),
                                            creator: String::new(),
                                        },
                                        cx,
                                    );
                                })
                                .child(icon(IconKind::Poll, 15.0, pal.accent_fg))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(pal.text)
                                                .truncate()
                                                .child(q_disp),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(px(10.5))
                                                .text_color(pal.muted)
                                                .child(format!(
                                                    "{votes} {}",
                                                    t(lang, "phiếu", "votes")
                                                ))
                                                .when(p.closed, |el| {
                                                    el.child(
                                                        div()
                                                            .text_color(pal.danger)
                                                            .child(t(lang, "Đã khoá", "Closed")),
                                                    )
                                                }),
                                        ),
                                )
                                .child(icon(IconKind::ChevronRight, 12.0, pal.muted)),
                        );
                    }
                }
            }
            body = body.child(poll_sec);
        }

        // 7) NHẮC HẸN (Collapsible — mặc định thu gọn giống `main`)
        {
            let mut rem_sec = div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(make_sec_head(
                    "reminders",
                    format!(
                        "{} ({})",
                        t(lang, "Danh sách nhắc hẹn", "Reminders"),
                        reminders.len()
                    ),
                    None,
                    false,
                    cx,
                ));

            if !is_closed("reminders") {
                let view_rem_add = cx.entity().clone();
                let mut delay_chips = div().flex().flex_wrap().gap(px(5.0));
                for (vi_l, en_l, mins) in [
                    ("+15p", "+15m", 15i64),
                    ("+1 giờ", "+1h", 60),
                    ("+3 giờ", "+3h", 180),
                    ("Ngày mai", "Tomorrow", 1440),
                ] {
                    let on = reminder_delay == mins;
                    let st_d = self.store.clone();
                    delay_chips = delay_chips.child(
                        div()
                            .id(SharedString::from(format!("info-rem-d-{mins}")))
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded_full()
                            .bg(if on { pal.accent_soft } else { pal.surface2 })
                            .border_1()
                            .border_color(if on { pal.accent } else { pal.border })
                            .text_size(px(11.0))
                            .text_color(if on { pal.accent_fg } else { pal.text2 })
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                st_d.update(cx, |s, cx| {
                                    s.reminder_delay_mins = mins;
                                    cx.notify();
                                });
                            })
                            .child(t(lang, vi_l, en_l)),
                    );
                }

                rem_sec = rem_sec
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().flex_1().min_w(px(0.0)).child(Input::new(&self.reminder_input)))
                            .child(action_btn(
                                "info-rem-create",
                                t(lang, "Tạo", "Create"),
                                true,
                                false,
                                pal,
                                move |window, cx| {
                                    view_rem_add.update(cx, |this, cx| {
                                        social_actions::reminder_now(this.store.clone(), cx);
                                        this.reminder_input
                                            .update(cx, |inp, cx| inp.set_value("", window, cx));
                                    });
                                },
                            )),
                    )
                    .child(delay_chips);

                if reminders.is_empty() {
                    rem_sec = rem_sec.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.muted)
                            .child(t(lang, "Chưa có nhắc hẹn", "No reminders yet")),
                    );
                } else {
                    for (ri, r) in reminders.iter().enumerate() {
                        let st_open = self.store.clone();
                        let st_ctx = self.store.clone();
                        let st_del = self.store.clone();
                        let r_open = r.clone();
                        let r_ctx = r.clone();
                        let rid_del = r.id.clone();
                        let creator_nm = thread.name.clone();
                        let creator_ctx = thread.name.clone();

                        rem_sec = rem_sec.child(
                            div()
                                .id(SharedString::from(format!("info-rem-{ri}")))
                                .w_full()
                                .px(px(9.0))
                                .py(px(7.0))
                                .rounded(px(9.0))
                                .bg(pal.surface2)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(pal.surface3))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    move |ev: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        st_ctx.update(cx, |s, cx| {
                                            s.close_popovers();
                                            s.side_ctx = Some(SideCtxMenu {
                                                target: SideCtxTarget::Reminder {
                                                    id: r_ctx.id.clone(),
                                                    title: r_ctx.title.clone(),
                                                    ts: r_ctx.ts,
                                                    creator: creator_ctx.clone(),
                                                },
                                                x: f32::from(ev.position.x) as f64,
                                                y: f32::from(ev.position.y) as f64,
                                            });
                                            cx.notify();
                                        });
                                    },
                                )
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    st_open.update(cx, |s, cx| {
                                        let l = s.lang();
                                        s.reminder_detail = Some(ReminderDetailState {
                                            id: r_open.id.clone(),
                                            title: r_open.title.clone(),
                                            creator: creator_nm.clone(),
                                            created_ts: r_open.ts,
                                            due_text: fmt_time(r_open.ts),
                                            due_ts: r_open.ts,
                                            repeat_label: t(
                                                l,
                                                "Không lặp lại",
                                                "Does not repeat",
                                            )
                                            .to_string(),
                                        });
                                        cx.notify();
                                    });
                                })
                                .child(icon(IconKind::Clock, 15.0, pal.amber))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(pal.text)
                                                .truncate()
                                                .child(r.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(pal.muted)
                                                .child(fmt_time(r.ts)),
                                        ),
                                )
                                .when(!rid_del.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .id(SharedString::from(format!("info-rem-del-{ri}")))
                                            .size(px(22.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hexa(0xf05d67, 0.18)))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                social_actions::reminder_remove_now(
                                                    st_del.clone(),
                                                    rid_del.clone(),
                                                    cx,
                                                );
                                            })
                                            .child(icon(IconKind::Trash, 12.0, pal.danger)),
                                    )
                                }),
                        );
                    }
                }
            }
            body = body.child(rem_sec);
        }

        // 8) TO-DO (Giao việc — collapsible)
        {
            let st_td_ref = self.store.clone();
            let td_ref_btn = div()
                .id("info-todo-refresh")
                .size(px(22.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(pal.surface3))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    social_actions::load_todos_now(st_td_ref.clone(), cx);
                })
                .child(icon(IconKind::Refresh, 12.0, pal.muted))
                .into_any_element();

            let mut todo_sec = div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(make_sec_head(
                    "todos",
                    format!(
                        "{} ({})",
                        t(lang, "Giao việc (To-Do)", "To-Do"),
                        todos.len()
                    ),
                    Some(td_ref_btn),
                    true,
                    cx,
                ));

            if !is_closed("todos") {
                let view_td_add = cx.entity().clone();
                todo_sec = todo_sec.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().flex_1().min_w(px(0.0)).child(Input::new(&self.todo_input)))
                        .child(action_btn(
                            "info-todo-add",
                            t(lang, "Thêm", "Add"),
                            true,
                            false,
                            pal,
                            move |window, cx| {
                                view_td_add.update(cx, |this, cx| {
                                    this.submit_todo(window, cx);
                                });
                            },
                        )),
                );

                if todo_loading && todos.is_empty() {
                    todo_sec = todo_sec.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.muted)
                            .child(t(lang, "Đang tải công việc…", "Loading tasks…")),
                    );
                } else if todos.is_empty() {
                    todo_sec = todo_sec.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.muted)
                            .child(t(lang, "Chưa có công việc nào", "No tasks yet")),
                    );
                } else {
                    for (ti, td) in todos.iter().take(20).enumerate() {
                        let st_tog = self.store.clone();
                        let st_del = self.store.clone();
                        let td_id = td.id.clone();
                        let td_del_id = td.id.clone();
                        let done = td.done;

                        todo_sec = todo_sec.child(
                            div()
                                .id(SharedString::from(format!("info-td-{ti}")))
                                .w_full()
                                .px(px(8.0))
                                .py(px(7.0))
                                .rounded(px(9.0))
                                .bg(pal.surface2)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    social_actions::todo_toggle_now(
                                        st_tog.clone(),
                                        td_id.clone(),
                                        !done,
                                        cx,
                                    );
                                })
                                .child(render_checkbox(done, true, pal))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .text_size(px(12.0))
                                        .text_color(if done { pal.muted } else { pal.text })
                                        .when(done, |el| el.line_through())
                                        .truncate()
                                        .child(td.content.clone()),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("info-td-del-{ti}")))
                                        .size(px(22.0))
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hexa(0xf05d67, 0.18)))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            social_actions::todo_delete_now(
                                                st_del.clone(),
                                                td_del_id.clone(),
                                                cx,
                                            );
                                        })
                                        .child(icon(IconKind::Trash, 12.0, pal.danger)),
                                ),
                        );
                    }
                }
            }
            body = body.child(todo_sec);
        }

        // 9) THIẾT LẬP BẢO MẬT (Tin nhắn tự xoá + Ẩn trò chuyện)
        {
            let mut sec_security = div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(make_sec_head(
                    "security",
                    t(lang, "Thiết lập bảo mật", "Security settings").to_string(),
                    None,
                    false,
                    cx,
                ));

            if !is_closed("security") {
                if !is_oa && !is_cloud {
                    let cur_ttl = self.auto_del_ttl;
                    let ttl_open = self.auto_del_open;
                    let view_ttl = cx.entity().clone();
                    sec_security = sec_security.child(
                        div()
                            .id("info-ttl-row")
                            .px(px(9.0))
                            .py(px(8.0))
                            .rounded(px(9.0))
                            .bg(pal.surface2)
                            .border_1()
                            .border_color(pal.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .on_click(move |_, _, cx| {
                                view_ttl.update(cx, |this, cx| {
                                    this.auto_del_open = !this.auto_del_open;
                                    cx.notify();
                                });
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(icon(IconKind::Clock, 15.0, pal.muted))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(pal.text)
                                                    .child(t(
                                                        lang,
                                                        "Tin nhắn tự xóa",
                                                        "Disappearing messages",
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(pal.muted)
                                                    .child(ttl_label(cur_ttl, lang)),
                                            ),
                                    ),
                            )
                            .child(icon(
                                if ttl_open {
                                    IconKind::ChevronUp
                                } else {
                                    IconKind::ChevronDown
                                },
                                13.0,
                                pal.muted,
                            )),
                    );

                    if ttl_open {
                        let mut chips = div().flex().flex_wrap().gap(px(5.0));
                        for (vi_l, en_l, val) in [
                            ("Không bao giờ", "Never", 0i64),
                            ("1 ngày", "1 day", 86_400_000i64),
                            ("7 ngày", "7 days", 604_800_000i64),
                            ("30 ngày", "30 days", 2_592_000_000i64),
                        ] {
                            let on = cur_ttl == val;
                            let view_c = cx.entity().clone();
                            let st_c = self.store.clone();
                            let tid_c = tid.clone();
                            chips = chips.child(
                                div()
                                    .id(SharedString::from(format!("info-ttl-{val}")))
                                    .px(px(9.0))
                                    .py(px(4.0))
                                    .rounded_full()
                                    .bg(if on { pal.accent_soft } else { pal.surface2 })
                                    .border_1()
                                    .border_color(if on { pal.accent } else { pal.border })
                                    .text_size(px(11.5))
                                    .text_color(if on { pal.accent_fg } else { pal.text2 })
                                    .cursor_pointer()
                                    .on_click(move |_, _, cx| {
                                        view_c.update(cx, |this, cx| {
                                            this.auto_del_ttl = val;
                                            this.auto_del_open = false;
                                            cx.notify();
                                        });
                                        let st = st_c.clone();
                                        let t_bg = tid_c.clone();
                                        cx.spawn(async move |cx: &mut AsyncApp| {
                                            let res = spawn_bg(async move {
                                                api::set_auto_delete_ttl(&t_bg, val).await
                                            })
                                            .await
                                            .unwrap_or_else(|e| Err(e.to_string()));
                                            st.update(cx, |s, cx| {
                                                let l = s.lang();
                                                match res {
                                                    Ok(()) => s.show_toast(
                                                        format!(
                                                            "{}: {}",
                                                            t(
                                                                l,
                                                                "Đã đặt tin nhắn tự xóa",
                                                                "Disappearing messages set to"
                                                            ),
                                                            t(l, vi_l, en_l)
                                                        ),
                                                        false,
                                                        cx,
                                                    ),
                                                    Err(e) => s.show_toast(e, true, cx),
                                                }
                                            });
                                        })
                                        .detach();
                                    })
                                    .child(t(lang, vi_l, en_l)),
                            );
                        }
                        sec_security = sec_security.child(chips);
                    }
                }

                let st_h = self.store.clone();
                let tid_h = tid.clone();
                let name_h = thread.name.clone();
                let hid = thread.hidden;
                sec_security = sec_security.child(
                    div()
                        .id("info-sec-hide-row")
                        .px(px(9.0))
                        .py(px(8.0))
                        .rounded(px(9.0))
                        .bg(pal.surface2)
                        .border_1()
                        .border_color(pal.border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            if hid {
                                social_actions::unhide_conv_now(st_h.clone(), tid_h.clone(), cx);
                            } else {
                                st_h.update(cx, |s, cx| {
                                    s.hide_conv_for = Some((tid_h.clone(), name_h.clone()));
                                    cx.notify();
                                });
                            }
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(icon(IconKind::EyeOff, 15.0, pal.muted))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(pal.text)
                                        .child(t(lang, "Ẩn trò chuyện", "Hide conversation")),
                                ),
                        )
                        .child(render_toggle_switch(hid, true, pal)),
                );
            }
            body = body.child(sec_security);
        }

        // 10) DANGER ZONE (Xoá lịch sử, Rời nhóm / Giải tán / Huỷ kết bạn / Chặn)
        {
            let _ = &my_uid;
            let mut danger = div().flex().flex_col().gap(px(6.0));
            let danger_row = |id: &'static str,
                              kind: IconKind,
                              lbl: &'static str,
                              on_click: Box<dyn Fn(&mut Window, &mut App) + 'static>|
             -> AnyElement {
                div()
                    .id(id)
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(9.0))
                    .bg(hexa(0xf05d67, if pal.is_dark { 0.10 } else { 0.07 }))
                    .border_1()
                    .border_color(hexa(0xf05d67, 0.24))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(hexa(0xf05d67, 0.20)))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_click(window, cx);
                    })
                    .child(icon(kind, 14.0, pal.danger))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.danger)
                            .child(lbl),
                    )
                    .into_any_element()
            };

            if !is_cloud {
                let st_d = self.store.clone();
                let tid_d = tid.clone();
                let nm_d = thread.name.clone();
                danger = danger.child(danger_row(
                    "info-danger-del",
                    IconKind::Trash,
                    t(lang, "Xoá lịch sử trò chuyện", "Delete chat history"),
                    Box::new(move |_, cx| {
                        st_d.update(cx, |s, cx| {
                            s.confirm_thread_act =
                                Some((tid_d.clone(), "delete".to_string(), nm_d.clone()));
                            cx.notify();
                        });
                    }),
                ));
            }

            if is_group {
                let st_lv = self.store.clone();
                let tid_lv = tid.clone();
                let nm_lv = thread.name.clone();
                if is_leader {
                    let st_dis = self.store.clone();
                    let tid_dis = tid.clone();
                    let nm_dis = thread.name.clone();
                    danger = danger.child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(card_icon_btn(
                                "info-danger-leave",
                                IconKind::Logout,
                                t(lang, "Rời nhóm", "Leave"),
                                CardBtnStyle::Danger,
                                pal,
                                move |_, cx| {
                                    st_lv.update(cx, |s, cx| {
                                        s.confirm_thread_act =
                                            Some((tid_lv.clone(), "leave".to_string(), nm_lv.clone()));
                                        cx.notify();
                                    });
                                },
                            ))
                            .child(card_icon_btn(
                                "info-danger-disperse",
                                IconKind::Trash,
                                t(lang, "Giải tán", "Disband"),
                                CardBtnStyle::Danger,
                                pal,
                                move |_, cx| {
                                    st_dis.update(cx, |s, cx| {
                                        s.confirm_thread_act = Some((
                                            tid_dis.clone(),
                                            "disperse".to_string(),
                                            nm_dis.clone(),
                                        ));
                                        cx.notify();
                                    });
                                },
                            )),
                    );
                } else {
                    danger = danger.child(danger_row(
                        "info-danger-leave",
                        IconKind::Logout,
                        t(lang, "Rời nhóm", "Leave group"),
                        Box::new(move |_, cx| {
                            st_lv.update(cx, |s, cx| {
                                s.confirm_thread_act =
                                    Some((tid_lv.clone(), "leave".to_string(), nm_lv.clone()));
                                cx.notify();
                            });
                        }),
                    ));
                }
            } else if !is_oa && !is_cloud {
                let st_uf = self.store.clone();
                let tid_uf = tid.clone();
                let nm_uf = thread.name.clone();
                let st_bl = self.store.clone();
                let tid_bl = tid.clone();
                danger = danger.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(card_icon_btn(
                            "info-danger-unfriend",
                            IconKind::Trash,
                            t(lang, "Huỷ kết bạn", "Unfriend"),
                            CardBtnStyle::Danger,
                            pal,
                            move |_, cx| {
                                social_actions::remove_friend_now(
                                    st_uf.clone(),
                                    tid_uf.clone(),
                                    nm_uf.clone(),
                                    cx,
                                );
                            },
                        ))
                        .child(card_icon_btn(
                            "info-danger-block",
                            IconKind::Shield,
                            t(lang, "Chặn", "Block"),
                            CardBtnStyle::Danger,
                            pal,
                            move |_, cx| {
                                social_actions::block_friend_now(
                                    st_bl.clone(),
                                    tid_bl.clone(),
                                    true,
                                    cx,
                                );
                            },
                        )),
                );
            }
            body = body.child(danger);
        }

        let live_vw = f32::from(window.viewport_size().width);
        let is_overlay = live_vw > 100.0 && live_vw < 1160.0;
        let info_w = if is_overlay {
            (live_vw - 64.0 - 44.0).clamp(260.0, 312.0)
        } else {
            300.0
        };
        div()
            .id("info-panel")
            .w(px(info_w))
            .h_full()
            .flex_shrink_0()
            .bg(pal.bg2)
            .border_l_1()
            .border_color(if is_overlay {
                pal.border_strong
            } else {
                pal.border
            })
            .flex()
            .flex_col()
            .child(top_header)
            .child(identity)
            .child(quick_row)
            .child(body)
            .into_any_element()
    }
}

/// Tiện ích dựng `InfoPanelView` trong Shell layout.
pub fn render_info_panel(view: &Entity<InfoPanelView>) -> AnyElement {
    view.clone().into_any_element()
}

// ---------------------------------------------------------------------------
// PersonCard Modal (cache bất đồng bộ profile + ảnh chung + nhóm chung)
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct CachedPersonExtra {
    detail: Option<api::UserProfileDetail>,
    shared_photos: Vec<api::MediaPhoto>,
    related_gids: Vec<String>,
}

const MAX_PERSON_CACHE_ENTRIES: usize = 256;

static PERSON_CACHE: OnceLock<Mutex<HashMap<String, CachedPersonExtra>>> = OnceLock::new();
static PERSON_INFLIGHT: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

pub fn clear_person_cache() {
    if let Some(c) = PERSON_CACHE.get() {
        if let Ok(mut g) = c.lock() {
            g.clear();
        }
    }
    if let Some(inf) = PERSON_INFLIGHT.get() {
        if let Ok(mut g) = inf.lock() {
            g.clear();
        }
    }
}

fn ensure_person_extra(store: &Entity<AppStore>, uid: &str, is_self: bool, cx: &mut App) -> CachedPersonExtra {
    if is_self || uid.trim().is_empty() {
        return CachedPersonExtra::default();
    }
    let (logged_in, sess_gen) = {
        let s = store.read(cx);
        (s.logged_in, s.session_gen)
    };
    if !logged_in {
        return CachedPersonExtra::default();
    }
    let cache = PERSON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(g) = cache.lock() {
        if let Some(hit) = g.get(uid) {
            return hit.clone();
        }
    }
    let inflight = PERSON_INFLIGHT.get_or_init(|| Mutex::new(HashSet::new()));
    let should_fetch = inflight
        .lock()
        .map(|mut g| g.insert(uid.to_string()))
        .unwrap_or(false);
    if should_fetch {
        let uid_bg = uid.to_string();
        let st = store.clone();
        cx.spawn(async move |cx: &mut AsyncApp| {
            let uid_k = uid_bg.clone();
            let extra = spawn_bg(async move {
                let (prof, media, groups) = tokio::join!(
                    api::user_profile(&uid_bg),
                    api::media(&uid_bg),
                    api::related_groups(&uid_bg),
                );
                CachedPersonExtra {
                    detail: prof.ok(),
                    shared_photos: media.photos,
                    related_gids: groups.unwrap_or_default(),
                }
            })
            .await
            .unwrap_or_default();

            st.update(cx, |s, cx| {
                if s.session_gen == sess_gen && s.logged_in {
                    if let Ok(mut g) = PERSON_CACHE
                        .get_or_init(|| Mutex::new(HashMap::new()))
                        .lock()
                    {
                        if g.len() >= MAX_PERSON_CACHE_ENTRIES && !g.contains_key(&uid_k) {
                            if let Some(evict_k) = g.keys().next().cloned() {
                                g.remove(&evict_k);
                            }
                        }
                        g.insert(uid_k.clone(), extra);
                    }
                    if let Ok(mut g) = PERSON_INFLIGHT
                        .get_or_init(|| Mutex::new(HashSet::new()))
                        .lock()
                    {
                        g.remove(&uid_k);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    CachedPersonExtra::default()
}

pub fn render_person_card(
    store: &Entity<AppStore>,
    person: &api::GroupMember,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (lang, pal, me_uid, me, thread_match, is_friend_list, all_threads) = {
        let s = store.read(cx);
        let me_uid = current_uid(s);
        let tm = s.threads.iter().find(|t| t.id == person.uid).cloned();
        let in_friends = s.friends.iter().any(|f| f.uid == person.uid);
        (
            s.lang(),
            palette(&s.shell_settings.theme),
            me_uid,
            s.me.clone(),
            tm,
            in_friends,
            s.threads.clone(),
        )
    };

    let is_self = (!me_uid.is_empty() && person.uid == me_uid)
        || (!store.read(cx).my_uid.is_empty() && person.uid == store.read(cx).my_uid);
    let extra = ensure_person_extra(store, &person.uid, is_self, cx);
    let detail = extra.detail.as_ref();

    let display = if is_self {
        if !me.name.is_empty() {
            me.name.clone()
        } else {
            person.name.clone()
        }
    } else if let Some(d) = detail.filter(|x| !x.name.is_empty()) {
        d.name.clone()
    } else if let Some(th) = thread_match.as_ref().filter(|x| !x.name.is_empty()) {
        th.name.clone()
    } else if !person.name.is_empty() {
        person.name.clone()
    } else {
        t(lang, "Người dùng Zalo", "Zalo User").to_string()
    };

    let avatar = if is_self && !me.avatar.is_empty() {
        me.avatar.clone()
    } else if let Some(d) = detail.filter(|x| !x.avatar.is_empty()) {
        d.avatar.clone()
    } else if !person.avatar.is_empty() {
        person.avatar.clone()
    } else {
        thread_match
            .as_ref()
            .map(|t| t.avatar.clone())
            .unwrap_or_default()
    };

    let cover = if is_self {
        me.cover.clone()
    } else {
        detail.map(|d| d.cover.clone()).unwrap_or_default()
    };
    let bio = if is_self {
        me.status.trim().to_string()
    } else {
        detail
            .map(|d| d.status.trim().to_string())
            .unwrap_or_default()
    };
    let gender_val = if is_self {
        me.gender
    } else {
        detail.map(|d| d.gender).unwrap_or(-1)
    };
    let sdob = if is_self {
        me.sdob.trim().to_string()
    } else {
        detail.map(|d| d.sdob.trim().to_string()).unwrap_or_default()
    };
    let phone = if is_self {
        me.phone.trim().to_string()
    } else {
        detail
            .map(|d| d.phone.trim().to_string())
            .unwrap_or_default()
    };
    let zalo_name = if is_self {
        String::new()
    } else {
        detail
            .map(|d| d.zalo_name.trim().to_string())
            .unwrap_or_default()
    };

    let is_oa = detail.is_some_and(|d| d.oa) || thread_match.as_ref().is_some_and(|t| t.oa);
    let is_friend = detail.is_some_and(|d| d.is_friend) || is_friend_list;
    let is_online = !is_self
        && !is_oa
        && (thread_match
            .as_ref()
            .is_some_and(|t| t.presence.eq_ignore_ascii_case("online") || t.presence == "1")
            || detail.is_some_and(|d| d.online));
    let is_pinned = thread_match.as_ref().is_some_and(|t| t.pinned);
    let is_muted = thread_match.as_ref().is_some_and(|t| t.muted);

    let mutual_groups: Vec<api::Thread> = extra
        .related_gids
        .iter()
        .filter_map(|gid| all_threads.iter().find(|t| t.group && &t.id == gid).cloned())
        .take(6)
        .collect();

    let st_bg = store.clone();
    let st_close = store.clone();

    // Cover full-bleed bo góc trên 13px — mặc định 192px, tự nới rộng xuống tới 240px khi ảnh bìa cao.
    let cover_box = if !cover.is_empty() {
        let st_clb = store.clone();
        let cov_u = cover.clone();
        let cover_h = if let Some(hit) =
            crate::ui::common::request_image_for_store(store, &cover, 960, 0, cx)
        {
            let sz = hit.size(0);
            let nw = (sz.width.0 as f32).max(1.0);
            let nh = (sz.height.0 as f32).max(1.0);
            ((380.0 * nh) / nw).clamp(192.0, 240.0)
        } else {
            192.0
        };
        div()
            .id("pc-cover-box")
            .relative()
            .w_full()
            .h(px(cover_h))
            .flex_shrink_0()
            .rounded_t(px(13.0))
            .overflow_hidden()
            .bg(if pal.is_dark { hex(0x13223b) } else { hex(0xdbeafe) })
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                chat_actions::open_media_lightbox(
                    st_clb.clone(),
                    LightboxItem::photo(cov_u.clone()),
                    cx,
                );
            })
            .child(crate::ui::common::render_async_cover_img(
                store, &cover, 960, cover_h, 13.0, pal, cx,
            ))
            .child(render_cover_scrim(pal))
    } else {
        render_clean_header_gradient(pal, 128.0).id("pc-cover-box")
    };
    let close_btn = div()
        .id("pc-close-btn")
        .absolute()
        .top(px(10.0))
        .right(px(10.0))
        .size(px(28.0))
        .rounded_full()
        .bg(hexa(0x000000, 0.50))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(hexa(0x000000, 0.72)))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            st_close.update(cx, |s, cx| {
                s.person_card = None;
                cx.notify();
            });
        })
        .child(icon(IconKind::Close, 15.0, hex(0xffffff)));

    // Avatar + Tên + Badges
    let av_click_u = avatar.clone();
    let st_avlb = store.clone();
    let mut badges = div().flex().flex_wrap().justify_center().gap(px(5.0));
    if is_online {
        badges = badges.child(pill_badge(
            t(lang, "Đang hoạt động", "Online"),
            hexa(0x22c55e, 0.16),
            pal.green,
        ));
    }
    if person.admin {
        badges = badges.child(pill_badge(
            t(lang, "Quản trị viên", "Admin"),
            pal.accent_soft,
            pal.accent_fg,
        ));
    }
    if is_oa {
        badges = badges.child(pill_badge(
            t(lang, "Tài khoản chính thức", "Official Account"),
            pal.accent_soft,
            pal.accent_fg,
        ));
    }
    if is_self {
        badges = badges.child(pill_badge(
            t(lang, "Tài khoản của bạn", "Your account"),
            pal.surface3,
            pal.text2,
        ));
    }

    let st_self_cam = store.clone();
    let st_self_name_ed = store.clone();
    let mut av_stage = div()
        .relative()
        .child(
            div()
                .id("pc-avatar-btn")
                .p(px(3.0))
                .rounded_full()
                .bg(pal.glass)
                .border_1()
                .border_color(pal.border_strong)
                .when(!av_click_u.is_empty(), |el| {
                    el.cursor_pointer().on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        chat_actions::open_media_lightbox(
                            st_avlb.clone(),
                            LightboxItem::photo(av_click_u.clone()),
                            cx,
                        );
                    })
                })
                .child(render_avatar(
                    store, &avatar, &display, 84.0, is_online, pal, cx,
                )),
        );
    if is_self {
        av_stage = av_stage.child(
            div()
                .id("pc-self-cam-btn")
                .absolute()
                .right(px(0.0))
                .bottom(px(0.0))
                .size(px(28.0))
                .rounded_full()
                .bg(pal.accent)
                .border_2()
                .border_color(pal.glass)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(pal.accent2))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    st_self_cam.update(cx, |s, cx| {
                        s.person_card = None;
                        s.profile_modal_open = true;
                        cx.notify();
                    });
                })
                .child(icon(IconKind::Camera, 13.0, pal.accent_ink)),
        );
    }

    let vp = window.viewport_size();
    let max_card_w = (f32::from(vp.width) - 32.0).max(280.0);
    let max_card_h = (f32::from(vp.height) - 48.0).max(280.0);

    // Phần thân cuộn bên trong cùng container với `cover_box` để avatar `mt(-44px)` nổi ĐÈ LÊN TRÊN nền bìa.
    let mut scroll = div()
        .px(px(18.0))
        .pb(px(18.0))
        .pt(px(0.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .mt(px(-44.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.0))
                .child(av_stage)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(17.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.text)
                                .child(display.clone()),
                        )
                        .when(is_self, |el| {
                            el.child(
                                div()
                                    .id("pc-self-name-edit")
                                    .size(px(26.0))
                                    .rounded(px(8.0))
                                    .bg(pal.surface2)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(pal.surface3))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        st_self_name_ed.update(cx, |s, cx| {
                                            s.person_card = None;
                                            s.profile_modal_open = true;
                                            cx.notify();
                                        });
                                    })
                                    .child(icon(IconKind::Edit, 13.0, pal.muted)),
                            )
                        }),
                )
                .child(badges)
                .when(!bio.is_empty(), |el| {
                    el.child(
                        div()
                            .text_size(px(12.5))
                            .text_color(pal.text2)
                            .text_center()
                            .child(bio),
                    )
                }),
        );

    // Hàng hành động chính
    if is_self {
        let st_ed = store.clone();
        let st_av_btn = store.clone();
        scroll = scroll.child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(
                    div()
                        .id("pc-self-edit")
                        .flex_1()
                        .h(px(36.0))
                        .rounded(px(9.0))
                        .bg(pal.accent)
                        .text_color(pal.accent_ink)
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.accent2))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            st_ed.update(cx, |s, cx| {
                                s.person_card = None;
                                s.profile_modal_open = true;
                                cx.notify();
                            });
                        })
                        .child(icon(IconKind::Edit, 14.0, pal.accent_ink))
                        .child(t(lang, "Cập nhật thông tin", "Edit profile")),
                )
                .child(
                    div()
                        .id("pc-self-avatar-open")
                        .flex_1()
                        .h(px(36.0))
                        .rounded(px(9.0))
                        .bg(pal.surface2)
                        .border_1()
                        .border_color(pal.border)
                        .text_color(pal.text)
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.surface3))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            st_av_btn.update(cx, |s, cx| {
                                s.person_card = None;
                                s.profile_modal_open = true;
                                cx.notify();
                            });
                        })
                        .child(icon(IconKind::Camera, 14.0, pal.text2))
                        .child(t(lang, "Đổi ảnh đại diện", "Change avatar")),
                ),
        );
    } else if !person.uid.is_empty() {
        // Hàng nút hành động chính cân đối theo chiều ngang kèm icon (khớp `.pc-actions` trên `main`)
        let st_msg = store.clone();
        let uid_msg = person.uid.clone();
        let msg_btn = card_icon_btn(
            "pc-act-msg",
            IconKind::Chat,
            t(lang, "Nhắn tin", "Message"),
            CardBtnStyle::Primary,
            pal,
            move |_, cx| {
                social_actions::open_direct_chat(st_msg.clone(), uid_msg.clone(), cx);
            },
        );
        if is_oa {
            scroll = scroll.child(div().w_full().flex().items_center().child(msg_btn));
        } else {
            let st_vc = store.clone();
            let uid_vc = person.uid.clone();
            let nm_vc = display.clone();
            let av_vc = avatar.clone();
            let st_vid = store.clone();
            let uid_vid = person.uid.clone();
            let nm_vid = display.clone();
            let av_vid = avatar.clone();
            let voice_btn = card_icon_btn(
                "pc-act-voice",
                IconKind::Phone,
                t(lang, "Gọi thoại", "Voice call"),
                CardBtnStyle::Ghost,
                pal,
                move |_, cx| {
                    st_vc.update(cx, |s, cx| {
                        s.person_card = None;
                        cx.notify();
                    });
                    call_actions::start_call_with_peer(
                        st_vc.clone(),
                        uid_vc.clone(),
                        nm_vc.clone(),
                        av_vc.clone(),
                        false,
                        cx,
                    );
                },
            );
            let video_btn = card_icon_btn(
                "pc-act-video",
                IconKind::Video,
                t(lang, "Gọi video", "Video call"),
                CardBtnStyle::Ghost,
                pal,
                move |_, cx| {
                    st_vid.update(cx, |s, cx| {
                        s.person_card = None;
                        cx.notify();
                    });
                    call_actions::start_call_with_peer(
                        st_vid.clone(),
                        uid_vid.clone(),
                        nm_vid.clone(),
                        av_vid.clone(),
                        true,
                        cx,
                    );
                },
            );
            if !is_friend {
                // 4 nút -> lưới 2×2 cân đối tuyệt đối (`.pc-actions.four-col` trên `main`)
                let st_fr = store.clone();
                let uid_fr = person.uid.clone();
                let nm_fr = display.clone();
                let add_btn = card_icon_btn(
                    "pc-act-addfr",
                    IconKind::UserPlus,
                    t(lang, "Kết bạn", "Add friend"),
                    CardBtnStyle::AccentSoft,
                    pal,
                    move |_, cx| {
                        social_actions::send_friend_req_now(
                            st_fr.clone(),
                            uid_fr.clone(),
                            nm_fr.clone(),
                            t(lang, "Xin chào, mình muốn kết bạn!", "Hi, I'd like to connect!")
                                .to_string(),
                            cx,
                        );
                    },
                );
                scroll = scroll.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(msg_btn)
                                .child(add_btn),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(voice_btn)
                                .child(video_btn),
                        ),
                );
            } else {
                // 3 nút -> 1 hàng 3 cột đều nhau (`.pc-actions.three-col` trên `main`)
                scroll = scroll.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(msg_btn)
                        .child(voice_btn)
                        .child(video_btn),
                );
            }
        }
    }

    // Thông tin cá nhân
    let has_info = gender_val == 0
        || gender_val == 1
        || !sdob.is_empty()
        || !phone.is_empty()
        || (!zalo_name.is_empty() && zalo_name != display);
    if has_info {
        let mut info_box = div()
            .p(px(10.0))
            .rounded(px(11.0))
            .bg(pal.surface2)
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.text2)
                    .child(t(lang, "Thông tin cá nhân", "Personal info")),
            );

        let info_row = |k: &str, v: String| -> AnyElement {
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(12.5))
                .child(div().text_color(pal.muted).child(k.to_string()))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.text)
                        .child(v),
                )
                .into_any_element()
        };

        if gender_val == 0 || gender_val == 1 {
            info_box = info_box.child(info_row(
                t(lang, "Giới tính", "Gender"),
                if gender_val == 1 {
                    t(lang, "Nữ", "Female").to_string()
                } else {
                    t(lang, "Nam", "Male").to_string()
                },
            ));
        }
        if !sdob.is_empty() {
            info_box = info_box.child(info_row(t(lang, "Ngày sinh", "Birthday"), sdob));
        }
        if !phone.is_empty() {
            info_box = info_box.child(info_row(t(lang, "Điện thoại", "Phone"), phone));
        }
        if !zalo_name.is_empty() && zalo_name != display {
            info_box = info_box.child(info_row(t(lang, "Tên Zalo", "Zalo name"), zalo_name));
        }
        scroll = scroll.child(info_box);
    }

    // Tài khoản & dữ liệu (Đồng bộ tin nhắn, Dung lượng & Đăng xuất khi xem chính mình)
    if is_self {
        let st_sy = store.clone();
        let st_st = store.clone();
        let st_lo = store.clone();
        scroll = scroll.child(
            div()
                .pt(px(8.0))
                .border_t_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text2)
                        .child(t(lang, "Tài khoản & dữ liệu", "Account & data")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("pc-self-sync")
                                .flex_1()
                                .h(px(34.0))
                                .px(px(8.0))
                                .rounded(px(9.0))
                                .bg(hexa(0x0b7cff, if pal.is_dark { 0.14 } else { 0.08 }))
                                .border_1()
                                .border_color(hexa(0x0b7cff, if pal.is_dark { 0.28 } else { 0.22 }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(5.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pal.accent_fg)
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(hexa(0x0b7cff, if pal.is_dark { 0.22 } else { 0.14 }))
                                })
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    st_sy.update(cx, |s, cx| {
                                        s.person_card = None;
                                        s.sync_open = true;
                                        cx.notify();
                                    });
                                    call_actions::sync_check(st_sy.clone(), cx);
                                })
                                .child(icon(IconKind::Cloud, 13.5, pal.accent_fg))
                                .child(t(lang, "Đồng bộ", "Sync")),
                        )
                        .child({
                            let pie_fg = if pal.is_dark {
                                hex(0xa78bfa)
                            } else {
                                hex(0x6d28d9)
                            };
                            div()
                                .id("pc-self-storage")
                                .flex_1()
                                .h(px(34.0))
                                .px(px(8.0))
                                .rounded(px(9.0))
                                .bg(hexa(0x8b5cf6, if pal.is_dark { 0.14 } else { 0.08 }))
                                .border_1()
                                .border_color(hexa(0x8b5cf6, if pal.is_dark { 0.30 } else { 0.22 }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(5.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pie_fg)
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(hexa(0x8b5cf6, if pal.is_dark { 0.22 } else { 0.15 }))
                                })
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    st_st.update(cx, |s, cx| {
                                        s.person_card = None;
                                        s.storage_modal_open = true;
                                        cx.notify();
                                    });
                                })
                                .child(icon(IconKind::PieChart, 13.5, pie_fg))
                                .child(t(lang, "Dung lượng", "Storage"))
                        })
                        .child(
                            div()
                                .id("pc-self-logout")
                                .flex_1()
                                .h(px(34.0))
                                .px(px(8.0))
                                .rounded(px(9.0))
                                .bg(hexa(0xf05d67, if pal.is_dark { 0.12 } else { 0.08 }))
                                .border_1()
                                .border_color(hexa(0xf05d67, 0.28))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(5.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pal.danger)
                                .cursor_pointer()
                                .hover(|s| s.bg(hexa(0xf05d67, 0.20)))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    st_lo.update(cx, |s, cx| {
                                        s.person_card = None;
                                        s.logout_wipe = false;
                                        s.logout_confirm = true;
                                        cx.notify();
                                    });
                                })
                                .child(icon(IconKind::Logout, 13.5, pal.danger))
                                .child(t(lang, "Đăng xuất", "Sign out")),
                        ),
                ),
        );
    }

    // Ảnh đã chia sẻ chung
    if !is_self && !extra.shared_photos.is_empty() {
        let mut ph_row = div().flex().items_center().gap(px(6.0));
        for (idx_p, item) in extra.shared_photos.iter().take(4).enumerate() {
            let hint = photo_hint(&item.kind);
            let ms = m::media_src(hint, &item.thumb, &item.url, &item.href);
            let preview = if ms.preview.is_empty() {
                ms.full.clone()
            } else {
                ms.preview.clone()
            };
            let is_vid = is_video_media(&item.kind, &item.url, &item.href, ms.video);
            let clicked = LightboxItem::media(ms.full, preview.clone(), is_vid);
            let st_lb = store.clone();
            let mut thumb_cell = div()
                .id(SharedString::from(format!("pc-shph-{idx_p}")))
                .relative()
                .size(px(88.0))
                .rounded(px(8.0))
                .overflow_hidden()
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    chat_actions::open_media_lightbox(st_lb.clone(), clicked.clone(), cx);
                })
                .child(render_async_img(
                    store, &preview, 180, 0, 88.0, 88.0, 8.0, pal, cx,
                ));
            if is_vid {
                thumb_cell = thumb_cell.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(hexa(0x000000, 0.16))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .size(px(32.0))
                                .rounded_full()
                                .bg(hexa(0x000000, 0.62))
                                .border_1()
                                .border_color(hexa(0xffffff, 0.85))
                                .flex()
                                .items_center()
                                .justify_center()
                                .pl(px(2.0))
                                .child(icon(IconKind::Play, 14.0, hex(0xffffff))),
                        ),
                );
            }
            ph_row = ph_row.child(thumb_cell);
        }
        scroll = scroll.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text2)
                        .child(format!(
                            "{} ({})",
                            t(lang, "Ảnh đã chia sẻ", "Shared photos"),
                            extra.shared_photos.len()
                        )),
                )
                .child(ph_row),
        );
    }

    // Nhóm chung
    if !is_self && !mutual_groups.is_empty() {
        let mut g_col = div().flex().flex_col().gap(px(5.0)).child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.text2)
                .child(format!(
                    "{} ({})",
                    t(lang, "Nhóm chung", "Mutual groups"),
                    mutual_groups.len()
                )),
        );
        for (gi, grp) in mutual_groups.iter().enumerate() {
            let st_g = store.clone();
            let gid = grp.id.clone();
            g_col = g_col.child(
                div()
                    .id(SharedString::from(format!("pc-mgrp-{gi}")))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(pal.surface2)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_click(move |_, _, cx| {
                        social_actions::open_direct_chat(st_g.clone(), gid.clone(), cx);
                    })
                    .child(render_avatar(
                        store, &grp.avatar, &grp.name, 26.0, false, pal, cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.5))
                            .text_color(pal.text)
                            .truncate()
                            .child(grp.name.clone()),
                    )
                    .child(icon(IconKind::ChevronRight, 13.0, pal.muted)),
            );
        }
        scroll = scroll.child(g_col);
    }

    // Quản lý hội thoại — danh sách mục thao tác gọn mắt, không dàn nhiều nút đóng khung nặng nề
    if !is_self && !person.uid.is_empty() {
        let menu_row = |id: &'static str,
                        kind: IconKind,
                        label: &'static str,
                        active: bool,
                        danger: bool,
                        on_click: Box<dyn Fn(&mut Window, &mut App)>|
         -> AnyElement {
            let fg = if danger {
                pal.danger
            } else if active {
                pal.accent_fg
            } else {
                pal.text
            };
            let ico_fg = if danger {
                pal.danger
            } else if active {
                pal.accent_fg
            } else {
                pal.muted
            };
            let hover_bg = if danger {
                hexa(0xf05d67, if pal.is_dark { 0.14 } else { 0.09 })
            } else {
                pal.surface2
            };
            div()
                .id(id)
                .w_full()
                .h(px(36.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_click(window, cx);
                })
                .child(icon(kind, 15.0, ico_fg))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .font_weight(if danger || active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(fg)
                        .truncate()
                        .child(label),
                )
                .when(!danger, |el| {
                    el.child(icon(IconKind::ChevronRight, 13.0, pal.faint))
                })
                .into_any_element()
        };

        let mut mlist = div()
            .pt(px(8.0))
            .border_t_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(px(2.0));

        if thread_match.is_some() {
            let st_p = store.clone();
            let uid_p = person.uid.clone();
            let st_m = store.clone();
            let uid_m = person.uid.clone();
            mlist = mlist
                .child(menu_row(
                    "pc-m-pin",
                    if is_pinned { IconKind::PinOff } else { IconKind::Pin },
                    if is_pinned {
                        t(lang, "Bỏ ghim hội thoại", "Unpin conversation")
                    } else {
                        t(lang, "Ghim hội thoại", "Pin conversation")
                    },
                    is_pinned,
                    false,
                    Box::new(move |_, cx| {
                        social_actions::conv_for_thread(
                            st_p.clone(),
                            uid_p.clone(),
                            "pin",
                            !is_pinned,
                            cx,
                        );
                    }),
                ))
                .child(menu_row(
                    "pc-m-mute",
                    if is_muted { IconKind::Unmute } else { IconKind::Mute },
                    if is_muted {
                        t(lang, "Bật thông báo", "Unmute notifications")
                    } else {
                        t(lang, "Tắt thông báo", "Mute notifications")
                    },
                    is_muted,
                    false,
                    Box::new(move |_, cx| {
                        social_actions::conv_for_thread(
                            st_m.clone(),
                            uid_m.clone(),
                            "mute",
                            !is_muted,
                            cx,
                        );
                    }),
                ));
        }

        if !is_oa {
            let st_ag = store.clone();
            let uid_ag = person.uid.clone();
            mlist = mlist.child(menu_row(
                "pc-m-addgrp",
                IconKind::Users,
                t(lang, "Thêm vào nhóm", "Add to group"),
                false,
                false,
                Box::new(move |_, cx| {
                    st_ag.update(cx, |s, cx| {
                        s.person_card = None;
                        s.add_to_group_for = Some(uid_ag.clone());
                        cx.notify();
                    });
                }),
            ));

            if is_friend {
                let st_bf = store.clone();
                let uid_bf = person.uid.clone();
                mlist = mlist.child(menu_row(
                    "pc-m-blockfeed",
                    IconKind::EyeOff,
                    t(lang, "Chặn xem Nhật ký", "Block Timeline"),
                    false,
                    false,
                    Box::new(move |_, cx| {
                        social_actions::block_feed_now(
                            st_bf.clone(),
                            uid_bf.clone(),
                            true,
                            cx,
                        );
                    }),
                ));
            }

            // Nhóm thao tác nguy hiểm tách biệt bằng đường kẻ mảnh
            let mut danger_list = div()
                .mt(px(4.0))
                .pt(px(6.0))
                .border_t_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(2.0));

            if is_friend {
                let st_uf = store.clone();
                let uid_uf = person.uid.clone();
                let nm_uf = display.clone();
                danger_list = danger_list.child(menu_row(
                    "pc-m-unfriend",
                    IconKind::Trash,
                    t(lang, "Huỷ kết bạn", "Unfriend"),
                    false,
                    true,
                    Box::new(move |_, cx| {
                        st_uf.update(cx, |s, cx| {
                            s.person_card = None;
                            cx.notify();
                        });
                        social_actions::remove_friend_now(
                            st_uf.clone(),
                            uid_uf.clone(),
                            nm_uf.clone(),
                            cx,
                        );
                    }),
                ));
            }

            let st_bl = store.clone();
            let uid_bl = person.uid.clone();
            danger_list = danger_list.child(menu_row(
                "pc-m-block",
                IconKind::Shield,
                t(lang, "Chặn tin nhắn và cuộc gọi", "Block messages & calls"),
                false,
                true,
                Box::new(move |_, cx| {
                    st_bl.update(cx, |s, cx| {
                        s.person_card = None;
                        cx.notify();
                    });
                    social_actions::block_friend_now(
                        st_bl.clone(),
                        uid_bl.clone(),
                        true,
                        cx,
                    );
                }),
            ));

            mlist = mlist.child(danger_list);
        }
        scroll = scroll.child(mlist);
    }

    let card = div()
        .relative()
        .w(px(440.0_f32.min(max_card_w)))
        .max_w(px(max_card_w))
        .max_h(px(max_card_h))
        .rounded(px(14.0))
        .bg(pal.glass)
        .border_1()
        .border_color(pal.border_strong)
        .shadow_lg()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .id("pc-scroll-body")
                .flex_1()
                .min_h(px(0.0))
                .max_h(px(max_card_h))
                .rounded_t(px(13.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .child(cover_box)
                .child(scroll),
        )
        .child(close_btn);

    modal_backdrop(
        "person-card-backdrop",
        pal,
        move |_, cx| {
            st_bg.update(cx, |s, cx| {
                s.person_card = None;
                cx.notify();
            });
        },
        card,
    )
}

// ---------------------------------------------------------------------------
// GroupCard Modal (View 1: Overview, View 2: Settings, View 3: Members)
// ---------------------------------------------------------------------------

pub fn render_group_card(
    store: &Entity<AppStore>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (
        lang,
        pal,
        thread,
        group,
        media,
        in_settings,
        in_members,
        is_leader,
        is_admin,
        my_uid,
    ) = {
        let s = store.read(cx);
        let thread = s.active_thread().cloned().unwrap_or_default();
        let gid = if !thread.id.is_empty() {
            thread.id.clone()
        } else {
            s.group_info.id.clone()
        };
        let matched = same_group_id(&s.group_info.id, &gid);
        let (is_leader, is_admin) = if matched {
            group_roles(s, &s.group_info)
        } else {
            (false, false)
        };
        (
            s.lang(),
            palette(&s.shell_settings.theme),
            thread,
            s.group_info.clone(),
            s.media.clone(),
            s.group_popup_settings,
            s.group_popup_members,
            is_leader,
            is_admin,
            current_uid(s),
        )
    };

    let gid = if !thread.id.is_empty() {
        thread.id.clone()
    } else {
        group.id.clone()
    };
    let group_matched = same_group_id(&group.id, &gid);
    let gname = if !thread.name.is_empty() {
        thread.name.clone()
    } else {
        group.name.clone()
    };
    let av_src = if group_matched && !group.avatar.is_empty() {
        group.avatar.clone()
    } else {
        thread.avatar.clone()
    };
    let total = if group_matched {
        group
            .total
            .max(thread.member)
            .max(group.members.len() as i64)
    } else {
        thread.member
    };
    let gs = if group_matched {
        group.settings.clone()
    } else {
        api::GroupSettings::default()
    };
    let can_edit_meta = is_admin || !gs.block_name;

    let close_popup = |st: &Entity<AppStore>, cx: &mut App| {
        st.update(cx, |s, cx| {
            s.group_popup_open = false;
            s.group_popup_settings = false;
            s.group_popup_members = false;
            cx.notify();
        });
    };

    let st_bg = store.clone();
    let card_inner: AnyElement = if in_settings {
        // ---- View 2: Quản lý nhóm ----
        let st_back = store.clone();
        let st_cl = store.clone();
        let head = div()
            .w_full()
            .px(px(14.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(pal.border)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .id("gc-set-back")
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(6.0))
                    .py(px(4.0))
                    .rounded(px(7.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_click(move |_, _, cx| {
                        st_back.update(cx, |s, cx| {
                            s.group_popup_settings = false;
                            cx.notify();
                        });
                    })
                    .child(icon(IconKind::ChevronLeft, 15.0, pal.text2))
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text)
                            .child(t(lang, "Quản lý nhóm", "Group settings")),
                    ),
            )
            .child(
                div()
                    .id("gc-set-close")
                    .size(px(28.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_click(move |_, _, cx| close_popup(&st_cl, cx))
                    .child(icon(IconKind::Close, 15.0, pal.muted)),
            );

        let mut list = div()
            .id("gc-set-scroll")
            .max_h(px(460.0))
            .overflow_y_scroll()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0));

        if !is_admin {
            list = list.child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(9.0))
                    .bg(pal.accent_soft)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(icon(IconKind::Info, 14.0, pal.accent_fg))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.accent_fg)
                            .child(t(
                                lang,
                                "Chỉ trưởng/phó nhóm mới có thể thay đổi cài đặt nhóm",
                                "Only group owner/admins can change group settings",
                            )),
                    ),
            );
        }

        list = list.child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.muted)
                .child(t(
                    lang,
                    "Cho phép các thành viên trong nhóm:",
                    "Allow group members to:",
                )),
        );

        for (idx, (vi, en, checked)) in [
            ("Thay đổi tên & ảnh đại diện của nhóm", "Change group name & avatar", !gs.block_name),
            ("Ghim tin nhắn, ghi chú, bình chọn", "Pin messages, notes & polls", !gs.set_topic_only),
            ("Tạo mới ghi chú, nhắc hẹn", "Create notes & reminders", !gs.lock_create_post),
            ("Tạo mới bình chọn", "Create polls", !gs.lock_create_poll),
            ("Gửi tin nhắn", "Send messages", !gs.lock_send_msg),
        ]
        .iter()
        .enumerate()
        {
            let st_u = store.clone();
            let gid_u = gid.clone();
            let cur_s = gs.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("gc-chk-{idx}")))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(9.0))
                    .bg(pal.surface2)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .when(is_admin, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .on_click(move |_, _, cx| {
                                let mut next = cur_s.clone();
                                match idx {
                                    0 => next.block_name = !cur_s.block_name,
                                    1 => next.set_topic_only = !cur_s.set_topic_only,
                                    2 => next.lock_create_post = !cur_s.lock_create_post,
                                    3 => next.lock_create_poll = !cur_s.lock_create_poll,
                                    4 => next.lock_send_msg = !cur_s.lock_send_msg,
                                    _ => {}
                                }
                                social_actions::update_group_settings_now(
                                    st_u.clone(),
                                    gid_u.clone(),
                                    next,
                                    cx,
                                );
                            })
                    })
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.5))
                            .text_color(pal.text)
                            .child(t(lang, vi, en)),
                    )
                    .child(render_checkbox(*checked, is_admin, pal)),
            );
        }

        list = list.child(div().w_full().h(px(1.0)).bg(pal.border));

        for (idx, (vi, en, on)) in [
            ("Chế độ phê duyệt thành viên mới", "Membership approval", gs.join_appr),
            ("Đánh dấu tin nhắn từ trưởng/phó nhóm", "Highlight messages from owner/admins", gs.sign_admin_msg),
            ("Cho phép thành viên mới đọc tin gần nhất", "Allow new members to read recent messages", gs.enable_msg_history),
            ("Cho phép dùng link tham gia nhóm", "Allow joining via invite link", gs.enable_link),
        ]
        .iter()
        .enumerate()
        {
            let st_u = store.clone();
            let gid_u = gid.clone();
            let cur_s = gs.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("gc-sw-{idx}")))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(9.0))
                    .bg(pal.surface2)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .when(is_admin, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .on_click(move |_, _, cx| {
                                if idx == 3 {
                                    social_actions::toggle_group_link_now(
                                        st_u.clone(),
                                        gid_u.clone(),
                                        !cur_s.enable_link,
                                        cx,
                                    );
                                } else {
                                    let mut next = cur_s.clone();
                                    match idx {
                                        0 => next.join_appr = !cur_s.join_appr,
                                        1 => next.sign_admin_msg = !cur_s.sign_admin_msg,
                                        2 => next.enable_msg_history = !cur_s.enable_msg_history,
                                        _ => {}
                                    }
                                    social_actions::update_group_settings_now(
                                        st_u.clone(),
                                        gid_u.clone(),
                                        next,
                                        cx,
                                    );
                                }
                            })
                    })
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.5))
                            .text_color(pal.text)
                            .child(t(lang, vi, en)),
                    )
                    .child(render_toggle_switch(*on, is_admin, pal)),
            );
        }

        if is_leader {
            let st_dis = store.clone();
            let gid_dis = gid.clone();
            let nm_dis = gname.clone();
            list = list.child(div().w_full().h(px(1.0)).bg(pal.border)).child(action_btn(
                "gc-set-disband",
                t(lang, "Giải tán nhóm", "Disband group"),
                true,
                true,
                pal,
                move |_, cx| {
                    close_popup(&st_dis, cx);
                    st_dis.update(cx, |s, cx| {
                        s.confirm_thread_act =
                            Some((gid_dis.clone(), "disperse".to_string(), nm_dis.clone()));
                        cx.notify();
                    });
                },
            ));
        }

        div()
            .flex()
            .flex_col()
            .child(head)
            .child(list)
            .into_any_element()
    } else if in_members {
        // ---- View 3: Danh sách thành viên nhóm ----
        let members = if group_matched {
            sorted_members(&group)
        } else {
            Vec::new()
        };
        let st_back = store.clone();
        let st_inv = store.clone();
        let st_cl = store.clone();
        let head = div()
            .w_full()
            .px(px(14.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(pal.border)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .id("gc-mem-back")
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(6.0))
                    .py(px(4.0))
                    .rounded(px(7.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_click(move |_, _, cx| {
                        st_back.update(cx, |s, cx| {
                            s.group_popup_members = false;
                            cx.notify();
                        });
                    })
                    .child(icon(IconKind::ChevronLeft, 15.0, pal.text2))
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text)
                            .child(format!("{} ({total})", t(lang, "Thành viên", "Members"))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("gc-mem-invite")
                            .size(px(28.0))
                            .rounded(px(7.0))
                            .bg(pal.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                close_popup(&st_inv, cx);
                                if st_inv.read(cx).friends.is_empty() {
                                    social_actions::load_contacts_now(st_inv.clone(), cx);
                                }
                                st_inv.update(cx, |s, cx| {
                                    s.invite_group_open = true;
                                    cx.notify();
                                });
                            })
                            .child(icon(IconKind::UserPlus, 14.0, pal.accent_fg)),
                    )
                    .child(
                        div()
                            .id("gc-mem-close")
                            .size(px(28.0))
                            .rounded(px(7.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.surface3))
                            .on_click(move |_, _, cx| close_popup(&st_cl, cx))
                            .child(icon(IconKind::Close, 15.0, pal.muted)),
                    ),
            );

        let vp_m = window.viewport_size();
        let mem_max_h = (f32::from(vp_m.height) - 130.0).max(200.0);
        let mut mlist = div()
            .id("gc-mem-scroll")
            .max_h(px(mem_max_h))
            .overflow_y_scroll()
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(6.0));

        if members.is_empty() {
            mlist = mlist.child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.muted)
                    .child(if total > 0 && group_matched {
                        t(
                            lang,
                            "Nhóm cộng đồng này đang ẩn danh sách thành viên.",
                            "This community hides its full member list.",
                        )
                    } else {
                        t(lang, "Đang tải danh sách thành viên…", "Loading members…")
                    }),
            );
        } else {
            if total > members.len() as i64 {
                mlist = mlist.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .mb(px(4.0))
                        .rounded(px(8.0))
                        .bg(pal.surface2)
                        .border_1()
                        .border_color(pal.border)
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .text_size(px(11.5))
                        .text_color(pal.muted)
                        .child(icon(IconKind::Info, 13.0, pal.accent_fg))
                        .child(if lang.is_en() {
                            format!(
                                "Showing {} visible admins/members of {total} total",
                                members.len()
                            )
                        } else {
                            format!(
                                "Hiển thị {} quản trị viên / thành viên công khai trên tổng {total}",
                                members.len()
                            )
                        }),
                );
            }
            for (mi, mem) in members.iter().enumerate() {
                let is_owner_m = !group.creator_id.is_empty() && mem.uid == group.creator_id;
                let is_adm_m = mem.admin || group.admin_ids.iter().any(|id| id == &mem.uid);
                let can_kick =
                    is_admin && !mem.uid.is_empty() && mem.uid != my_uid && !is_owner_m && !is_adm_m;

                let display_name = if !api::looks_unresolved_uid_name(&mem.name, &mem.uid) {
                    mem.name.clone()
                } else {
                    t(lang, "Thành viên Zalo", "Zalo Member").to_string()
                };
                let st_p = store.clone();
                let mut mem_c = mem.clone();
                if api::looks_unresolved_uid_name(&mem_c.name, &mem_c.uid) {
                    mem_c.name = display_name.clone();
                }
                let st_k = store.clone();
                let gid_k = gid.clone();
                let muid_k = mem.uid.clone();
                let mname_k = display_name.clone();

                let mut row = div()
                    .id(SharedString::from(format!("gc-mfull-{mi}")))
                    .w_full()
                    .px(px(9.0))
                    .py(px(7.0))
                    .rounded(px(9.0))
                    .bg(pal.surface2)
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.surface3))
                    .on_click(move |_, _, cx| {
                        close_popup(&st_p, cx);
                        social_actions::open_person_card(st_p.clone(), mem_c.clone(), cx);
                    })
                    .child(render_avatar(
                        store, &mem.avatar, &display_name, 32.0, false, pal, cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text)
                            .truncate()
                            .child(display_name),
                    );

                if is_owner_m {
                    row = row.child(pill_badge(
                        t(lang, "Trưởng nhóm", "Owner"),
                        pal.accent_soft,
                        pal.accent_fg,
                    ));
                } else if is_adm_m {
                    row = row.child(pill_badge(
                        t(lang, "Phó nhóm", "Admin"),
                        pal.accent_soft,
                        pal.accent_fg,
                    ));
                }
                if can_kick {
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("gc-mkick-{mi}")))
                            .size(px(24.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(hexa(0xf05d67, 0.18)))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                social_actions::group_kick_member_now(
                                    st_k.clone(),
                                    gid_k.clone(),
                                    muid_k.clone(),
                                    mname_k.clone(),
                                    cx,
                                );
                            })
                            .child(icon(IconKind::Close, 12.0, pal.danger)),
                    );
                }
                mlist = mlist.child(row);
            }
        }

        div()
            .flex()
            .flex_col()
            .child(head)
            .child(mlist)
            .into_any_element()
    } else {
        // ---- View 1: Thông tin nhóm ----
        let st_cl = store.clone();
        let st_av = store.clone();
        let gid_av = gid.clone();
        let st_chat = store.clone();
        let st_allm = store.clone();
        let st_set = store.clone();
        let st_lv = store.clone();
        let gid_lv = gid.clone();
        let nm_lv = gname.clone();

        let members_preview: Vec<api::GroupMember> = if group_matched {
            sorted_members(&group).into_iter().take(4).collect()
        } else {
            Vec::new()
        };

        let gc_mavs: Vec<String> = if !group.member_avatars.is_empty() {
            group.member_avatars.clone()
        } else {
            members_preview
                .iter()
                .map(|m| m.avatar.clone())
                .filter(|u| !u.trim().is_empty())
                .collect()
        };
        let gc_mcnt = group.total.max(members_preview.len() as i64);
        let av_ring = div()
            .p(px(3.0))
            .rounded_full()
            .bg(pal.glass)
            .border_1()
            .border_color(pal.border_strong)
            .child(render_group_avatar(
                store, &av_src, &gname, &gc_mavs, gc_mcnt, 72.0, pal.surface, pal, cx,
            ));
        let mut av_box = div().relative().child(av_ring);
        if can_edit_meta && !gid_av.is_empty() {
            av_box = av_box.child(
                div()
                    .id("gc-av-cam")
                    .absolute()
                    .bottom(px(0.0))
                    .right(px(0.0))
                    .size(px(24.0))
                    .rounded_full()
                    .bg(pal.accent)
                    .border_2()
                    .border_color(pal.glass)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.accent2))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        social_actions::pick_and_upload_group_avatar(
                            st_av.clone(),
                            gid_av.clone(),
                            cx,
                        );
                    })
                    .child(icon(IconKind::Camera, 12.0, pal.accent_ink)),
            );
        }

        // Nhóm KHÔNG có ảnh bìa — tuyệt đối không lấy avatar nhóm/thành viên làm hình nền.
        let gc_cover = render_clean_header_gradient(pal, 96.0);
        let st_cl_cov = st_cl.clone();
        let gc_close_btn = div()
            .id("gc-close-btn")
            .absolute()
            .top(px(10.0))
            .right(px(10.0))
            .size(px(28.0))
            .rounded_full()
            .bg(hexa(0x000000, 0.42))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(hexa(0x000000, 0.68)))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                close_popup(&st_cl_cov, cx);
            })
            .child(icon(IconKind::Close, 15.0, hex(0xffffff)));

        let vp_g = window.viewport_size();
        let gc_scroll_max = (f32::from(vp_g.height) - 48.0).max(240.0);
        let st_set_top = st_set.clone();
        let mut body = div()
            .px(px(18.0))
            .pb(px(18.0))
            .pt(px(0.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .mt(px(-40.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.0))
                    .child(av_box)
                    .child(
                        div()
                            .text_size(px(16.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.text)
                            .text_center()
                            .child(gname.clone()),
                    )
                    .when(total > 0, |el| {
                        el.child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.muted)
                                .child(format!("{total} {}", t(lang, "thành viên", "members"))),
                        )
                    }),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(card_icon_btn(
                        "gc-btn-msg",
                        IconKind::Chat,
                        t(lang, "Nhắn tin", "Message"),
                        CardBtnStyle::Primary,
                        pal,
                        move |_, cx| close_popup(&st_chat, cx),
                    ))
                    .child(card_icon_btn(
                        "gc-open-settings",
                        IconKind::Settings,
                        t(lang, "Quản lý nhóm", "Manage group"),
                        CardBtnStyle::AccentSoft,
                        pal,
                        move |_, cx| {
                            st_set_top.update(cx, |s, cx| {
                                s.group_popup_settings = true;
                                s.group_popup_members = false;
                                cx.notify();
                            });
                        },
                    )),
            );

        // Thành viên preview: dải avatar chồng lên nhau chuẩn `.gcard-mem-strip` trên `main`
        let st_allm_strip = st_allm.clone();
        let mut av_strip = div().flex().items_center().pl(px(8.0));
        for (mi, mem) in members_preview.iter().enumerate() {
            let st_m = store.clone();
            let mem_c = mem.clone();
            av_strip = av_strip.child(
                div()
                    .id(SharedString::from(format!("gc-mprev-{mi}")))
                    .when(mi > 0, |el| el.ml(px(-8.0)))
                    .rounded_full()
                    .border_2()
                    .border_color(pal.glass)
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        close_popup(&st_m, cx);
                        social_actions::open_person_card(st_m.clone(), mem_c.clone(), cx);
                    })
                    .child(render_avatar(
                        store, &mem.avatar, &mem.name, 36.0, false, pal, cx,
                    )),
            );
        }
        av_strip = av_strip.child(
            div()
                .id("gc-open-members-dot")
                .ml(px(6.0))
                .size(px(36.0))
                .rounded_full()
                .bg(pal.surface2)
                .border_1()
                .border_color(pal.border)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(pal.surface3))
                .on_click(move |_, _, cx| {
                    st_allm_strip.update(cx, |s, cx| {
                        s.group_popup_settings = false;
                        s.group_popup_members = true;
                        cx.notify();
                    });
                })
                .child(icon(IconKind::MoreHoriz, 15.0, pal.text2)),
        );

        let mem_sec = div()
            .pt(px(10.0))
            .border_t_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text)
                            .child(format!("{} ({total})", t(lang, "Thành viên", "Members"))),
                    )
                    .child(
                        div()
                            .id("gc-open-members")
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .text_size(px(12.0))
                            .text_color(pal.accent_fg)
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                st_allm.update(cx, |s, cx| {
                                    s.group_popup_settings = false;
                                    s.group_popup_members = true;
                                    cx.notify();
                                });
                            })
                            .child(t(lang, "Xem tất cả", "View all"))
                            .child(icon(IconKind::ChevronRight, 12.0, pal.accent_fg)),
                    ),
            )
            .child(av_strip);
        body = body.child(mem_sec);

        // Ảnh/Video preview
        if !media.photos.is_empty() {
            let mut ph_row = div().flex().items_center().gap(px(6.0));
            for (i, p) in media.photos.iter().take(4).enumerate() {
                let hint = photo_hint(&p.kind);
                let ms = m::media_src(hint, &p.thumb, &p.url, &p.href);
                let preview = if ms.preview.is_empty() {
                    ms.full.clone()
                } else {
                    ms.preview.clone()
                };
                let clicked = LightboxItem::media(ms.full, preview.clone(), ms.video);
                let st_lb = store.clone();
                ph_row = ph_row.child(
                    div()
                        .id(SharedString::from(format!("gc-ph-{i}")))
                        .size(px(86.0))
                        .rounded(px(8.0))
                        .overflow_hidden()
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            close_popup(&st_lb, cx);
                            chat_actions::open_media_lightbox(st_lb.clone(), clicked.clone(), cx);
                        })
                        .child(render_async_img(
                            store, &preview, 160, 0, 86.0, 86.0, 8.0, pal, cx,
                        )),
                );
            }
            body = body.child(
                div()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(pal.border)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text)
                            .child(t(lang, "Ảnh / Video", "Photos / Videos")),
                    )
                    .child(ph_row),
            );
        }

        // Nhóm thao tác nguy hiểm dạng dòng danh sách gọn gàng (không dàn nút đóng khung nặng)
        let danger_row = |id: &'static str,
                          kind: IconKind,
                          label: &'static str,
                          on_click: Box<dyn Fn(&mut Window, &mut App)>|
         -> AnyElement {
            let hover_bg = hexa(0xf05d67, if pal.is_dark { 0.14 } else { 0.09 });
            div()
                .id(id)
                .w_full()
                .h(px(36.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_click(window, cx);
                })
                .child(icon(kind, 15.0, pal.danger))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.danger)
                        .truncate()
                        .child(label),
                )
                .into_any_element()
        };

        let mut foot = div()
            .pt(px(8.0))
            .border_t_1()
            .border_color(pal.border)
            .w_full()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(danger_row(
                "gc-leave-btn",
                IconKind::Logout,
                t(lang, "Rời nhóm", "Leave group"),
                Box::new(move |_, cx| {
                    close_popup(&st_lv, cx);
                    st_lv.update(cx, |s, cx| {
                        s.confirm_thread_act =
                            Some((gid_lv.clone(), "leave".to_string(), nm_lv.clone()));
                        cx.notify();
                    });
                }),
            ));

        if is_leader {
            let st_dis = store.clone();
            let gid_dis = gid.clone();
            let nm_dis = gname.clone();
            foot = foot.child(danger_row(
                "gc-disband-btn",
                IconKind::Trash,
                t(lang, "Giải tán nhóm", "Disband group"),
                Box::new(move |_, cx| {
                    close_popup(&st_dis, cx);
                    st_dis.update(cx, |s, cx| {
                        s.confirm_thread_act =
                            Some((gid_dis.clone(), "disperse".to_string(), nm_dis.clone()));
                        cx.notify();
                    });
                }),
            ));
        }

        body = body.child(foot);
        let _ = (st_cl, st_set);

        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .child(
                div()
                    .id("gc-v1-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .max_h(px(gc_scroll_max))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .child(gc_cover)
                    .child(body),
            )
            .child(gc_close_btn)
            .into_any_element()
    };

    let vp_gc = window.viewport_size();
    let max_gc_w = (f32::from(vp_gc.width) - 32.0).max(280.0);
    let max_gc_h = (f32::from(vp_gc.height) - 48.0).max(280.0);
    let card = div()
        .w(px(390.0_f32.min(max_gc_w)))
        .max_w(px(max_gc_w))
        .max_h(px(max_gc_h))
        .rounded(px(14.0))
        .bg(pal.glass)
        .border_1()
        .border_color(pal.border_strong)
        .shadow_lg()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(card_inner);

    modal_backdrop(
        "group-card-backdrop",
        pal,
        move |_, cx| close_popup(&st_bg, cx),
        card,
    )
}
