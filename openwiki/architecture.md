# Architecture

> Single-process Pure Rust + GPUI architecture isolating blocking I/O, SQLite, crypto, and media on Tokio background tasks away from the 120Hz GPU UI thread.

## Workspace Crates
1. **`zagi-call` (`src/`)**: Binary crate containing GPUI windowing (`src/main.rs`), `AppStore` (`src/app/store.rs`), GPU texture cache (`src/app/media_cache.rs`), OS shell integrations (`src/system/`), and UI views (`src/ui/`).
2. **`zalo-app` (`crates/zalo-app/`)**: Application state (`AppCore`), SQLCipher DB (`db.rs`), Envelope Encryption (`vault.rs`), QR/session lifecycle (`session.rs`), realtime WS event loop (`live.rs`), sync-v2 (`sync.rs`), media manager (`media.rs`), and 1:1 / group call engines (`call_engine.rs`, `group_engine.rs`).
3. **`zalo-core` (`crates/zalo-core/`)**: Zalo PC/Web protocol primitives: `ParamsEncryptor` & `signkey` (`crypto.rs`), HTTP/QR login (`qr.rs`, `webqr.rs`), WebSocket binary framing (`ws.rs`), sync protobuf (`sync/`), and ZRTC/SRTP/RTP transport (`call/`).
4. **`zalo-media` (`crates/zalo-media/`)**: Audio (`opus`, `cpal`) and video (`ffmpeg`, `gst-launch-1.0`) capture/playback helpers.
5. **`xim-ctext-patch` (`crates/xim-ctext-patch/`)**: Patched `xim-ctext` crate via `[patch.crates-io]` preventing `zed-xim` panics with Vietnamese IMEs on Linux X11.

## Concurrency & Isolation Rules
- **UI Thread (`GPUI`)**: Never runs blocking SQLite, network I/O, Argon2id, or heavy decoding.
- **Background Tasks (`Tokio`)**: Spawned via `crate::app::spawn_bg`; results are pushed back to `Entity<AppStore>` with `cx.notify()`.
- **Cross-Account Safety**: `SessionGuard` (`session_gen`, `db_gen`, `uid`) in `crates/zalo-app/src/core.rs` prevents stale async tasks from writing to a newly switched account's DB or state.
- **OS Boundaries**: Platform-specific dependencies (`wayland`/`x11`/`ksni`/`zbus` on Linux, `windows-sys` on Windows, `apple-native` keyring on macOS) are gated with `#[cfg(target_os = "...")]`.
