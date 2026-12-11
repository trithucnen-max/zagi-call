# Database

> Per-account SQLCipher AES-256 database (`accounts/<uid>/zalo-lite.db`) using 4 isolated WAL connections and Vietnamese FTS5 indexing.

## Connection Isolation (`crates/zalo-app/src/db.rs`)
`Db` maintains 4 separate `rusqlite::Connection` handles in WAL mode plus `InterruptHandle`s for instant cancellation on logout/account switch:
1. `conn`: Primary read-write connection.
2. `read_conn`: Dedicated read-only connection for UI history/conversation reads.
3. `bg_read_conn`: Background read-only connection (4 MiB cache) for storage summaries and sender backfill.
4. `search_conn`: Isolated read-only connection for FTS5 search (`search_gen` cancels superseded queries).

## Key Features
- **Encryption**: Key derived via `HKDF-SHA256(master_key, "db-v1:<uid>")` as a 64-char hex SQLCipher key. Falls back to `open_in_memory()` if OS Keyring is unavailable and `allow_unencrypted_storage` is `false`.
- **Vietnamese Search**: `messages_fts` (FTS5) + `fold_vi_diacritics()` (handles both NFC and NFD combining marks) + `build_fts5_query()` for phrase matching.
- **Tombstones & State**: `deleted_tombstones` (capped at `MAX_DELETED_TOMBSTONES = 10_000`) and in-memory `HashSet`s (`deleted_ids`, `trashed_or_hidden_ids`) prevent `get-last-msgs` / `sync-v2` from resurrecting deleted/hidden messages.
