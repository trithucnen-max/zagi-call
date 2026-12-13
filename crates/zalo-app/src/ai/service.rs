//! High-level AI orchestration service: thread digest (map-reduce), period digest, and person profile.

use crate::ai::chunk::build_chunks;
use crate::ai::prompts::{
    thread_digest_schema_json, AskAnswer, PeriodDigest, PeriodThreadHighlight, PersonProfile,
    ThreadDigest, ASK_THREAD_SYSTEM, PERSON_PROFILE_SYSTEM, THREAD_DIGEST_SYSTEM,
    THREAD_REDUCE_SYSTEM,
};
use crate::ai::provider::{AiError, AiRequest};
use crate::ai::redact::RedactionMap;
use crate::ai::router::ProviderRouter;
use crate::ai::store;
use crate::db::Db;
use tokio::sync::watch;

const CHUNK_TOKEN_BUDGET: usize = 6000;
const MAX_MESSAGES_PER_DIGEST: usize = 400;

#[derive(Clone, Debug)]
pub struct DigestResult<T> {
    pub data: T,
    pub provider: String,
    pub model: String,
    pub msg_count: usize,
    pub from_cache: bool,
}

/// Summarizes a single opted-in thread over `[from_ts, to_ts]` with PII redaction,
/// map-reduce chunking, and per-account SQLCipher caching.
pub async fn summarize_thread(
    db: &Db,
    router: &ProviderRouter,
    thread_id: &str,
    from_ts: i64,
    to_ts: i64,
    force_refresh: bool,
    cancel: watch::Receiver<bool>,
) -> Result<DigestResult<ThreadDigest>, AiError> {
    let msgs = store::query_thread_messages(db, thread_id, from_ts, to_ts, MAX_MESSAGES_PER_DIGEST)
        .map_err(AiError::NotAvailable)?;
    if msgs.is_empty() {
        return Ok(DigestResult {
            data: ThreadDigest {
                summary: "Không có tin nhắn nào trong khoảng thời gian đã chọn.".into(),
                coverage_note: "0 tin nhắn cục bộ".into(),
                urgency: "low".into(),
                ..Default::default()
            },
            provider: "local".into(),
            model: String::new(),
            msg_count: 0,
            from_cache: true,
        });
    }

    let max_ts = msgs.iter().map(|m| m.ts).max().unwrap_or(0);
    let min_ts = msgs.iter().map(|m| m.ts).min().unwrap_or(0);
    if !force_refresh {
        if let Ok(Some(cached)) =
            store::find_cached_digest(db, "thread", thread_id, from_ts, to_ts, max_ts)
        {
            if let Ok(parsed) = serde_json::from_str::<ThreadDigest>(&cached.payload) {
                let s = parsed.summary.trim();
                let looks_like_raw_json = s.starts_with('{') || s.contains("\"commitments\":");
                if !looks_like_raw_json && (!s.is_empty() || !parsed.key_points.is_empty()) {
                    return Ok(DigestResult {
                        data: parsed,
                        provider: cached.provider,
                        model: cached.model,
                        msg_count: cached.msg_count as usize,
                        from_cache: true,
                    });
                }
            }
        }
    }

    let mut redactor = RedactionMap::default();
    let chunks = build_chunks(&msgs, CHUNK_TOKEN_BUDGET, &mut redactor);
    let thread_name = msgs
        .first()
        .map(|m| m.thread_name.clone())
        .unwrap_or_else(|| thread_id.to_string());

    let (digest, provider, model) = if chunks.len() == 1 {
        let mut req = AiRequest::new(
            THREAD_DIGEST_SYSTEM,
            format!("Hội thoại: {thread_name}\n\n{}", chunks[0]),
        );
        req.json_schema = Some(thread_digest_schema_json().to_string());
        req.timeout_secs = router.config.timeout_secs;
        let resp = router.complete(&req, false, cancel).await?;
        let d: ThreadDigest = serde_json::from_value(resp.json)
            .map_err(|e| AiError::InvalidJson(format!("ThreadDigest decode: {e}")))?;
        (d, resp.provider, resp.model)
    } else {
        // Map phase: summarize each chunk sequentially to respect local CLI concurrency
        let mut partials: Vec<String> = Vec::with_capacity(chunks.len());
        let mut last_model = String::new();
        for (idx, chunk) in chunks.iter().enumerate() {
            let mut req = AiRequest::new(
                THREAD_DIGEST_SYSTEM,
                format!(
                    "Hội thoại: {thread_name} (Phần {}/{})\n\n{}",
                    idx + 1,
                    chunks.len(),
                    chunk
                ),
            );
            req.json_schema = Some(thread_digest_schema_json().to_string());
            req.timeout_secs = router.config.timeout_secs;
            let resp = router.complete(&req, false, cancel.clone()).await?;
            last_model = resp.model;
            partials.push(resp.json.to_string());
        }
        // Reduce phase
        let mut reduce_req = AiRequest::new(
            THREAD_REDUCE_SYSTEM,
            format!("Các phần tóm tắt của hội thoại {thread_name}:\n\n{}", partials.join("\n\n")),
        );
        reduce_req.json_schema = Some(thread_digest_schema_json().to_string());
        reduce_req.timeout_secs = router.config.timeout_secs;
        let resp = router.complete(&reduce_req, false, cancel).await?;
        let d: ThreadDigest = serde_json::from_value(resp.json)
            .map_err(|e| AiError::InvalidJson(format!("ThreadDigest reduce decode: {e}")))?;
        (
            d,
            resp.provider,
            if resp.model.is_empty() { last_model } else { resp.model },
        )
    };

    let mut final_digest = digest;
    if final_digest.summary.trim().is_empty() && final_digest.key_points.is_empty() {
        return Err(AiError::InvalidJson(
            "AI trả về bản tóm tắt rỗng — vui lòng thử lại".into(),
        ));
    }
    if final_digest.coverage_note.is_empty() {
        final_digest.coverage_note = format!("Dựa trên {} tin nhắn cục bộ (ts {}..{})", msgs.len(), min_ts, max_ts);
    }

    if let Ok(payload_str) = serde_json::to_string(&final_digest) {
        let _ = store::save_digest(
            db,
            "thread",
            thread_id,
            from_ts,
            to_ts,
            max_ts,
            provider.as_str(),
            &model,
            msgs.len() as i64,
            &payload_str,
        );
    }

    Ok(DigestResult {
        data: final_digest,
        provider: provider.as_str().to_string(),
        model,
        msg_count: msgs.len(),
        from_cache: false,
    })
}

