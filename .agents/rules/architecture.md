---
description: Core architecture, GPUI UI-thread isolation, RAM/media discipline, and cross-platform boundaries for zagi-call.
---

# Architecture & Cross-Platform Rules

## 1. 100% Pure Rust + GPUI Stack
- Frontend uses **GPUI** (`gpui-pre` + `gpui-component`) rendering natively via GPU (Vulkan on Linux, DirectX on Windows, Metal on macOS) in a single process.
- **Forbidden dependencies:** Electron, Tauri, Dioxus, WebKitGTK, GTK, GDK, Cairo.
- Backend crates (`crates/zalo-core`, `crates/zalo-app`, `crates/zalo-media`) are vendored inside the workspace; never introduce external relative paths outside this repo.

## 2. Main UI Thread Isolation
- Never run blocking SQLite queries, network requests, file downloads, Argon2id hashing, image/video decoding, or update staging on the GPUI UI thread.
- Offload all I/O and heavy work via `crate::app::spawn_bg` (Tokio), then marshal state updates back to `Entity<AppStore>` and call `cx.notify()`.
- Guard post-await `AppStore` and SQLite writes with `session_gen` / `owner_uid` so account switching or logout never corrupts the active session.

## 3. RAM, Media & Rendering Hygiene
- Respect byte-budget LRU pools in `src/app/media_cache.rs` and release evicted/dropped GPU textures via `cx.drop_image()` / `window.drop_image()`.
- Keep animated GIF grid thumbnails static (frame 0) and animate at most one hovered item to avoid exhausting the shared GPUI GPU texture atlas.
- Do not add distracting infinite animations on always-visible navigation chrome or slow transitions on high-frequency keyboard actions.

## 4. Cross-Platform Boundaries (`linux` / `windows` / `macos`)
- Gate Linux-only crates (`wayland`, `x11`, `ksni`, `zbus`, `v4l2`, `xdg-portal`) strictly inside `[target.'cfg(target_os = "linux")'.dependencies]` and `#[cfg(target_os = "linux")]`.
- Keep desktop shell integrations (`src/system/`) and media capture (`crates/zalo-media/`, `crates/zalo-app/src/call_video.rs`) cleanly separable per OS so `windows-latest` and `macos-14` CI runners compile cleanly.
