//! Root GPUI Shell và điều phối toàn bộ giao diện Zagi Call (3-pane + Login + Overlays + Cửa sổ cuộc gọi).

pub mod active_call_window;
pub mod ai_digest;
pub mod bubbles;
pub mod call;
pub mod call_window;
pub mod chat;
pub mod common;
pub mod composer;
pub mod contacts;
pub mod features;
pub mod icons;
pub mod info;
pub mod lightbox;
pub mod login;
pub mod media;
pub mod menu;
pub mod modals;
pub mod picker;
pub mod profile;
pub mod rail;
pub mod reaction;
pub mod rich;
pub mod rows;
pub mod settings;
pub mod sidebar;
pub mod contact_manager;
pub mod storage_modal;
pub mod theme;

use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Animation, AnimationExt as _, BoxShadow, MouseButton, StatefulInteractiveElement as _,
    StyledImage as _, div, ease_out_quint, point, px, size,
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Styled, Subscription, Window,
};

use crate::app::{chat_actions, AppEvent, AppStore};
use crate::system;

/// Ngưỡng thu gọn cột danh sách (sidebar) sang ngăn kéo nổi overlay phủ lên màn hoạt động.
const COMPACT_SIDEBAR_BP: f64 = 900.0;
/// Ngưỡng chuyển bảng Thông tin hội thoại (Info) sang ngăn kéo nổi phủ mép phải khung chat.
const OVERLAY_INFO_BP: f64 = 1160.0;

/// Cửa sổ chính của Zagi Call trên GPUI: chuyển đổi mượt giữa màn Đăng nhập QR và
/// Shell 3-pane, đồng thời gắn toàn bộ overlay tầng gốc.
pub struct RootShell {
    store: Entity<AppStore>,
    focus_handle: FocusHandle,
    sidebar: Entity<sidebar::SidebarView>,
    chat: Entity<chat::ChatPaneView>,
    composer: Entity<composer::ComposerView>,
    picker: Entity<picker::PickerView>,
    info: Entity<info::InfoPanelView>,
    contacts: Entity<contacts::ContactsPaneView>,
    create_group_modal: Entity<contacts::CreateGroupModalView>,
    invite_members_modal: Entity<contacts::InviteMembersModalView>,
    group_call_pick_modal: Entity<call::GroupCallPickModalView>,
    group_call_invite_modal: Entity<call::GroupCallInviteModalView>,
    call_pill: Entity<call::CallPillView>,
    profile_modal: Entity<profile::ProfileModalView>,
    settings_modal: Entity<settings::SettingsModalView>,
    storage_modal: Entity<storage_modal::StorageModalView>,
    contact_manager: Entity<contact_manager::ContactManagerModalView>,
    lightbox: Entity<lightbox::LightboxView>,
    modals: Entity<modals::GlobalModalsView>,
    pending_geom: Option<(f64, f64, bool)>,
    geom_save_seq: u64,
    last_title_unread: i64,
    last_window_title: String,
    last_viewport: (f64, f64),
    last_compact_layout: bool,
    last_show_info: bool,
    last_compact_sidebar_open: bool,
    local_sidebar_anim_gen: u64,
    local_info_anim_gen: u64,
    last_theme: String,
    _subs: Vec<Subscription>,
}

