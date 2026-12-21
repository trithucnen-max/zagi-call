//! Async GPUI <-> Tokio actions for Zagi Call's AI Relationship Intelligence layer.
//!
//! All provider probes, SQLCipher queries, and CLI/HTTP executions run off the UI thread
//! via `crate::app::spawn_bg` and guard state writes with `session_gen`.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{App, AsyncApp, Entity};
use tokio::sync::watch;
use zalo_app::ai::{
    DigestResult, PeriodDigest, PersonProfile, ProviderProbe, ThreadDigest,
};

use crate::api;
use crate::app::{spawn_bg, AppStore};

/// Preset time ranges for AI summarization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigestRange {
    Today,
    Days7,
    Days30,
}

impl DigestRange {
    pub fn window_ms(self) -> (i64, i64) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let span_ms = match self {
            Self::Today => 24 * 3600 * 1000,
            Self::Days7 => 7 * 24 * 3600 * 1000,
            Self::Days30 => 30 * 24 * 3600 * 1000,
        };
        (now.saturating_sub(span_ms), now)
    }
}

/// UI-facing AI state held inside `AppStore`.
pub struct AiState {
    pub probes: Vec<ProviderProbe>,
    pub probing: bool,
    pub selected_range: DigestRange,
    pub show_recordings_tab: bool,
    pub busy_thread: Option<String>,
    pub busy_period: bool,
    pub busy_person: Option<String>,
    pub busy_qa: bool,
    pub thread_digests: HashMap<String, DigestResult<ThreadDigest>>,
    pub period_digest: Option<PeriodDigest>,
    pub person_profiles: HashMap<String, DigestResult<PersonProfile>>,
    pub qa_history: HashMap<String, Vec<(String, String)>>,
    pub last_error: Option<String>,
    cancel_tx: Option<watch::Sender<bool>>,
}

impl Default for AiState {
    fn default() -> Self {
        Self {
            probes: Vec::new(),
            probing: false,
            selected_range: DigestRange::Days7,
            show_recordings_tab: false,
            busy_thread: None,
            busy_period: false,
            busy_person: None,
            busy_qa: false,
            thread_digests: HashMap::new(),
            period_digest: None,
            person_profiles: HashMap::new(),
            qa_history: HashMap::new(),
            last_error: None,
            cancel_tx: None,
        }
    }
}

impl AiState {
    /// Cancels any active AI child process and clears per-account caches on logout/account switch.
    pub fn cancel_and_reset(&mut self) {
        if let Some(tx) = self.cancel_tx.take() {
            let _ = tx.send(true);
        }
        self.busy_thread = None;
        self.busy_period = false;
        self.busy_person = None;
        self.busy_qa = false;
        self.thread_digests.clear();
        self.period_digest = None;
        self.person_profiles.clear();
        self.qa_history.clear();
        self.last_error = None;
    }

    fn start_cancel_token(&mut self) -> watch::Receiver<bool> {
        if let Some(prev) = self.cancel_tx.take() {
            let _ = prev.send(true);
        }
        let (tx, rx) = watch::channel(false);
        self.cancel_tx = Some(tx);
        rx
    }
}

/// Moves `kind` to the top of `AiConfig.priority`, persists it, and reorders UI probes immediately.
pub fn set_primary_provider_now(
    store: Entity<AppStore>,
    kind: zalo_app::ai::ProviderKind,
    cx: &mut App,
) {
    let gen = store.update(cx, |s, cx| {
        if let Some(pos) = s.ai.probes.iter().position(|p| p.kind == kind) {
            let item = s.ai.probes.remove(pos);
            s.ai.probes.insert(0, item);
        }
        s.ai.last_error = None;
        s.show_toast(
            format!("Đã chuyển AI mặc định sang {}", kind.display_name()),
            false,
            cx,
        );
        cx.notify();
        s.session_gen
    });

    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move {
            let mut cfg = api::ai_load_config();
            cfg.priority.retain(|&k| k != kind);
            cfg.priority.insert(0, kind);
            api::ai_save_config(&cfg)
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        if let Err(err) = res {
            let _ = store.update(cx, |s, cx| {
                if s.session_gen != gen {
                    return;
                }
                s.show_toast(err, true, cx);
                cx.notify();
            });
        }
    })
    .detach();
}

