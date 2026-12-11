//! Điều phối kiểm tra, tải và áp dụng bản cập nhật (Tokio → GPUI `Entity<AppStore>`).

use std::time::Duration;

use gpui::{App, AsyncApp, Entity};

use crate::app::{AppEvent, AppStore, open_external, spawn_bg};
use crate::i18n::t;
use crate::system::updater::{self, CheckOutcome, UpdatePhase};

/// Khởi chạy kiểm tra cập nhật nền sau khi mở app (trễ 12 giây để không chặn khởi động)
/// và lặp lại định kỳ mỗi 8 giờ nếu `auto_check_updates` đang bật.
pub fn start_background_update_check(store: Entity<AppStore>, cx: &mut App) {
    spawn_bg(async {
        updater::cleanup_stale_update_files();
    });

    cx.spawn(async move |cx: &mut AsyncApp| {
        cx.background_executor()
            .timer(Duration::from_secs(12))
            .await;

        loop {
            let should_check = cx
                .update(|cx| {
                    let s = store.read(cx);
                    s.shell_settings.auto_check_updates
                        && !s.update_state.is_busy()
                        && !matches!(
                            s.update_state.phase,
                            UpdatePhase::ReadyToRestart { .. } | UpdatePhase::Available(_)
                        )
                });
            if should_check {
                let st = store.clone();
                cx.update(|cx| {
                    check_for_updates_now(st, false, cx);
                });
            }
            cx.background_executor()
                .timer(Duration::from_secs(8 * 3600))
                .await;
        }
    })
    .detach();
}

