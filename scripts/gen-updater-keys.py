#!/usr/bin/env python3
"""Generate an Ed25519 keypair for Zagi Call auto-updater release signing.

Usage:
    python3 scripts/gen-updater-keys.py

Outputs two Base64 strings ready to paste into GitHub Repository Secrets:
  - UPDATER_SIGNING_KEY  (32-byte raw Ed25519 private seed, keep secret!)
  - UPDATER_PUBLIC_KEY   (32-byte raw Ed25519 public key, embedded via ZAGI_UPDATER_PUBKEY)
"""

from __future__ import annotations

import base64
import hashlib


def main() -> None:
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
        from cryptography.hazmat.primitives.serialization import (
            Encoding,
            NoEncryption,
            PrivateFormat,
            PublicFormat,
        )
    except ImportError as exc:
        raise SystemExit(
            "Missing Python 'cryptography' package. Install with:\n"
            "  pip install cryptography   (or: sudo dnf install python3-cryptography)"
        ) from exc

    priv = Ed25519PrivateKey.generate()
    pub = priv.public_key()

    priv_raw = priv.private_bytes(Encoding.Raw, PrivateFormat.Raw, NoEncryption())
    pub_raw = pub.public_bytes(Encoding.Raw, PublicFormat.Raw)

    assert len(priv_raw) == 32
    assert len(pub_raw) == 32

    # Self-test roundtrip on a sample SHA-256 hex string (exact format verified by ring in updater.rs)
    sample_digest = hashlib.sha256(b"zagi-call-updater-selftest").hexdigest().encode("ascii")
    sig = priv.sign(sample_digest)
    pub.verify(sig, sample_digest)

    priv_b64 = base64.b64encode(priv_raw).decode("ascii")
    pub_b64 = base64.b64encode(pub_raw).decode("ascii")

    print("=== Zagi Call Auto-Updater Ed25519 Keypair ===\n")
    print("Add these two values under GitHub -> Settings -> Secrets and variables -> Actions:\n")
    print(f"UPDATER_SIGNING_KEY={priv_b64}")
    print(f"UPDATER_PUBLIC_KEY={pub_b64}\n")
    print("(Never commit UPDATER_SIGNING_KEY to git!)")


if __name__ == "__main__":
    main()