/// Saves an encrypted BYOK API key for `kind` into Keychain-backed SQLCipher settings and re-probes.
pub fn save_api_key_now(
    store: Entity<AppStore>,
    kind: zalo_app::ai::ProviderKind,
    api_key: String,
    cx: &mut App,
) {
    let key = api_key.trim().to_string();
    if key.is_empty() {
        store.update(cx, |s, cx| {
            s.show_toast("Vui lòng nhập API key trước khi lưu", true, cx);
        });
        return;
    }
    let gen = store.read(cx).session_gen;
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move {
            let mut keys = api::ai_load_api_keys();
            keys.insert(kind, key);
            api::ai_save_api_keys(&keys)?;
            Ok::<Vec<ProviderProbe>, String>(api::ai_probe_providers().await)
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        let _ = store.update(cx, |s, cx| {
            if s.session_gen != gen {
                return;
            }
            match res {
                Ok(probes) => {
                    s.ai.probes = probes;
                    s.show_toast(
                        format!("Đã lưu API key cho {} (mã hoá Keychain)", kind.display_name()),
                        false,
                        cx,
                    );
                }
                Err(err) => s.show_toast(err, true, cx),
            }
            cx.notify();
        });
    })
    .detach();
}

/// Removes a stored BYOK API key for `kind` and re-probes providers.
pub fn delete_api_key_now(
    store: Entity<AppStore>,
    kind: zalo_app::ai::ProviderKind,
    cx: &mut App,
) {
    let gen = store.read(cx).session_gen;
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move {
            let mut keys = api::ai_load_api_keys();
            keys.remove(&kind);
            api::ai_save_api_keys(&keys)?;
            Ok::<Vec<ProviderProbe>, String>(api::ai_probe_providers().await)
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        let _ = store.update(cx, |s, cx| {
            if s.session_gen != gen {
                return;
            }
            match res {
                Ok(probes) => {
                    s.ai.probes = probes;
                    s.show_toast(
                        format!("Đã xoá API key của {}", kind.display_name()),
                        false,
                        cx,
                    );
                }
                Err(err) => s.show_toast(err, true, cx),
            }
            cx.notify();
        });
    })
    .detach();
}

/// Probes local AI CLIs (`claude`, `agy`, `codex`) and BYOK API keys in background.
pub fn probe_providers_now(store: Entity<AppStore>, cx: &mut App) {
    let gen = store.update(cx, |s, cx| {
        s.ai.probing = true;
        cx.notify();
        s.session_gen
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let probes = spawn_bg(async { api::ai_probe_providers().await })
            .await
            .unwrap_or_default();
        let _ = store.update(cx, |s, cx| {
            if s.session_gen != gen {
                return;
            }
            s.ai.probes = probes;
            s.ai.probing = false;
            cx.notify();
        });
    })
    .detach();
}

