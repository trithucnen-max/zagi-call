//! Các nguyên thuỷ mã hoá giao thức cho yêu cầu HTTP và sự kiện WebSocket:
//! chữ ký `signkey`, `ParamsEncryptor` (`zcid`/`encryptKey`), mã hoá/giải mã AES-CBC,
//! decryptResp, decodeEventData, generateZaloUUID, message-type map.

use crate::error::{Result, ZaloApiError};
use aes::{Aes128, Aes192, Aes256};
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use cbc::{Decryptor, Encryptor};
use rand::Rng;
use std::collections::BTreeMap;

fn zero_iv() -> [u8; 16] {
    [0u8; 16]
}

/// Compute request signature `signkey`: sort parameter keys, then `MD5("zsecure" + type + concat(values))`.
pub fn get_sign_key(api: &str, params: &BTreeMap<String, String>) -> String {
    let mut a = format!("zsecure{api}");
    for v in params.values() {
        a.push_str(v);
    }
    format!("{:x}", md5::compute(a.as_bytes()))
}

fn aes_cbc_encrypt(key_bytes: &[u8], plaintext: &[u8]) -> Vec<u8> {
    match key_bytes.len() {
        16 => Encryptor::<Aes128>::new_from_slices(key_bytes, &zero_iv())
            .expect("key/iv")
            .encrypt_padded_vec_mut::<Pkcs7>(plaintext),
        24 => Encryptor::<Aes192>::new_from_slices(key_bytes, &zero_iv())
            .expect("key/iv")
            .encrypt_padded_vec_mut::<Pkcs7>(plaintext),
        32 => Encryptor::<Aes256>::new_from_slices(key_bytes, &zero_iv())
            .expect("key/iv")
            .encrypt_padded_vec_mut::<Pkcs7>(plaintext),
        n => panic!("unsupported AES key len {n}"),
    }
}

fn aes_cbc_decrypt(key_bytes: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>> {
    if ciphertext.len() % 16 != 0 || ciphertext.is_empty() {
        return Err(ZaloApiError::Crypto("bad ciphertext length".into()));
    }
    match key_bytes.len() {
        16 => Decryptor::<Aes128>::new_from_slices(key_bytes, &zero_iv())
            .map_err(|e| ZaloApiError::Crypto(e.to_string()))?
            .decrypt_padded_vec_mut::<Pkcs7>(ciphertext)
            .map_err(|e| ZaloApiError::Crypto(format!("unpad: {e}"))),
        24 => Decryptor::<Aes192>::new_from_slices(key_bytes, &zero_iv())
            .map_err(|e| ZaloApiError::Crypto(e.to_string()))?
            .decrypt_padded_vec_mut::<Pkcs7>(ciphertext)
            .map_err(|e| ZaloApiError::Crypto(format!("unpad: {e}"))),
        32 => Decryptor::<Aes256>::new_from_slices(key_bytes, &zero_iv())
            .map_err(|e| ZaloApiError::Crypto(e.to_string()))?
            .decrypt_padded_vec_mut::<Pkcs7>(ciphertext)
            .map_err(|e| ZaloApiError::Crypto(format!("unpad: {e}"))),
        n => Err(ZaloApiError::Crypto(format!("unsupported AES key len {n}"))),
    }
}

/// Split characters of a string into even-indexed and odd-indexed halves (odd half reversed).
pub fn process_str(s: &str) -> (Vec<char>, Vec<char>) {
    let mut even = vec![];
    let mut odd = vec![];
    for (i, c) in s.chars().enumerate() {
        if i % 2 == 0 {
            even.push(c);
        } else {
            odd.push(c);
        }
    }
    (even, odd)
}

/// Generate a random hex string of length `min_len..=max_len` (default 6..12).
pub fn random_string() -> String {
    let mut rng = rand::thread_rng();
    let n: usize = 6;
    let a: usize = 12;
    let s: usize = rng.gen_range(n..=a);
    const HEX: &[u8] = b"0123456789abcdef";
    (0..s).map(|_| HEX[rng.gen_range(0..16)] as char).collect()
}

/// Encrypt UTF-8 plaintext with AES-CBC (PKCS#7, zero IV) using a UTF-8 key.
/// `out`: "hex" | "base64".
pub fn encode_aes_strkey(key_utf8: &str, message: &str, out: &str, uppercase: bool) -> Result<String> {
    let ct = aes_cbc_encrypt(key_utf8.as_bytes(), message.as_bytes());
    let s = if out == "hex" {
        hex::encode(ct)
    } else {
        B64.encode(ct)
    };
    Ok(if uppercase { s.to_uppercase() } else { s })
}

#[derive(Debug, Clone)]
pub struct ParamsEncryptor {
    pub zcid: String,
    pub zcid_ext: String,
    pub enc_ver: String,
    pub encrypt_key: String,
}

impl ParamsEncryptor {
    /// Construct request parameter encryptor (`zcid` + derived `encryptKey`, up to 3 retries).
    pub fn new(api_type: i32, imei: &str, first_launch_time: i64) -> Result<Self> {
        if imei.is_empty() {
            return Err(ZaloApiError::MissingParam("imei".into()));
        }
        let msg = format!("{api_type},{imei},{first_launch_time}");
        let mut last_err = String::new();
        for _ in 0..3 {
            let zcid = encode_aes_strkey("3FC4F0D2AB50057BCE0D90D9187A22B1", &msg, "hex", true);
            if let Ok(zcid) = zcid {
                let zcid_ext = random_string();
                if let Some(encrypt_key) = Self::derive_key(&zcid, &zcid_ext) {
                    return Ok(Self {
                        zcid,
                        zcid_ext,
                        enc_ver: "v2".into(),
                        encrypt_key,
                    });
                }
                last_err = "derive encryptKey failed".into();
            }
        }
        Err(ZaloApiError::Crypto(format!("createZcid failed: {last_err}")))
    }

    fn derive_key(zcid: &str, zcid_ext: &str) -> Option<String> {
        let n = format!("{:X}", md5::compute(zcid_ext.as_bytes()));
        let (n_even, _) = process_str(&n);
        let (a_even, a_odd) = process_str(zcid);
        if n_even.is_empty() || a_even.is_empty() || a_odd.is_empty() {
            return None;
        }
        let part1: String = n_even.iter().take(8).collect();
        let part2: String = a_even.iter().take(12).collect();
        let mut rev = a_odd.clone();
        rev.reverse();
        let part3: String = rev.iter().take(12).collect();
        Some(format!("{part1}{part2}{part3}"))
    }

    /// Deterministic ctor for tests (fixed zcid_ext).
    pub fn with_ext(api_type: i32, imei: &str, first_launch_time: i64, zcid_ext: &str) -> Result<Self> {
        let msg = format!("{api_type},{imei},{first_launch_time}");
        let zcid = encode_aes_strkey("3FC4F0D2AB50057BCE0D90D9187A22B1", &msg, "hex", true)?;
        let key = Self::derive_key(&zcid, zcid_ext).ok_or_else(|| ZaloApiError::Crypto("derive".into()))?;
        Ok(Self {
            zcid,
            zcid_ext: zcid_ext.into(),
            enc_ver: "v2".into(),
            encrypt_key: key,
        })
    }

    pub fn params(&self) -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        m.insert("zcid".into(), self.zcid.clone());
        m.insert("zcid_ext".into(), self.zcid_ext.clone());
        m.insert("enc_ver".into(), self.enc_ver.clone());
        m
    }

    /// Encrypt request JSON payload with `encryptKey` (UTF-8 key, Base64 output).
    pub fn encrypt_data(&self, json: &str) -> Result<String> {
        let ct = aes_cbc_encrypt(self.encrypt_key.as_bytes(), json.as_bytes());
        Ok(B64.encode(ct))
    }
}