impl RootShell {
    pub fn new(store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();

        let sidebar = cx.new(|cx| sidebar::SidebarView::new(store.clone(), window, cx));
        let chat = cx.new(|cx| chat::ChatPaneView::new(store.clone(), window, cx));
        let composer = cx.new(|cx| composer::ComposerView::new(store.clone(), window, cx));
        let picker = cx.new(|cx| picker::PickerView::new(store.clone(), window, cx));
        let info = cx.new(|cx| info::InfoPanelView::new(store.clone(), window, cx));
        let contacts = cx.new(|cx| contacts::ContactsPaneView::new(store.clone(), window, cx));
        let create_group_modal =
            cx.new(|cx| contacts::CreateGroupModalView::new(store.clone(), window, cx));
        let invite_members_modal =
            cx.new(|cx| contacts::InviteMembersModalView::new(store.clone(), window, cx));
        let group_call_pick_modal =
            cx.new(|cx| call::GroupCallPickModalView::new(store.clone(), window, cx));
        let group_call_invite_modal =
            cx.new(|cx| call::GroupCallInviteModalView::new(store.clone(), window, cx));
        let call_pill = cx.new(|cx| call::CallPillView::new(store.clone(), cx));
        let profile_modal = cx.new(|cx| profile::ProfileModalView::new(store.clone(), window, cx));
        let settings_modal =
            cx.new(|cx| settings::SettingsModalView::new(store.clone(), window, cx));
        let storage_modal =
            cx.new(|cx| storage_modal::StorageModalView::new(store.clone(), window, cx));
        let contact_manager =
            cx.new(|cx| contact_manager::ContactManagerModalView::new(store.clone(), window, cx));
        let lightbox = cx.new(|cx| lightbox::LightboxView::new(store.clone(), cx));
        let modals = cx.new(|cx| modals::GlobalModalsView::new(store.clone(), window, cx));

        let mut subs = Vec::new();
        subs.push(cx.observe_window_activation(window, |_this, window, _cx| {
            system::SystemManager::set_window_focused(window.is_window_active());
        }));
        subs.push(cx.observe_in(&store, window, |this, _, window, cx| {
            let unread = this.store.read(cx).unread_total();
            if unread != this.last_title_unread {
                this.last_title_unread = unread;
                system::SystemManager::set_unread(unread);
            }
            window.refresh();
            cx.notify();
        }));

        subs.push(cx.subscribe_in(
            &store,
            window,
            |_this, _store, ev: &AppEvent, window, cx| match ev {
                AppEvent::LoggedInChanged(logged_in) => {
                    if *logged_in {
                        let (w, h, max) = system::saved_chat_window_size();
                        window.resize(size(px(w as f32), px(h as f32)));
                        if max && !window.is_maximized() {
                            window.zoom_window();
                        }
                    } else {
                        if window.is_maximized() {
                            window.zoom_window();
                        }
                        window.resize(size(px(400.0), px(640.0)));
                    }
                    cx.notify();
                }
                AppEvent::StateChanged
                | AppEvent::ScrollChatBottom
                | AppEvent::ScrollChatToIndex(_)
                | AppEvent::ScrollSidebarTop
                | AppEvent::MediaCacheUpdated(_)
                | AppEvent::ComposerInsertText(_)
                | AppEvent::ComposerSetDraft(_) => {
                    cx.notify();
                }
                AppEvent::FocusMainWindow
                | AppEvent::QuitApp
                | AppEvent::SyncIncomingCallWindow(_)
                | AppEvent::SyncActiveCallWindow(_)
                | AppEvent::FocusComposer => {}
            },
        ));

        subs.push(cx.observe_window_activation(window, |this, window, cx| {
            let active = window.is_window_active();
            system::SystemManager::set_window_focused(active);
            if active && this.store.read(cx).logged_in {
                chat_actions::mark_active_read_now(this.store.clone(), cx);
            }
        }));

        subs.push(cx.observe_window_bounds(window, |this, window, cx| {
            let vp = window.viewport_size();
            let w = f32::from(vp.width) as f64;
            let h = f32::from(vp.height) as f64;
            if this.store.read(cx).logged_in && w >= 700.0 && h >= 480.0 {
                let max = window.is_maximized();
                this.pending_geom = Some((w, h, max));
                this.geom_save_seq = this.geom_save_seq.wrapping_add(1);
                let seq = this.geom_save_seq;
                cx.spawn(async move |weak, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(400))
                        .await;
                    let to_save = weak
                        .update(cx, |this, _cx| {
                            if this.geom_save_seq == seq {
                                this.pending_geom.take()
                            } else {
                                None
                            }
                        })
                        .ok()
                        .flatten();
                    if let Some((sw, sh, smax)) = to_save {
                        let _ = crate::app::spawn_bg(async move {
                            system::SystemManager::save_window_geometry(sw, sh, smax);
                        })
                        .await;
                    }
                })
                .detach();
            }
        }));

        subs.push(cx.observe_window_appearance(window, |this, window, cx| {
            let changed = theme::sync_window_appearance(window.appearance());
            let cur_theme = this.store.read(cx).shell_settings.theme.clone();
            if changed && cur_theme.eq_ignore_ascii_case("system") {
                theme::sync_gpui_component_theme(&cur_theme, Some(window), cx);
                cx.notify();
            }
        }));

        let initial_theme = store.read(cx).shell_settings.theme.clone();
        theme::sync_window_appearance(window.appearance());
        theme::sync_gpui_component_theme(&initial_theme, Some(window), cx);

        Self {
            store,
            focus_handle,
            sidebar,
            chat,
            composer,
            picker,
            info,
            contacts,
            create_group_modal,
            invite_members_modal,
            group_call_pick_modal,
            group_call_invite_modal,
            call_pill,
            profile_modal,
            settings_modal,
            storage_modal,
            contact_manager,
            lightbox,
            modals,
            pending_geom: None,
            geom_save_seq: 0,
            last_title_unread: -1,
            last_window_title: String::new(),
            last_viewport: (0.0, 0.0),
            last_compact_layout: false,
            last_show_info: false,
            last_compact_sidebar_open: false,
            local_sidebar_anim_gen: 0,
            local_info_anim_gen: 0,
            last_theme: initial_theme,
            _subs: subs,
        }
    }

    fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let ctrl_or_cmd = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        let shift = event.keystroke.modifiers.shift;

        if key == "escape" {
            crate::system::sound::stop_preview();
            let had_modal_or_popover = self.store.update(cx, |s, cx| {
                if s.playing_voice_url.is_some() {
                    s.playing_voice_url = None;
                    s.playing_voice_started_at = None;
                    cx.notify();
                }
                let any = s.lightbox.is_some()
                    || s.msg_menu.is_some()
                    || s.thread_menu.is_some()
                    || s.side_ctx.is_some()
                    || s.side_filter_open
                    || s.react_for.is_some()
                    || s.chat_menu
                    || s.sticker_open
                    || s.settings_open
                    || s.sync_open
                    || s.storage_modal_open
                    || s.contact_manager_open.is_some()
                    || s.profile_modal_open
                    || s.person_card.is_some()
                    || s.group_popup_open
                    || s.forward_for.is_some()
                    || s.forward_batch.is_some()
                    || s.poll_modal_open
                    || s.poll_detail_modal.is_some()
                    || s.hide_conv_for.is_some()
                    || s.confirm_thread_act.is_some()
                    || s.add_to_group_for.is_some()
                    || s.reminder_detail.is_some()
                    || s.sticker_preview_pack.is_some()
                    || s.msg_preview_modal.is_some()
                    || s.logout_confirm
                    || s.react_detail.is_some()
                    || s.msg_detail.is_some()
                    || s.create_group_open
                    || s.invite_group_open
                    || s.group_call_pick_open
                    || s.group_call_invite_open;
                if any {
                    s.close_overlay_modals();
                    cx.notify();
                    return true;
                }
                if s.select_mode {
                    s.select_mode = false;
                    s.selected_msgs.clear();
                    cx.notify();
                    return true;
                }
                if s.chat_search_open {
                    s.chat_search_open = false;
                    s.chat_search_q.clear();
                    s.chat_search_hits.clear();
                    cx.notify();
                    return true;
                }
                if s.search_open {
                    s.search_open = false;
                    s.search.clear();
                    s.pin_check_query.clear();
                    s.pin_matched_tids.clear();
                    s.pin_check_gen = s.pin_check_gen.wrapping_add(1);
                    s.search_msg_filter = None;
                    s.global_msg_search_hits.clear();
                    cx.notify();
                    return true;
                }
                if s.show_info {
                    s.show_info = false;
                    cx.notify();
                    return true;
                }
                if s.compact_sidebar_open {
                    s.compact_sidebar_open = false;
                    cx.notify();
                    return true;
                }
                false
            });
            if had_modal_or_popover {
                cx.stop_propagation();
            }
            return;
        }

        if ctrl_or_cmd && !shift && key.eq_ignore_ascii_case("q") {
            self.store.update(cx, |_, cx| {
                cx.emit(AppEvent::QuitApp);
            });
            cx.stop_propagation();
            return;
        }

        if ctrl_or_cmd && key.eq_ignore_ascii_case("f") {
            let (logged_in, has_active, rail_tab) = {
                let s = self.store.read(cx);
                (s.logged_in, s.active.is_some(), s.rail_tab)
            };
            if logged_in {
                if has_active && rail_tab == 0 {
                    self.store.update(cx, |s, cx| {
                        s.chat_search_open = !s.chat_search_open;
                        if !s.chat_search_open {
                            s.chat_search_q.clear();
                            s.chat_search_hits.clear();
                        }
                        cx.notify();
                    });
                } else {
                    self.store.update(cx, |s, cx| {
                        s.rail_tab = 0;
                        s.search_open = true;
                        if s.compact_layout {
                            s.compact_sidebar_open = true;
                            s.show_info = false;
                            s.sidebar_drawer_gen = s.sidebar_drawer_gen.wrapping_add(1);
                        }
                        cx.notify();
                    });
                }
                cx.stop_propagation();
            }
            return;
        }

        if ctrl_or_cmd && key.eq_ignore_ascii_case("k") {
            if self.store.read(cx).logged_in {
                self.store.update(cx, |s, cx| {
                    s.rail_tab = 0;
                    s.search_open = true;
                    if s.compact_layout {
                        s.compact_sidebar_open = true;
                        s.show_info = false;
                        s.sidebar_drawer_gen = s.sidebar_drawer_gen.wrapping_add(1);
                    }
                    cx.notify();
                });
                cx.stop_propagation();
            }
            return;
        }

        if (ctrl_or_cmd && key == ",") || (ctrl_or_cmd && shift && key.eq_ignore_ascii_case("p")) {
            if self.store.read(cx).logged_in {
                self.store.update(cx, |s, cx| {
                    s.settings_open = !s.settings_open;
                    if s.settings_open {
                        s.sticker_open = false;
                    }
                    cx.notify();
                });
                cx.stop_propagation();
            }
            let _ = window;
        }
    }
}

