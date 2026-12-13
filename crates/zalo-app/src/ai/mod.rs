//! AI Relationship Intelligence module for Zagi Call.
//!
//! Connects local subscription CLIs (`claude`, `agy`, `codex`) with BYOK HTTP API fallback,
//! PII redaction, token-budget chunking, and per-account SQLCipher digest storage.

pub mod chunk;
pub mod cli;
pub mod http;
pub mod prompts;
pub mod provider;
pub mod redact;
pub mod router;
pub mod service;
pub mod store;

#[cfg(test)]
mod tests;

pub use prompts::{
    AskAnswer, CommitmentItem, PeriodDigest, PeriodThreadHighlight, PersonProfile, ThreadDigest,
};
pub use provider::{
    AiConfig, AiError, AiRequest, AiResponse, ProviderKind, ProviderProbe, ProviderStatus,
};
pub use router::ProviderRouter;
pub use service::{ask_thread, summarize_period, summarize_person, summarize_thread, DigestResult};
