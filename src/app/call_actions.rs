//! Hành động cuộc gọi 1-1, cuộc gọi nhóm & đồng bộ lịch sử Sync v2 (GPUI).
//!
//! Mọi thay đổi trạng thái cuộc gọi đều phát `emit_incoming_call_window(cx)` và
//! `emit_active_call_window(cx)` để các cửa sổ GPUI cuộc gọi đến / đang gọi luôn đồng bộ 100%.

use std::time::Duration;

use gpui::{App, AsyncApp, Entity};
use serde_json::Value;

use crate::api;
use crate::app::{
    spawn_bg, AppEvent, AppStore, CallUi, GroupMemberUi, GroupUi, SyncProgress,
};
use crate::i18n::{t, tr};
use crate::system;

fn is_weak_preview(s: &str) -> bool {
    matches!(s.trim(), "" | "[Tin nhắn]" | "Tin nhắn mới" | "[Cuộc gọi]")
}

fn sync_thread_preview_store(s: &mut AppStore, tid: &str, text: &str, ts: i64) {
    let mut changed = false;
    let mut need_sort = false;
    for th in s.threads.iter_mut() {
        if th.id != tid {
            continue;
        }
        if ts > th.last_ts {
            th.last_ts = ts;
            if !is_weak_preview(text) || is_weak_preview(&th.last) {
                th.last = text.to_string();
            }
            changed = true;
            need_sort = true;
        } else if ts == th.last_ts && !is_weak_preview(text) && th.last != text {
            th.last = text.to_string();
            changed = true;
        }
    }
    if changed && need_sort {
        api::sort_threads(&mut s.threads);
    }
}

fn sync_summary(v: &Value) -> String {
    let status = v.get("status").and_then(|x| x.as_str()).unwrap_or("");
    let running = v.get("running").and_then(|x| x.as_bool()).unwrap_or(false);
    let msgs = v.get("messages").and_then(|x| x.as_u64()).unwrap_or(0);
    if status.is_empty() {
        return if running {
            tr("Đang đồng bộ…", "Syncing…").into()
        } else {
            tr("Chưa đồng bộ", "Not synced").into()
        };
    }
    let mut out = status.to_string();
    if msgs > 0 && !out.contains(&msgs.to_string()) {
        out.push_str(&format!(" · {msgs} {}", tr("tin", "messages")));
    }
    out
}

// ---------------------------------------------------------------------------
// Cuộc gọi nhóm
// ---------------------------------------------------------------------------

pub fn start_group_call_from_pick(
    store: Entity<AppStore>,
    _video: bool,
    ids: Vec<String>,
    cx: &mut App,
) {
    // Gọi nhóm chỉ hỗ trợ gọi video.
    start_group_call(store, true, Some(ids), cx);
}

pub fn start_group_call(
    store: Entity<AppStore>,
    _video: bool,
    member_ids: Option<Vec<String>>,
    cx: &mut App,
) {
    let video = true;
    let init = store.update(cx, |s, cx| {
        if !s.logged_in {
            return None;
        }
        let tid = s.active.clone()?;
        let thread = s.threads.iter().find(|th| th.id == tid)?.clone();
        zalo_app::call_video::clear_live_frames_prefix("grp-");
        let me_profile = s.me.clone();
        let my_uid = if !me_profile.uid.is_empty() {
            me_profile.uid
        } else {
            s.my_uid.clone()
        };
        let self_name = if !me_profile.name.trim().is_empty() {
            me_profile.name
        } else {
            t(s.lang(), "Tôi", "Me").to_string()
        };
        let mut initial_members = vec![GroupMemberUi {
            id: if my_uid.is_empty() {
                "self".to_string()
            } else {
                my_uid.clone()
            },
            name: self_name,
            avatar: me_profile.avatar,
            muted: false,
            video,
            call_state: 2,
            me: true,
        }];
        if s.group_info.id == tid {
            for m in &s.group_info.members {
                if m.uid.trim().is_empty() || m.uid == my_uid {
                    continue;
                }
                let picked = match member_ids.as_deref() {
                    None => true,
                    Some(ids) => {
                        ids.is_empty()
                            || ids
                                .iter()
                                .any(|i| i == &m.uid || (!m.global.is_empty() && i == &m.global))
                    }
                };
                if picked {
                    initial_members.push(GroupMemberUi {
                        id: m.uid.clone(),
                        name: m.name.clone(),
                        avatar: m.avatar.clone(),
                        muted: true,
                        video: false,
                        call_state: 1,
                        me: false,
                    });
                }
            }
        }
        s.chat_menu = false;
        s.group_call_pick_open = false;
        s.group_call = Some(GroupUi {
            call_id: String::new(),
            conv_id: tid.clone(),
            name: thread.name.clone(),
            avatar: thread.avatar.clone(),
            state: "calling".into(),
            video,
            cam_on: video,
            started_ms: system::unix_ms(),
            count: initial_members.len() as i64,
            members: initial_members,
            ..Default::default()
        });
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some((s.session_gen, tid, thread.name, thread.avatar))
    });

    let Some((sess_gen, tid, name, avatar)) = init else {
        return;
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move {
            api::group_start(&tid, &name, &avatar, video, member_ids.as_deref()).await
        })
        .await;
        match res {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => {
                store.update(cx, |s, cx| {
                    if !s.logged_in || s.session_gen != sess_gen {
                        return;
                    }
                    s.group_call = None;
                    s.emit_incoming_call_window(cx);
                    s.emit_active_call_window(cx);
                    s.show_toast(e, true, cx);
                });
            }
            Err(e) => {
                store.update(cx, |s, cx| {
                    if !s.logged_in || s.session_gen != sess_gen {
                        return;
                    }
                    s.group_call = None;
                    s.emit_incoming_call_window(cx);
                    s.emit_active_call_window(cx);
                    s.show_toast(e.to_string(), true, cx);
                });
            }
        }
    })
    .detach();
}