impl Focusable for RootShell {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Thanh tiêu đề + vùng kéo đổi kích thước dự phòng (Client-Side Decorations)
/// chỉ hiển thị khi compositor Wayland (ví dụ GNOME/Mutter trên Ubuntu 26) từ chối
/// Server-Side Decorations (`Decorations::Client`). Không bao giờ hiện trên Windows/macOS/KDE/X11.
fn render_csd_titlebar(title: &str, pal: theme::Palette, window: &Window) -> gpui::AnyElement {
    let is_max = window.is_maximized();
    let logo_el = if let Some(logo) = crate::app::media_cache::zagi_logo() {
        gpui::img(gpui::ImageSource::Render(logo))
            .size(px(16.0))
            .rounded(px(4.0))
            .object_fit(gpui::ObjectFit::Cover)
            .into_any_element()
    } else {
        div()
            .size(px(14.0))
            .rounded(px(4.0))
            .bg(pal.accent)
            .into_any_element()
    };

    let ctrl_btn = |id: &'static str,
                    glyph: &'static str,
                    danger: bool,
                    on_click: Box<dyn Fn(&mut Window, &mut App) + 'static>| {
        div()
            .id(id)
            .w(px(36.0))
            .h(px(28.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(13.0))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(pal.text2)
            .cursor_pointer()
            .hover(move |s| {
                if danger {
                    s.bg(pal.danger).text_color(theme::hex(0xffffff))
                } else {
                    s.bg(pal.surface3).text_color(pal.text)
                }
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_click(window, cx);
            })
            .child(glyph)
    };

    div()
        .id("zagi-call-csd-titlebar")
        .w_full()
        .h(px(34.0))
        .flex_shrink_0()
        .px(px(10.0))
        .bg(pal.bg2)
        .border_b_1()
        .border_color(pal.border)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .on_mouse_down(MouseButton::Left, |ev, window, _| {
            if ev.click_count == 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .min_w_0()
                .child(logo_el)
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .truncate()
                        .child(title.to_string()),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .flex_shrink_0()
                .child(ctrl_btn(
                    "csd-win-min",
                    "−",
                    false,
                    Box::new(|window, _| window.minimize_window()),
                ))
                .child(ctrl_btn(
                    "csd-win-max",
                    if is_max { "❐" } else { "□" },
                    false,
                    Box::new(|window, _| window.zoom_window()),
                ))
                .child(ctrl_btn(
                    "csd-win-close",
                    "×",
                    true,
                    Box::new(|window, _| window.remove_window()),
                )),
        )
        .into_any_element()
}

fn append_csd_resize_handles(mut root: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
    use gpui::{CursorStyle, ResizeEdge};
    let edge = px(5.0);
    let corner = px(10.0);
    root = root
        .child(
            div()
                .id("csd-resize-t")
                .absolute()
                .top_0()
                .left(corner)
                .right(corner)
                .h(edge)
                .cursor(CursorStyle::ResizeUpDown)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(ResizeEdge::Top);
                }),
        )
        .child(
            div()
                .id("csd-resize-b")
                .absolute()
                .bottom_0()
                .left(corner)
                .right(corner)
                .h(edge)
                .cursor(CursorStyle::ResizeUpDown)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(ResizeEdge::Bottom);
                }),
        )
        .child(
            div()
                .id("csd-resize-l")
                .absolute()
                .left_0()
                .top(corner)
                .bottom(corner)
                .w(edge)
                .cursor(CursorStyle::ResizeLeftRight)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(ResizeEdge::Left);
                }),
        )
        .child(
            div()
                .id("csd-resize-r")
                .absolute()
                .right_0()
                .top(corner)
                .bottom(corner)
                .w(edge)
                .cursor(CursorStyle::ResizeLeftRight)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(ResizeEdge::Right);
                }),
        )
        .child(
            div()
                .id("csd-resize-tl")
                .absolute()
                .top_0()
                .left_0()
                .size(corner)
                .cursor(CursorStyle::ResizeUpLeftDownRight)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(ResizeEdge::TopLeft);
                }),
        )
        .child(
            div()
                .id("csd-resize-tr")
                .absolute()
                .top_0()
                .right_0()
                .size(corner)
                .cursor(CursorStyle::ResizeUpRightDownLeft)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(ResizeEdge::TopRight);
                }),
        )
        .child(
            div()
                .id("csd-resize-bl")
                .absolute()
                .bottom_0()
                .left_0()
                .size(corner)
                .cursor(CursorStyle::ResizeUpRightDownLeft)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(ResizeEdge::BottomLeft);
                }),
        )
        .child(
            div()
                .id("csd-resize-br")
                .absolute()
                .bottom_0()
                .right_0()
                .size(corner)
                .cursor(CursorStyle::ResizeUpLeftDownRight)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(ResizeEdge::BottomRight);
                }),
        );
    root
}