/// Decrypt Base64 ciphertext using a Base64-encoded AES-CBC `secretKey` (zero IV).
/// Decrypt with a per-request `encryptKey` (UTF-8 string; len picks AES-128/192/256).
pub fn aes_cbc_decrypt_request_key(encrypt_key_utf8: &str, data_b64url: &str) -> Result<Vec<u8>> {
    let decoded_uri = urlencoding_like_decode(data_b64url);
    let ct = B64
        .decode(decoded_uri.trim())
        .map_err(|e| ZaloApiError::Crypto(e.to_string()))?;
    aes_cbc_decrypt(encrypt_key_utf8.as_bytes(), &ct)
}

/// Encrypt UTF-8 plaintext using a Base64-encoded AES-CBC `secretKey` (zero IV).
pub fn encode_aes_secret(secret_b64: &str, plaintext: &[u8]) -> Result<String> {
    let key = B64
        .decode(secret_b64.trim())
        .map_err(|e| ZaloApiError::Crypto(e.to_string()))?;
    if key.len() != 16 && key.len() != 24 && key.len() != 32 {
        // Session secret keys decode from Base64 to 16, 24, or 32 bytes; validate key length.
        if key.len() < 16 {
            return Err(ZaloApiError::Crypto("secretKey too short".into()));
        }
    }
    // Use first 16 bytes as AES-128 when longer? crypto-js handles 128/192/256 by key len.
    // We support 16/24/32 via generic: use aes crate accordingly — here implement 16-byte path
    // (zpw_enk is 16 bytes after base64 in practice). For other lens, hash-pad to 16 is NOT correct,
    // so return an explicit error on unexpected key lengths rather than silently producing invalid output.
    if key.len() != 16 {
        return Err(ZaloApiError::Crypto(format!("unsupported secretKey len {}", key.len())));
    }
    Ok(B64.encode(aes_cbc_encrypt(&key, plaintext)))
}