pub fn group_accept(store: Entity<AppStore>, cx: &mut App) {
    system::sound::stop_ringtone_loop();
    system::notification::close_incoming_call_notification();
    let prepared = store.update(cx, |s, cx| {
        if !s.logged_in {
            return None;
        }
        let g = s.group_call.as_mut()?;
        g.state = "connecting".into();
        let id = g.call_id.clone();
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some((s.session_gen, id))
    });
    let Some((sess_gen, id)) = prepared else {
        return;
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move { api::group_accept(&id).await }).await;
        if let Ok(Err(e)) = res {
            store.update(cx, |s, cx| {
                if s.logged_in && s.session_gen == sess_gen {
                    s.show_toast(e, true, cx);
                }
            });
        }
    })
    .detach();
}

pub fn group_decline(store: Entity<AppStore>, cx: &mut App) {
    system::sound::stop_ringtone_loop();
    system::notification::close_incoming_call_notification();
    let id = store.update(cx, |s, cx| {
        let g = s.group_call.take()?;
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some(g.call_id)
    });
    let Some(id) = id else {
        return;
    };
    cx.spawn(async move |_cx: &mut AsyncApp| {
        let _ = spawn_bg(async move { api::group_decline(&id).await }).await;
    })
    .detach();
}

pub fn group_hangup(store: Entity<AppStore>, cx: &mut App) {
    system::sound::stop_ringtone_loop();
    system::notification::close_incoming_call_notification();
    store.update(cx, |s, cx| {
        s.group_call = None;
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
    });
    cx.spawn(async move |_cx: &mut AsyncApp| {
        let _ = spawn_bg(async move { api::group_hangup().await }).await;
    })
    .detach();
}

pub fn group_toggle_mute(store: Entity<AppStore>, cx: &mut App) {
    let muted = store.update(cx, |s, cx| {
        let g = s.group_call.as_mut()?;
        g.muted = !g.muted;
        let muted = g.muted;
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some(muted)
    });
    let Some(muted) = muted else {
        return;
    };
    cx.spawn(async move |_cx: &mut AsyncApp| {
        let _ = spawn_bg(async move { api::group_mute(muted).await }).await;
    })
    .detach();
}

pub fn group_toggle_camera(store: Entity<AppStore>, cx: &mut App) {
    let on = store.update(cx, |s, cx| {
        let g = s.group_call.as_mut()?;
        g.cam_on = !g.cam_on;
        if g.cam_on {
            g.video = true;
        }
        let on = g.cam_on;
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some(on)
    });
    let Some(on) = on else {
        return;
    };
    cx.spawn(async move |_cx: &mut AsyncApp| {
        let _ = spawn_bg(async move { api::group_camera(on).await }).await;
    })
    .detach();
}

