//! Bộ thực thi mật mã phiên đồng bộ `transfer-sync-v2` thuần Rust (100% Pure Rust).
//!
//! Thay thế hoàn toàn runtime WebAssembly cũ bằng các nguyên hàm mật mã chuẩn:
//! - Khoá định danh & tạm thời (`ik` / `ek`): DJB Curve25519 (`0x05 || X25519`, private 32 byte).
//! - Xác thực chữ ký gói metadata: Signal XEdDSA (SHA-512 trên đường cong Edwards25519).
//! - Thoả thuận khoá 3-DH (`X25519`) + dẫn xuất khoá `HKDF-SHA256` (`ZaloSyncKey`, `ZaloSyncMsgSecure`).
//! - Giải mã có xác thực `ChaCha20-Poly1305` (RFC 8439) với dữ liệu liên kết (AAD) ràng buộc phiên.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use curve25519_dalek::edwards::{CompressedEdwardsY, EdwardsPoint};
use curve25519_dalek::montgomery::MontgomeryPoint;
use curve25519_dalek::scalar::Scalar;
use hkdf::Hkdf;
use rand::{RngCore, SeedableRng};
use rand_chacha::ChaCha20Rng;
use sha2::{Digest, Sha256, Sha512};

use crate::error::{Result, ZaloApiError};

/// Tiền tố định danh khoá công khai DJB Curve25519 (33 byte = `0x05 || u[32]`).
const DJB_KEY_TYPE: u8 = 0x05;

/// Tiền tố phiên bản thông điệp ký XEdDSA trên metadata (`0x0306` little-endian).
const METADATA_SIG_PREFIX: [u8; 2] = [0x06, 0x03];

/// Nhãn ngữ cảnh AAD khi mở khoá trung gian `ssk`.
const SSK_AAD: &[u8] = b"\x01ZaloTrustedSync";

/// Nhãn `HKDF-SHA256` dẫn xuất `session_key` từ khoá trung gian `ssk`.
const HKDF_INFO_SYNC_KEY: &[u8] = b"ZaloSyncKey";

/// Nhãn `HKDF-SHA256` dẫn xuất khoá giải mã cho từng chunk tin nhắn đồng bộ.
const HKDF_INFO_MSG_SECURE: &[u8] = b"ZaloSyncMsgSecure";

/// Cặp khoá phiên đồng bộ: `public_key` 33 byte (`0x05 || X25519`), `private_key` 32 byte.
#[derive(Debug, Clone)]
pub struct Keypair {
    pub public_key: Vec<u8>,
    pub private_key: Vec<u8>,
}

/// Kết quả giải mã chunk `batchType = 2` (metadata khởi tạo phiên đồng bộ).
#[derive(Debug, Clone)]
pub struct MetaDecrypted {
    pub plaintext: Vec<u8>,
    pub session_record: Vec<u8>,
    pub sender_identity: Vec<u8>,
    pub session_id: String,
}

/// Bộ giải mã phiên `transfer-sync-v2` thuần Rust (không trạng thái, chi phí khởi tạo bằng 0).
#[derive(Debug, Default, Clone, Copy)]
pub struct Zproto;

impl Zproto {
    pub fn new() -> Result<Self> {
        Ok(Self)
    }

    /// Sinh cặp khoá Curve25519 ngẫu nhiên từ nguồn entropy hệ điều hành.
    pub fn keypair(&mut self) -> Result<Keypair> {
        let mut priv_bytes = [0u8; 32];
        getrandom::fill(&mut priv_bytes)
            .map_err(|e| ZaloApiError::Crypto(format!("zproto rng: {e}")))?;
        clamp_scalar(&mut priv_bytes);

        let pub_u = EdwardsPoint::mul_base_clamped(priv_bytes)
            .to_montgomery()
            .to_bytes();
        let mut public_key = Vec::with_capacity(33);
        public_key.push(DJB_KEY_TYPE);
        public_key.extend_from_slice(&pub_u);

        Ok(Keypair {
            public_key,
            private_key: priv_bytes.to_vec(),
        })
    }

