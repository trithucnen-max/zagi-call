//! Thanh điều hướng dọc 64px bên trái của Zagi Call (GPUI).
//!
//! - Trên cùng: Avatar chính mình (`42×42` tròn + chấm online xanh `10px`) bấm mở thẻ hồ sơ cá nhân
//!   qua `social_actions::open_person_card`.
//! - Đúng 4 tab điều hướng (`RAIL_TABS`):
//!   0: Tin nhắn (`Chat` + huy hiệu đỏ tổng chưa đọc `99+`)
//!   1: Bạn bè (`UserPlus` — tự nạp danh bạ & lời mời khi bấm)
//!   2: Thông báo (`Bell` + huy hiệu đỏ thông báo chưa xem — tự nạp thông báo khi bấm)
//!   4: Thùng rác (`Trash` + huy hiệu phụ số tin trong thùng rác — tự làm mới bộ đệm khi bấm)
//! - Dưới cùng: `flex_1()` spacer và duy nhất nút **Thiết lập Zagi Call** (`Settings`).

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{AnyElement, App, BoxShadow, Entity, FontWeight, MouseButton, SharedString, Window, div, point, px};
use gpui_component::tooltip::Tooltip;

use crate::api;
use crate::app::{AppEvent, AppStore, chat_actions, social_actions};
use crate::i18n::{Lang, t};
use crate::ui::common::{count_badge, render_avatar};
use crate::ui::icons::{IconKind, icon};
use crate::ui::theme::{Palette, hex, hexa, palette};

/// 4 tab thanh điều hướng trái: Tin nhắn · Bạn bè · Thông báo · Thùng rác.
#[allow(dead_code)]
pub const RAIL_TABS: &[(usize, &str, &str)] = &[
    (0, "Tin nhắn", "chat"),
    (1, "Bạn bè", "user-plus"),
    (2, "Thông báo", "bell"),
    (4, "Thùng rác", "trash"),
];

pub fn rail_tab_label(tab: usize, lang: Lang) -> &'static str {
    match tab {
        0 => t(lang, "Tin nhắn", "Messages"),
        1 => t(lang, "Bạn bè", "Contacts"),
        2 => t(lang, "Thông báo", "Notifications"),
        4 => t(lang, "Tin nhắn thu hồi & Thùng rác", "Recalled & Trash"),
        _ => t(lang, "Tin nhắn", "Messages"),
    }
}

fn format_badge(n: i64) -> Option<String> {
    if n <= 0 {
        None
    } else if n > 99 {
        Some("99+".to_string())
    } else {
        Some(n.to_string())
    }
}

#[allow(clippy::too_many_arguments)]
fn rail_nav_btn(
    id: &'static str,
    tooltip: &'static str,
    kind: IconKind,
    icon_size: f32,
    radius_px: f32,
    active: bool,
    studio: bool,
    badge: Option<String>,
    subtle_badge: bool,
    pal: Palette,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let (bg, border, icon_color, hover_bg) = if studio {
        if active {
            (
                if pal.is_dark {
                    pal.accent_soft
                } else {
                    pal.rail_active
                },
                if pal.is_dark {
                    hexa(0x3f9bff, 0.42)
                } else {
                    hexa(0xffffff, 0.34)
                },
                if pal.is_dark {
                    hex(0xffffff)
                } else {
                    hex(0xffffff)
                },
                if pal.is_dark {
                    hexa(0x0b7cff, 0.24)
                } else {
                    pal.rail_active
                },
            )
        } else {
            (
                if pal.is_dark {
                    hexa(0x0b7cff, 0.09)
                } else {
                    hexa(0xffffff, 0.14)
                },
                if pal.is_dark {
                    hexa(0x0b7cff, 0.18)
                } else {
                    hexa(0xffffff, 0.24)
                },
                if pal.is_dark {
                    pal.accent_fg
                } else {
                    hex(0xffffff)
                },
                if pal.is_dark {
                    hexa(0x0b7cff, 0.22)
                } else {
                    hexa(0xffffff, 0.22)
                },
            )
        }
    } else if active {
        (
            pal.rail_active,
            if pal.is_dark {
                hexa(0x3f9bff, 0.28)
            } else {
                hexa(0xffffff, 0.24)
            },
            if pal.is_dark {
                pal.accent_fg
            } else {
                hex(0xffffff)
            },
            pal.rail_active,
        )
    } else {
        (
            gpui::transparent_black(),
            gpui::transparent_black(),
            pal.rail_fg,
            pal.rail_hover,
        )
    };

    let mut btn = div()
        .id(id)
        .relative()
        .size(px(42.0))
        .rounded(px(radius_px))
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(icon(kind, icon_size, icon_color));

    if let Some(label) = badge {
        if subtle_badge {
            let (badge_bg, badge_fg) = if pal.is_dark {
                (pal.surface3, pal.muted)
            } else {
                (hexa(0xffffff, 0.24), hex(0xffffff))
            };
            btn = btn.child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .right(px(2.0))
                    .child(
                        count_badge(label, badge_bg, badge_fg, false)
                            .h(px(15.0))
                            .min_w(px(15.0))
                            .text_size(px(9.0))
                            .line_height(px(9.0)),
                    ),
            );
        } else {
            btn = btn.child(
                div()
                    .absolute()
                    .top(px(1.0))
                    .right(px(1.0))
                    .child(
                        count_badge(label, pal.badge, hex(0xffffff), true)
                            .border_1()
                            .border_color(pal.rail),
                    ),
            );
        }
    }

    btn.into_any_element()
}