pub fn group_toggle_speaker(store: Entity<AppStore>, cx: &mut App) {
    let off = store.update(cx, |s, cx| {
        let g = s.group_call.as_mut()?;
        g.speaker_off = !g.speaker_off;
        let off = g.speaker_off;
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some(off)
    });
    let Some(off) = off else {
        return;
    };
    cx.spawn(async move |_cx: &mut AsyncApp| {
        let _ = spawn_bg(async move { api::group_speaker_off(off).await }).await;
    })
    .detach();
}

pub fn group_set_audio_device(
    store: Entity<AppStore>,
    input: Option<String>,
    output: Option<String>,
    cx: &mut App,
) {
    let (logged_in, sess_gen) = {
        let s = store.read(cx);
        (s.logged_in, s.session_gen)
    };
    if !logged_in {
        return;
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move { api::group_set_audio_device(input, output).await }).await;
        store.update(cx, |s, cx| {
            if !s.logged_in || s.session_gen != sess_gen {
                return;
            }
            match res {
                Ok(Ok(_)) => {
                    let lang = s.lang();
                    s.show_toast(
                        t(
                            lang,
                            "Đã đổi thiết bị âm thanh nhóm",
                            "Changed group audio device",
                        ),
                        false,
                        cx,
                    );
                }
                Ok(Err(e)) => s.show_toast(e, true, cx),
                Err(e) => s.show_toast(e.to_string(), true, cx),
            }
        });
    })
    .detach();
}

pub fn group_toggle_screen_share(store: Entity<AppStore>, cx: &mut App) {
    let (sess_gen, on_opt) = {
        let s = store.read(cx);
        if !s.logged_in {
            return;
        }
        (
            s.session_gen,
            s.group_call.as_ref().map(|g| !g.sharing_screen),
        )
    };
    let Some(on) = on_opt else {
        return;
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move {
            tokio::task::spawn_blocking(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())
                    .and_then(|rt| rt.block_on(api::group_screen_share(on)))
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        })
        .await;
        if let Ok(Err(e)) = res {
            store.update(cx, |s, cx| {
                if s.logged_in && s.session_gen == sess_gen {
                    s.show_toast(e, true, cx);
                }
            });
        }
    })
    .detach();
}

pub fn call_toggle_screen_share(store: Entity<AppStore>, cx: &mut App) {
    let (sess_gen, on_opt) = {
        let s = store.read(cx);
        if !s.logged_in {
            return;
        }
        (
            s.session_gen,
            s.call_state.as_ref().map(|c| !c.sharing_screen),
        )
    };
    let Some(on) = on_opt else {
        return;
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move {
            tokio::task::spawn_blocking(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())
                    .and_then(|rt| rt.block_on(api::call_screen_share(on)))
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        })
        .await;
        if let Ok(Err(e)) = res {
            store.update(cx, |s, cx| {
                if s.logged_in && s.session_gen == sess_gen {
                    s.show_toast(e, true, cx);
                }
            });
        }
    })
    .detach();
}

pub fn group_invite_call_members(store: Entity<AppStore>, user_ids: Vec<String>, cx: &mut App) {
    let (logged_in, sess_gen) = {
        let s = store.read(cx);
        (s.logged_in, s.session_gen)
    };
    if !logged_in || user_ids.is_empty() {
        return;
    }
    let count = user_ids.len();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move { api::group_invite_call(&user_ids).await }).await;
        store.update(cx, |s, cx| {
            if !s.logged_in || s.session_gen != sess_gen {
                return;
            }
            match res {
                Ok(Ok(_)) => {
                    let msg = if s.lang().is_en() {
                        format!("Invited {count} members to call")
                    } else {
                        format!("Đã mời {count} thành viên vào cuộc gọi")
                    };
                    s.show_toast(msg, false, cx);
                }
                Ok(Err(e)) => {
                    let lang = s.lang();
                    s.show_toast(
                        format!(
                            "{}: {e}",
                            t(
                                lang,
                                "Mời vào cuộc gọi thất bại",
                                "Failed to invite to call",
                            )
                        ),
                        true,
                        cx,
                    );
                }
                Err(e) => s.show_toast(e.to_string(), true, cx),
            }
        });
    })
    .detach();
}