    /// Giải mã gói `MetadataCipherProto` (`batchType = 2`) và trích xuất `session_record` (`SessionProto`).
    pub fn decrypt_metadata(
        &mut self,
        cipher: &[u8],
        ik_pub: &[u8],
        ik_priv: &[u8],
        ek_priv: &[u8],
    ) -> Result<MetaDecrypted> {
        let recv_ik_u = parse_djb_pub(ik_pub)?;
        let recv_ik_priv = parse_priv_32(ik_priv)?;
        let recv_ek_priv = parse_priv_32(ek_priv)?;

        let meta = decode_metadata_proto(cipher)?;
        if meta.version != 1 {
            return Err(ZaloApiError::Crypto("zproto: Invalid version".into()));
        }
        // Cấu trúc ssk: 32B salt || 1B ver(1) || 32B sender_ek || 12B nonce || >=48B (32B sk + 16B tag).
        if meta.ssk.len() < 77 + 16 {
            return Err(ZaloApiError::Crypto("zproto: Encrypted data too short".into()));
        }
        if meta.ssk[32] != 1 {
            return Err(ZaloApiError::Crypto("zproto: Invalid version".into()));
        }
        if meta.encrypted_data.len() < 12 + 16 {
            return Err(ZaloApiError::Crypto("zproto: Encrypted data too short".into()));
        }

        let sender_ik_u = parse_djb_pub(&meta.identity_key)?;

        // Hạt giống 64-bit sinh tất định hai giá trị ràng buộc AAD qua ChaCha20Rng.
        let mut rng = ChaCha20Rng::seed_from_u64(meta.seed);
        let aad_1 = rng.next_u64();
        let aad_2 = rng.next_u64();

        // Kiểm tra chữ ký XEdDSA của thiết bị gửi trên `[0x06, 0x03] || seed_le8 || ssk`.
        let mut signed_msg = Vec::with_capacity(2 + 8 + meta.ssk.len());
        signed_msg.extend_from_slice(&METADATA_SIG_PREFIX);
        signed_msg.extend_from_slice(&meta.seed.to_le_bytes());
        signed_msg.extend_from_slice(&meta.ssk);
        verify_xeddsa(&sender_ik_u, &signed_msg, &meta.signature)?;

        let mut sender_ek_u = [0u8; 32];
        sender_ek_u.copy_from_slice(&meta.ssk[33..65]);

        // Thoả thuận khoá 3-DH X25519 và băm SHA-256 tạo master secret.
        let dh1 = x25519_dh(&recv_ek_priv, &sender_ik_u)?;
        let dh2 = x25519_dh(&recv_ik_priv, &sender_ik_u)?;
        let dh3 = x25519_dh(&recv_ek_priv, &sender_ek_u)?;

        let mut ms_hasher = Sha256::new();
        ms_hasher.update(dh1);
        ms_hasher.update(dh2);
        ms_hasher.update(dh3);
        let master_secret: [u8; 32] = ms_hasher.finalize().into();

        let mut clamped_ek = recv_ek_priv;
        clamp_scalar(&mut clamped_ek);
        let recv_ek_u = EdwardsPoint::mul_base_clamped(clamped_ek)
            .to_montgomery()
            .to_bytes();

        let mut sid_hasher = Sha256::new();
        sid_hasher.update(sender_ik_u);
        sid_hasher.update(recv_ik_u);
        sid_hasher.update(recv_ek_u);
        let expected_sid: [u8; 32] = sid_hasher.finalize().into();
        if !meta.session_id.is_empty() && meta.session_id.as_slice() != expected_sid {
            return Err(ZaloApiError::Crypto("zproto: session_id mismatch".into()));
        }

        // Mở khoá trung gian `sk` (32 byte) từ `ssk`.
        let mut ssk_info = Vec::with_capacity(137);
        ssk_info.push(0x01);
        ssk_info.extend_from_slice(&sender_ik_u);
        ssk_info.extend_from_slice(&recv_ik_u);
        ssk_info.extend_from_slice(&recv_ek_u);
        ssk_info.extend_from_slice(&sender_ek_u);
        ssk_info.extend_from_slice(&aad_1.to_le_bytes());

        let hk_ssk = Hkdf::<Sha256>::new(Some(&[0u8; 32]), &master_secret);
        let mut ssk_cipher_key = [0u8; 32];
        hk_ssk
            .expand(&ssk_info, &mut ssk_cipher_key)
            .map_err(|_| ZaloApiError::Crypto("zproto: HKDF ssk expand failed".into()))?;

        let sk = ChaCha20Poly1305::new((&ssk_cipher_key).into())
            .decrypt(
                Nonce::from_slice(&meta.ssk[65..77]),
                Payload {
                    msg: &meta.ssk[77..],
                    aad: SSK_AAD,
                },
            )
            .map_err(|_| ZaloApiError::Crypto("zproto: Decryption failed (ssk)".into()))?;
        if sk.len() != 32 {
            return Err(ZaloApiError::Crypto("zproto: invalid ssk key length".into()));
        }

        // Dẫn xuất `session_key` bằng salt 32 byte đầu của `ssk` và giải mã `encrypted_data`.
        let hk_meta = Hkdf::<Sha256>::new(Some(&meta.ssk[0..32]), &sk);
        let mut session_key = [0u8; 32];
        hk_meta
            .expand(HKDF_INFO_SYNC_KEY, &mut session_key)
            .map_err(|_| ZaloApiError::Crypto("zproto: HKDF session_key expand failed".into()))?;

        let mut meta_aad = Vec::with_capacity(41);
        meta_aad.extend_from_slice(&expected_sid);
        meta_aad.extend_from_slice(&aad_2.to_le_bytes());
        meta_aad.push(0x01);

        let plaintext = ChaCha20Poly1305::new((&session_key).into())
            .decrypt(
                Nonce::from_slice(&meta.encrypted_data[0..12]),
                Payload {
                    msg: &meta.encrypted_data[12..],
                    aad: &meta_aad,
                },
            )
            .map_err(|_| ZaloApiError::Crypto("zproto: Decryption failed (metadata)".into()))?;

        let session_record = encode_session_proto(&SessionProto {
            session_id: expected_sid.to_vec(),
            session_key: session_key.to_vec(),
            session_aad: meta.seed,
        });

        Ok(MetaDecrypted {
            plaintext,
            session_record,
            sender_identity: meta.identity_key,
            session_id: B64.encode(expected_sid),
        })
    }