/// Toggles opt-in AI consent for a single thread (refused automatically for hidden/PIN threads).
pub fn toggle_thread_consent_now(
    store: Entity<AppStore>,
    thread_id: String,
    enabled: bool,
    cx: &mut App,
) {
    let gen = store.read(cx).session_gen;
    cx.spawn(async move |cx: &mut AsyncApp| {
        let tid = thread_id.clone();
        let res = spawn_bg(async move { api::ai_set_thread_consent(&tid, enabled) })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
        let _ = store.update(cx, |s, cx| {
            if s.session_gen != gen {
                return;
            }
            match res {
                Ok(()) => {
                    s.ai.last_error = None;
                    s.show_toast(
                        if enabled {
                            "Đã bật tổng hợp AI cho hội thoại này"
                        } else {
                            "Đã tắt tổng hợp AI cho hội thoại này"
                        },
                        false,
                        cx,
                    );
                }
                Err(err) => {
                    s.ai.last_error = Some(err.clone());
                    s.show_toast(&err, true, cx);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// Runs AI summarization for a single opted-in thread in background.
pub fn summarize_thread_now(
    store: Entity<AppStore>,
    thread_id: String,
    range: DigestRange,
    force_refresh: bool,
    cx: &mut App,
) {
    let (gen, cancel) = store.update(cx, |s, cx| {
        s.ai.busy_thread = Some(thread_id.clone());
        s.ai.last_error = None;
        let rx = s.ai.start_cancel_token();
        cx.notify();
        (s.session_gen, rx)
    });
    let (from_ts, to_ts) = range.window_ms();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let tid = thread_id.clone();
        let res = spawn_bg(async move {
            api::ai_summarize_thread(tid, from_ts, to_ts, force_refresh, cancel).await
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        let _ = store.update(cx, |s, cx| {
            if s.session_gen != gen {
                return;
            }
            s.ai.busy_thread = None;
            match res {
                Ok(digest) => {
                    let auto_items = if api::ai_auto_sync_tasks() && !digest.data.commitments.is_empty() {
                        Some((thread_id.clone(), digest.data.commitments.clone()))
                    } else {
                        None
                    };
                    s.ai.thread_digests.insert(thread_id, digest);
                    s.ai.last_error = None;
                    if let Some((tid_sync, items)) = auto_items {
                        sync_commitments_to_zalo_tasks_now(store.clone(), tid_sync, items, cx);
                    }
                }
                Err(err) => {
                    s.ai.last_error = Some(err.clone());
                    s.show_toast(&err, true, cx);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// Summarizes all opted-in threads over `range` for the AI Overview ("Tổng quan AI") view.
pub fn summarize_period_now(store: Entity<AppStore>, range: DigestRange, cx: &mut App) {
    let (gen, cancel) = store.update(cx, |s, cx| {
        s.ai.selected_range = range;
        s.ai.busy_period = true;
        s.ai.last_error = None;
        let rx = s.ai.start_cancel_token();
        cx.notify();
        (s.session_gen, rx)
    });
    let (from_ts, to_ts) = range.window_ms();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move {
            api::ai_summarize_period(from_ts, to_ts, 12, cancel).await
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        let _ = store.update(cx, |s, cx| {
            if s.session_gen != gen {
                return;
            }
            s.ai.busy_period = false;
            match res {
                Ok(period) => {
                    s.ai.period_digest = Some(period);
                    s.ai.last_error = None;
                }
                Err(err) => {
                    s.ai.last_error = Some(err.clone());
                    s.show_toast(&err, true, cx);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// Builds or refreshes an AI relationship profile for `person_uid` across 1:1 and consented groups.
pub fn summarize_person_now(
    store: Entity<AppStore>,
    person_uid: String,
    range: DigestRange,
    cx: &mut App,
) {
    let (gen, cancel) = store.update(cx, |s, cx| {
        s.ai.busy_person = Some(person_uid.clone());
        s.ai.last_error = None;
        let rx = s.ai.start_cancel_token();
        cx.notify();
        (s.session_gen, rx)
    });
    let (from_ts, to_ts) = range.window_ms();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let uid = person_uid.clone();
        let res = spawn_bg(async move {
            api::ai_summarize_person(uid, from_ts, to_ts, cancel).await
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        let _ = store.update(cx, |s, cx| {
            if s.session_gen != gen {
                return;
            }
            s.ai.busy_person = None;
            match res {
                Ok(profile) => {
                    s.ai.person_profiles.insert(person_uid, profile);
                    s.ai.last_error = None;
                }
                Err(err) => {
                    s.ai.last_error = Some(err.clone());
                    s.show_toast(&err, true, cx);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// Interactive Q&A over a thread's digest and recent redacted messages.
pub fn ask_thread_now(
    store: Entity<AppStore>,
    thread_id: String,
    range: DigestRange,
    question: String,
    cx: &mut App,
) {
    let q = question.trim().to_string();
    if q.is_empty() {
        return;
    }
    let (gen, cancel, existing_digest) = store.update(cx, |s, cx| {
        s.ai.busy_qa = true;
        s.ai.last_error = None;
        let rx = s.ai.start_cancel_token();
        let digest = s.ai.thread_digests.get(&thread_id).map(|d| d.data.clone());
        cx.notify();
        (s.session_gen, rx, digest)
    });
    let (from_ts, to_ts) = range.window_ms();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let tid = thread_id.clone();
        let q_bg = q.clone();
        let res = spawn_bg(async move {
            api::ai_ask_thread(tid, existing_digest, from_ts, to_ts, q_bg, cancel).await
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        let _ = store.update(cx, |s, cx| {
            if s.session_gen != gen {
                return;
            }
            s.ai.busy_qa = false;
            match res {
                Ok(ans) => {
                    let mut reply = ans.data.answer;
                    if !ans.data.key_points.is_empty() {
                        reply.push_str("\n• ");
                        reply.push_str(&ans.data.key_points.join("\n• "));
                    }
                    s.ai.qa_history
                        .entry(thread_id)
                        .or_default()
                        .push((q, reply));
                    s.ai.last_error = None;
                }
                Err(err) => {
                    s.ai.last_error = Some(err.clone());
                    s.show_toast(&err, true, cx);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// Promotes a single commitment item into Zalo To-Do (falling back to Zalo Chat Reminder + `local_todos`).
pub fn promote_commitment_now(
    store: Entity<AppStore>,
    thread_id: String,
    who: String,
    what: String,
    due: Option<String>,
    cx: &mut App,
) {
    let gen = store.read(cx).session_gen;
    cx.spawn(async move |cx: &mut AsyncApp| {
        let res = spawn_bg(async move {
            api::ai_sync_commitment_to_zalo_task(thread_id, who, what, due).await
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        let _ = store.update(cx, |s, cx| {
            if s.session_gen != gen {
                return;
            }
            match res {
                Ok(val) => {
                    let mode = val["mode"].as_str().unwrap_or("");
                    let msg = match mode {
                        "zalo_todo" => "✓ Đã giao việc lên Zalo Task",
                        "zalo_reminder_and_local" => "✓ Đã tạo Nhắc hẹn trên Zalo & lưu vào Tab Công việc",
                        "duplicate_skipped" => "Công việc này đã tồn tại trong danh sách",
                        _ => "✓ Đã lưu vào Tab Công việc (⌘4)",
                    };
                    s.show_toast(msg, false, cx);
                }
                Err(err) => s.show_toast(&err, true, cx),
            }
            cx.notify();
        });
    })
    .detach();
}

/// Đồng bộ hàng loạt toàn bộ cam kết AI bóc tách từ luồng chat vào Zalo Task / Nhắc hẹn + Tab Công việc.
pub fn sync_commitments_to_zalo_tasks_now(
    store: Entity<AppStore>,
    thread_id: String,
    items: Vec<zalo_app::ai::CommitmentItem>,
    cx: &mut App,
) {
    if items.is_empty() {
        return;
    }
    let gen = store.read(cx).session_gen;
    cx.spawn(async move |cx: &mut AsyncApp| {
        let summary = spawn_bg(async move {
            let mut synced_zalo = 0usize;
            let mut synced_rem = 0usize;
            let mut synced_local = 0usize;
            let mut skipped = 0usize;
            for item in items {
                if let Ok(val) = api::ai_sync_commitment_to_zalo_task(
                    thread_id.clone(),
                    item.who,
                    item.what,
                    item.due,
                )
                .await
                {
                    match val["mode"].as_str().unwrap_or("") {
                        "zalo_todo" => synced_zalo += 1,
                        "zalo_reminder_and_local" => synced_rem += 1,
                        "duplicate_skipped" => skipped += 1,
                        _ => synced_local += 1,
                    }
                }
            }
            (synced_zalo, synced_rem, synced_local, skipped)
        })
        .await
        .unwrap_or((0, 0, 0, 0));

        let _ = store.update(cx, |s, cx| {
            if s.session_gen != gen {
                return;
            }
            let (z, r, l, dup) = summary;
            let total = z + r + l;
            let msg = if total > 0 {
                if z > 0 {
                    format!("✓ Đã tự động giao {total} việc lên Zalo Task")
                } else if r > 0 {
                    format!("✓ Đã tạo {r} Nhắc hẹn giao việc trên Zalo & lưu Tab Công việc")
                } else {
                    format!("✓ Đã lưu {total} việc vào Tab Công việc (⌘4)")
                }
            } else if dup > 0 {
                "Tất cả việc cần làm từ hội thoại này đã được đồng bộ trước đó".to_string()
            } else {
                "Không có việc mới nào được đồng bộ".to_string()
            };
            s.show_toast(msg, false, cx);
            cx.notify();
        });
    })
    .detach();
}