#[allow(clippy::too_many_arguments)]
pub fn group_rejoin_call(
    store: Entity<AppStore>,
    call_id: String,
    group_id: String,
    host_id: String,
    name: String,
    avatar: String,
    video: bool,
    cx: &mut App,
) {
    let (logged_in, sess_gen) = {
        let s = store.read(cx);
        (s.logged_in, s.session_gen)
    };
    if !logged_in {
        return;
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move {
            api::group_rejoin(&call_id, &group_id, &host_id, &name, &avatar, video).await
        })
        .await;
        if let Ok(Err(e)) = res {
            store.update(cx, |s, cx| {
                if s.logged_in && s.session_gen == sess_gen {
                    s.show_toast(e, true, cx);
                }
            });
        }
    })
    .detach();
}

pub fn group_toggle_minimize(store: Entity<AppStore>, cx: &mut App) {
    store.update(cx, |s, cx| {
        let Some(g) = s.group_call.as_mut() else {
            return;
        };
        g.minimized = !g.minimized;
        if g.minimized {
            g.maximized = false;
        }
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
    });
}

pub fn group_toggle_maximize(store: Entity<AppStore>, cx: &mut App) {
    store.update(cx, |s, cx| {
        let Some(g) = s.group_call.as_mut() else {
            return;
        };
        g.maximized = !g.maximized;
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
    });
}

// ---------------------------------------------------------------------------
// Cuộc gọi 1-1
// ---------------------------------------------------------------------------

pub fn start_call(store: Entity<AppStore>, video: bool, cx: &mut App) {
    let (sess_gen, thread_opt) = {
        let s = store.read(cx);
        if !s.logged_in {
            return;
        }
        (
            s.session_gen,
            s.active
                .as_deref()
                .and_then(|tid| s.threads.iter().find(|th| th.id == tid).cloned()),
        )
    };
    let Some(thread) = thread_opt else {
        return;
    };
    if thread.group {
        let tid = thread.id.clone();
        let need_info = store.update(cx, |s, cx| {
            s.chat_menu = false;
            s.group_call_pick_open = true;
            cx.notify();
            s.group_info.members.is_empty() || s.group_info.id != tid
        });
        if need_info {
            let tid_load = tid.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                let tid_bg = tid_load.clone();
                if let Ok(gi) = spawn_bg(async move { api::group_info(&tid_bg).await }).await {
                    store.update(cx, |s, cx| {
                        if !s.logged_in || s.session_gen != sess_gen {
                            return;
                        }
                        if !gi.id.is_empty() || !gi.members.is_empty() || gi.total > 0 {
                            s.cache_group_info(tid_load.clone(), gi.clone());
                        }
                        if s.active.as_deref() == Some(tid_load.as_str()) {
                            s.set_group_info(gi);
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        }
        return;
    }
    if thread.oa {
        store.update(cx, |s, cx| {
            let lang = s.lang();
            s.show_toast(
                t(
                    lang,
                    "Tài khoản Zalo không hỗ trợ gọi",
                    "This Zalo account does not support calls",
                ),
                true,
                cx,
            );
        });
        return;
    }
    start_call_with_peer(store, thread.id, thread.name, thread.avatar, video, cx);
}

pub fn start_call_with_peer(
    store: Entity<AppStore>,
    peer_uid: String,
    name: String,
    avatar: String,
    video: bool,
    cx: &mut App,
) {
    if peer_uid.is_empty() {
        return;
    }
    zalo_app::call_video::clear_live_frames_prefix("1v1-");
    let sess_opt = store.update(cx, |s, cx| {
        if !s.logged_in {
            return None;
        }
        s.chat_menu = false;
        s.person_card = None;
        s.call_state = Some(CallUi {
            peer_uid: peer_uid.clone(),
            name,
            avatar,
            state: "calling".into(),
            video,
            cam_on: video,
            ..Default::default()
        });
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some(s.session_gen)
    });
    let Some(sess_gen) = sess_opt else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move { api::call_invite(&peer_uid, video).await }).await;
        match res {
            Ok(Ok(v)) => {
                let id = v
                    .get("call_id")
                    .and_then(|x| x.as_u64())
                    .or_else(|| {
                        v.get("call_id")
                            .and_then(|x| x.as_str())
                            .and_then(|s| s.parse().ok())
                    })
                    .unwrap_or(0);
                store.update(cx, |s, cx| {
                    if !s.logged_in || s.session_gen != sess_gen {
                        return;
                    }
                    if let Some(c) = s.call_state.as_mut() {
                        c.call_id = id;
                    }
                    s.emit_incoming_call_window(cx);
                    s.emit_active_call_window(cx);
                    cx.notify();
                });
            }
            Ok(Err(e)) => end_call_with_error_async(store, sess_gen, e, cx),
            Err(e) => end_call_with_error_async(store, sess_gen, e.to_string(), cx),
        }
    })
    .detach();
}

fn end_call_with_error_async(
    store: Entity<AppStore>,
    sess_gen: u64,
    error: String,
    cx: &mut AsyncApp,
) {
    let valid = store.update(cx, |s, cx| {
        if !s.logged_in || s.session_gen != sess_gen {
            return false;
        }
        if let Some(c) = s.call_state.as_mut() {
            c.state = "ended".into();
            c.error = error.clone();
        }
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        s.show_toast(error, true, cx);
        true
    });
    if !valid {
        return;
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        let _ = spawn_bg(async move {
            tokio::time::sleep(Duration::from_millis(2400)).await;
        })
        .await;
        store.update(cx, |s, cx| {
            if !s.logged_in || s.session_gen != sess_gen {
                return;
            }
            if s.call_state
                .as_ref()
                .map(|c| c.state == "ended")
                .unwrap_or(false)
            {
                s.call_state = None;
                s.emit_incoming_call_window(cx);
                s.emit_active_call_window(cx);
                cx.notify();
            }
        });
    })
    .detach();
}