    /// Giải mã một chunk tin nhắn đồng bộ (`batchType = 1`) từ `session_record` đã thoả thuận.
    pub fn decrypt_message(&mut self, cipher: &[u8], record: &[u8]) -> Result<Vec<u8>> {
        // Cấu trúc cipher: 32B salt || 12B nonce || ciphertext || 16B Poly1305 tag.
        if cipher.len() < 44 + 16 {
            return Err(ZaloApiError::Crypto("zproto: Encrypted message too short".into()));
        }
        let session = decode_session_proto(record)?;
        if session.session_key.len() != 32 {
            return Err(ZaloApiError::Crypto("zproto: invalid session_key length".into()));
        }

        let salt = &cipher[0..32];
        let nonce = &cipher[32..44];
        let ct = &cipher[44..];

        let hk = Hkdf::<Sha256>::new(Some(salt), &session.session_key);
        let mut msg_key = [0u8; 32];
        hk.expand(HKDF_INFO_MSG_SECURE, &mut msg_key)
            .map_err(|_| ZaloApiError::Crypto("zproto: HKDF msg_key expand failed".into()))?;

        let mut aad = Vec::with_capacity(session.session_id.len() + 8 + 1 + 32);
        aad.extend_from_slice(&session.session_id);
        aad.extend_from_slice(&session.session_aad.to_le_bytes());
        aad.push(0x01);
        aad.extend_from_slice(salt);

        ChaCha20Poly1305::new((&msg_key).into())
            .decrypt(Nonce::from_slice(nonce), Payload { msg: ct, aad: &aad })
            .map_err(|_| ZaloApiError::Crypto("zproto: Decryption failed (message)".into()))
    }
}

#[inline]
fn clamp_scalar(bytes: &mut [u8; 32]) {
    bytes[0] &= 248;
    bytes[31] &= 63;
    bytes[31] |= 64;
}