/// Dựng thanh điều hướng dọc 64px bên trái (đúng 4 tab + avatar trên cùng + Thiết lập dưới cùng).
pub fn render_rail(store: &Entity<AppStore>, _window: &mut Window, cx: &mut App) -> AnyElement {
    let (
        lang,
        pal,
        my_uid,
        avatar,
        me_name,
        current_tab,
        total_unread,
        unseen_notifs,
        trash_count,
        settings_open,
        account_switcher_open,
        saved_accounts_count,
        has_update_notice,
        update_ready,
        update_version,
    ) = {
        let s = store.read(cx);
        let pal = palette(&s.shell_settings.theme);
        let avatar = if s.me.avatar.is_empty() {
            s.qr_avatar.clone()
        } else {
            s.me.avatar.clone()
        };
        let trash_count = s
            .hidden_msgs_cache
            .iter()
            .filter(|item| item.trashed)
            .count() as i64;
        let has_update_notice = s.update_state.has_update_notice();
        let update_ready = matches!(
            s.update_state.phase,
            crate::system::updater::UpdatePhase::ReadyToRestart { .. }
        );
        let update_version = s.update_state.available_version().map(str::to_string);
        (
            s.lang(),
            pal,
            s.my_uid.clone(),
            avatar,
            s.me.name.clone(),
            s.rail_tab,
            s.unread_total(),
            s.unread_notifications_count() as i64,
            trash_count,
            s.settings_open,
            s.account_switcher_open,
            s.saved_accounts.len(),
            has_update_notice,
            update_ready,
            update_version,
        )
    };

    let display_name = if me_name.trim().is_empty() {
        "Zagi Call".to_string()
    } else {
        me_name.clone()
    };

    // Avatar chính mình 42×42 + chấm xanh online 10px ở góc dưới-phải.
    // Bấm mở thẻ hồ sơ cá nhân qua `social_actions::open_person_card`.
    let st_me = store.clone();
    let uid_click = my_uid;
    let name_click = me_name;
    let av_click = avatar.clone();
    let me_ring = if pal.is_dark {
        hexa(0x7cb9ff, 0.30)
    } else {
        hexa(0xffffff, 0.35)
    };
    let me_tip = SharedString::from(display_name.clone());
    let me_btn = div()
        .id("rail-me")
        .relative()
        .size(px(42.0))
        .mb(px(8.0))
        .rounded_full()
        .border_1()
        .border_color(me_ring)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .cursor_pointer()
        .hover(move |s| s.bg(pal.rail_hover))
        .tooltip(move |window, cx| Tooltip::new(me_tip.clone()).build(window, cx))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            social_actions::open_person_card(
                st_me.clone(),
                api::GroupMember {
                    uid: uid_click.clone(),
                    name: name_click.clone(),
                    avatar: av_click.clone(),
                    ..Default::default()
                },
                cx,
            );
        })
        .child(render_avatar(
            store,
            &avatar,
            &display_name,
            40.0,
            false,
            pal,
            cx,
        ));

    // Tab 0: Tin nhắn (click đúp vào icon danh sách sẽ cuộn lên đầu danh sách hội thoại)
    let st0 = store.clone();
    let tab_chat = rail_nav_btn(
        "rail-tab-chat",
        rail_tab_label(0, lang),
        IconKind::Chat,
        20.0,
        13.0,
        current_tab == 0,
        false,
        format_badge(total_unread),
        false,
        pal,
        move |_, cx| {
            static LAST_CLICK: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
            let now = Instant::now();
            let is_double = LAST_CLICK
                .get_or_init(|| Mutex::new(None))
                .lock()
                .ok()
                .map(|mut guard| {
                    let hit = guard
                        .as_ref()
                        .is_some_and(|prev| now.duration_since(*prev) <= Duration::from_millis(450));
                    if hit {
                        *guard = None;
                    } else {
                        *guard = Some(now);
                    }
                    hit
                })
                .unwrap_or(false);
            st0.update(cx, |s, cx| {
                let was_chat = s.rail_tab == 0;
                s.chat_menu = false;
                s.show_info = false;
                if s.compact_layout {
                    if was_chat && s.compact_sidebar_open {
                        s.compact_sidebar_open = false;
                    } else {
                        s.rail_tab = 0;
                        s.compact_sidebar_open = true;
                        s.sidebar_drawer_gen = s.sidebar_drawer_gen.wrapping_add(1);
                    }
                } else {
                    s.rail_tab = 0;
                    if was_chat && is_double {
                        s.stranger_filter = false;
                        cx.emit(AppEvent::ScrollSidebarTop);
                    }
                }
                cx.notify();
            });
        },
    );

    // Tab 1: Bạn bè
    let st1 = store.clone();
    let tab_contacts = rail_nav_btn(
        "rail-tab-contacts",
        rail_tab_label(1, lang),
        IconKind::UserPlus,
        20.0,
        13.0,
        current_tab == 1,
        false,
        None,
        false,
        pal,
        move |_, cx| {
            st1.update(cx, |s, cx| {
                let was_contacts = s.rail_tab == 1;
                s.chat_menu = false;
                s.show_info = false;
                if s.compact_layout {
                    if was_contacts && s.compact_sidebar_open {
                        s.compact_sidebar_open = false;
                    } else {
                        s.rail_tab = 1;
                        s.compact_sidebar_open = true;
                        s.sidebar_drawer_gen = s.sidebar_drawer_gen.wrapping_add(1);
                    }
                } else {
                    s.rail_tab = 1;
                }
                cx.notify();
            });
            social_actions::load_contacts_now(st1.clone(), cx);
            social_actions::load_friend_requests_now(st1.clone(), cx);
        },
    );

    // Tab 2: Thông báo
    let st2 = store.clone();
    let tab_notifs = rail_nav_btn(
        "rail-tab-notifs",
        rail_tab_label(2, lang),
        IconKind::Bell,
        20.0,
        13.0,
        current_tab == 2,
        false,
        format_badge(unseen_notifs),
        false,
        pal,
        move |_, cx| {
            st2.update(cx, |s, cx| {
                let was_notifs = s.rail_tab == 2;
                s.chat_menu = false;
                s.show_info = false;
                if s.compact_layout {
                    if was_notifs && s.compact_sidebar_open {
                        s.compact_sidebar_open = false;
                    } else {
                        s.rail_tab = 2;
                        s.compact_sidebar_open = true;
                        s.sidebar_drawer_gen = s.sidebar_drawer_gen.wrapping_add(1);
                    }
                } else {
                    s.rail_tab = 2;
                }
                cx.notify();
            });
            social_actions::load_notifications_now(st2.clone(), cx);
        },
    );

    // Tab 4: Tin nhắn thu hồi & Thùng rác
    let st4 = store.clone();
    let tab_trash = rail_nav_btn(
        "rail-tab-trash",
        rail_tab_label(4, lang),
        IconKind::History,
        20.0,
        13.0,
        current_tab == 4,
        false,
        format_badge(trash_count),
        true,
        pal,
        move |_, cx| {
            st4.update(cx, |s, cx| {
                let was_trash = s.rail_tab == 4;
                s.chat_menu = false;
                s.show_info = false;
                if s.compact_layout {
                    if was_trash && s.compact_sidebar_open {
                        s.compact_sidebar_open = false;
                    } else {
                        s.rail_tab = 4;
                        s.compact_sidebar_open = true;
                        s.sidebar_drawer_gen = s.sidebar_drawer_gen.wrapping_add(1);
                    }
                } else {
                    s.rail_tab = 4;
                }
                cx.notify();
            });
            chat_actions::refresh_hidden_msgs_now(st4.clone(), cx);
        },
    );

    // Dưới cùng: duy nhất nút Thiết lập Zagi Call (42×42 bo 11px)
    // Khi có phiên bản mới: hiện chấm tròn tinh tế 8px góc trên-phải (viền cắt trùng nền rail),
    // bấm vào sẽ nhảy thẳng tới tab Hệ thống để cập nhật ngay.
    let st_settings = store.clone();
    let settings_tooltip: SharedString = match update_version.as_deref() {
        Some(ver) if has_update_notice => {
            if lang.is_en() {
                format!("Settings · Update v{ver} available").into()
            } else {
                format!("Thiết lập · Có bản cập nhật v{ver}").into()
            }
        }
        _ => t(lang, "Thiết lập", "Settings").into(),
    };
    let (set_bg, set_border, set_icon_color, set_hover_bg) = if settings_open {
        (
            if pal.is_dark {
                pal.accent_soft
            } else {
                pal.rail_active
            },
            if pal.is_dark {
                hexa(0x3f9bff, 0.42)
            } else {
                hexa(0xffffff, 0.34)
            },
            hex(0xffffff),
            if pal.is_dark {
                hexa(0x0b7cff, 0.24)
            } else {
                pal.rail_active
            },
        )
    } else {
        (
            if pal.is_dark {
                hexa(0x0b7cff, 0.09)
            } else {
                hexa(0xffffff, 0.14)
            },
            if pal.is_dark {
                hexa(0x0b7cff, 0.18)
            } else {
                hexa(0xffffff, 0.24)
            },
            if pal.is_dark {
                pal.accent_fg
            } else {
                hex(0xffffff)
            },
            if pal.is_dark {
                hexa(0x0b7cff, 0.22)
            } else {
                hexa(0xffffff, 0.22)
            },
        )
    };
    let mut btn_settings = div()
        .id("rail-btn-settings")
        .relative()
        .size(px(42.0))
        .rounded(px(11.0))
        .bg(set_bg)
        .border_1()
        .border_color(set_border)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .cursor_pointer()
        .hover(move |s| s.bg(set_hover_bg))
        .tooltip(move |window, cx| Tooltip::new(settings_tooltip.clone()).build(window, cx))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            st_settings.update(cx, |s, cx| {
                s.close_popovers();
                if s.update_state.has_update_notice() {
                    s.settings_target_tab = Some(4);
                } else {
                    s.settings_target_tab = None;
                }
                s.settings_open = true;
                cx.notify();
            });
        })
        .child(icon(IconKind::Settings, 19.0, set_icon_color));

    if has_update_notice {
        let dot_color = if update_ready {
            pal.green
        } else if pal.is_dark {
            pal.accent
        } else {
            hex(0x34d399)
        };
        btn_settings = btn_settings.child(
            div()
                .absolute()
                .top(px(5.0))
                .right(px(5.0))
                .size(px(9.0))
                .rounded_full()
                .bg(dot_color)
                .border_2()
                .border_color(pal.rail),
        );
    }

    let st_accounts = store.clone();
    let acc_tooltip = format!(
        "{} ({}/{})",
        t(lang, "Chuyển tài khoản", "Switch account"),
        saved_accounts_count.max(1),
        crate::api::MAX_SAVED_ACCOUNTS,
    );
    let (acc_bg, acc_border, acc_icon_color, acc_hover_bg) = if account_switcher_open {
        (
            if pal.is_dark {
                hexa(0x0b7cff, 0.24)
            } else {
                hexa(0xffffff, 0.28)
            },
            if pal.is_dark {
                hexa(0x3b9eff, 0.55)
            } else {
                hexa(0xffffff, 0.45)
            },
            if pal.is_dark {
                pal.accent_fg
            } else {
                hex(0xffffff)
            },
            if pal.is_dark {
                hexa(0x0b7cff, 0.30)
            } else {
                hexa(0xffffff, 0.32)
            },
        )
    } else {
        (
            if pal.is_dark {
                hexa(0xffffff, 0.04)
            } else {
                hexa(0xffffff, 0.14)
            },
            if pal.is_dark {
                hexa(0xffffff, 0.08)
            } else {
                hexa(0xffffff, 0.16)
            },
            if pal.is_dark {
                pal.muted
            } else {
                hexa(0xffffff, 0.88)
            },
            if pal.is_dark {
                hexa(0x0b7cff, 0.20)
            } else {
                hexa(0xffffff, 0.22)
            },
        )
    };
    let mut btn_accounts = div()
        .id("rail-btn-accounts")
        .relative()
        .size(px(42.0))
        .rounded(px(11.0))
        .bg(acc_bg)
        .border_1()
        .border_color(acc_border)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .cursor_pointer()
        .hover(move |s| s.bg(acc_hover_bg))
        .tooltip(move |window, cx| Tooltip::new(acc_tooltip.clone()).build(window, cx))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            st_accounts.update(cx, |s, cx| {
                let next = !s.account_switcher_open;
                s.close_popovers();
                s.account_switcher_open = next;
                cx.notify();
            });
        })
        .child(icon(IconKind::Sync, 18.0, acc_icon_color));

    if saved_accounts_count > 1 {
        let count_text = saved_accounts_count.min(9).to_string();
        btn_accounts = btn_accounts.child(
            div()
                .absolute()
                .top(px(-2.0))
                .right(px(-2.0))
                .min_w(px(16.0))
                .h(px(16.0))
                .px(px(4.0))
                .rounded_full()
                .bg(pal.accent)
                .border_2()
                .border_color(pal.rail)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.5))
                .font_weight(FontWeight::BOLD)
                .text_color(pal.accent_ink)
                .child(count_text),
        );
    }

    let _ = rail_tab_label(current_tab, lang);

    div()
        .id("main-rail")
        .w(px(64.0))
        .h_full()
        .flex_shrink_0()
        .bg(pal.rail)
        .border_r_1()
        .border_color(pal.line_soft)
        .flex()
        .flex_col()
        .items_center()
        .py(px(12.0))
        .gap(px(5.0))
        .child(me_btn)
        .child(tab_chat)
        .child(tab_contacts)
        .child(tab_notifs)
        .child(tab_trash)
        .child(div().flex_1())
        .child(btn_accounts)
        .child(btn_settings)
        .into_any_element()
}