pub fn call_accept(store: Entity<AppStore>, cx: &mut App) {
    call_accept_opts(store, false, cx);
}

pub fn call_accept_opts(store: Entity<AppStore>, cam_start_off: bool, cx: &mut App) {
    system::sound::stop_ringtone_loop();
    system::notification::close_incoming_call_notification();
    let prepared = store.update(cx, |s, cx| {
        if !s.logged_in {
            return None;
        }
        let c = s.call_state.as_mut()?;
        c.state = "connecting".into();
        if cam_start_off {
            c.cam_on = false;
        }
        let cid = c.call_id.to_string();
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some((s.session_gen, cid))
    });
    let Some((sess_gen, call_id)) = prepared else {
        return;
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res =
            spawn_bg(async move { api::call_accept_with_options(&call_id, cam_start_off).await })
                .await;
        match res {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => end_call_with_error_async(store, sess_gen, e, cx),
            Err(e) => end_call_with_error_async(store, sess_gen, e.to_string(), cx),
        }
    })
    .detach();
}

pub fn call_decline(store: Entity<AppStore>, cx: &mut App) {
    system::sound::stop_ringtone_loop();
    system::notification::close_incoming_call_notification();
    let prepared = store.update(cx, |s, cx| {
        if !s.logged_in {
            return None;
        }
        let c = s.call_state.as_mut()?;
        c.state = "incoming-ended".into();
        let cid = c.call_id.to_string();
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some((s.session_gen, cid))
    });
    let Some((sess_gen, call_id)) = prepared else {
        return;
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let _ = spawn_bg(async move {
            let _ = api::call_decline(&call_id).await;
            tokio::time::sleep(Duration::from_millis(600)).await;
        })
        .await;
        store.update(cx, |s, cx| {
            if !s.logged_in || s.session_gen != sess_gen {
                return;
            }
            s.call_state = None;
            s.emit_incoming_call_window(cx);
            s.emit_active_call_window(cx);
            cx.notify();
        });
    })
    .detach();
}

