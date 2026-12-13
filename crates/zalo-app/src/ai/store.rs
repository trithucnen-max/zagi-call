//! Per-account SQLCipher storage and privacy-enforced queries for AI features.

use crate::ai::chunk::AiMessageRow;
use crate::db::Db;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredDigest {
    pub id: i64,
    pub scope: String,
    pub scope_key: String,
    pub from_ts: i64,
    pub to_ts: i64,
    pub max_msg_ts: i64,
    pub provider: String,
    pub model: String,
    pub msg_count: i64,
    pub payload: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StoredPersonNote {
    pub uid: String,
    pub profile: String,
    pub user_note: String,
    pub updated_at: i64,
}

#[derive(Clone, Debug)]
pub struct PeriodThreadSummaryRow {
    pub thread_id: String,
    pub thread_name: String,
    pub msg_count: i64,
    pub max_ts: i64,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Checks if AI consent is explicitly enabled for `thread_id`.
/// Always returns `false` for hidden or PIN-protected conversations.
pub fn is_thread_consented(db: &Db, thread_id: &str) -> Result<bool, String> {
    db.with_bg_read(|conn| {
        let is_restricted: bool = conn
            .query_row(
                "SELECT (hidden != 0 OR length(trim(pin_hash)) > 0) FROM conversations WHERE id = ?1",
                params![thread_id],
                |r| r.get::<_, i64>(0),
            )
            .map(|v| v != 0)
            .unwrap_or(false);
        if is_restricted {
            return false;
        }
        conn.query_row(
            "SELECT enabled FROM ai_consent WHERE thread_id = ?1",
            params![thread_id],
            |r| r.get::<_, i64>(0),
        )
        .map(|v| v != 0)
        .unwrap_or(false)
    })
}

/// Sets explicit opt-in consent for `thread_id`. Refuses hidden or PIN-protected threads.
pub fn set_thread_consent(db: &Db, thread_id: &str, enabled: bool) -> Result<(), String> {
    if enabled {
        let restricted = db.with_bg_read(|conn| {
            conn.query_row(
                "SELECT (hidden != 0 OR length(trim(pin_hash)) > 0) FROM conversations WHERE id = ?1",
                params![thread_id],
                |r| r.get::<_, i64>(0),
            )
            .map(|v| v != 0)
            .unwrap_or(false)
        })?;
        if restricted {
            return Err("Không thể bật AI cho hội thoại ẩn hoặc có mã PIN".into());
        }
    }
    let ts = now_ms();
    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO ai_consent (thread_id, enabled, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(thread_id) DO UPDATE SET enabled = excluded.enabled, updated_at = excluded.updated_at",
            params![thread_id, if enabled { 1i64 } else { 0i64 }, ts],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })?
}

/// Lists all consented, non-hidden, non-PIN threads that have messages in `[from_ts, to_ts]`.
pub fn query_consented_threads_in_period(
    db: &Db,
    from_ts: i64,
    to_ts: i64,
    limit: usize,
) -> Result<Vec<PeriodThreadSummaryRow>, String> {
    db.with_bg_read(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT m.thread_id, COALESCE(c.name, m.thread_id), COUNT(*), MAX(m.ts)
                 FROM messages m
                 INNER JOIN ai_consent ac ON ac.thread_id = m.thread_id AND ac.enabled = 1
                 LEFT JOIN conversations c ON c.id = m.thread_id
                 WHERE m.ts >= ?1 AND m.ts <= ?2
                   AND m.hidden = 0 AND m.trashed = 0
                   AND COALESCE(c.hidden, 0) = 0
                   AND length(trim(COALESCE(c.pin_hash, ''))) = 0
                 GROUP BY m.thread_id
                 ORDER BY MAX(m.ts) DESC
                 LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![from_ts, to_ts, limit as i64], |r| {
                Ok(PeriodThreadSummaryRow {
                    thread_id: r.get(0)?,
                    thread_name: r.get(1)?,
                    msg_count: r.get(2)?,
                    max_ts: r.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    })?
}

/// Queries visible messages of a single opted-in thread in `[from_ts, to_ts]`.
pub fn query_thread_messages(
    db: &Db,
    thread_id: &str,
    from_ts: i64,
    to_ts: i64,
    limit: usize,
) -> Result<Vec<AiMessageRow>, String> {
    if !is_thread_consented(db, thread_id)? {
        return Err("Hội thoại chưa được bật đồng ý tổng hợp AI hoặc đang ẩn/khóa PIN".into());
    }
    db.with_bg_read(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT COALESCE(m.msg_id, CAST(m.id AS TEXT)),
                        m.thread_id,
                        COALESCE(c.name, m.thread_id),
                        COALESCE(m.sender_uid, ''),
                        COALESCE(un.name, m.sender, ''),
                        m.direction,
                        m.text,
                        m.ts
                 FROM messages m
                 LEFT JOIN conversations c ON c.id = m.thread_id
                 LEFT JOIN user_names un ON un.uid = m.sender_uid
                 WHERE m.thread_id = ?1
                   AND m.ts >= ?2 AND m.ts <= ?3
                   AND m.hidden = 0 AND m.trashed = 0
                   AND COALESCE(c.hidden, 0) = 0
                   AND length(trim(COALESCE(c.pin_hash, ''))) = 0
                 ORDER BY m.ts DESC
                 LIMIT ?4",
            )
            .map_err(|e| e.to_string())?;
        let mut out: Vec<AiMessageRow> = stmt
            .query_map(params![thread_id, from_ts, to_ts, limit as i64], |r| {
                Ok(AiMessageRow {
                    msg_id: r.get(0)?,
                    thread_id: r.get(1)?,
                    thread_name: r.get(2)?,
                    sender_uid: r.get(3)?,
                    sender_name: r.get(4)?,
                    direction: r.get(5)?,
                    text: r.get(6)?,
                    ts: r.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        out.reverse();
        Ok(out)
    })?
}

/// Queries messages involving `person_uid` across their 1:1 thread and all consented shared groups.
pub fn query_person_messages(
    db: &Db,
    person_uid: &str,
    from_ts: i64,
    to_ts: i64,
    limit: usize,
) -> Result<Vec<AiMessageRow>, String> {
    db.with_bg_read(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT COALESCE(m.msg_id, CAST(m.id AS TEXT)),
                        m.thread_id,
                        COALESCE(c.name, m.thread_id),
                        COALESCE(m.sender_uid, ''),
                        COALESCE(un.name, m.sender, ''),
                        m.direction,
                        m.text,
                        m.ts
                 FROM messages m
                 INNER JOIN ai_consent ac ON ac.thread_id = m.thread_id AND ac.enabled = 1
                 LEFT JOIN conversations c ON c.id = m.thread_id
                 LEFT JOIN user_names un ON un.uid = m.sender_uid
                 WHERE (m.thread_id = ?1 OR m.sender_uid = ?1)
                   AND m.ts >= ?2 AND m.ts <= ?3
                   AND m.hidden = 0 AND m.trashed = 0
                   AND COALESCE(c.hidden, 0) = 0
                   AND length(trim(COALESCE(c.pin_hash, ''))) = 0
                 ORDER BY m.ts DESC
                 LIMIT ?4",
            )
            .map_err(|e| e.to_string())?;
        let mut out: Vec<AiMessageRow> = stmt
            .query_map(params![person_uid, from_ts, to_ts, limit as i64], |r| {
                Ok(AiMessageRow {
                    msg_id: r.get(0)?,
                    thread_id: r.get(1)?,
                    thread_name: r.get(2)?,
                    sender_uid: r.get(3)?,
                    sender_name: r.get(4)?,
                    direction: r.get(5)?,
                    text: r.get(6)?,
                    ts: r.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        out.reverse();
        Ok(out)
    })?
}

/// Finds a cached digest if `(scope, scope_key, from_ts, to_ts)` matches and no newer message arrived.
pub fn find_cached_digest(
    db: &Db,
    scope: &str,
    scope_key: &str,
    from_ts: i64,
    to_ts: i64,
    current_max_msg_ts: i64,
) -> Result<Option<StoredDigest>, String> {
    db.with_bg_read(|conn| {
        conn.query_row(
            "SELECT id, scope, scope_key, from_ts, to_ts, max_msg_ts, provider, model, msg_count, payload, created_at
             FROM ai_digests
             WHERE scope = ?1 AND scope_key = ?2 AND from_ts = ?3 AND to_ts = ?4 AND max_msg_ts >= ?5
             ORDER BY created_at DESC LIMIT 1",
            params![scope, scope_key, from_ts, to_ts, current_max_msg_ts],
            |r| {
                Ok(StoredDigest {
                    id: r.get(0)?,
                    scope: r.get(1)?,
                    scope_key: r.get(2)?,
                    from_ts: r.get(3)?,
                    to_ts: r.get(4)?,
                    max_msg_ts: r.get(5)?,
                    provider: r.get(6)?,
                    model: r.get(7)?,
                    msg_count: r.get(8)?,
                    payload: r.get(9)?,
                    created_at: r.get(10)?,
                })
            },
        )
        .ok()
    })
}

/// Saves a validated AI digest JSON into per-account SQLCipher DB.
#[allow(clippy::too_many_arguments)]
pub fn save_digest(
    db: &Db,
    scope: &str,
    scope_key: &str,
    from_ts: i64,
    to_ts: i64,
    max_msg_ts: i64,
    provider: &str,
    model: &str,
    msg_count: i64,
    payload: &str,
) -> Result<i64, String> {
    let created = now_ms();
    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO ai_digests (scope, scope_key, from_ts, to_ts, max_msg_ts, provider, model, msg_count, payload, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![scope, scope_key, from_ts, to_ts, max_msg_ts, provider, model, msg_count, payload, created],
        )
        .map_err(|e| e.to_string())?;
        Ok(conn.last_insert_rowid())
    })?
}

/// Reads stored relationship profile + manual user note for a person.
pub fn get_person_note(db: &Db, uid: &str) -> Result<Option<StoredPersonNote>, String> {
    db.with_bg_read(|conn| {
        conn.query_row(
            "SELECT uid, profile, user_note, updated_at FROM ai_person_notes WHERE uid = ?1",
            params![uid],
            |r| {
                Ok(StoredPersonNote {
                    uid: r.get(0)?,
                    profile: r.get(1)?,
                    user_note: r.get(2)?,
                    updated_at: r.get(3)?,
                })
            },
        )
        .ok()
    })
}

/// Updates AI-synthesized profile JSON for `uid` WITHOUT overwriting the user's manual `user_note`.
pub fn save_person_profile(db: &Db, uid: &str, profile_json: &str) -> Result<(), String> {
    let ts = now_ms();
    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO ai_person_notes (uid, profile, user_note, updated_at) VALUES (?1, ?2, '', ?3)
             ON CONFLICT(uid) DO UPDATE SET profile = excluded.profile, updated_at = excluded.updated_at",
            params![uid, profile_json, ts],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })?
}

/// Updates manual user note for `uid` WITHOUT overwriting AI `profile`.
pub fn save_person_user_note(db: &Db, uid: &str, user_note: &str) -> Result<(), String> {
    let ts = now_ms();
    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO ai_person_notes (uid, profile, user_note, updated_at) VALUES (?1, '{}', ?2, ?3)
             ON CONFLICT(uid) DO UPDATE SET user_note = excluded.user_note, updated_at = excluded.updated_at",
            params![uid, user_note, ts],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })?
}

/// Promotes a user-confirmed AI commitment into Zagi Call's existing `local_todos` table.
pub fn promote_commitment_to_todo(
    db: &Db,
    thread_id: &str,
    content: &str,
    due_ms: i64,
) -> Result<String, String> {
    let created = now_ms();
    let id = format!("ai-todo-{created}-{}", content.len());
    db.with_write(|conn| {
        conn.execute(
            "INSERT INTO local_todos (id, content, done, thread_id, due_ms, created_at)
             VALUES (?1, ?2, 0, ?3, ?4, ?5)",
            params![id, content.trim(), thread_id, due_ms, created],
        )
        .map_err(|e| e.to_string())?;
        Ok(id)
    })?
}