fn parse_djb_pub(key: &[u8]) -> Result<[u8; 32]> {
    if key.is_empty() {
        return Err(ZaloApiError::Crypto(
            "zproto: CurveError: no key type identifier".into(),
        ));
    }
    if key[0] != DJB_KEY_TYPE {
        return Err(ZaloApiError::Crypto(format!(
            "zproto: CurveError: bad key type {}",
            key[0]
        )));
    }
    if key.len() != 33 {
        return Err(ZaloApiError::Crypto(format!(
            "zproto: bad public key length {}",
            key.len()
        )));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&key[1..33]);
    Ok(out)
}

fn parse_priv_32(key: &[u8]) -> Result<[u8; 32]> {
    if key.len() != 32 {
        return Err(ZaloApiError::Crypto(format!(
            "zproto: invalid private key size {}",
            key.len()
        )));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(key);
    Ok(out)
}

fn x25519_dh(priv_key: &[u8; 32], pub_u: &[u8; 32]) -> Result<[u8; 32]> {
    let shared = MontgomeryPoint(*pub_u).mul_clamped(*priv_key).to_bytes();
    if shared.iter().all(|&b| b == 0) {
        return Err(ZaloApiError::Crypto("zproto: low-order X25519 point".into()));
    }
    Ok(shared)
}

/// Xác thực chữ ký XEdDSA 64 byte (`R[32] || (s[32] | (sign_bit << 255))`) bằng khoá Montgomery `u`.
fn verify_xeddsa(pub_u: &[u8; 32], msg: &[u8], sig: &[u8]) -> Result<()> {
    if sig.len() != 64 {
        return Err(ZaloApiError::Crypto("zproto: invalid signature size".into()));
    }
    // Kiểm tra u < p = 2^255 - 19 (canonical Montgomery coordinate).
    if !is_canonical_fe25519(pub_u) {
        return Err(ZaloApiError::Crypto("zproto: non-canonical public key".into()));
    }

    let sign_bit = (sig[63] >> 7) & 1;
    let ed_pub = MontgomeryPoint(*pub_u)
        .to_edwards(sign_bit)
        .ok_or_else(|| ZaloApiError::Crypto("zproto: invalid curve25519 public key".into()))?;
    let a_bytes = ed_pub.compress().to_bytes();

    let mut r_bytes = [0u8; 32];
    r_bytes.copy_from_slice(&sig[0..32]);
    let mut s_bytes = [0u8; 32];
    s_bytes.copy_from_slice(&sig[32..64]);
    s_bytes[31] &= 0x7f;

    let s: Scalar = Option::from(Scalar::from_canonical_bytes(s_bytes))
        .ok_or_else(|| ZaloApiError::Crypto("zproto: non-canonical signature scalar".into()))?;
    let _ = CompressedEdwardsY(r_bytes)
        .decompress()
        .ok_or_else(|| ZaloApiError::Crypto("zproto: invalid signature point".into()))?;

    let mut hasher = Sha512::new();
    hasher.update(r_bytes);
    hasher.update(a_bytes);
    hasher.update(msg);
    let h_bytes: [u8; 64] = hasher.finalize().into();
    let k = Scalar::from_bytes_mod_order_wide(&h_bytes);

    let check_r = EdwardsPoint::vartime_double_scalar_mul_basepoint(&(-k), &ed_pub, &s);
    if check_r.compress().as_bytes() != &r_bytes {
        return Err(ZaloApiError::Crypto("zproto: invalid signature detected".into()));
    }
    Ok(())
}

/// Kiểm tra số nguyên 256-bit little-endian nhỏ hơn `p = 2^255 - 19`.
fn is_canonical_fe25519(u: &[u8; 32]) -> bool {
    if (u[31] & 0x80) != 0 {
        return false;
    }
    if u[31] < 0x7f {
        return true;
    }
    for &b in u[1..31].iter().rev() {
        if b < 0xff {
            return true;
        }
    }
    u[0] < 0xed
}

#[derive(Default)]
struct MetadataCipherProto {
    session_id: Vec<u8>,
    ssk: Vec<u8>,
    signature: Vec<u8>,
    identity_key: Vec<u8>,
    encrypted_data: Vec<u8>,
    version: u64,
    seed: u64,
}

#[derive(Default)]
struct SessionProto {
    session_id: Vec<u8>,
    session_key: Vec<u8>,
    session_aad: u64,
}

fn read_varint(b: &[u8], i: &mut usize) -> Result<u64> {
    let mut out = 0u64;
    let mut shift = 0;
    loop {
        if *i >= b.len() || shift > 63 {
            return Err(ZaloApiError::Crypto("zproto: invalid protobuf varint".into()));
        }
        let x = b[*i];
        *i += 1;
        out |= ((x & 0x7f) as u64) << shift;
        if x & 0x80 == 0 {
            return Ok(out);
        }
        shift += 7;
    }
}

fn read_len_bytes<'a>(b: &'a [u8], i: &mut usize) -> Result<&'a [u8]> {
    let n = read_varint(b, i)? as usize;
    if *i + n > b.len() {
        return Err(ZaloApiError::Crypto("zproto: protobuf buffer underflow".into()));
    }
    let s = &b[*i..*i + n];
    *i += n;
    Ok(s)
}