/// Từ chối cuộc gọi đến và tự động gửi câu trả lời nhanh vào khung chat người gọi.
pub fn call_decline_with_reply(store: Entity<AppStore>, message: String, cx: &mut App) {
    system::sound::stop_ringtone_loop();
    system::notification::close_incoming_call_notification();
    let info = store.update(cx, |s, cx| {
        if !s.logged_in {
            return None;
        }
        if let Some(c) = s.call_state.as_mut().filter(|c| c.state == "incoming") {
            let peer = c.peer_uid.clone();
            let cid = c.call_id.to_string();
            c.state = "incoming-ended".into();
            s.emit_incoming_call_window(cx);
            s.emit_active_call_window(cx);
            cx.notify();
            return Some((s.session_gen, peer, cid, false));
        }
        if let Some(g) = s.group_call.as_mut().filter(|g| g.incoming()) {
            let peer = g.conv_id.clone();
            let cid = g.call_id.clone();
            g.state = "incoming-ended".into();
            s.emit_incoming_call_window(cx);
            s.emit_active_call_window(cx);
            cx.notify();
            return Some((s.session_gen, peer, cid, true));
        }
        None
    });
    let Some((sess_gen, peer, cid, is_group)) = info else {
        return;
    };
    let trimmed = message.trim().to_string();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let peer_bg = peer.clone();
        let trimmed_bg = trimmed.clone();
        let send_res = spawn_bg(async move {
            if is_group {
                let _ = api::group_decline(&cid).await;
            } else {
                let _ = api::call_decline(&cid).await;
            }
            if !peer_bg.is_empty() && !trimmed_bg.is_empty() {
                Some(api::send_text(&peer_bg, &trimmed_bg).await)
            } else {
                None
            }
        })
        .await;

        if let Ok(Some(res)) = send_res {
            match res {
                Ok((cli, mid)) => {
                    api::invalidate_thread_msg_cache(&peer);
                    let ts = system::unix_ms();
                    store.update(cx, |s, cx| {
                        if !s.logged_in || s.session_gen != sess_gen {
                            return;
                        }
                        let lang = s.lang();
                        sync_thread_preview_store(s, &peer, &trimmed, ts);
                        if s.active.as_deref() == Some(peer.as_str()) && !s.has_newer {
                            let new_id = if mid.is_empty() {
                                cli.clone()
                            } else {
                                mid.clone()
                            };
                            let dup = s.messages.iter().any(|m| {
                                (!new_id.is_empty() && m.id == new_id)
                                    || (!cli.is_empty() && m.cli_id == cli)
                            });
                            if !dup {
                                s.messages.push(api::Message {
                                    id: new_id,
                                    cli_id: cli,
                                    text: trimmed.clone(),
                                    ts,
                                    mine: true,
                                    kind: "webchat".into(),
                                    ..Default::default()
                                });
                            }
                            s.scroll_seq = s.scroll_seq.wrapping_add(1);
                            cx.emit(AppEvent::ScrollChatBottom);
                        }
                        s.show_toast(
                            t(
                                lang,
                                "Đã từ chối và gửi lời nhắn nhanh",
                                "Declined and sent quick reply",
                            ),
                            false,
                            cx,
                        );
                    });
                }
                Err(e) => {
                    store.update(cx, |s, cx| {
                        if !s.logged_in || s.session_gen != sess_gen {
                            return;
                        }
                        let lang = s.lang();
                        s.show_toast(
                            format!(
                                "{}: {e}",
                                t(
                                    lang,
                                    "Đã từ chối nhưng gửi tin lỗi",
                                    "Declined, but failed to send reply",
                                )
                            ),
                            true,
                            cx,
                        );
                    });
                }
            }
        }

        let _ = spawn_bg(async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
        })
        .await;
        store.update(cx, |s, cx| {
            if !s.logged_in || s.session_gen != sess_gen {
                return;
            }
            if is_group {
                if s.group_call
                    .as_ref()
                    .is_some_and(|g| g.state == "incoming-ended")
                {
                    s.group_call = None;
                }
            } else {
                s.call_state = None;
            }
            s.emit_incoming_call_window(cx);
            s.emit_active_call_window(cx);
            cx.notify();
        });
    })
    .detach();
}

pub fn call_hangup(store: Entity<AppStore>, cx: &mut App) {
    system::sound::stop_ringtone_loop();
    system::notification::close_incoming_call_notification();
    let prepared = store.update(cx, |s, cx| {
        if !s.logged_in {
            return None;
        }
        let c = s.call_state.as_mut()?;
        c.state = "ended".into();
        c.minimized = false;
        let cid = c.call_id.to_string();
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some((s.session_gen, cid))
    });
    let Some((sess_gen, call_id)) = prepared else {
        return;
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let _ = spawn_bg(async move {
            let _ = api::call_hangup(&call_id).await;
            tokio::time::sleep(Duration::from_millis(800)).await;
        })
        .await;
        store.update(cx, |s, cx| {
            if !s.logged_in || s.session_gen != sess_gen {
                return;
            }
            s.call_state = None;
            s.emit_incoming_call_window(cx);
            s.emit_active_call_window(cx);
            cx.notify();
        });
    })
    .detach();
}

