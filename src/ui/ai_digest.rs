//! AI Overview, Thread Digest & Interactive Q&A sidebar pane (`rail_tab == 5`).
//!
//! Styled using the semantic `ai_*` tokens, `TypeScale`, `Space`, and `Radius` from `DESIGN.md`
//! and Apple HIG `generative-ai.md` (clear ✦ AI attribution, opt-in consent, user confirmation for Todos).

use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, px, AnyElement, App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window,
};
use gpui_component::input::{Input, InputState};

use crate::api;
use crate::app::ai_actions::{self, DigestRange};
use crate::app::AppStore;
use crate::i18n::{t, Lang};
use crate::ui::theme::{Palette, Radius, Space, TypeScale};

pub fn render_ai_digest_pane(
    store: &Entity<AppStore>,
    qa_input: &Entity<InputState>,
    pal: Palette,
    lang: Lang,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (
        selected_range,
        show_recordings_tab,
        busy_period,
        busy_thread,
        busy_qa,
        period_digest,
        active_tid,
        active_digest,
        qa_items,
        last_error,
        ready_providers,
    ) = {
        let s = store.read(cx);
        let ready: Vec<(zalo_app::ai::ProviderKind, String)> = s
            .ai
            .probes
            .iter()
            .filter(|p| p.status.is_ready())
            .map(|p| (p.kind, p.label.clone()))
            .collect();
        let active_d = s
            .active
            .as_ref()
            .and_then(|tid| s.ai.thread_digests.get(tid).cloned());
        let qa = s
            .active
            .as_ref()
            .and_then(|tid| s.ai.qa_history.get(tid).cloned())
            .unwrap_or_default();
        (
            s.ai.selected_range,
            s.ai.show_recordings_tab,
            s.ai.busy_period,
            s.ai.busy_thread.clone(),
            s.ai.busy_qa,
            s.ai.period_digest.clone(),
            s.active.clone(),
            active_d,
            qa,
            s.ai.last_error.clone(),
            ready,
        )
    };

    let all_recordings = zalo_app::list_call_recordings();
    let rec_count = all_recordings.len();

    let mut header = div()
        .flex_shrink_0()
        .px(px(Space::MD))
        .pt(px(Space::MD))
        .pb(px(Space::SM))
        .border_b_1()
        .border_color(pal.border)
        .flex()
        .flex_col()
        .gap(px(Space::SM));

    let st_cycle = store.clone();
    let ready_for_click = ready_providers.clone();
    let title_row = div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(TypeScale::SUBHEAD))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .child(t(lang, "✦ Tổng quan AI", "✦ AI Overview")),
                ),
        )
        .child(
            div()
                .id("ai-switch-provider-pill")
                .px(px(Space::SM))
                .py(px(2.0))
                .rounded(px(Radius::SM))
                .bg(pal.ai_soft)
                .border_1()
                .border_color(pal.ai_border)
                .text_size(px(TypeScale::CAPTION2))
                .font_weight(FontWeight::MEDIUM)
                .text_color(pal.ai_fg)
                .cursor_pointer()
                .child(if let Some((_, first)) = ready_providers.first() {
                    if ready_providers.len() > 1 {
                        SharedString::from(format!("{first} ⇄"))
                    } else {
                        SharedString::from(first.clone())
                    }
                } else {
                    SharedString::from(t(lang, "Chưa kết nối CLI", "No CLI ready"))
                })
                .on_click(move |_, _, cx| {
                    if ready_for_click.len() > 1 {
                        let next_kind = ready_for_click[1].0;
                        ai_actions::set_primary_provider_now(st_cycle.clone(), next_kind, cx);
                    } else {
                        ai_actions::probe_providers_now(st_cycle.clone(), cx);
                    }
                }),
        );

    let mut range_row = div().flex().items_center().gap(px(6.0));
    for (r, label_vi, label_en) in [
        (DigestRange::Today, "Hôm nay", "Today"),
        (DigestRange::Days7, "7 ngày", "7 days"),
        (DigestRange::Days30, "30 ngày", "30 days"),
    ] {
        let active = selected_range == r;
        let st = store.clone();
        range_row = range_row.child(
            div()
                .id(SharedString::from(format!("ai-range-{label_en}")))
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(Radius::SM))
                .cursor_pointer()
                .bg(if active { pal.ai_accent } else { pal.surface2 })
                .text_color(if active { pal.ai_ink } else { pal.text2 })
                .text_size(px(TypeScale::CAPTION))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .child(t(lang, label_vi, label_en))
                .on_click(move |_, _, cx| {
                    st.update(cx, |s, cx| {
                        s.ai.selected_range = r;
                        cx.notify();
                    });
                }),
        );
    }

    let st_run = store.clone();
    let run_btn = div()
        .id("ai-run-period-digest")
        .w_full()
        .py(px(Space::SM))
        .px(px(Space::MD))
        .rounded(px(Radius::MD))
        .bg(pal.ai_accent)
        .text_color(pal.ai_ink)
        .text_size(px(TypeScale::BODY))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .child(if busy_period {
            t(lang, "Đang tổng hợp…", "Summarizing…")
        } else {
            t(lang, "✦ Tổng hợp các hội thoại đã bật AI", "✦ Summarize opted-in chats")
        })
        .on_click(move |_, _, cx| {
            if !busy_period {
                ai_actions::summarize_period_now(st_run.clone(), selected_range, cx);
            }
        });

    // Apple Segmented Control: ✦ Tổng quan AI | 🎙 Ghi âm cuộc gọi
    let st_seg_ai = store.clone();
    let st_seg_rec = store.clone();
    let seg_bar = div()
        .p(px(3.0))
        .rounded(px(Radius::MD))
        .bg(pal.surface2)
        .border_1()
        .border_color(pal.border)
        .flex()
        .items_center()
        .gap(px(3.0))
        .child(
            div()
                .id("ai-seg-overview")
                .flex_1()
                .py(px(5.0))
                .rounded(px(Radius::SM))
                .bg(if !show_recordings_tab {
                    pal.surface
                } else {
                    gpui::transparent_black()
                })
                .text_color(if !show_recordings_tab { pal.ai_fg } else { pal.muted })
                .text_size(px(TypeScale::CAPTION))
                .font_weight(FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(t(lang, "✦ Tổng quan", "✦ Overview"))
                .on_click(move |_, _, cx| {
                    st_seg_ai.update(cx, |s, cx| {
                        s.ai.show_recordings_tab = false;
                        cx.notify();
                    });
                }),
        )
        .child(
            div()
                .id("ai-seg-recordings")
                .flex_1()
                .py(px(5.0))
                .rounded(px(Radius::SM))
                .bg(if show_recordings_tab {
                    pal.surface
                } else {
                    gpui::transparent_black()
                })
                .text_color(if show_recordings_tab {
                    pal.accent_fg
                } else {
                    pal.muted
                })
                .text_size(px(TypeScale::CAPTION))
                .font_weight(FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(if rec_count > 0 {
                    SharedString::from(format!(
                        "{} ({rec_count})",
                        t(lang, "🎙 Ghi âm", "🎙 Recordings")
                    ))
                } else {
                    SharedString::from(t(lang, "🎙 Ghi âm", "🎙 Recordings"))
                })
                .on_click(move |_, _, cx| {
                    st_seg_rec.update(cx, |s, cx| {
                        s.ai.show_recordings_tab = true;
                        cx.notify();
                    });
                }),
        );

    header = header.child(title_row).child(seg_bar);

    if show_recordings_tab {
        return render_recordings_manager(store, header, all_recordings, pal, lang, cx);
    }

    let auto_sync_tasks = api::ai_auto_sync_tasks();
    let st_auto_task = store.clone();
    let auto_task_bar = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .px(px(9.0))
        .py(px(6.0))
        .rounded(px(Radius::MD))
        .bg(if auto_sync_tasks {
            pal.ai_soft
        } else {
            pal.surface2
        })
        .border_1()
        .border_color(if auto_sync_tasks {
            pal.ai_border
        } else {
            pal.border
        })
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION2))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .child(t(
                            lang,
                            "Tự động gán việc từ chat vào Task Zalo",
                            "Auto-assign chat tasks to Zalo",
                        )),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(pal.muted)
                        .child(if auto_sync_tasks {
                            t(
                                lang,
                                "Đang bật · Gán Zalo To-Do / Nhắc hẹn sau tóm tắt",
                                "On · Syncs Zalo To-Do / Reminder on summarize",
                            )
                        } else {
                            t(
                                lang,
                                "Đang tắt · Bấm để tự động giao việc",
                                "Off · Click to auto-assign tasks",
                            )
                        }),
                ),
        )
        .child(
            div()
                .id("ai-auto-sync-tasks-toggle")
                .px(px(9.0))
                .py(px(3.5))
                .rounded_full()
                .bg(if auto_sync_tasks { pal.ai_accent } else { pal.surface })
                .border_1()
                .border_color(if auto_sync_tasks {
                    pal.ai_accent
                } else {
                    pal.border
                })
                .text_size(px(TypeScale::CAPTION2))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if auto_sync_tasks {
                    pal.ai_ink
                } else {
                    pal.text2
                })
                .cursor_pointer()
                .child(if auto_sync_tasks {
                    t(lang, "✓ Đang bật", "✓ On")
                } else {
                    t(lang, "Tắt", "Off")
                })
                .on_click(move |_, _, cx| {
                    let next = !api::ai_auto_sync_tasks();
                    api::ai_set_auto_sync_tasks(next);
                    st_auto_task.update(cx, |s, cx| {
                        let l = s.lang();
                        s.show_toast(
                            if next {
                                t(
                                    l,
                                    "Đã bật tự động giao việc từ chat vào Task Zalo",
                                    "Auto-sync chat tasks enabled",
                                )
                            } else {
                                t(
                                    l,
                                    "Đã tắt tự động giao việc từ chat",
                                    "Auto-sync chat tasks disabled",
                                )
                            },
                            false,
                            cx,
                        );
                        cx.notify();
                    });
                }),
        );

    header = header.child(range_row).child(run_btn).child(auto_task_bar);

    let mut body = div()
        .id("ai-digest-scroll")
        .w_full()
        .min_w_0()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .p(px(Space::MD))
        .flex()
        .flex_col()
        .gap(px(Space::MD));

    // Active thread summary + interactive Q&A card
    if let Some(tid) = active_tid {
        let consented = api::ai_is_thread_consented(&tid);
        let st_consent = store.clone();
        let tid_c = tid.clone();
        let st_sum = store.clone();
        let tid_s = tid.clone();
        let st_refresh = store.clone();
        let tid_r = tid.clone();
        let is_busy_this = busy_thread.as_deref() == Some(tid.as_str());

        let mut card = div()
            .p(px(Space::MD))
            .rounded(px(Radius::LG))
            .bg(pal.surface)
            .border_1()
            .border_color(pal.ai_border)
            .flex()
            .flex_col()
            .gap(px(Space::SM))
            .child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.ai_fg)
                    .child(t(lang, "Hội thoại đang mở", "Active Conversation")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("ai-toggle-active-consent")
                            .px(px(9.0))
                            .py(px(5.0))
                            .rounded(px(Radius::SM))
                            .bg(if consented { pal.ai_soft } else { pal.surface2 })
                            .border_1()
                            .border_color(if consented { pal.ai_border } else { pal.border })
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(if consented { pal.ai_fg } else { pal.text2 })
                            .cursor_pointer()
                            .child(if consented {
                                t(lang, "✓ Đã bật AI", "✓ AI Enabled")
                            } else {
                                t(lang, "Bật AI cho hội thoại này", "Enable AI for this chat")
                            })
                            .on_click(move |_, _, cx| {
                                ai_actions::toggle_thread_consent_now(
                                    st_consent.clone(),
                                    tid_c.clone(),
                                    !consented,
                                    cx,
                                );
                            }),
                    )
                    .when(consented, |el| {
                        el.child(
                            div()
                                .id("ai-summarize-active")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(Radius::SM))
                                .bg(pal.ai_accent)
                                .text_color(pal.ai_ink)
                                .text_size(px(TypeScale::CAPTION))
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .child(if is_busy_this {
                                    t(lang, "Đang tóm tắt…", "Summarizing…")
                                } else {
                                    t(lang, "✦ Tóm tắt", "✦ Summarize")
                                })
                                .on_click(move |_, _, cx| {
                                    if !is_busy_this {
                                        ai_actions::summarize_thread_now(
                                            st_sum.clone(),
                                            tid_s.clone(),
                                            selected_range,
                                            false,
                                            cx,
                                        );
                                    }
                                }),
                        )
                        .child(
                            div()
                                .id("ai-refresh-active")
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(px(Radius::SM))
                                .bg(pal.surface2)
                                .text_color(pal.text2)
                                .text_size(px(TypeScale::CAPTION))
                                .cursor_pointer()
                                .child(t(lang, "↻ Làm mới", "↻ Refresh"))
                                .on_click(move |_, _, cx| {
                                    if !is_busy_this {
                                        ai_actions::summarize_thread_now(
                                            st_refresh.clone(),
                                            tid_r.clone(),
                                            selected_range,
                                            true,
                                            cx,
                                        );
                                    }
                                }),
                        )
                    }),
            );

        if let Some(res) = active_digest {
            if !res.data.summary.trim().is_empty() {
                card = card.child(
                    div()
                        .p(px(Space::SM))
                        .rounded(px(Radius::MD))
                        .bg(pal.ai_soft)
                        .border_1()
                        .border_color(pal.ai_border)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(TypeScale::CAPTION2))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.ai_fg)
                                .child(t(lang, "Tóm tắt chính", "Executive Summary")),
                        )
                        .child(
                            div()
                                .text_size(px(TypeScale::BODY))
                                .text_color(pal.text)
                                .child(res.data.summary),
                        ),
                );
            }
            if !res.data.key_points.is_empty() {
                let mut kp_box = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION2))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.muted)
                            .child(t(lang, "Điểm nổi bật", "Key Points")),
                    );
                for pt in res.data.key_points {
                    kp_box = kp_box.child(
                        div()
                            .pl(px(4.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(pal.text2)
                            .child(format!("• {pt}")),
                    );
                }
                card = card.child(kp_box);
            }
            if !res.data.decisions.is_empty() {
                let mut dec_box = div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION2))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.accent_fg)
                            .child(t(lang, "Quyết định đã chốt", "Decisions")),
                    );
                for d in res.data.decisions {
                    dec_box = dec_box.child(
                        div()
                            .pl(px(4.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(pal.text2)
                            .child(format!("✓ {d}")),
                    );
                }
                card = card.child(dec_box);
            }
            if !res.data.open_questions.is_empty() {
                let mut oq_box = div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION2))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.amber)
                            .child(t(lang, "Câu hỏi chưa trả lời", "Open Questions")),
                    );
                for q in res.data.open_questions {
                    oq_box = oq_box.child(
                        div()
                            .pl(px(4.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(pal.text2)
                            .child(format!("? {q}")),
                    );
                }
                card = card.child(oq_box);
            }
            if !res.data.commitments.is_empty() {
                let st_all = store.clone();
                let tid_all = tid.clone();
                let all_items = res.data.commitments.clone();
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(TypeScale::CAPTION2))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.muted)
                                .child(t(lang, "Cam kết & Việc cần làm", "Commitments & Todos")),
                        )
                        .child(
                            div()
                                .id("ai-sync-all-tasks")
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(Radius::SM))
                                .bg(pal.ai_accent)
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.ai_ink)
                                .cursor_pointer()
                                .child(t(lang, "⚡ Giao tất cả lên Zalo", "⚡ Sync All to Zalo"))
                                .on_click(move |_, _, cx| {
                                    ai_actions::sync_commitments_to_zalo_tasks_now(
                                        st_all.clone(),
                                        tid_all.clone(),
                                        all_items.clone(),
                                        cx,
                                    );
                                }),
                        ),
                );
            }
            for (idx, c) in res.data.commitments.into_iter().enumerate() {
                let st_todo = store.clone();
                let tid_t = tid.clone();
                let due_suffix = c
                    .due
                    .as_deref()
                    .filter(|d| !d.trim().is_empty() && *d != "null")
                    .map(|d| format!(" ({d})"))
                    .unwrap_or_default();
                let content_str = format!("{}: {}{}", c.who, c.what, due_suffix);
                let who_c = c.who.clone();
                let what_c = c.what.clone();
                let due_c = c.due.clone();
                card = card.child(
                    div()
                        .p(px(Space::SM))
                        .rounded(px(Radius::SM))
                        .bg(pal.surface2)
                        .border_1()
                        .border_color(pal.border)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(pal.text)
                                .child(content_str),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .child(
                                    div()
                                        .id(SharedString::from(format!("ai-todo-{idx}")))
                                        .px(px(Space::SM))
                                        .py(px(3.0))
                                        .rounded(px(Radius::SM))
                                        .bg(pal.accent_soft)
                                        .text_size(px(TypeScale::CAPTION2))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.accent_fg)
                                        .cursor_pointer()
                                        .child(t(lang, "→ Giao việc Zalo", "→ Assign Zalo Task"))
                                        .on_click(move |_, _, cx| {
                                            ai_actions::promote_commitment_now(
                                                st_todo.clone(),
                                                tid_t.clone(),
                                                who_c.clone(),
                                                what_c.clone(),
                                                due_c.clone(),
                                                cx,
                                            );
                                        }),
                                ),
                        ),
                );
            }
            card = card.child(
                div()
                    .text_size(px(TypeScale::CAPTION2))
                    .text_color(pal.faint)
                    .child(format!(
                        "✦ AI · {} · {} tin nhắn{}",
                        res.provider,
                        res.msg_count,
                        if res.from_cache { " (cache)" } else { "" }
                    )),
            );
        }

        // Interactive Q&A section over the digest & thread
        if consented {
            let mut qa_box = div()
                .pt(px(Space::SM))
                .border_t_1()
                .border_color(pal.line_soft)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.ai_fg)
                        .child(t(lang, "💬 Hỏi đáp từ bản tóm tắt", "💬 Ask AI about this summary")),
                );

            // Quick suggested question chips
            let mut chips = div().flex().flex_wrap().gap(px(4.0));
            for (idx, (label, prompt)) in [
                ("Việc cần làm?", "Liệt kê các đầu việc, người phụ trách và thời hạn trong hội thoại này."),
                ("Ai cần trả lời?", "Có câu hỏi hay yêu cầu nào đang chờ phản hồi không?"),
                ("Quyết định / Link?", "Tổng hợp các quyết định đã chốt, link tài liệu hoặc thông báo quan trọng."),
                ("Kế hoạch tiếp theo", "Đề xuất 3 bước hành động ưu tiên tiếp theo từ nội dung này."),
            ]
            .into_iter()
            .enumerate()
            {
                let st_q = store.clone();
                let tid_q = tid.clone();
                let p_str = prompt.to_string();
                chips = chips.child(
                    div()
                        .id(SharedString::from(format!("ai-qa-chip-{idx}")))
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded(px(Radius::SM))
                        .bg(pal.surface2)
                        .border_1()
                        .border_color(pal.border)
                        .text_size(px(TypeScale::CAPTION2))
                        .text_color(pal.text2)
                        .cursor_pointer()
                        .child(label)
                        .on_click(move |_, _, cx| {
                            if !busy_qa {
                                ai_actions::ask_thread_now(
                                    st_q.clone(),
                                    tid_q.clone(),
                                    selected_range,
                                    p_str.clone(),
                                    cx,
                                );
                            }
                        }),
                );
            }
            qa_box = qa_box.child(chips);

            // Custom question input + Ask button
            let st_ask = store.clone();
            let tid_ask = tid.clone();
            let qa_in_click = qa_input.clone();
            qa_box = qa_box.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(qa_input).appearance(true)),
                    )
                    .child(
                        div()
                            .id("ai-qa-send-btn")
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(Radius::SM))
                            .bg(pal.ai_accent)
                            .text_color(pal.ai_ink)
                            .text_size(px(TypeScale::CAPTION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .child(if busy_qa {
                                t(lang, "Đang hỏi…", "Asking…")
                            } else {
                                t(lang, "Hỏi AI", "Ask")
                            })
                            .on_click(move |_, win, cx| {
                                if busy_qa {
                                    return;
                                }
                                let q_text = qa_in_click.read(cx).value().to_string();
                                if !q_text.trim().is_empty() {
                                    qa_in_click.update(cx, |st, cx| {
                                        st.set_value("", win, cx);
                                    });
                                    ai_actions::ask_thread_now(
                                        st_ask.clone(),
                                        tid_ask.clone(),
                                        selected_range,
                                        q_text,
                                        cx,
                                    );
                                }
                            }),
                    ),
            );

            // Q&A history bubbles (newest at bottom)
            for (q, a) in qa_items {
                qa_box = qa_box.child(
                    div()
                        .p(px(Space::SM))
                        .rounded(px(Radius::MD))
                        .bg(pal.surface2)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(TypeScale::CAPTION))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.ai_fg)
                                .child(format!("Hỏi: {q}")),
                        )
                        .child(
                            div()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(pal.text)
                                .child(a),
                        ),
                );
            }

            let _ = window;
            card = card.child(qa_box);
        }

        body = body.child(card);
    }

    if let Some(err) = last_error {
        body = body.child(
            div()
                .p(px(Space::SM))
                .rounded(px(Radius::MD))
                .bg(pal.surface2)
                .border_1()
                .border_color(pal.danger)
                .text_size(px(TypeScale::CAPTION))
                .text_color(pal.danger)
                .child(err),
        );
    }

    if let Some(period) = period_digest {
        body = body.child(
            div()
                .text_size(px(TypeScale::CAPTION))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.muted)
                .child(period.overview),
        );
        for (idx, h) in period.highlights.into_iter().enumerate() {
            let st_open = store.clone();
            let tid_open = h.thread_id.clone();
            body = body.child(
                div()
                    .id(SharedString::from(format!("ai-hl-{idx}")))
                    .p(px(Space::MD))
                    .rounded(px(Radius::MD))
                    .bg(pal.surface)
                    .border_1()
                    .border_color(if h.needs_reply {
                        pal.ai_border
                    } else {
                        pal.border
                    })
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap(px(Space::XS))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(TypeScale::BODY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.text)
                                    .child(h.thread_name),
                            )
                            .when(h.needs_reply, |el| {
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(Radius::SM))
                                        .bg(pal.ai_soft)
                                        .text_size(px(TypeScale::CAPTION2))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.ai_fg)
                                        .child(t(lang, "Cần hồi đáp", "Needs reply")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(pal.text2)
                            .child(h.summary),
                    )
                    .on_click(move |_, _, cx| {
                        st_open.update(cx, |s, cx| {
                            s.rail_tab = 0;
                            s.active = Some(tid_open.clone());
                            cx.notify();
                        });
                    }),
            );
        }
    } else {
        body = body.child(
            div()
                .p(px(Space::LG))
                .rounded(px(Radius::LG))
                .bg(pal.surface2)
                .flex()
                .flex_col()
                .gap(px(Space::XS))
                .child(
                    div()
                        .text_size(px(TypeScale::BODY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .child(t(lang, "Chưa có bản tổng hợp nào", "No digests yet")),
                )
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(pal.muted)
                        .child(t(
                            lang,
                            "Bật AI cho các hội thoại quan trọng (không bao gồm hội thoại ẩn/PIN), rồi bấm Tổng hợp để xem nhanh việc cần hồi đáp và cam kết.",
                            "Opt in important conversations (hidden/PIN chats are always excluded), then run Summarize to view priority replies and commitments.",
                        )),
                ),
        );
    }

    div()
        .flex()
        .flex_col()
        .size_full()
        .bg(pal.bg2)
        .child(header)
        .child(body)
        .into_any_element()
}