/// Decrypt URL-encoded Base64 ciphertext using a Base64-encoded AES-CBC `secretKey`.
pub fn decode_aes_secret(secret_b64: &str, data_b64url: &str) -> Result<String> {
    let key = B64
        .decode(secret_b64.trim())
        .map_err(|e| ZaloApiError::Crypto(e.to_string()))?;
    if key.len() != 16 {
        return Err(ZaloApiError::Crypto(format!("unsupported secretKey len {}", key.len())));
    }
    let decoded_uri = urlencoding_like_decode(data_b64url);
    let ct = B64
        .decode(decoded_uri.trim())
        .map_err(|e| ZaloApiError::Crypto(e.to_string()))?;
    let pt = aes_cbc_decrypt(&key, &ct)?;
    String::from_utf8(pt).map_err(|e| ZaloApiError::Crypto(e.to_string()))
}

fn urlencoding_like_decode(s: &str) -> String {
    // minimal percent-decode (data comes from decodeURIComponent in JS)
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v as char);
                i += 3;
                continue;
            }
        }
        out.push(b[i] as char);
        i += 1;
    }
    out
}

/// Decrypt an encrypted API response envelope: AES-CBC decode followed by JSON parse (with raw string fallback).
pub fn decrypt_resp(key: &str, data: &str) -> Result<serde_json::Value> {
    let pt = decode_aes_secret(key, data)?;
    Ok(serde_json::from_str(&pt)?)
}

/// Generate device UUID string in the format `uuidv4 + "-" + MD5(user_agent)`.
pub fn generate_imei(user_agent: &str) -> String {
    let u = uuid::Uuid::new_v4().to_string();
    let h = format!("{:x}", md5::compute(user_agent.as_bytes()));
    format!("{u}-{h}")
}

/// Map wire `msgType` string identifier to numeric client message type code.
pub fn client_message_type(msg: &str) -> i32 {
    match msg {
        "webchat" => 1,
        "chat.voice" => 31,
        "chat.photo" => 32,
        "chat.sticker" => 36,
        "chat.doodle" => 37,
        "chat.recommended" | "chat.link" => 38,
        "chat.location.new" => 43,
        "chat.video.msg" => 44,
        "share.file" => 46,
        "chat.gif" => 49,
        _ => 1,
    }
}

/// Decode realtime event payload for `encrypt == 0` (plain JSON) or `encrypt == 1` (Base64 + zlib/gzip).
pub fn decode_event_plain(encrypt: i32, data: &str) -> Result<serde_json::Value> {
    match encrypt {
        0 => Ok(serde_json::from_str(data)?),
        1 => {
            let raw = B64
                .decode(data.trim())
                .map_err(|e| ZaloApiError::Crypto(e.to_string()))?;
            let mut dec = flate2::read::ZlibDecoder::new(&raw[..]);
            let mut s = String::new();
            use std::io::Read;
            dec.read_to_string(&mut s)
                .map_err(|e| ZaloApiError::Crypto(e.to_string()))?;
            Ok(serde_json::from_str(&s)?)
        }
        _ => Err(ZaloApiError::Crypto(format!(
            "encrypt type {encrypt} needs cipherKey (AES-GCM); capture required"
        ))),
    }
}

/// AES-GCM decrypt for encrypt types 2/3: buf = iv[0..16] + aad[16..32] + ct[32..].
pub fn decrypt_gcm(_cipher_key_b64: &str, _payload_b64url: &str) -> Result<Vec<u8>> {
    // JS WebCrypto AES-GCM with 16-byte IV is non-standard; Rust aes-gcm expects 12-byte nonce.
    // Zalo uses 16-byte IV via WebCrypto. We do NOT silently truncate — return explicit error
    // until the 16-byte nonce derivation path is explicitly enabled for modes 2 and 3.
    Err(ZaloApiError::Crypto(
        "AES-GCM 16-byte IV (WebCrypto) needs lab-verified nonce mapping; see docs/protocol-map.md §2.7".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn signkey_orders_keys() {
        let mut a = BTreeMap::new();
        a.insert("b".into(), "2".into());
        a.insert("a".into(), "1".into());
        let mut b = BTreeMap::new();
        b.insert("a".into(), "1".into());
        b.insert("b".into(), "2".into());
        assert_eq!(get_sign_key("t", &a), get_sign_key("t", &b));
        assert_eq!(get_sign_key("t", &a).len(), 32);
    }

    #[test]
    fn zcid_is_deterministic() {
        let e1 = ParamsEncryptor::with_ext(30, "test-imei", 1700000000000, "abcdef123456").unwrap();
        let e2 = ParamsEncryptor::with_ext(30, "test-imei", 1700000000000, "abcdef123456").unwrap();
        assert_eq!(e1.zcid, e2.zcid);
        assert_eq!(e1.zcid.len() % 32, 0);
        assert_eq!(e1.encrypt_key.len(), 8 + 12 + 12);
    }

    #[test]
    fn secret_roundtrip() {
        // 16-byte key -> base64
        let key = B64.encode([1u8; 16]);
        let ct = encode_aes_secret(&key, b"{\"hello\":\"world\"}").unwrap();
        let pt = decode_aes_secret(&key, &ct).unwrap();
        assert_eq!(pt, "{\"hello\":\"world\"}");
    }
}