/// Bật / tắt ghi âm cuộc gọi 1:1 hoặc nhóm; lưu WAV 16 kHz mono vào `~/Documents/ZagiCall Recordings`
/// theo quy tắc `<Tên zalo>_<Ngày>_<giờ>_<phút>_<giây>.wav`.
pub fn toggle_call_recording(store: Entity<AppStore>, cx: &mut App) {
    if zalo_app::is_call_recording() {
        let saved = zalo_app::stop_call_recording();
        store.update(cx, |s, cx| {
            if let Some(path) = saved {
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("recording.wav");
                s.show_toast(
                    format!("✓ Đã lưu ghi âm: {fname} (Documents/ZagiCall Recordings)"),
                    false,
                    cx,
                );
            }
            s.emit_active_call_window(cx);
            cx.notify();
        });
        return;
    }

    let zalo_name = {
        let s = store.read(cx);
        if let Some(g) = s.group_call.as_ref() {
            g.name.clone()
        } else if let Some(c) = s.call_state.as_ref() {
            c.name.clone()
        } else {
            "CuocGoiZalo".to_string()
        }
    };

    match zalo_app::start_call_recording(&zalo_name) {
        Ok(path) => {
            let fname = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("recording.wav")
                .to_string();
            store.update(cx, |s, cx| {
                s.show_toast(format!("🔴 Đang ghi âm: {fname}"), false, cx);
                s.emit_active_call_window(cx);
                cx.notify();
            });
        }
        Err(err) => {
            store.update(cx, |s, cx| {
                s.show_toast(err, true, cx);
                cx.notify();
            });
        }
    }
}

pub fn call_toggle_mute(store: Entity<AppStore>, cx: &mut App) {
    let info = store.update(cx, |s, cx| {
        let c = s.call_state.as_mut()?;
        c.muted = !c.muted;
        let out = (c.call_id.to_string(), c.muted);
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some(out)
    });
    let Some((cid, muted)) = info else {
        return;
    };
    cx.spawn(async move |_cx: &mut AsyncApp| {
        let _ = spawn_bg(async move { api::call_mute(&cid, muted).await }).await;
    })
    .detach();
}

pub fn call_toggle_speaker(store: Entity<AppStore>, cx: &mut App) {
    let off = store.update(cx, |s, cx| {
        let c = s.call_state.as_mut()?;
        c.speaker_off = !c.speaker_off;
        let off = c.speaker_off;
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some(off)
    });
    let Some(off) = off else {
        return;
    };
    cx.spawn(async move |_cx: &mut AsyncApp| {
        let _ = spawn_bg(async move { api::call_speaker_off(off).await }).await;
    })
    .detach();
}

pub fn call_toggle_camera(store: Entity<AppStore>, cx: &mut App) {
    let on = store.update(cx, |s, cx| {
        let c = s.call_state.as_mut()?;
        c.cam_on = !c.cam_on;
        let on = c.cam_on;
        if on {
            // Bật camera giữa cuộc gọi thoại → chuyển ngay UI sang chế độ video.
            c.video = true;
        }
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
        Some(on)
    });
    let Some(on) = on else {
        return;
    };
    cx.spawn(async move |_cx: &mut AsyncApp| {
        let _ = spawn_bg(async move { api::call_camera(on).await }).await;
    })
    .detach();
}

pub fn call_toggle_minimize(store: Entity<AppStore>, cx: &mut App) {
    store.update(cx, |s, cx| {
        let Some(c) = s.call_state.as_mut() else {
            return;
        };
        c.minimized = !c.minimized;
        if c.minimized {
            c.maximized = false;
        }
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
    });
}

pub fn call_toggle_maximize(store: Entity<AppStore>, cx: &mut App) {
    store.update(cx, |s, cx| {
        let Some(c) = s.call_state.as_mut() else {
            return;
        };
        c.maximized = !c.maximized;
        s.emit_incoming_call_window(cx);
        s.emit_active_call_window(cx);
        cx.notify();
    });
}

pub fn call_set_audio_device(
    store: Entity<AppStore>,
    input: Option<String>,
    output: Option<String>,
    cx: &mut App,
) {
    let (logged_in, sess_gen) = {
        let s = store.read(cx);
        (s.logged_in, s.session_gen)
    };
    if !logged_in {
        return;
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move { api::call_set_audio_device(input, output).await }).await;
        store.update(cx, |s, cx| {
            if !s.logged_in || s.session_gen != sess_gen {
                return;
            }
            match res {
                Ok(Ok(_)) => {
                    let lang = s.lang();
                    s.show_toast(
                        t(lang, "Đã đổi thiết bị âm thanh", "Changed audio device"),
                        false,
                        cx,
                    );
                }
                Ok(Err(e)) => s.show_toast(e, true, cx),
                Err(e) => s.show_toast(e.to_string(), true, cx),
            }
        });
    })
    .detach();
}