fn render_recordings_manager(
    store: &Entity<AppStore>,
    mut header: gpui::Div,
    recordings: Vec<zalo_app::RecordingEntry>,
    pal: Palette,
    lang: Lang,
    _cx: &mut App,
) -> AnyElement {
    let total_bytes: u64 = recordings.iter().map(|r| r.size_bytes).sum();
    let total_mb = (total_bytes as f64) / (1024.0 * 1024.0);
    let playing_path = zalo_app::playing_call_recording_path();
    let auto_rec_on = crate::api::auto_record_calls();
    let st_ref = store.clone();
    let st_auto = store.clone();

    header = header
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(Radius::MD))
                .bg(if auto_rec_on {
                    crate::ui::theme::hexa(0xef4444, if pal.is_dark { 0.14 } else { 0.08 })
                } else {
                    pal.surface2
                })
                .border_1()
                .border_color(if auto_rec_on {
                    crate::ui::theme::hexa(0xef4444, 0.35)
                } else {
                    pal.border
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(TypeScale::CAPTION))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text)
                                .child(t(lang, "Tự động ghi âm cuộc gọi", "Auto-record calls")),
                        )
                        .child(
                            div()
                                .text_size(px(TypeScale::CAPTION2))
                                .text_color(pal.muted)
                                .child(if auto_rec_on {
                                    t(
                                        lang,
                                        "Đang bật · Tự ghi ngay khi kết nối",
                                        "On · Starts when call connects",
                                    )
                                } else {
                                    t(
                                        lang,
                                        "Đang tắt · Bấm để bật ghi liên tục",
                                        "Off · Click to auto-record calls",
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .id("rec-auto-record-toggle")
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded_full()
                        .bg(if auto_rec_on {
                            crate::ui::theme::hex(0xdc2626)
                        } else {
                            pal.surface
                        })
                        .border_1()
                        .border_color(if auto_rec_on {
                            crate::ui::theme::hex(0xef4444)
                        } else {
                            pal.border
                        })
                        .text_size(px(TypeScale::CAPTION2))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if auto_rec_on {
                            crate::ui::theme::hex(0xffffff)
                        } else {
                            pal.text2
                        })
                        .cursor_pointer()
                        .child(if auto_rec_on {
                            t(lang, "● Đang bật", "● On")
                        } else {
                            t(lang, "Tắt", "Off")
                        })
                        .on_click(move |_, _, cx| {
                            let next = !crate::api::auto_record_calls();
                            crate::api::set_auto_record_calls(next);
                            st_auto.update(cx, |s, cx| {
                                let l = s.lang();
                                s.show_toast(
                                    if next {
                                        t(
                                            l,
                                            "Đã bật tự động ghi âm cuộc gọi",
                                            "Auto-record calls enabled",
                                        )
                                    } else {
                                        t(
                                            l,
                                            "Đã tắt tự động ghi âm cuộc gọi",
                                            "Auto-record calls disabled",
                                        )
                                    },
                                    false,
                                    cx,
                                );
                                cx.notify();
                            });
                        }),
                ),
        )
        .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(pal.muted)
                    .child(format!("{} file · {:.1} MB", recordings.len(), total_mb)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("rec-open-folder")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(Radius::SM))
                            .bg(pal.surface2)
                            .border_1()
                            .border_color(pal.border)
                            .text_size(px(TypeScale::CAPTION2))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text2)
                            .cursor_pointer()
                            .child(t(lang, "📁 Thư mục", "📁 Folder"))
                            .on_click(move |_, _, _| {
                                zalo_app::reveal_call_recording(&zalo_app::call_recordings_dir());
                            }),
                    )
                    .child(
                        div()
                            .id("rec-refresh-btn")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(Radius::SM))
                            .bg(pal.surface2)
                            .text_size(px(TypeScale::CAPTION2))
                            .text_color(pal.text2)
                            .cursor_pointer()
                            .child("↻")
                            .on_click(move |_, _, cx| {
                                st_ref.update(cx, |_, cx| cx.notify());
                            }),
                    ),
            ),
    );

    let mut body = div()
        .id("rec-manager-scroll")
        .w_full()
        .min_w_0()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .p(px(Space::MD))
        .flex()
        .flex_col()
        .gap(px(Space::SM));

    if recordings.is_empty() {
        body = body.child(
            div()
                .p(px(Space::LG))
                .rounded(px(Radius::LG))
                .bg(pal.surface2)
                .flex()
                .flex_col()
                .gap(px(Space::XS))
                .child(
                    div()
                        .text_size(px(TypeScale::BODY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .child(t(lang, "Chưa có file ghi âm nào", "No call recordings yet")),
                )
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(pal.muted)
                        .child(t(
                            lang,
                            "Bấm nút Ghi âm (●) trong cửa sổ cuộc gọi để lưu vào Documents/ZagiCall Recordings.",
                            "Click the Record button during any call to save WAV files in Documents/ZagiCall Recordings.",
                        )),
                ),
        );
    } else {
        for (idx, rec) in recordings.into_iter().enumerate() {
            let is_playing = playing_path.as_deref() == Some(rec.path.as_path());
            let path_play = rec.path.clone();
            let path_rev = rec.path.clone();
            let path_del = rec.path.clone();
            let st_play = store.clone();
            let st_del = store.clone();
            let kb = (rec.size_bytes as f64) / 1024.0;
            let size_label = if kb >= 1024.0 {
                format!("{:.1} MB", kb / 1024.0)
            } else {
                format!("{:.0} KB", kb)
            };
            let meta_line = if rec.date_str.is_empty() {
                format!("{} · {size_label}", rec.duration_label())
            } else {
                format!(
                    "{} {} · {} · {size_label}",
                    rec.date_str,
                    rec.time_str,
                    rec.duration_label()
                )
            };

            body = body.child(
                div()
                    .id(SharedString::from(format!("rec-item-{idx}")))
                    .p(px(10.0))
                    .rounded(px(Radius::MD))
                    .bg(pal.surface)
                    .border_1()
                    .border_color(if is_playing {
                        pal.accent
                    } else {
                        pal.border
                    })
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(TypeScale::BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.text)
                            .truncate()
                            .child(rec.zalo_name),
                    )
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION2))
                            .text_color(pal.faint)
                            .child(meta_line),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id(SharedString::from(format!("rec-play-{idx}")))
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(Radius::SM))
                                    .bg(if is_playing {
                                        pal.danger
                                    } else {
                                        pal.accent
                                    })
                                    .text_color(pal.accent_ink)
                                    .text_size(px(TypeScale::CAPTION2))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .child(if is_playing {
                                        t(lang, "⏹ Dừng", "⏹ Stop")
                                    } else {
                                        t(lang, "▶ Nghe lại", "▶ Play")
                                    })
                                    .on_click(move |_, _, cx| {
                                        if is_playing {
                                            zalo_app::stop_call_recording_playback();
                                        } else if let Err(e) =
                                            zalo_app::play_call_recording(&path_play)
                                        {
                                            st_play.update(cx, |s, cx| s.show_toast(e, true, cx));
                                            return;
                                        }
                                        st_play.update(cx, |_, cx| cx.notify());
                                    }),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("rec-reveal-{idx}")))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(Radius::SM))
                                    .bg(pal.surface2)
                                    .text_color(pal.text2)
                                    .text_size(px(TypeScale::CAPTION2))
                                    .cursor_pointer()
                                    .child(t(lang, "⬇ Tải / Mở", "⬇ Reveal"))
                                    .on_click(move |_, _, _| {
                                        zalo_app::reveal_call_recording(&path_rev);
                                    }),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("rec-del-{idx}")))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(Radius::SM))
                                    .bg(pal.surface2)
                                    .text_color(pal.danger)
                                    .text_size(px(TypeScale::CAPTION2))
                                    .cursor_pointer()
                                    .child(t(lang, "Xoá", "Delete"))
                                    .on_click(move |_, _, cx| {
                                        match zalo_app::delete_call_recording(&path_del) {
                                            Ok(()) => st_del.update(cx, |s, cx| {
                                                s.show_toast("Đã xoá file ghi âm", false, cx);
                                                cx.notify();
                                            }),
                                            Err(e) => st_del.update(cx, |s, cx| {
                                                s.show_toast(e, true, cx);
                                                cx.notify();
                                            }),
                                        }
                                    }),
                            ),
                    ),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .size_full()
        .bg(pal.bg2)
        .child(header)
        .child(body)
        .into_any_element()
}