fn skip_pb_field(b: &[u8], i: &mut usize, wire: u64) -> Result<()> {
    match wire {
        0 => {
            let _ = read_varint(b, i)?;
        }
        1 => *i = i.saturating_add(8),
        2 => {
            let _ = read_len_bytes(b, i)?;
        }
        5 => *i = i.saturating_add(4),
        _ => {
            return Err(ZaloApiError::Crypto(format!(
                "zproto: invalid wire type {wire}"
            )));
        }
    }
    if *i > b.len() {
        return Err(ZaloApiError::Crypto("zproto: protobuf field overflow".into()));
    }
    Ok(())
}

fn decode_metadata_proto(b: &[u8]) -> Result<MetadataCipherProto> {
    let mut out = MetadataCipherProto::default();
    let mut i = 0;
    while i < b.len() {
        let tag = read_varint(b, &mut i)?;
        if tag >> 3 == 0 {
            return Err(ZaloApiError::Crypto("zproto: invalid tag value: 0".into()));
        }
        match (tag >> 3, tag & 7) {
            (1, 2) => out.session_id = read_len_bytes(b, &mut i)?.to_vec(),
            (2, 2) => out.ssk = read_len_bytes(b, &mut i)?.to_vec(),
            (3, 2) => out.signature = read_len_bytes(b, &mut i)?.to_vec(),
            (4, 2) => out.identity_key = read_len_bytes(b, &mut i)?.to_vec(),
            (5, 2) => out.encrypted_data = read_len_bytes(b, &mut i)?.to_vec(),
            (6, 0) => out.version = read_varint(b, &mut i)?,
            (7, 0) => out.seed = read_varint(b, &mut i)?,
            (_, w) => skip_pb_field(b, &mut i, w)?,
        }
    }
    Ok(out)
}

fn decode_session_proto(b: &[u8]) -> Result<SessionProto> {
    let mut out = SessionProto::default();
    let mut i = 0;
    while i < b.len() {
        let tag = read_varint(b, &mut i)?;
        if tag >> 3 == 0 {
            return Err(ZaloApiError::Crypto("zproto: invalid tag value: 0".into()));
        }
        match (tag >> 3, tag & 7) {
            (1, 2) => out.session_id = read_len_bytes(b, &mut i)?.to_vec(),
            (2, 2) => out.session_key = read_len_bytes(b, &mut i)?.to_vec(),
            (3, 0) => out.session_aad = read_varint(b, &mut i)?,
            (_, w) => skip_pb_field(b, &mut i, w)?,
        }
    }
    Ok(out)
}

fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn encode_session_proto(s: &SessionProto) -> Vec<u8> {
    let mut out = Vec::with_capacity(80);
    if !s.session_id.is_empty() {
        out.push(0x0a);
        write_varint(&mut out, s.session_id.len() as u64);
        out.extend_from_slice(&s.session_id);
    }
    if !s.session_key.is_empty() {
        out.push(0x12);
        write_varint(&mut out, s.session_key.len() as u64);
        out.extend_from_slice(&s.session_key);
    }
    if s.session_aad != 0 {
        out.push(0x18);
        write_varint(&mut out, s.session_aad);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypair_produces_clamped_32_byte_priv_and_33_byte_djb_pub() {
        let mut zp = Zproto::new().unwrap();
        let kp1 = zp.keypair().unwrap();
        let kp2 = zp.keypair().unwrap();
        assert_eq!(kp1.public_key.len(), 33);
        assert_eq!(kp1.private_key.len(), 32);
        assert_eq!(kp1.public_key[0], 0x05);
        assert_eq!(kp1.private_key[0] & 7, 0);
        assert_eq!(kp1.private_key[31] & 0xc0, 0x40);
        assert_ne!(kp1.public_key, kp2.public_key);
        assert_ne!(kp1.private_key, kp2.private_key);
    }

    #[test]
    fn decrypt_metadata_and_message_match_reference_vectors_bit_for_bit() {
        let sender_ik_pub = hex::decode(
            "059bd81dae81c1fd336c448a9bf06afe6193bf8d428e9549280a6b814a88e3b613",
        )
        .unwrap();
        let recv_ik_pub = hex::decode(
            "058ce5f216ca5f1177913e35d00dab628927d26391c2f591c742cb2dfb80af3a5a",
        )
        .unwrap();
        let recv_ik_priv = hex::decode(
            "381f45d29e00de5163e80e09a41bacca03dd7290c7cdee2e2ceaa66af210ab5b",
        )
        .unwrap();
        let recv_ek_priv = hex::decode(
            "c09dd84c9947f7c3011931e7ff5d8a6bae6dcebf22f60e13757e51ad4e24c97c",
        )
        .unwrap();

        let meta_cipher = hex::decode(
            "0a2012e5d6d155aab6536b69cc792b58f33489d60be0edf5744b64c8ac576655c516\
             127d6a59769393c7ebf9b48d42b6113079a52d600b4a9c1a0394554431a8e2ecc0ec\
             016d88f4258fe6a8ab02ea3149f8c9eb34ca3b16b93a76bd26fe0352fbaddc672184\
             243f121e318f7badfd1368bc4288bb46ba0794f45043028cd0c3b4033d532751babe\
             51f2c4db4defa4cbdf3f8e647a89883d3b6e13849e2b36230a1a40205fce3feb3ab1\
             594bd1cc769c87676cc483d846f4d9fc462cd33be3993d1def5760a5fbf2cbf141ef\
             e9c0d97b805ccd286f13424fb20a489f4f5ee7ead468062221059bd81dae81c1fd33\
             6c448a9bf06afe6193bf8d428e9549280a6b814a88e3b6132a37d6ee923e4f751d3b\
             1f6153ac80c56f5727a74d0adace6188c5e9357d423966b94dc264efc16cf240108f\
             f1132db97741f33692976543ae300138eacbc7c0a7e1cdaed701",
        )
        .unwrap();
        let expected_record = hex::decode(
            "0a2012e5d6d155aab6536b69cc792b58f33489d60be0edf5744b64c8ac576655c516\
             1220289e40944f4bf558560f0322d13c3184f9b10cd50786ab5d23e36fd70f295dec\
             18eacbc7c0a7e1cdaed701",
        )
        .unwrap();
        let msg_cipher = hex::decode(
            "9f7c9e4ab6126973a2fb45afddc25260a59db391c9437ee380aed649372072744d84\
             cfcd3f78e2ae038dcdd6a63a16f43cc262ca0baaa085496fcca352320e92f666296a\
             28acb22605ceecfcd019c699a7a14d3981095c46881dc6",
        )
        .unwrap();

        let mut zp = Zproto::new().unwrap();
        let meta = zp
            .decrypt_metadata(&meta_cipher, &recv_ik_pub, &recv_ik_priv, &recv_ek_priv)
            .unwrap();
        assert_eq!(meta.plaintext, b"metadata-payload-test-12345");
        assert_eq!(
            meta.session_id,
            "EuXW0VWqtlNracx5K1jzNInWC+Dt9XRLZMisV2ZVxRY="
        );
        assert_eq!(meta.sender_identity, sender_ik_pub);
        assert_eq!(meta.session_record, expected_record);

        let msg = zp.decrypt_message(&msg_cipher, &meta.session_record).unwrap();
        assert_eq!(msg, b"batch-message-chunk-hello-zalux");
    }

    #[test]
    fn tamper_resistance_rejects_modified_signature_and_ciphertexts() {
        let recv_ik_pub = hex::decode(
            "058ce5f216ca5f1177913e35d00dab628927d26391c2f591c742cb2dfb80af3a5a",
        )
        .unwrap();
        let recv_ik_priv = hex::decode(
            "381f45d29e00de5163e80e09a41bacca03dd7290c7cdee2e2ceaa66af210ab5b",
        )
        .unwrap();
        let recv_ek_priv = hex::decode(
            "c09dd84c9947f7c3011931e7ff5d8a6bae6dcebf22f60e13757e51ad4e24c97c",
        )
        .unwrap();
        let meta_cipher = hex::decode(
            "0a2012e5d6d155aab6536b69cc792b58f33489d60be0edf5744b64c8ac576655c516\
             127d6a59769393c7ebf9b48d42b6113079a52d600b4a9c1a0394554431a8e2ecc0ec\
             016d88f4258fe6a8ab02ea3149f8c9eb34ca3b16b93a76bd26fe0352fbaddc672184\
             243f121e318f7badfd1368bc4288bb46ba0794f45043028cd0c3b4033d532751babe\
             51f2c4db4defa4cbdf3f8e647a89883d3b6e13849e2b36230a1a40205fce3feb3ab1\
             594bd1cc769c87676cc483d846f4d9fc462cd33be3993d1def5760a5fbf2cbf141ef\
             e9c0d97b805ccd286f13424fb20a489f4f5ee7ead468062221059bd81dae81c1fd33\
             6c448a9bf06afe6193bf8d428e9549280a6b814a88e3b6132a37d6ee923e4f751d3b\
             1f6153ac80c56f5727a74d0adace6188c5e9357d423966b94dc264efc16cf240108f\
             f1132db97741f33692976543ae300138eacbc7c0a7e1cdaed701",
        )
        .unwrap();
        let expected_record = hex::decode(
            "0a2012e5d6d155aab6536b69cc792b58f33489d60be0edf5744b64c8ac576655c516\
             1220289e40944f4bf558560f0322d13c3184f9b10cd50786ab5d23e36fd70f295dec\
             18eacbc7c0a7e1cdaed701",
        )
        .unwrap();
        let msg_cipher = hex::decode(
            "9f7c9e4ab6126973a2fb45afddc25260a59db391c9437ee380aed649372072744d84\
             cfcd3f78e2ae038dcdd6a63a16f43cc262ca0baaa085496fcca352320e92f666296a\
             28acb22605ceecfcd019c699a7a14d3981095c46881dc6",
        )
        .unwrap();

        let mut zp = Zproto::new().unwrap();

        // Đảo 1 bit trong chữ ký XEdDSA -> phải từ chối ngay.
        let mut bad_sig = meta_cipher.clone();
        bad_sig[170] ^= 0x01;
        assert!(
            zp.decrypt_metadata(&bad_sig, &recv_ik_pub, &recv_ik_priv, &recv_ek_priv)
                .is_err()
        );

        // Đảo 1 bit trong encrypted_data -> AEAD Poly1305 tag phải bắt được.
        let mut bad_enc = meta_cipher.clone();
        bad_enc[300] ^= 0x80;
        assert!(
            zp.decrypt_metadata(&bad_enc, &recv_ik_pub, &recv_ik_priv, &recv_ek_priv)
                .is_err()
        );

        // Đảo 1 bit trong chunk tin nhắn hoặc cắt ngắn -> phải từ chối.
        let mut bad_msg = msg_cipher.clone();
        bad_msg[60] ^= 0x01;
        assert!(zp.decrypt_message(&bad_msg, &expected_record).is_err());
        assert!(zp.decrypt_message(&msg_cipher[..40], &expected_record).is_err());
    }
}