/// Kiểm tra bản cập nhật mới từ GitHub Releases (`manual = true` khi người dùng bấm nút).
pub fn check_for_updates_now(store: Entity<AppStore>, manual: bool, cx: &mut App) {
    if store.read(cx).update_state.is_busy() {
        return;
    }
    if manual {
        store.update(cx, |s, cx| {
            s.update_state.phase = UpdatePhase::Checking;
            cx.notify();
        });
    }

    let handle = spawn_bg(async move { updater::check_for_updates().await });

    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = match handle.await {
            Ok(r) => r,
            Err(e) => Err(format!("Tác vụ kiểm tra cập nhật bị gián đoạn: {e}")),
        };
        let hm = updater::now_hhmm();
        cx.update(|cx| {
            store.update(cx, |s, cx| {
                // Nếu đang tải/cài đặt thì không ghi đè trạng thái.
                if matches!(
                    s.update_state.phase,
                    UpdatePhase::Downloading { .. }
                        | UpdatePhase::ReadyToRestart { .. }
                        | UpdatePhase::Applying(_)
                ) {
                    return;
                }
                match result {
                    Ok(CheckOutcome::Available(rel)) => {
                        s.update_state.last_checked_hm = Some(hm);
                        s.update_state.latest_known_version = Some(rel.version.clone());
                        s.update_state.phase = UpdatePhase::Available(*rel);
                    }
                    Ok(CheckOutcome::UpToDate) => {
                        s.update_state.last_checked_hm = Some(hm);
                        if s.update_state.latest_known_version.is_none() {
                            s.update_state.latest_known_version =
                                Some(updater::CURRENT_VERSION.to_string());
                        }
                        s.update_state.phase = UpdatePhase::UpToDate;
                    }
                    Err(err) => {
                        if manual {
                            s.update_state.phase = UpdatePhase::Error(err);
                        } else {
                            tracing::debug!("[updater] background check skipped/failed: {err}");
                        }
                    }
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// Tải lịch sử các bản phát hành từ GitHub Releases trên luồng nền (Tokio)
/// để xem Release Notes dạng diff ngay trong ứng dụng.
pub fn load_releases_history(store: Entity<AppStore>, force: bool, cx: &mut App) {
    {
        let s = store.read(cx);
        if s.update_state.releases_loading {
            return;
        }
        if !force && !s.update_state.releases.is_empty() {
            return;
        }
    }
    store.update(cx, |s, cx| {
        s.update_state.releases_loading = true;
        s.update_state.releases_error = None;
        cx.notify();
    });

    let handle = spawn_bg(async move { updater::fetch_releases_history().await });

    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = match handle.await {
            Ok(r) => r,
            Err(e) => Err(format!("Không tải được lịch sử phát hành: {e}")),
        };
        cx.update(|cx| {
            store.update(cx, |s, cx| {
                s.update_state.releases_loading = false;
                match res {
                    Ok(list) => {
                        if let Some(top) = list
                            .iter()
                            .find(|r| !r.prerelease)
                            .or_else(|| list.first())
                        {
                            s.update_state.latest_known_version = Some(top.version.clone());
                        }
                        s.update_state.releases = list;
                        s.update_state.releases_error = None;
                    }
                    Err(err) => {
                        s.update_state.releases_error = Some(err);
                    }
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// Tải gói cập nhật mới và xác thực SHA-256 + Ed25519 (hoặc mở trang Release nếu cài hệ thống).
pub fn start_download_update(store: Entity<AppStore>, cx: &mut App) {
    let (release, install_kind) = {
        let s = store.read(cx);
        let rel = match &s.update_state.phase {
            UpdatePhase::Available(r) => r.clone(),
            _ => return,
        };
        (rel, s.update_state.install_kind.clone())
    };

    if !install_kind.can_self_replace() || release.asset_url.is_none() {
        open_external(&release.release_url);
        return;
    }

    let total_init = release.size_bytes.unwrap_or(0);
    store.update(cx, |s, cx| {
        s.update_state.phase = UpdatePhase::Downloading {
            release: release.clone(),
            downloaded: 0,
            total: total_init,
        };
        cx.notify();
    });

    let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel::<(u64, u64)>();
    let rel_bg = release.clone();
    let dl_handle = spawn_bg(async move {
        updater::download_and_verify(&rel_bg, move |downloaded, total| {
            let _ = prog_tx.send((downloaded, total));
        })
        .await
    });

    let store_prog = store.clone();
    let rel_prog = release.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Some((downloaded, total)) = prog_rx.recv().await {
            let rel_clone = rel_prog.clone();
            cx.update(|cx| {
                store_prog.update(cx, |s, cx| {
                    if matches!(s.update_state.phase, UpdatePhase::Downloading { .. }) {
                        s.update_state.phase = UpdatePhase::Downloading {
                            release: rel_clone,
                            downloaded,
                            total,
                        };
                        cx.notify();
                    }
                });
            });
        }
    })
    .detach();

    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = match dl_handle.await {
            Ok(r) => r,
            Err(e) => Err(format!("Tác vụ tải cập nhật bị gián đoạn: {e}")),
        };
        cx.update(|cx| {
            store.update(cx, |s, cx| {
                let lang = s.lang();
                match result {
                    Ok(staged_path) => {
                        let ver = release.version.clone();
                        s.update_state.phase = UpdatePhase::ReadyToRestart {
                            release,
                            staged_path,
                        };
                        let msg = if lang.is_en() {
                            format!("Zagi Call v{ver} is ready — restart to apply")
                        } else {
                            format!("Đã tải xong v{ver} — bấm Khởi động lại để cập nhật")
                        };
                        s.show_toast(msg, false, cx);
                    }
                    Err(err) => {
                        s.update_state.phase = UpdatePhase::Error(err.clone());
                        s.show_toast(
                            t(
                                lang,
                                "Không thể tải bản cập nhật",
                                "Failed to download update",
                            ),
                            true,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// Áp dụng gói đã tải (atomic swap) và khởi động lại Zagi Call.
pub fn apply_staged_update_and_restart(store: Entity<AppStore>, cx: &mut App) {
    let (release, staged_path, install_kind) = {
        let s = store.read(cx);
        match &s.update_state.phase {
            UpdatePhase::ReadyToRestart {
                release,
                staged_path,
            } => (
                release.clone(),
                staged_path.clone(),
                s.update_state.install_kind.clone(),
            ),
            _ => return,
        }
    };

    store.update(cx, |s, cx| {
        s.update_state.phase = UpdatePhase::Applying(release.clone());
        cx.notify();
    });

    let handle = spawn_bg(async move { updater::apply_and_relaunch(&install_kind, &staged_path) });

    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = match handle.await {
            Ok(r) => r,
            Err(e) => Err(format!("Lỗi áp dụng cập nhật: {e}")),
        };
        cx.update(|cx| {
            store.update(cx, |s, cx| match result {
                Ok(()) => {
                    crate::system::mark_quitting();
                    cx.emit(AppEvent::QuitApp);
                }
                Err(err) => {
                    s.update_state.phase = UpdatePhase::Error(err);
                    cx.notify();
                }
            });
        });
    })
    .detach();
}
