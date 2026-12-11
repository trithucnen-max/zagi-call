//! Các hàm tiện ích dựng URL kèm tham số phiên và sinh định danh UUID thiết bị.

use crate::context::Context;
use crate::crypto::{generate_imei, get_sign_key};
use std::collections::BTreeMap;
use url::Url;

pub fn make_url(
    ctx: &Context,
    base: &str,
    params: &BTreeMap<String, String>,
    api_version: bool,
) -> crate::error::Result<String> {
    let mut url = Url::parse(base)?;
    let has_ver = url.query_pairs().any(|(k, _)| k == "zpw_ver");
    let has_type = url.query_pairs().any(|(k, _)| k == "zpw_type");
    {
        let mut q = url.query_pairs_mut();
        for (k, v) in params {
            q.append_pair(k, v);
        }
        if api_version {
            if !has_ver {
                q.append_pair("zpw_ver", &ctx.api_version.to_string());
            }
            if !has_type {
                q.append_pair("zpw_type", &ctx.api_type.to_string());
            }
        }
    }
    Ok(url.to_string())
}

pub fn signkey_for(api: &str, params: &BTreeMap<String, String>) -> String {
    get_sign_key(api, params)
}

pub fn new_imei(user_agent: &str) -> String {
    generate_imei(user_agent)
}