// ---------------------------------------------------------------------------
// Đồng bộ lịch sử từ điện thoại (Sync v2)
// ---------------------------------------------------------------------------

pub fn sync_check(store: Entity<AppStore>, cx: &mut App) {
    let sess_opt = store.update(cx, |s, cx| {
        if !s.logged_in {
            return None;
        }
        let lang = s.lang();
        s.sync_msg = t(lang, "Đang kiểm tra…", "Checking…").to_string();
        cx.notify();
        Some(s.session_gen)
    });
    let Some(sess_gen) = sess_opt else {
        return;
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move { api::sync_status().await }).await;
        store.update(cx, |s, cx| {
            if !s.logged_in || s.session_gen != sess_gen {
                return;
            }
            match res {
                Ok(Ok(v)) => {
                    s.sync_progress = SyncProgress::from_value(&v);
                    s.sync_msg = sync_summary(&v);
                }
                Ok(Err(e)) => s.sync_msg = e,
                Err(e) => s.sync_msg = e.to_string(),
            }
            cx.notify();
        });
    })
    .detach();
}

pub fn sync_start_now(store: Entity<AppStore>, cx: &mut App) {
    sync_start_mode(store, false, cx);
}

pub fn sync_start_full_now(store: Entity<AppStore>, cx: &mut App) {
    sync_start_mode(store, true, cx);
}

fn sync_start_mode(store: Entity<AppStore>, full: bool, cx: &mut App) {
    let sess_opt = store.update(cx, |s, cx| {
        if !s.logged_in {
            return None;
        }
        let lang = s.lang();
        s.sync_msg = t(
            lang,
            "Đang gửi yêu cầu đồng bộ tới điện thoại…",
            "Sending sync request to your phone…",
        )
        .to_string();
        s.sync_progress = SyncProgress {
            running: true,
            phase: "conversation".into(),
            status: t(
                lang,
                "Đang gửi yêu cầu tới điện thoại…",
                "Sending request to your phone…",
            )
            .to_string(),
            percent: 8,
            ..Default::default()
        };
        cx.notify();
        Some(s.session_gen)
    });
    let Some(sess_gen) = sess_opt else {
        return;
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move {
            if full {
                api::sync_start_full().await
            } else {
                api::sync_start().await
            }
        })
        .await;
        store.update(cx, |s, cx| {
            if !s.logged_in || s.session_gen != sess_gen {
                return;
            }
            match res {
                Ok(Ok(v)) => {
                    s.sync_progress = SyncProgress::from_value(&v);
                    s.sync_msg = sync_summary(&v);
                }
                Ok(Err(e)) => {
                    s.sync_msg = e.clone();
                    s.sync_progress = SyncProgress {
                        running: false,
                        done: true,
                        error: Some(e),
                        ..Default::default()
                    };
                }
                Err(e) => {
                    let msg = e.to_string();
                    s.sync_msg = msg.clone();
                    s.sync_progress = SyncProgress {
                        running: false,
                        done: true,
                        error: Some(msg),
                        ..Default::default()
                    };
                }
            }
            cx.notify();
        });
    })
    .detach();
}

pub fn sync_cancel_now(store: Entity<AppStore>, cx: &mut App) {
    let sess_opt = store.update(cx, |s, cx| {
        if !s.logged_in {
            return None;
        }
        let lang = s.lang();
        s.sync_msg = t(lang, "Đang huỷ…", "Cancelling…").to_string();
        cx.notify();
        Some(s.session_gen)
    });
    let Some(sess_gen) = sess_opt else {
        return;
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move { api::sync_cancel().await }).await;
        store.update(cx, |s, cx| {
            if !s.logged_in || s.session_gen != sess_gen {
                return;
            }
            match res {
                Ok(Ok(v)) => {
                    s.sync_msg = format!("{v}");
                    s.sync_progress.running = false;
                }
                Ok(Err(e)) => s.sync_msg = e,
                Err(e) => s.sync_msg = e.to_string(),
            }
            cx.notify();
        });
    })
    .detach();
}
