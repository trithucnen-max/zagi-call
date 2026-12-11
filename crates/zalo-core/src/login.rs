//! Luồng lấy thông tin máy chủ (`getServerInfo`) và khôi phục/đăng nhập phiên.

use crate::context::{Context, COMPUTER_NAME};
use crate::crypto::ParamsEncryptor;
use crate::error::{Result, ZaloApiError};
use crate::utils::make_url;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct EncryptedParams {
    pub params: BTreeMap<String, String>,
    pub enk: Option<String>,
}

pub fn encrypt_params(
    ctx: &Context,
    data_json: &serde_json::Value,
    api: &str,
    encrypt: bool,
) -> Result<EncryptedParams> {
    let imei = ctx.imei.clone().unwrap_or_default();
    let mut params = BTreeMap::new();
    if !encrypt {
        if let Some(o) = data_json.as_object() {
            for (k, v) in o {
                params.insert(k.clone(), v.to_string().trim_matches('"').to_string());
            }
        }
        params.insert("type".into(), ctx.api_type.to_string());
        params.insert("client_version".into(), ctx.api_version.to_string());
        let sign = crate::crypto::get_sign_key(api, &params);
        params.insert("signkey".into(), sign);
        return Ok(EncryptedParams { params, enk: None });
    }
    let now = ctx.first_launch_ms.unwrap_or_else(chrono_like_millis);
    let encryptor = ParamsEncryptor::new(ctx.api_type, &imei, now)?;
    let json = serde_json::to_string(data_json)?;
    let enc_data = encryptor.encrypt_data(&json)?;
    for (k, v) in encryptor.params() {
        params.insert(k, v);
    }
    params.insert("params".into(), enc_data);
    params.insert("type".into(), ctx.api_type.to_string());
    params.insert("client_version".into(), ctx.api_version.to_string());
    let sign = crate::crypto::get_sign_key(api, &params);
    params.insert("signkey".into(), sign);
    Ok(EncryptedParams {
        params,
        enk: Some(encryptor.encrypt_key),
    })
}

fn chrono_like_millis() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Build `getLoginInfo` endpoint URL (caller performs the authenticated HTTP GET request).
pub fn get_login_info_url(ctx: &Context, enc: &EncryptedParams) -> Result<String> {
    let mut p = enc.params.clone();
    p.insert("nretry".into(), "0".into());
    make_url(ctx, "https://wpa.chat.zalo.me/api/login/getLoginInfo", &p, true)
}

/// Build `getServerInfo` URL — note `apiVersion=false` in JS.
pub fn get_server_info_url(ctx: &Context, signkey: &str) -> Result<String> {
    let mut p = BTreeMap::new();
    p.insert("imei".into(), ctx.imei.clone().unwrap_or_default());
    p.insert("type".into(), ctx.api_type.to_string());
    p.insert("client_version".into(), ctx.api_version.to_string());
    p.insert("computer_name".into(), COMPUTER_NAME.into());
    p.insert("signkey".into(), signkey.into());
    make_url(ctx, "https://wpa.chat.zalo.me/api/login/getServerInfo", &p, false)
}

pub fn server_signkey(ctx: &Context) -> String {
    server_signkey_for(ctx, COMPUTER_NAME)
}

pub fn server_signkey_for(ctx: &Context, computer_name: &str) -> String {
    let mut m = BTreeMap::new();
    m.insert("imei".into(), ctx.imei.clone().unwrap_or_default());
    m.insert("type".into(), ctx.api_type.to_string());
    m.insert("client_version".into(), ctx.api_version.to_string());
    m.insert("computer_name".into(), computer_name.into());
    crate::crypto::get_sign_key("getserverinfo", &m)
}

pub fn login_data_payload(ctx: &Context) -> serde_json::Value {
    serde_json::json!({
        "computer_name": COMPUTER_NAME,
        "imei": ctx.imei.clone().unwrap_or_default(),
        "language": ctx.language,
        "ts": chrono_like_millis(),
    })
}

pub fn ensure_session(ctx: &Context) -> Result<()> {
    if ctx.is_session() {
        Ok(())
    } else {
        Err(ZaloApiError::Message("chưa login: thiếu secretKey (zpw_enk)".into()))
    }
}
