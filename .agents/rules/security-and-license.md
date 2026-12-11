---
description: Security, at-rest encryption, auto-updater integrity, GPL-3.0-only licensing, trademark, and anti-abuse rules.
---

# Security, Licensing & Community Rules

## 1. At-Rest Data Security
- Never write plaintext cookies, session tokens, or encryption keys to disk or logs.
- Use cross-platform **Envelope Encryption**: a single 32-byte master key in the OS Keyring (Secret Service / Windows Credential Manager / Apple Keychain) → HKDF-SHA256 → AES-256-GCM for session secrets + SQLCipher AES-256 for local message storage.
- Keep hidden-conversation PIN verification off the UI thread (Argon2id) and fail closed on invalid/missing state.

## 2. Auto-Updater Integrity (`src/system/updater.rs`)
- Allow downloads **strictly over HTTPS** from `https://github.com/basancorp/zagi-call/releases/` and GitHub's official release asset hosts.
- Verify `SHA-256` checksums on every downloaded package, and enforce `Ed25519` signature verification via `ring` whenever `ZAGI_UPDATER_PUBKEY` is embedded at build time.
- Perform atomic replacement only for user-writable installs (AppImage, portable binary, macOS `.app`); never attempt unprivileged writes to system package paths (`/usr/bin`, `/opt`, `/nix`).

## 3. Licensing, Trademark & Anti-Abuse
- All workspace crates are licensed under **`GPL-3.0-only`** (`LICENSE`). Preserve GPL-3.0 headers/metadata across all crates.
- Respect `TRADEMARK.md`: "Zagi Call" and official icons are protected project marks; public forks with behavioral modifications must rebrand.
- **Anti-Abuse:** Reject features or patches intended for bulk messaging, spam automation, or multi-account farming.
- **Independent disclaimer:** Always preserve clear disclosure that Zagi Call is an independent community project not affiliated with VNG / Zalo.