impl Render for RootShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Giải phóng ngay GPU Texture Atlas của các ảnh đã bị đuổi khỏi LRU hoặc sau khi đóng Lightbox.
        let _ = crate::app::media_cache::flush_dropped_images_in_window(window, cx);

        // Đồng bộ viewport + tiêu đề unread + theme gpui-component.
        let vp = window.viewport_size();
        let vw = f32::from(vp.width) as f64;
        let vh = f32::from(vp.height) as f64;
        if (vw - self.last_viewport.0).abs() > 1.0 || (vh - self.last_viewport.1).abs() > 1.0 {
            self.last_viewport = (vw, vh);
            self.store.update(cx, |s, _| {
                s.viewport = (vw, vh);
            });
        }

        let is_compact = vw > 100.0 && vw < COMPACT_SIDEBAR_BP;
        let info_overlay = vw > 100.0 && vw < OVERLAY_INFO_BP;
        if is_compact != self.last_compact_layout {
            self.last_compact_layout = is_compact;
            self.store.update(cx, |s, _| {
                s.compact_layout = is_compact;
                if !is_compact {
                    s.compact_sidebar_open = false;
                }
            });
        }

        let (logged_in, me_name, theme_name, rail_tab, has_active, show_info, compact_sidebar_open,
            sidebar_drawer_gen, info_drawer_gen, sticker_open, toast, toast_error,
            person_card, group_popup_open, create_group_open, invite_group_open,
            group_call_pick_open, group_call_invite_open, profile_modal_open,
            settings_open, sync_open, storage_modal_open, contact_manager_open, lightbox_open) = {
            let s = self.store.read(cx);
            (
                s.logged_in,
                s.me.name.trim().to_string(),
                s.shell_settings.theme.clone(),
                s.rail_tab,
                s.active.is_some(),
                s.show_info,
                s.compact_sidebar_open,
                s.sidebar_drawer_gen,
                s.info_drawer_gen,
                s.sticker_open,
                s.toast.clone(),
                s.toast_error,
                s.person_card.clone(),
                s.group_popup_open,
                s.create_group_open,
                s.invite_group_open,
                s.group_call_pick_open,
                s.group_call_invite_open,
                s.profile_modal_open,
                s.settings_open,
                s.sync_open,
                s.storage_modal_open,
                s.contact_manager_open.is_some(),
                s.lightbox.is_some(),
            )
        };

        if theme_name != self.last_theme {
            self.last_theme = theme_name.clone();
            theme::sync_gpui_component_theme(&theme_name, Some(window), cx);
        }

        let title = if logged_in && !me_name.is_empty() {
            format!("Zagi Call - {me_name}")
        } else {
            "Zagi Call".to_string()
        };
        if title != self.last_window_title {
            self.last_window_title = title.clone();
            window.set_window_title(&title);
        }

        let pal = theme::palette(&theme_name);
        let emoji_fallbacks = theme::emoji_font_fallbacks();
        let needs_csd = matches!(window.window_decorations(), gpui::Decorations::Client { .. });

        if !logged_in {
            let mut login_root = div()
                .id("zagi-calloot-login")
                .track_focus(&self.focus_handle)
                .on_key_down(cx.listener(Self::on_key_down))
                .relative()
                .flex()
                .flex_col()
                .size_full()
                .font_family(theme::current_ui_font_family())
                .bg(pal.bg)
                .text_color(pal.text)
                .when(needs_csd, |d| d.child(render_csd_titlebar(&title, pal, window)))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(login::render_login(&self.store, window, cx)),
                )
                .when(!toast.is_empty(), |d| {
                    d.child(common::toast_banner(&toast, toast_error, pal))
                });
            if needs_csd && !window.is_maximized() {
                login_root = append_csd_resize_handles(login_root);
            }
            login_root.text_style().font_fallbacks = Some(emoji_fallbacks);
            return login_root.into_any_element();
        }

        let with_info = show_info && rail_tab != 1 && has_active;
        let show_sidebar_overlay = is_compact && compact_sidebar_open;
        let show_info_overlay = with_info && info_overlay;

        if show_sidebar_overlay && !self.last_compact_sidebar_open {
            self.local_sidebar_anim_gen = self.local_sidebar_anim_gen.wrapping_add(1);
        }
        self.last_compact_sidebar_open = show_sidebar_overlay;

        if show_info_overlay && !self.last_show_info {
            self.local_info_anim_gen = self.local_info_anim_gen.wrapping_add(1);
            if compact_sidebar_open {
                self.store.update(cx, |s, _| {
                    s.compact_sidebar_open = false;
                });
            }
        }
        self.last_show_info = show_info_overlay;

        let sidebar_anim_key = sidebar_drawer_gen.wrapping_add(self.local_sidebar_anim_gen);
        let info_anim_key = info_drawer_gen.wrapping_add(self.local_info_anim_gen);
        let composer_el = self.composer.clone().into_any_element();
        let picker_el = if sticker_open {
            Some(self.picker.clone().into_any_element())
        } else {
            None
        };
        let chat_el = self
            .chat
            .update(cx, |v, cx| v.render_pane(composer_el, picker_el, window, cx));

        let call_bar = call::render_call_bar(&self.store, window, cx);

        let mut root = div()
            .id("zagi-calloot-shell")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .font_family(theme::current_ui_font_family())
            .bg(pal.bg)
            .text_color(pal.text);
        root.text_style().font_fallbacks = Some(emoji_fallbacks);

        if needs_csd {
            root = root.child(render_csd_titlebar(&title, pal, window));
        }

        if let Some(bar) = call_bar {
            root = root.child(bar);
        }

        // Bố cục chính responsive:
        // - Màn rộng (>= 900px): Rail | Sidebar | Contacts / Chat [+ Info inline khi >= 1160px]
        // - Màn hẹp (< 900px): tự thu gọn Sidebar; bấm icon trái cùng sẽ trượt Sidebar overlay
        //   ra từ DƯỚI thanh Rail bên trái (bị clip sạch ở rìa phải Rail); bấm Thông tin (i) sẽ
        //   trượt bảng Info phủ mép phải khung chat.
        let mut body = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
            .overflow_hidden()
            .child(rail::render_rail(&self.store, window, cx));

        if !is_compact {
            body = body.child(self.sidebar.clone());
        }

        let mut main_stage = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_hidden();

        if rail_tab == 1 {
            main_stage = main_stage.child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .overflow_hidden()
                    .child(self.contacts.clone()),
            );
        } else {
            main_stage = main_stage.child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .overflow_hidden()
                    .child(chat_el),
            );
            if with_info && !info_overlay {
                main_stage = main_stage.child(info::render_info_panel(&self.info));
            }
        }

        let scrim_col = theme::hexa(0x000000, if pal.is_dark { 0.44 } else { 0.22 });

        // Ngăn kéo danh sách nổi overlay nằm TRONG `main_stage` (bên phải Rail + `overflow_hidden`)
        // nên trượt mượt ra từ dưới thanh nút nóng bên trái, không bao giờ đè lên Rail.
        if show_sidebar_overlay {
            let st_dismiss = self.store.clone();
            let scrim = div()
                .id("compact-sidebar-scrim")
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .right_0()
                .bg(scrim_col)
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    st_dismiss.update(cx, |s, cx| {
                        s.compact_sidebar_open = false;
                        cx.notify();
                    });
                })
                .with_animation(
                    ("compact-sidebar-scrim-in", sidebar_anim_key),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                    |el, delta| el.opacity(delta),
                );

            let drawer = div()
                .id("compact-sidebar-drawer")
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .h_full()
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .shadow(vec![BoxShadow {
                    color: theme::hexa(0x000000, if pal.is_dark { 0.52 } else { 0.18 }),
                    offset: point(px(10.0), px(0.0)),
                    blur_radius: px(28.0),
                    spread_radius: px(0.0),
                    inset: false,
                }])
                .child(self.sidebar.clone())
                .with_animation(
                    ("compact-sidebar-drawer-in", sidebar_anim_key),
                    Animation::new(Duration::from_millis(210)).with_easing(ease_out_quint()),
                    |el, delta| {
                        el.opacity(0.28 + 0.72 * delta)
                            .ml(px(-(1.0 - delta) * 32.0))
                    },
                );

            main_stage = main_stage.child(scrim).child(drawer);
        }

        // Bảng Thông tin hội thoại nổi overlay phủ mép phải màn chat khi khung hẹp (< 1160px).
        if show_info_overlay {
            let st_dismiss = self.store.clone();
            let scrim = div()
                .id("overlay-info-scrim")
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .right_0()
                .bg(scrim_col)
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    st_dismiss.update(cx, |s, cx| {
                        s.show_info = false;
                        cx.notify();
                    });
                })
                .with_animation(
                    ("overlay-info-scrim-in", info_anim_key),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                    |el, delta| el.opacity(delta),
                );

            let drawer = div()
                .id("overlay-info-drawer")
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .h_full()
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .shadow(vec![BoxShadow {
                    color: theme::hexa(0x000000, if pal.is_dark { 0.52 } else { 0.18 }),
                    offset: point(px(-10.0), px(0.0)),
                    blur_radius: px(28.0),
                    spread_radius: px(0.0),
                    inset: false,
                }])
                .child(info::render_info_panel(&self.info))
                .with_animation(
                    ("overlay-info-drawer-in", info_anim_key),
                    Animation::new(Duration::from_millis(210)).with_easing(ease_out_quint()),
                    |el, delta| {
                        el.opacity(0.28 + 0.72 * delta)
                            .mr(px(-(1.0 - delta) * 32.0))
                    },
                );

            main_stage = main_stage.child(scrim).child(drawer);
        }

        body = body.child(main_stage);
        root = root.child(body);

        // --- Tab nổi cuộc gọi đang diễn ra neo mép phải khung chat (hover bung chi tiết, kéo lên/xuống) ---
        root = root.child(self.call_pill.clone());

        // --- Tầng Popover & Context Menu gốc (không bao giờ bị cắt bởi overflow) ---
        if let Some(m) = menu::render_message_menu(&self.store, window, cx) {
            root = root.child(m);
        }
        if let Some(m) = menu::render_thread_context_menu(&self.store, window, cx) {
            root = root.child(m);
        }
        if let Some(m) = menu::render_side_context_menu(&self.store, window, cx) {
            root = root.child(gpui::deferred(m).with_priority(65));
        }
        if let Some(m) = menu::render_quick_react_bar(&self.store, window, cx) {
            root = root.child(gpui::deferred(m).with_priority(65));
        }
        if let Some(m) = rail::render_account_switcher_popover(&self.store, window, cx) {
            root = root.child(gpui::deferred(m).with_priority(65));
        }

        // --- Card hồ sơ người / nhóm (deferred 45: nổi trên Quản lý bạn bè/nhóm ở 35, dưới Lightbox ở 55) ---
        if let Some(person) = person_card.as_ref() {
            root = root.child(
                gpui::deferred(info::render_person_card(&self.store, person, window, cx))
                    .with_priority(45),
            );
        }
        if group_popup_open {
            root = root.child(
                gpui::deferred(info::render_group_card(&self.store, window, cx))
                    .with_priority(45),
            );
        }

        // --- Tầng Modal toàn cục ---
        root = root.child(modals::render_global_modals(&self.modals));
        if let Some(m) = menu::render_reaction_detail(&self.store, window, cx) {
            root = root.child(gpui::deferred(m).with_priority(65));
        }
        if let Some(m) = menu::render_message_detail(&self.store, window, cx) {
            root = root.child(m);
        }
        if create_group_open {
            root = root.child(self.create_group_modal.clone());
        }
        if invite_group_open {
            root = root.child(self.invite_members_modal.clone());
        }
        if group_call_pick_open {
            root = root.child(self.group_call_pick_modal.clone());
        }
        if group_call_invite_open {
            root = root.child(self.group_call_invite_modal.clone());
        }
        if profile_modal_open {
            root = root.child(profile::render_profile_modal(&self.profile_modal));
        }
        if settings_open {
            root = root.child(settings::render_settings_modal(&self.settings_modal));
        }
        if sync_open {
            root = root.child(settings::render_sync_modal(&self.store, window, cx));
        }
        if storage_modal_open {
            root = root.child(
                gpui::deferred(storage_modal::render_storage_modal(&self.storage_modal))
                    .with_priority(35),
            );
        }
        if contact_manager_open {
            root = root.child(
                gpui::deferred(contact_manager::render_contact_manager_modal(
                    &self.contact_manager,
                ))
                .with_priority(35),
            );
        }

        // --- Lightbox ảnh/video toàn màn hình (deferred 55: nổi trên PersonCard 45 & chat 8,
        // đồng thời vẫn cho phép popup cảm xúc & chi tiết cảm xúc chung ở tầng 65 nổi phía trên) ---
        if lightbox_open {
            root = root.child(gpui::deferred(lightbox::render_lightbox(&self.lightbox)).with_priority(55));
        }

        // --- Toast thông báo ---
        if !toast.is_empty() {
            root = root.child(gpui::deferred(common::toast_banner(&toast, toast_error, pal)).with_priority(75));
        }

        if needs_csd && !window.is_maximized() {
            root = append_csd_resize_handles(root);
        }

        root.into_any_element()
    }
}