/// Dựng popover chuyển đổi nhanh giữa các tài khoản Zalo đã lưu (tối đa 5 tài khoản).
pub fn render_account_switcher_popover(
    store: &Entity<AppStore>,
    _window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let (open, lang, pal, my_uid, accounts) = {
        let s = store.read(cx);
        if !s.account_switcher_open {
            return None;
        }
        (
            s.account_switcher_open,
            s.lang(),
            palette(&s.shell_settings.theme),
            s.my_uid.clone(),
            s.saved_accounts.clone(),
        )
    };
    if !open {
        return None;
    }

    let st_close = store.clone();
    let mut rows = div().flex().flex_col().gap(px(4.0)).w_full();

    if accounts.is_empty() {
        rows = rows.child(
            div()
                .px(px(10.0))
                .py(px(12.0))
                .text_size(px(12.0))
                .text_color(pal.muted)
                .child(t(
                    lang,
                    "Chưa có tài khoản nào được lưu.",
                    "No saved accounts yet.",
                )),
        );
    } else {
        for acc in &accounts {
            let is_active = !my_uid.is_empty() && acc.uid == my_uid;
            let display_name = if acc.name.trim().is_empty() {
                format!("UID {}", acc.uid)
            } else {
                acc.name.clone()
            };
            let st_switch = store.clone();
            let uid_switch = acc.uid.clone();
            let st_remove = store.clone();
            let uid_remove = acc.uid.clone();

            let row_bg = if is_active {
                pal.accent_soft
            } else {
                pal.surface
            };
            let hover_bg = if is_active {
                pal.accent_soft
            } else {
                pal.surface2
            };

            let mut row = div()
                .id(SharedString::from(format!("acc-switch-{}", acc.uid)))
                .w_full()
                .px(px(8.0))
                .py(px(7.0))
                .rounded(px(9.0))
                .bg(row_bg)
                .flex()
                .items_center()
                .gap(px(9.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg));

            if !is_active {
                row = row.on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    crate::app::events::switch_account_now(
                        st_switch.clone(),
                        uid_switch.clone(),
                        cx,
                    );
                });
            } else {
                row = row.on_click(|_, _, cx| cx.stop_propagation());
            }

            row = row
                .child(render_avatar(store, &display_name, &acc.avatar, 32.0, is_active, pal, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(if is_active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(pal.text)
                                .truncate()
                                .child(display_name),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(pal.muted)
                                .truncate()
                                .child(if is_active {
                                    t(lang, "Đang hoạt động", "Active").to_string()
                                } else {
                                    format!("ID: {}", acc.uid)
                                }),
                        ),
                );

            if is_active {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .child(icon(IconKind::Check, 14.0, pal.accent)),
                );
            } else {
                let rm_tooltip = t(lang, "Xoá khỏi danh sách", "Remove saved account");
                row = row.child(
                    div()
                        .id(SharedString::from(format!("acc-rm-{}", acc.uid)))
                        .size(px(24.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.border))
                        .tooltip(move |w, cx| Tooltip::new(rm_tooltip).build(w, cx))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            crate::app::events::remove_saved_account_now(
                                st_remove.clone(),
                                uid_remove.clone(),
                                cx,
                            );
                        })
                        .child(icon(IconKind::Close, 12.0, pal.muted)),
                );
            }

            rows = rows.child(row);
        }
    }

    let at_limit = accounts.len() >= api::MAX_SAVED_ACCOUNTS;
    let st_add = store.clone();
    let add_btn = div()
        .id("acc-switch-add")
        .w_full()
        .px(px(10.0))
        .py(px(8.0))
        .rounded(px(9.0))
        .bg(if at_limit { pal.surface2 } else { pal.accent_soft })
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .cursor_pointer()
        .when(!at_limit, |d| d.hover(move |s| s.bg(pal.border)))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            if at_limit {
                st_add.update(cx, |s, cx| {
                    let msg = t(
                        s.lang(),
                        "Đã đạt tối đa 5 tài khoản. Hãy xoá bớt 1 tài khoản trước.",
                        "Maximum 5 saved accounts reached. Remove one first.",
                    )
                    .to_string();
                    s.show_toast(msg, true, cx);
                });
            } else {
                crate::app::events::begin_add_account_now(st_add.clone(), cx);
            }
        })
        .child(icon(
            IconKind::Plus,
            13.0,
            if at_limit { pal.muted } else { pal.accent },
        ))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if at_limit { pal.muted } else { pal.accent })
                .child(t(lang, "Thêm tài khoản Zalo", "Add Zalo account")),
        );

    let card = div()
        .id("account-switcher-popover")
        .absolute()
        .left(px(72.0))
        .bottom(px(58.0))
        .w(px(286.0))
        .rounded(px(14.0))
        .bg(pal.surface)
        .border_1()
        .border_color(pal.border_strong)
        .shadow(vec![BoxShadow {
            color: hexa(0x000000, if pal.is_dark { 0.45 } else { 0.16 }),
            offset: point(px(0.0), px(8.0)),
            blur_radius: px(24.0),
            spread_radius: px(0.0),
            inset: false,
        }])
        .p(px(10.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .px(px(6.0))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .child(t(lang, "Tài khoản Zalo", "Zalo Accounts")),
                )
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(1.5))
                        .rounded(px(6.0))
                        .bg(pal.surface2)
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.muted)
                        .child(format!(
                            "{}/{}",
                            accounts.len(),
                            api::MAX_SAVED_ACCOUNTS
                        )),
                ),
        )
        .child(rows)
        .child(div().h(px(1.0)).w_full().bg(pal.border))
        .child(add_btn);

    Some(
        div()
            .id("account-switcher-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                st_close.update(cx, |s, cx| {
                    s.account_switcher_open = false;
                    cx.notify();
                });
            })
            .child(card)
            .into_any_element(),
    )
}
