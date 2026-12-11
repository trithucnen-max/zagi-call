# Data Flow

> End-to-end flows for QR authentication, realtime WebSocket message ingestion, and media/file handling.

## 1. QR Authentication & Optimistic Startup
1. On startup, `AppCore::new` peeks `session.json` (`peek_session_uid`) and opens `<data_dir>/accounts/<uid>/zalo-lite.db` via `Db::open_for_account`.
2. `session::load_session` decrypts `{secret_key, cookies}` from `session.json` using `HKDF(master_key, "session-v1")` (or falls back to RAM-only mode if OS Keyring is unavailable and `allow_unencrypted_storage` is false).
3. UI renders cached SQLite conversations immediately (<50ms), while `validate_session()` and `live::start()` run asynchronously in the background.
4. For fresh login, `qr_start()` spawns `qr_poll_loop()` using `qr_http_client()` (`cookie_store(false)` to avoid duplicate `Cookie:` headers across `wpa.chat.zalo.me` and `qr.id.zalo.me`).

## 2. Realtime WebSocket & Sync
- `WsConnection` connects to `zpw_ws` endpoints with `Origin: https://chat.zalo.me`.
- Incoming frames: 4-byte binary header (`cmd`, `subCmd`) + JSON `{key, encrypt, data}`.
- `encrypt`: `0` (plain JSON), `1` (base64 + zlib/deflate/gzip), `2` (AES-128-GCM + inflate), `3` (AES-128-GCM).
- `live.rs` dispatches decoded events into `Db` (guarded by `SessionGuard`) and emits `(event_name, Value)` to `AppStore`.

## 3. Media & File Downloads
- `media_cache.rs` deduplicates concurrent image fetches, decodes off-thread (PNG/JPEG/WebP/GIF/JXL), uploads to `Arc<RenderImage>`, and evicts oldest entries by byte/count limits calling `drop_image()`.
- `crates/zalo-app/src/media.rs` sanitizes filenames (`sanitize_download_name`) and thread directories (`sanitize_thread_dir`) before saving under `accounts/<uid>/files/<thread_id>/`.
