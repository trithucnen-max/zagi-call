# Zagi Call (`zagi-call`) — OpenWiki

> Native 100% Pure Rust + GPUI desktop client for Zalo targeting Linux, macOS, and Windows with SQLCipher at-rest encryption and ZRTC/SRTP calling.

## Quick Navigation
- [Architecture](./architecture.md) — Workspace crate layout, GPUI UI-thread isolation, cross-platform boundaries
- [Services](./services.md) — Core application services (`AppCore`, `vault`, `session`, `updater`, `media_cache`, VoIP)
- [Data Flow](./data-flow.md) — QR login, WebSocket realtime events, sync-v2, and media pipeline
- [UI](./ui.md) — GPUI `RootShell`, `AppStore` state entity, and view modules
- [Database](./database.md) — Multi-connection SQLCipher WAL schema, FTS5 Vietnamese search, tombstones
- [Patterns](./patterns.md) — Mandatory coding, security, and verification conventions (READ FIRST)

## Tech Stack
| Layer | Technology |
|---|---|
| UI & Rendering | `gpui-pre` + `gpui-component` (Metal / Vulkan / DirectX), `mimalloc` |
| Async Runtime | `tokio` (multi-thread) marshaled to `Entity<AppStore>` |
| Local Storage | `rusqlite` with `bundled-sqlcipher` (AES-256) + FTS5 |
| Cryptography & Auth | `ring` (Ed25519), `aes-gcm`, `hkdf`, `argon2`, `keyring` |
| Media & VoIP | `opus`, `cpal`, `jxl-oxide`, `image`, `ffmpeg` / `gstreamer`, custom ZRTC/SRTP |

## Key Entry Points
- Binary Entry: `src/main.rs`
- UI State Store: `src/app/store.rs` (`AppStore`)
- Core Session/Business Logic: `crates/zalo-app/src/core.rs` (`AppCore`)
- Protocol & Crypto: `crates/zalo-core/src/lib.rs`
- Media Codecs: `crates/zalo-media/src/lib.rs`
