---
description: Mandatory build, test, clippy verification gate and release hygiene for zagi-call.
---

# Verification & Release Standards

## 1. Verification Gate
Before considering any code change complete, run and verify zero new errors across:

```bash
cargo check
cargo test
cargo test -p zalo-app
cargo clippy --bin zagi-call -- -D clippy::correctness -D clippy::let_underscore_future
```

When modifying Python release scripts (`scripts/generate-latest-json.py`), also verify syntax with `python3 -m py_compile`.

## 2. Storage & Database Safety
- Keep heavy FTS5/history queries on the dedicated WAL `read_conn` with bounded limits and verified indexes (`EXPLAIN QUERY PLAN`).
- Never silently wipe or reset a user's SQLCipher database on transient `SQLITE_BUSY` errors.

## 3. Release & Packaging Hygiene
- Release artifacts are built per OS/arch via `.github/workflows/release.yml` (Linux `.deb`/`.rpm`/`.AppImage`, Windows `.zip`, macOS `.dmg`/`.app.tar.gz`) and published alongside `latest.json` and `SHA256SUMS.txt`.
- Keep version numbers synchronized via `Cargo.toml` (`env!("CARGO_PKG_VERSION")`), never hardcode stale versions in manifests or `Info.plist`.
- Public documentation (`README.md`, `CONTRIBUTING.md`, `SECURITY.md`, `docs/`) should stay clear, natural, and free of internal developer scratch notes.