/// Summarizes all opted-in threads in `[from_ts, to_ts]` and prioritizes conversations needing a reply.
pub async fn summarize_period(
    db: &Db,
    router: &ProviderRouter,
    from_ts: i64,
    to_ts: i64,
    max_threads: usize,
    cancel: watch::Receiver<bool>,
) -> Result<PeriodDigest, AiError> {
    let threads = store::query_consented_threads_in_period(db, from_ts, to_ts, max_threads)
        .map_err(AiError::NotAvailable)?;
    let mut highlights = Vec::new();
    let mut priority_replies = Vec::new();

    for t in threads {
        if *cancel.borrow() {
            return Err(AiError::Cancelled);
        }
        if let Ok(res) =
            summarize_thread(db, router, &t.thread_id, from_ts, to_ts, false, cancel.clone()).await
        {
            if res.data.needs_reply {
                priority_replies.push(format!("{}: {}", t.thread_name, res.data.summary));
            }
            highlights.push(PeriodThreadHighlight {
                thread_id: t.thread_id,
                thread_name: t.thread_name,
                summary: res.data.summary,
                needs_reply: res.data.needs_reply,
                urgency: res.data.urgency,
                commitments: res.data.commitments,
            });
        }
    }

    // Sort high urgency & needs_reply first
    highlights.sort_by_key(|h| {
        let urg = match h.urgency.as_str() {
            "high" => 0,
            "medium" => 1,
            _ => 2,
        };
        (if h.needs_reply { 0 } else { 1 }, urg)
    });

    let overview = format!(
        "Đã tổng hợp {} hội thoại ({} hội thoại cần hồi đáp).",
        highlights.len(),
        priority_replies.len()
    );

    Ok(PeriodDigest {
        overview,
        highlights,
        priority_replies,
    })
}

