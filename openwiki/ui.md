# UI Architecture

> GPUI-based desktop interface driven by a single reactive `Entity<AppStore>` and modular view components in `src/ui/`.

## Core State (`src/app/store.rs`)
- **`AppStore`**: Holds session state, `threads`, `active` thread, windowed `messages` (`MSG_WINDOW_MAX = 200`, `MSG_WINDOW_KEEP = 160`), search/filter state, draft/attachments, sticker/GIF pickers, and toast notifications.
- **`AppEvent`**: Event channel bridging `AppCore` background tasks to `AppStore` updates.

## Key UI Modules (`src/ui/`)
- `login.rs`: QR login screen and keyring/RAM-only warnings.
- `sidebar.rs`, `rail.rs`, `rows.rs`: Navigation rail, conversation list, unread/label filters.
- `chat.rs`, `bubbles.rs`, `composer.rs`, `rich.rs`: Message timeline, ZStyle/RTF/location/link rendering, rich composer.
- `lightbox.rs`, `media.rs`, `picker.rs`: Media viewer, sticker/emoji/GIF pickers.
- `call.rs`, `call_window.rs`, `active_call_window.rs`: Incoming floating call alerts and active 1:1 / group call windows.
- `settings.rs`, `storage_modal.rs`, `modals.rs`: Preferences, auto-updater UI, storage cleanup, hidden-chat PIN modals.
