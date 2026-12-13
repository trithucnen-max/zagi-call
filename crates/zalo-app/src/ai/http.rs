//! BYOK HTTP API fallback providers (Anthropic, OpenAI, Gemini) and vault-encrypted key storage.

use crate::ai::provider::{extract_json_payload, AiError, AiRequest, AiResponse, ProviderKind};
use crate::vault;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::watch;

const AI_KEYS_SUBKEY_INFO: &[u8] = b"zagi-call-ai-api-keys-v1";

/// Encrypts a map of BYOK API keys using the OS Keyring master key (HKDF-SHA256 + AES-256-GCM).
pub fn encrypt_api_keys(
    master_key: &[u8; 32],
    keys: &HashMap<ProviderKind, String>,
) -> Result<String, String> {
    let subkey = vault::derive_subkey(master_key, AI_KEYS_SUBKEY_INFO);
    let cipher = Aes256Gcm::new_from_slice(&subkey).map_err(|e| format!("cipher init: {e}"))?;
    let nonce_bytes: [u8; 12] = vault::random_bytes()?;
    let plaintext = serde_json::to_vec(keys).map_err(|e| format!("serialize keys: {e}"))?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext.as_ref())
        .map_err(|e| format!("encrypt keys: {e}"))?;
    let mut combined = Vec::with_capacity(12 + ciphertext.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ciphertext);
    Ok(base64::engine::general_purpose::STANDARD.encode(combined))
}

/// Decrypts a vault-encrypted map of BYOK API keys.
pub fn decrypt_api_keys(
    master_key: &[u8; 32],
    encoded: &str,
) -> Result<HashMap<ProviderKind, String>, String> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|e| format!("base64 decode: {e}"))?;
    if raw.len() < 13 {
        return Err("encrypted key blob too short".into());
    }
    let (nonce_bytes, ciphertext) = raw.split_at(12);
    let subkey = vault::derive_subkey(master_key, AI_KEYS_SUBKEY_INFO);
    let cipher = Aes256Gcm::new_from_slice(&subkey).map_err(|e| format!("cipher init: {e}"))?;
    let plaintext = cipher
        .decrypt(Nonce::from_slice(nonce_bytes), ciphertext)
        .map_err(|_| "decrypt keys failed (wrong key or tampered data)".to_string())?;
    serde_json::from_slice(&plaintext).map_err(|e| format!("deserialize keys: {e}"))
}

/// Calls Anthropic, OpenAI, or Gemini HTTP API using a user-supplied API key.
pub async fn run_http_api(
    kind: ProviderKind,
    api_key: &str,
    model_override: Option<&str>,
    req: &AiRequest,
    mut cancel: watch::Receiver<bool>,
) -> Result<AiResponse, AiError> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(AiError::NotAvailable("missing API key".into()));
    }
    if *cancel.borrow() {
        return Err(AiError::Cancelled);
    }

    let started = Instant::now();
    let timeout = Duration::from_secs(req.timeout_secs.max(5));
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| AiError::HttpFailed {
            status: 0,
            body: e.to_string(),
        })?;

    let (model, http_req) = match kind {
        ProviderKind::AnthropicApi => {
            let model = model_override
                .filter(|m| !m.trim().is_empty())
                .unwrap_or("claude-sonnet-4-20250514")
                .to_string();
            let body = json!({
                "model": model,
                "max_tokens": req.max_tokens,
                "system": req.system_prompt,
                "messages": [{ "role": "user", "content": req.user_prompt }],
            });
            let builder = client
                .post("https://api.anthropic.com/v1/messages")
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01")
                .header("content-type", "application/json")
                .body(body.to_string());
            (model, builder)
        }
        ProviderKind::OpenAiApi => {
            let model = model_override
                .filter(|m| !m.trim().is_empty())
                .unwrap_or("gpt-4o-mini")
                .to_string();
            let body = json!({
                "model": model,
                "max_tokens": req.max_tokens,
                "response_format": { "type": "json_object" },
                "messages": [
                    { "role": "system", "content": req.system_prompt },
                    { "role": "user", "content": req.user_prompt },
                ],
            });
            let builder = client
                .post("https://api.openai.com/v1/chat/completions")
                .bearer_auth(key)
                .header("content-type", "application/json")
                .body(body.to_string());
            (model, builder)
        }
        ProviderKind::GeminiApi => {
            let model = model_override
                .filter(|m| !m.trim().is_empty())
                .unwrap_or("gemini-2.5-flash")
                .to_string();
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
            );
            let body = json!({
                "system_instruction": { "parts": [{ "text": req.system_prompt }] },
                "contents": [{ "role": "user", "parts": [{ "text": req.user_prompt }] }],
                "generationConfig": {
                    "responseMimeType": "application/json",
                    "maxOutputTokens": req.max_tokens,
                }
            });
            let builder = client
                .post(url)
                .header("x-goog-api-key", key)
                .header("content-type", "application/json")
                .body(body.to_string());
            (model, builder)
        }
        _ => {
            return Err(AiError::NotAvailable(format!(
                "{} is not an HTTP API provider",
                kind.display_name()
            )));
        }
    };

    let resp = tokio::select! {
        res = http_req.send() => res.map_err(|e| {
            if e.is_timeout() {
                AiError::Timeout(req.timeout_secs)
            } else {
                AiError::HttpFailed { status: 0, body: e.to_string() }
            }
        })?,
        _ = wait_cancelled(&mut cancel) => return Err(AiError::Cancelled),
    };

    let status = resp.status().as_u16();
    let text = resp.text().await.map_err(|e| AiError::HttpFailed {
        status,
        body: e.to_string(),
    })?;

    if status == 429 {
        return Err(AiError::RateLimited(text));
    }
    if status == 401 || status == 403 {
        return Err(AiError::AuthFailed(text));
    }
    if !(200..300).contains(&status) {
        return Err(AiError::HttpFailed { status, body: text });
    }

    let parsed: Value = serde_json::from_str(&text)
        .map_err(|e| AiError::InvalidJson(format!("API JSON parse: {e}")))?;

    let assistant_text = match kind {
        ProviderKind::AnthropicApi => parsed["content"]
            .as_array()
            .and_then(|arr| arr.iter().find_map(|b| b["text"].as_str()))
            .unwrap_or("")
            .to_string(),
        ProviderKind::OpenAiApi => parsed["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("")
            .to_string(),
        ProviderKind::GeminiApi => parsed["candidates"][0]["content"]["parts"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    };

    let json = extract_json_payload(&assistant_text)?;
    Ok(AiResponse {
        provider: kind,
        model,
        raw_text: assistant_text,
        json,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

async fn wait_cancelled(rx: &mut watch::Receiver<bool>) {
    while !*rx.borrow() {
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}
