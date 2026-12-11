use std::collections::BTreeMap;
use zalo_core::crypto::{decode_event_plain, get_sign_key, ParamsEncryptor};

#[test]
fn signkey_matches_js_semantics() {
    // getSignKey("getserverinfo", {imei,type,client_version,computer_name}) — order-independent
    let mut m = BTreeMap::new();
    m.insert("client_version".into(), "685".into());
    m.insert("computer_name".into(), "Web".into());
    m.insert("imei".into(), "test-imei".into());
    m.insert("type".into(), "30".into());
    let s = get_sign_key("getserverinfo", &m);
    assert_eq!(s.len(), 32);
    assert!(s.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn encrypt_params_shape() {
    let e = ParamsEncryptor::with_ext(30, "test-imei", 1700000000000, "abcdef123456").unwrap();
    let p = e.params();
    assert!(p.contains_key("zcid"));
    assert!(p.contains_key("zcid_ext"));
    assert_eq!(p["enc_ver"], "v2");
    let enc = e.encrypt_data(r#"{"computer_name":"Web"}"#).unwrap();
    assert!(!enc.is_empty());
}

#[test]
fn vectors_match_zca_js() {
    // Reference test vectors for parameter encryption and key derivation. Do not change.
    let e = zalo_core::crypto::ParamsEncryptor::with_ext(30, "test-imei", 1700000000000, "abcdef123456").unwrap();
    assert_eq!(e.zcid, "D030581B24D15348598F1FC1D1CE6BDF7786AACE1A11883E6084878E9DC9FEED");
    assert_eq!(e.encrypt_key, "9E2FEF15D3512D54581CDE9DE740E81A");
    let mut m = BTreeMap::new();
    m.insert("client_version".into(), "685".into());
    m.insert("computer_name".into(), "Web".into());
    m.insert("imei".into(), "test-imei".into());
    m.insert("type".into(), "30".into());
    assert_eq!(
        zalo_core::crypto::get_sign_key("getserverinfo", &m),
        "3aed78caa4187af079a4d121dd0784d1"
    );
    let key = "AQEBAQEBAQEBAQEBAQEBAQ==";
    let ct = zalo_core::crypto::encode_aes_secret(key, b"{\"hello\":\"world\"}").unwrap();
    assert_eq!(ct, "leW9pWTqEOYQ4sS4VQE1L/3lfqtPWVIZxfX2fygOzAY=");
    let pt = zalo_core::crypto::decode_aes_secret(key, &ct).unwrap();
    assert_eq!(pt, "{\"hello\":\"world\"}");
}

#[test]
fn event_plain_types() {
    let v = decode_event_plain(0, r#"{"a":1}"#).unwrap();
    assert_eq!(v["a"], 1);
    // encrypt==2/3 must error until lab verifies AES-GCM nonce mapping
    assert!(decode_event_plain(2, "e30=").is_err());
}
