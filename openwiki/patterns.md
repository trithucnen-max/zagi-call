# Patterns & Conventions

> Mandatory architectural, security, and verification rules for contributors and AI agents working on `zagi-call`.

## Mandatory Rules
1. **Pure Rust + GPUI**: Never add Electron, WebView, GTK, GDK, or Cairo dependencies.
2. **UI Thread Discipline**: Offload all DB, HTTP, crypto, and media work to Tokio (`crate::app::spawn_bg`) and guard post-await writes with `SessionGuard`.
3. **At-Rest Security**: Never log `secret_key` or cookies. Keep `allow_unencrypted_storage` opt-in only.
4. **Updater Safety**: Enforce HTTPS-only GitHub Releases URLs, SHA-256 verification, and Ed25519 signature verification.
5. **Anti-Abuse**: Do not implement spam, bulk messaging, or multi-account farming features.

## Verification Gate
Run before finalizing any code change:
```bash
cargo check
cargo test
cargo test -p zalo-app
cargo clippy --bin zagi-call -- -D clippy::correctness -D clippy::let_underscore_future
```