/// Builds or refreshes a relationship profile for `person_uid` across 1:1 and consented shared groups.
pub async fn summarize_person(
    db: &Db,
    router: &ProviderRouter,
    person_uid: &str,
    from_ts: i64,
    to_ts: i64,
    cancel: watch::Receiver<bool>,
) -> Result<DigestResult<PersonProfile>, AiError> {
    let msgs = store::query_person_messages(db, person_uid, from_ts, to_ts, MAX_MESSAGES_PER_DIGEST)
        .map_err(AiError::NotAvailable)?;
    if msgs.is_empty() {
        return Ok(DigestResult {
            data: PersonProfile {
                relationship_summary: "Chưa có tin nhắn nào (trong các hội thoại đã bật AI) với người này.".into(),
                ..Default::default()
            },
            provider: "local".into(),
            model: String::new(),
            msg_count: 0,
            from_cache: true,
        });
    }

    let mut redactor = RedactionMap::default();
    let chunks = build_chunks(&msgs, CHUNK_TOKEN_BUDGET, &mut redactor);
    let joined = chunks.into_iter().next().unwrap_or_default();
    let mut req = AiRequest::new(
        PERSON_PROFILE_SYSTEM,
        format!("Người liên hệ UID={person_uid}\n\n{joined}"),
    );
    req.timeout_secs = router.config.timeout_secs;

    let resp = router.complete(&req, false, cancel).await?;
    let profile: PersonProfile = serde_json::from_value(resp.json)
        .map_err(|e| AiError::InvalidJson(format!("PersonProfile decode: {e}")))?;

    if let Ok(json_str) = serde_json::to_string(&profile) {
        let _ = store::save_person_profile(db, person_uid, &json_str);
    }

    Ok(DigestResult {
        data: profile,
        provider: resp.provider.as_str().to_string(),
        model: resp.model,
        msg_count: msgs.len(),
        from_cache: false,
    })
}

/// Interactive Q&A over a thread's digest and recent redacted messages.
pub async fn ask_thread(
    db: &Db,
    router: &ProviderRouter,
    thread_id: &str,
    existing_digest: Option<&ThreadDigest>,
    from_ts: i64,
    to_ts: i64,
    question: &str,
    cancel: watch::Receiver<bool>,
) -> Result<DigestResult<AskAnswer>, AiError> {
    let q = question.trim();
    if q.is_empty() {
        return Err(AiError::NotAvailable("Câu hỏi đang trống".into()));
    }
    let msgs = store::query_thread_messages(db, thread_id, from_ts, to_ts, 120)
        .map_err(AiError::NotAvailable)?;
    let mut redactor = RedactionMap::default();
    let chunks = build_chunks(&msgs, CHUNK_TOKEN_BUDGET, &mut redactor);
    let recent_context = chunks.into_iter().last().unwrap_or_default();

    let digest_block = if let Some(d) = existing_digest {
        format!(
            "Bản tóm tắt hiện có:\n{}\nĐiểm chính: {}\nQuyết định: {}\n\n",
            d.summary,
            d.key_points.join("; "),
            d.decisions.join("; ")
        )
    } else {
        String::new()
    };

    let mut req = AiRequest::new(
        ASK_THREAD_SYSTEM,
        format!(
            "{digest_block}Tin nhắn gần đây:\n{recent_context}\n\nCâu hỏi của người dùng: {q}"
        ),
    );
    req.timeout_secs = router.config.timeout_secs;

    let resp = router.complete(&req, false, cancel).await?;
    let mut ans: AskAnswer = serde_json::from_value(resp.json.clone()).unwrap_or_default();
    if ans.answer.trim().is_empty() {
        if let Some(s) = resp.json.get("summary").and_then(|v| v.as_str()) {
            ans.answer = s.to_string();
        } else {
            ans.answer = resp.raw_text.trim().to_string();
        }
    }

    Ok(DigestResult {
        data: ans,
        provider: resp.provider.as_str().to_string(),
        model: resp.model,
        msg_count: msgs.len(),
        from_cache: false,
    })
}
