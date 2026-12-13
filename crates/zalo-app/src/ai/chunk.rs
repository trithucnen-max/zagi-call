//! Chronological token-budget chunker for map-reduce chat summarization.

use crate::ai::redact::RedactionMap;

/// Normalized message row read from SQLCipher `messages` for AI processing.
#[derive(Clone, Debug)]
pub struct AiMessageRow {
    pub msg_id: String,
    pub thread_id: String,
    pub thread_name: String,
    pub sender_uid: String,
    pub sender_name: String,
    pub direction: String,
    pub text: String,
    pub ts: i64,
}

/// Estimates token count for Vietnamese UTF-8 text (~3.5 Unicode chars per token).
pub fn estimate_tokens(text: &str) -> usize {
    let chars = text.chars().count();
    (chars * 10 + 34) / 35
}

/// Formats and redacts chronological messages into chunks that each fit within `max_tokens_per_chunk`.
pub fn build_chunks(
    messages: &[AiMessageRow],
    max_tokens_per_chunk: usize,
    redactor: &mut RedactionMap,
) -> Vec<String> {
    let budget = max_tokens_per_chunk.max(500);
    let mut sorted: Vec<&AiMessageRow> = messages.iter().collect();
    sorted.sort_by_key(|m| m.ts);

    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_tokens = 0usize;

    for msg in sorted {
        let clean = msg.text.trim();
        if clean.is_empty() {
            continue;
        }
        let redacted = redactor.redact(clean);
        let who = if msg.direction == "out" {
            "Tôi".to_string()
        } else if !msg.sender_name.trim().is_empty() {
            msg.sender_name.trim().to_string()
        } else if !msg.sender_uid.trim().is_empty() {
            format!("User({})", msg.sender_uid)
        } else {
            "Đối phương".to_string()
        };
        let line = format!("[ts={}] {}: {}\n", msg.ts, who, redacted);
        let line_tokens = estimate_tokens(&line);

        if current_tokens > 0 && current_tokens + line_tokens > budget {
            chunks.push(std::mem::take(&mut current));
            current_tokens = 0;
        }
        current.push_str(&line);
        current_tokens += line_tokens;
    }

    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}
