# Services

> Index of core services across `zagi-call`, `zalo-app`, and `zalo-core` handling security, updates, media, and realtime messaging.

| Service | File | Responsibility |
|---|---|---|
| `AppCore` | `crates/zalo-app/src/core.rs` | Central session coordinator, `SessionGuard`, friend/online caches, WS output channel |
| `vault` | `crates/zalo-app/src/vault.rs` | Envelope Encryption (`master_key_v1` in OS Keyring -> HKDF-SHA256 -> AES-256-GCM / SQLCipher), Argon2id PIN hashing, Unix `0700`/`0600` hardening |
| `session` | `crates/zalo-app/src/session.rs` | QR login flow (`qr_start`, `qr_poll_loop`), optimistic startup, `validate_session`, `force_logout`, `logout(wipe)` |
| `updater` | `src/system/updater.rs` | GitHub Releases manifest check, HTTPS-only asset download, SHA-256 + Ed25519 (`ring`) verification, OS-specific atomic binary/bundle swap |
| `media_cache` | `src/app/media_cache.rs` | Byte-budgeted GPU `RenderImage` LRU pools (`AVATARS`, `MEDIA`, `LIGHTBOX`, `EMOJIS`, `STICKERS`) with inflight deduplication |
| `single_instance` | `src/system/single_instance.rs` | Unix domain socket (`0600`) on macOS/Linux; Win32 Named Mutex + Event on Windows |
| `WsCodec` / `WsConnection` | `crates/zalo-core/src/ws.rs` | Binary 4-byte header + JSON envelope WebSocket codec with AES-128-GCM (16B IV) and 16 MiB bounded inflate |
| `SrtpKey` / `transport` | `crates/zalo-core/src/call/srtp.rs`, `transport.rs` | RFC 3711 AES-128-CTR + HMAC-SHA1-80 SRTP protection for ZRTC 1:1 and group calls |
