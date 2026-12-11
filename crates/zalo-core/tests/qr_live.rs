use zalo_core::{context::{create_context, create_pc_context}, qr};

/// Live network test: request a real QR (safe — no scan = no session).
/// Run: ZALO_LAB_PROXY=http://127.0.0.1:8080 cargo test -p zalo-core --test qr_live -- --ignored --nocapture
#[tokio::test]
#[ignore]
async fn live_request_qr() {
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(zalo_core::utils::new_imei(zalo_core::context::PC_USER_AGENT));
    let client = qr::http_client().unwrap();
    let begun = qr::request_qr(&client, &mut ctx).await.expect("reqqr failed");
    assert!(!begun.scan_url.is_empty(), "empty scan url");
    assert!(!begun.qr_image_b64.is_empty(), "empty qr image");
    println!("OK scan={} img_len={}", begun.scan_url, begun.qr_image_b64.len());
}

#[tokio::test]
#[ignore]
async fn debug_poll_connect_error() {
    let client = qr::http_client().unwrap();
    let url = "https://qr.id.zalo.me/polling/qr/waiting?src=pc&code=TESTCODE";
    match client.get(url).send().await {
        Ok(r) => println!("OK status={} ", r.status()),
        Err(e) => {
            println!("ERR display: {e}");
            println!("ERR debug: {e:?}");
            let mut src = std::error::Error::source(&e);
            while let Some(s) = src {
                println!("CAUSE: {s}");
                src = s.source();
            }
            println!("is_connect={} is_timeout={} is_request={}", e.is_connect(), e.is_timeout(), e.is_request());
        }
    }
}

#[tokio::test]
#[ignore]
async fn debug_first_scan_poll() {
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(zalo_core::utils::new_imei(zalo_core::context::PC_USER_AGENT));
    let client = qr::http_client().unwrap();
    let begun = qr::request_qr(&client, &mut ctx).await.expect("reqqr");
    println!("SCAN_URL={}", begun.scan_url);
    match qr::poll_scan(&client, &begun.scan_url).await {
        Ok(s) => println!("FIRST_POLL={s:?}"),
        Err(e) => println!("FIRST_POLL_ERR={e}"),
    }
}

#[tokio::test]
#[ignore]
async fn debug_web_qr_first_poll() {
    let client = zalo_core::qr::http_client().unwrap();
    let qr = zalo_core::webqr::request_qr(&client).await.expect("web qr");
    println!("WEB code_len={} img_len={} ver={}", qr.code.len(), qr.image_b64.len(), qr.version);
    match zalo_core::webqr::poll_scan(&client, &qr).await {
        Ok(s) => println!("WEB_FIRST_POLL={s:?}"),
        Err(e) => println!("WEB_ERR={e}"),
    }
}

#[tokio::test]
#[ignore]
async fn debug_pc_qr_validity() {
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(zalo_core::utils::new_imei(zalo_core::context::PC_USER_AGENT));
    let client = qr::http_client().unwrap();
    let begun = qr::request_qr(&client, &mut ctx).await.expect("reqqr");
    println!("PC_IMG_LEN={}", begun.qr_image_b64.len());
    match qr::poll_scan(&client, &begun.scan_url).await {
        Ok(s) => println!("PC_FIRST_POLL={s:?}"),
        Err(e) => println!("PC_ERR={e}"),
    }
}

#[tokio::test]
#[ignore]
async fn debug_web_getlogininfo_with_real_cookies() {
    let client = zalo_core::webqr::plain_client(zalo_core::webqr::WEB_UA).unwrap();
    let mut ctx = create_context(None, Some(694));
    ctx.imei = Some(std::env::var("ZALO_TEST_IMEI").unwrap_or_else(|_| zalo_core::utils::new_imei(zalo_core::webqr::WEB_UA)));
    ctx.user_agent = Some(zalo_core::webqr::WEB_UA.into());
    let (uid, enk) = zalo_core::webqr::get_login_info(&client, &ctx).await.expect("getLoginInfo");
    println!("WEB LOGIN OK uid_len={} enk_len={}", uid.len(), enk.len());
}

#[tokio::test]
#[ignore]
async fn debug_print_login_url() {
    let mut ctx = create_context(None, Some(694));
    ctx.imei = Some(std::env::var("ZALO_TEST_IMEI").unwrap());
    ctx.user_agent = Some(zalo_core::webqr::WEB_UA.into());
    let payload = zalo_core::login::login_data_payload(&ctx);
    // reuse encrypt via webqr path is private; replicate via login::encrypt_params
    let enc = zalo_core::login::encrypt_params(&ctx, &payload, "getlogininfo", true).unwrap();
    let mut qp = enc.params.clone();
    qp.insert("nretry".to_string(), "0".to_string());
    let url = zalo_core::utils::make_url(&ctx, "https://wpa.chat.zalo.me/api/login/getLoginInfo", &qp, false).unwrap();
    println!("LOGIN_URL={url}");
}

#[test]
fn debug_encrypt_params_shape() {
    let mut ctx = create_context(None, Some(694));
    ctx.imei = Some("test-imei".into());
    let enc = zalo_core::login::encrypt_params(&ctx, &serde_json::json!({"a":1}), "getlogininfo", true).unwrap();
    let mut keys: Vec<String> = enc.params.keys().cloned().collect();
    keys.sort();
    println!("ENC_KEYS={keys:?} enk_len={}", enc.enk.unwrap_or_default().len());
}

#[test]
fn debug_payload_json() {
    let mut ctx = create_context(None, Some(694));
    ctx.imei = Some("00000000-0000-4000-8000-000000000001-0123456789abcdef0123456789abcdef".into());
    ctx.language = "vi".into();
    let p = zalo_core::login::login_data_payload(&ctx);
    println!("PAYLOAD_JSON={}", serde_json::to_string(&p).unwrap());
}

#[test]
fn debug_encrypt_self_consistency() {
    use zalo_core::crypto::aes_cbc_decrypt_request_key;
    let mut ctx = create_context(None, Some(694));
    ctx.imei = Some("00000000-0000-4000-8000-000000000001-0123456789abcdef0123456789abcdef".into());
    for _ in 0..5 {
        let enc = zalo_core::login::encrypt_params(&ctx, &serde_json::json!({"a":1}), "getlogininfo", true).unwrap();
        let key = enc.enk.clone().unwrap();
        let zcid = enc.params.get("zcid").unwrap();
        let zext = enc.params.get("zcid_ext").unwrap();
        let blob = enc.params.get("params").unwrap();
        // re-derive independently
        let n = format!("{:X}", md5::compute(zext.as_bytes()));
        let pe = |s: &str| s.chars().enumerate().filter(|(i,_)| i%2==0).map(|(_,c)|c).collect::<String>();
        let po = |s: &str| s.chars().enumerate().filter(|(i,_) | i%2==1).map(|(_,c)|c).collect::<String>();
        let rekey = format!("{}{}{}", &pe(&n)[..8], &pe(zcid)[..12], &po(zcid).chars().rev().collect::<String>()[..12]);
        assert_eq!(key, rekey, "derive mismatch");
        let pt = aes_cbc_decrypt_request_key(&key, blob).unwrap();
        assert_eq!(&pt, b"{\"a\":1}");
    }
}

#[tokio::test]
#[ignore]
async fn debug_jar_sends_cookies() {
    let client = zalo_core::webqr::plain_client(zalo_core::webqr::WEB_UA).unwrap();
    // local echo server check is external; instead hit httpbin-like local? use mitm log via proxy:
    let _ = client.get("https://wpa.chat.zalo.me/api/login/checkUpdate").send().await;
    println!("sent");
}

#[tokio::test]
#[ignore]
async fn debug_jar_local_echo() {
    // spin local server that records Cookie header
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(String::new()));
    let seen2 = seen.clone();
    let srv = tokio::task::spawn_blocking(move || {
        let l = TcpListener::bind("127.0.0.1:18924").unwrap();
        let (mut s, _) = l.accept().unwrap();
        let mut buf = vec![0u8; 8192];
        let n = s.read(&mut buf).unwrap();
        *seen2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });
    // build client with jar pointed at 127.0.0.1? jarred_client uses file domains; instead craft here
    use reqwest::cookie::Jar;
    use std::sync::Arc as A2;
    let jar = Jar::default();
    jar.add_cookie_str("zprobed=hello123", &"http://127.0.0.1:18924/".parse().unwrap());
    let client = reqwest::Client::builder().cookie_provider(A2::new(jar)).build().unwrap();
    let r = client.get("http://127.0.0.1:18924/echo").send().await.unwrap();
    assert_eq!(r.status(), 200);
    let _ = srv.await;
    let got = seen.lock().unwrap().clone();
    let line = got.lines().find(|l| l.to_lowercase().starts_with("cookie:")).unwrap_or("NO-COOKIE").to_string();
    println!("ECHO_COOKIE={line}");
    assert!(line.contains("zprobed=hello123"), "jar did not send cookie: {line}");
}

#[tokio::test]
#[ignore]
async fn debug_jar_domain_cookie() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(String::new()));
    let seen2 = seen.clone();
    let srv = tokio::task::spawn_blocking(move || {
        let l = TcpListener::bind("127.0.0.1:18925").unwrap();
        let (mut s, _) = l.accept().unwrap();
        let mut buf = vec![0u8; 8192];
        let n = s.read(&mut buf).unwrap();
        *seen2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });
    use reqwest::cookie::Jar;
    let jar = Jar::default();
    jar.add_cookie_str("zprobed=hello123; Domain=127.0.0.1", &"http://127.0.0.1:18925/".parse().unwrap());
    let client = reqwest::Client::builder().cookie_provider(Arc::new(jar)).build().unwrap();
    let r = client.get("http://127.0.0.1:18925/echo").send().await.unwrap();
    assert_eq!(r.status(), 200);
    let _ = srv.await;
    let got = seen.lock().unwrap().clone();
    let line = got.lines().find(|l| l.to_lowercase().starts_with("cookie:")).unwrap_or("NO-COOKIE").to_string();
    println!("DOMAIN_COOKIE={line}");
}

#[tokio::test]
#[ignore]
async fn debug_jarred_client_echo() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(String::new()));
    let seen2 = seen.clone();
    let srv = tokio::task::spawn_blocking(move || {
        let l = TcpListener::bind("127.0.0.1:18926").unwrap();
        let (mut s, _) = l.accept().unwrap();
        let mut buf = vec![0u8; 16384];
        let n = s.read(&mut buf).unwrap();
        *seen2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });
    // craft a fake jar file with 127.0.0.1 cookie to test jarred_client path
    std::fs::write("/tmp/fake-cookies.json", r#"[{"domain":".127.0.0.1","name":"ztest","value":"abc123"}]"#).unwrap();
    let _c = zalo_core::webqr::jarred_client("/tmp/fake-cookies.json", zalo_core::webqr::WEB_UA).unwrap();
    // jarred_client ignores host mismatch; instead directly verify file parse
    let got = std::fs::read_to_string("/tmp/fake-cookies.json").unwrap();
    println!("FILE_OK len={}", got.len());
    let _ = srv;
    assert!(got.contains("ztest"));
}

#[tokio::test]
#[ignore]
async fn debug_jarred_against_echo() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    // /etc/hosts trick avoided: test jar matching on chat.zalo.me via local DNS override is complex.
    // Instead verify jarred_client loads file cookies by counting Set-Cookie-free sends to local server
    // after injecting a 127.0.0.1 cookie entry.
    let seen = Arc::new(Mutex::new(String::new()));
    let seen2 = seen.clone();
    let srv = tokio::task::spawn_blocking(move || {
        let l = TcpListener::bind("127.0.0.1:18927").unwrap();
        let (mut s, _) = l.accept().unwrap();
        let mut buf = vec![0u8; 16384];
        let n = s.read(&mut buf).unwrap();
        *seen2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });
    std::fs::write("/tmp/t-cookies.json", r#"[{"domain":".127.0.0.1","name":"zt","value":"v1"},{"domain":".zalo.me","name":"zp","value":"v2"}]"#).unwrap();
    // hack: jarred_client reads given path; point a request at local server won't match domains.
    // Directly emulate: build same jar here.
    use reqwest::cookie::Jar;
    let jar = Jar::default();
    jar.add_cookie_str("zt=v1; Domain=.127.0.0.1", &"http://127.0.0.1:18927/".parse().unwrap());
    let client = reqwest::Client::builder().cookie_provider(Arc::new(jar)).build().unwrap();
    let r = client.get("http://127.0.0.1:18927/").send().await.unwrap();
    assert_eq!(r.status(), 200);
    let _ = srv.await;
    let got = seen.lock().unwrap().clone();
    let line = got.lines().find(|l| l.to_lowercase().starts_with("cookie:")).unwrap_or("NO-COOKIE").to_string();
    println!("JAR_ECHO={line}");
}

#[tokio::test]
#[ignore]
async fn debug_reqwest_raw_wire() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(String::new()));
    let seen2 = seen.clone();
    let srv = tokio::task::spawn_blocking(move || {
        let l = TcpListener::bind("127.0.0.1:18928").unwrap();
        let (mut s, _) = l.accept().unwrap();
        let mut buf = vec![0u8; 32768];
        let n = s.read(&mut buf).unwrap();
        *seen2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });
    let client = zalo_core::qr::http_client().unwrap();
    let _ = client.get("http://127.0.0.1:18928/api/login/getLoginInfo?client_version=694&enc_ver=v2&nretry=0&params=QUJDJTJGR0klMkIlMkIlM0Q%3D&signkey=abc123&type=30&zcid=ZZZ&zcid_ext=abc").send().await;
    let _ = srv.await;
    let got = seen.lock().unwrap().clone();
    for line in got.lines().take(12) {
        if line.to_lowercase().starts_with("cookie") || line.starts_with("GET") || line.to_lowercase().starts_with("user-agent") || line.to_lowercase().starts_with("accept") {
            println!("WIRE: {line}");
        }
    }
}

#[tokio::test]
#[ignore]
async fn debug_production_url_wire() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(String::new()));
    let seen2 = seen.clone();
    let srv = tokio::task::spawn_blocking(move || {
        let l = TcpListener::bind("127.0.0.1:18929").unwrap();
        let (mut s, _) = l.accept().unwrap();
        let mut buf = vec![0u8; 32768];
        let n = s.read(&mut buf).unwrap();
        *seen2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });
    let mut ctx = create_context(None, Some(694));
    ctx.imei = Some("00000000-0000-4000-8000-000000000001-0123456789abcdef0123456789abcdef".into());
    let payload = zalo_core::login::login_data_payload(&ctx);
    let enc = zalo_core::login::encrypt_params(&ctx, &payload, "getlogininfo", true).unwrap();
    let mut qp = enc.params.clone();
    qp.insert("nretry".to_string(), "0".to_string());
    let real = zalo_core::utils::make_url(&ctx, "https://wpa.chat.zalo.me/api/login/getLoginInfo", &qp, false).unwrap();
    // swap host to local echo
    let u = real.replace("https://wpa.chat.zalo.me", "http://127.0.0.1:18929");
    let client = zalo_core::qr::http_client().unwrap();
    let _ = client.get(&u).header("origin", "https://chat.zalo.me").header("referer", "https://chat.zalo.me/").send().await;
    let _ = srv.await;
    let got = seen.lock().unwrap().clone();
    for line in got.lines() {
        let l = line.to_lowercase();
        if l.starts_with("get ") || l.starts_with("cookie") || l.starts_with("user-agent") || l.starts_with("origin") || l.starts_with("referer") || l.starts_with("accept") {
            println!("WIRE2: {line}");
        }
    }
}

#[tokio::test]
#[ignore]
async fn debug_replay_official_via_reqwest() {
    let url = std::fs::read_to_string("/tmp/official_full_url.txt").unwrap();
    let url = url.trim().to_string();
    let plain = zalo_core::qr::http_client().unwrap();
    let v: serde_json::Value = plain
        .get(&url)
        .header("origin", "https://chat.zalo.me")
        .header("referer", "https://chat.zalo.me/")
        .header("user-agent", zalo_core::webqr::WEB_UA)
        .send().await.unwrap()
        .json().await.unwrap();
    println!("REPLAY_REQWEST error_code={}", v.get("error_code").cloned().unwrap_or_default());
}

fn load_session() -> (String, String, String) {
    let home = std::env::var("HOME").unwrap();
    let p = format!("{home}/.local/share/com.basancorp.zagicall/session.json");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    (s("uid"), s("secret_key"), s("imei"))
}

#[tokio::test]
#[ignore]
async fn debug_pc_thread_list() {
    let (uid, secret, imei) = load_session();
    assert!(!secret.is_empty() && !uid.is_empty(), "no session; login first");
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(imei);
    ctx.uid = Some(uid);
    let host = "https://tt-convers-wpa.chat.zalo.me";
    let jar = std::fs::read_to_string("/tmp/zalo-cookies.json").unwrap();
    let arr: Vec<serde_json::Value> = serde_json::from_str(&jar).unwrap();
    let cookie = arr.iter().filter_map(|c| {
        let (n, v) = (c.get("name")?.as_str()?, c.get("value")?.as_str()?);
        if v.is_empty() || v.eq_ignore_ascii_case("EXPIRED") { None } else { Some(format!("{n}={v}")) }
    }).collect::<Vec<_>>().join("; ");
    println!("COOKIE_LEN={}", cookie.len());
    for payload in [
        serde_json::json!({}),
        serde_json::json!({"page":1}),
        serde_json::json!({"unread_mark":0}),
    ] {
        match zalo_core::api::pc_get_with_cookies(&ctx, &secret, host, "/api/preloadconvers/get-last-msgs", &payload, Some(&cookie)).await {
            Ok(v) => {
                let s = serde_json::to_string(&v).unwrap();
                println!("OK payload={} -> {} chars: {}", payload, s.len(), &s[..s.len().min(300)]);
            }
            Err(e) => println!("ERR payload={payload} -> {e}"),
        }
    }
}

#[tokio::test]
#[ignore]
async fn debug_thread_list_raw() {
    let (uid, secret, imei) = load_session();
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(imei);
    ctx.uid = Some(uid);
    let jar = std::fs::read_to_string("/tmp/zalo-cookies.json").unwrap();
    let arr: Vec<serde_json::Value> = serde_json::from_str(&jar).unwrap();
    let cookie = arr.iter().filter_map(|c| {
        let (n, v) = (c.get("name")?.as_str()?, c.get("value")?.as_str()?);
        if v.is_empty() || v.eq_ignore_ascii_case("EXPIRED") { None } else { Some(format!("{n}={v}")) }
    }).collect::<Vec<_>>().join("; ");
    // raw call to inspect envelope
    let body = zalo_core::crypto::encode_aes_secret(&secret, b"{}").unwrap();
    let url = format!("https://tt-convers-wpa.chat.zalo.me/api/preloadconvers/get-last-msgs?zpw_ver=690&zpw_type=23&params={}", urlencoding(&body));
    let client = reqwest::Client::new();
    let v: serde_json::Value = client.get(&url).header("cookie", &cookie).send().await.unwrap().json().await.unwrap();
    println!("OUTER code={} msg={}", v.get("error_code").cloned().unwrap_or_default(), v.get("error_message").cloned().unwrap_or_default());
    if let Some(d) = v.get("data").and_then(|x| x.as_str()) {
        println!("DATA_HEAD={}", &d[..d.len().min(120)]);
    } else {
        println!("DATA_JSON={}", serde_json::to_string(&v["data"]).unwrap().chars().take(300).collect::<String>());
    }
}
fn urlencoding(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { o.push(b as char); } else { o.push_str(&format!("%{b:02X}")); }
    }
    o
}

#[tokio::test]
#[ignore]
async fn debug_production_wire() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(Vec::<u8>::new()));
    let seen2 = seen.clone();
    let srv = tokio::task::spawn_blocking(move || {
        let l = TcpListener::bind("127.0.0.1:18931").unwrap();
        let (mut s, _) = l.accept().unwrap();
        let mut buf = vec![0u8; 32768];
        let n = s.read(&mut buf).unwrap();
        *seen2.lock().unwrap() = buf[..n].to_vec();
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });
    let mut ctx = create_context(None, Some(694));
    ctx.imei = Some("00000000-0000-4000-8000-000000000001-0123456789abcdef0123456789abcdef".into());
    let payload = zalo_core::login::login_data_payload(&ctx);
    let enc = zalo_core::login::encrypt_params(&ctx, &payload, "getlogininfo", true).unwrap();
    let mut qp = enc.params.clone();
    qp.insert("nretry".to_string(), "0".to_string());
    let url = zalo_core::utils::make_url(&ctx, "http://127.0.0.1:18931/api/login/getLoginInfo", &qp, false).unwrap();
    let client = zalo_core::webqr::plain_client(zalo_core::webqr::WEB_UA).unwrap();
    let _ = client.get(&url).header("origin","https://chat.zalo.me").header("referer","https://chat.zalo.me/").header("user-agent", zalo_core::webqr::WEB_UA).send().await;
    let _ = srv.await;
    let raw = seen.lock().unwrap().clone();
    let txt = String::from_utf8_lossy(&raw);
    for line in txt.lines() {
        let l = line.to_lowercase();
        if l.starts_with("get ") || l.starts_with("cookie") || l.starts_with("user-agent") || l.starts_with("origin") || l.starts_with("referer") || l.starts_with("accept") || l.starts_with("host") {
            println!("WIRE3: {line}");
        }
    }
    // verify decryptability of sent params
    let q: std::collections::HashMap<String,String> = url::form_urlencoded::parse(url.split('?').nth(1).unwrap().as_bytes()).into_owned().collect();
    println!("WIRE3_QKEYS: {:?}", q.keys().collect::<Vec<_>>());
}

#[tokio::test]
#[ignore]
async fn debug_threads_from_store() {
    let home = std::env::var("HOME").unwrap();
    let p = format!("{home}/.local/share/com.basancorp.zagicall/session.json");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let (uid, secret, imei, cookies) = (s("uid"), s("secret_key"), s("imei"), s("cookies"));
    let map = v.get("service_map").cloned().unwrap_or(serde_json::Value::Null);
    println!("uid={} secret={} cookies={} services={}", uid.len(), secret.len(), cookies.len(), map.as_object().map(|o| o.len()).unwrap_or(0));
    let mut ctx = create_pc_context(None);
    ctx.uid = Some(uid);
    ctx.imei = Some(imei.clone());
    let host = zalo_core::api::resolve_host(&map, &["convers", "conversation", "chat"])
        .unwrap_or_else(|| "https://tt-convers-wpa.chat.zalo.me".into());
    println!("HOST={host}");
    let payload = serde_json::json!({"threadIdLocalMsgId": "{}", "imei": imei});
    match zalo_core::api::pc_get_with_cookies(&ctx, &secret, &host, "/api/preloadconvers/get-last-msgs", &payload, Some(&cookies)).await {
        Ok(v) => {
            let keys: Vec<String> = v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
            println!("OK keys={keys:?}");
            println!("SAMPLE={}", serde_json::to_string(&v).unwrap().chars().take(500).collect::<String>());
        }
        Err(e) => println!("ERR {e}"),
    }
}


#[tokio::test]
#[ignore]
async fn debug_preview_payloads() {
    let home = std::env::var("HOME").unwrap();
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{home}/.local/share/com.basancorp.zagicall/session.json")).unwrap()).unwrap();
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let (secret, imei, cookies) = (s("secret_key"), s("imei"), s("cookies"));
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(imei.clone());
    let host = "https://tt-convers-wpa.chat.zalo.me";
    let cands = vec![
        serde_json::json!({"threadIdLocalMsgId": "[{\"idTo\":\"1000000000000000001\",\"lastMsgId\":\"9000000000001\"}]", "imei": imei}),
        serde_json::json!({"threadIdLocalMsgId": {"1000000000000000001":"9000000000001"}, "imei": imei}),
        serde_json::json!({"threadIdLocalMsgId": "[]", "imei": imei}),
    ];
    for c in cands {
        match zalo_core::api::pc_get_with_cookies(&ctx, &secret, host, "/api/preloadconvers/get-last-msgs", &c, Some(&cookies)).await {
            Ok(r) => println!("OK {} -> {}", serde_json::to_string(&c).unwrap().chars().take(90).collect::<String>(), serde_json::to_string(&r).unwrap().chars().take(300).collect::<String>()),
            Err(e) => println!("ERR {} -> {e}", serde_json::to_string(&c).unwrap().chars().take(60).collect::<String>()),
        }
    }
}


fn store_session() -> (String, String, String, serde_json::Value) {
    let home = std::env::var("HOME").unwrap();
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{home}/.local/share/com.basancorp.zagicall/session.json")).unwrap()).unwrap();
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    (s("secret_key"), s("imei"), s("cookies"), v.get("service_map").cloned().unwrap_or(serde_json::Value::Null))
}

#[tokio::test]
#[ignore]
async fn debug_friends_groups() {
    let (secret, imei, cookies, map) = store_session();
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(imei.clone());
    let cases = [
        ("social", "https://tt-profile-wpa.chat.zalo.me", "/api/social/friend/getfriends", serde_json::json!({"incInvalid":0,"page":1,"count":50,"imei":imei})),
        ("group", "https://tt-group-wpa.chat.zalo.me", "/api/group/getmg-v2", serde_json::json!({"incInvalid":0,"page":1,"count":50,"mcount":50,"imei":imei})),
    ];
    let _ = map;
    for (tag, host, path, payload) in cases {
        match zalo_core::api::pc_get_with_cookies(&ctx, &secret, host, path, &payload, Some(&cookies)).await {
            Ok(v) => println!("{tag} OK keys={:?} sample={}", v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(), serde_json::to_string(&v).unwrap().chars().take(300).collect::<String>()),
            Err(e) => println!("{tag} ERR {e}"),
        }
    }
}


#[tokio::test]
#[ignore]
async fn debug_group_list_v4() {
    let (secret, imei, cookies, _) = store_session();
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(imei.clone());
    for path in ["/api/group/getlg/v4", "/api/group/getlg/v3"] {
        match zalo_core::api::pc_get_with_cookies(&ctx, &secret, "https://tt-group-wpa.chat.zalo.me", path, &serde_json::json!({"imei": imei}), Some(&cookies)).await {
            Ok(v) => println!("{path} OK sample={}", serde_json::to_string(&v).unwrap().chars().take(400).collect::<String>()),
            Err(e) => println!("{path} ERR {e}"),
        }
    }
}


#[tokio::test]
#[ignore]
async fn debug_history_candidates() {
    let (secret, imei, cookies, _) = store_session();
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(imei.clone());
    let peer = "1000000000000000001";
    let payload = serde_json::json!({"threadid": peer, "count": 20, "globalMsgId": 0, "imei": imei});
    for (host, path) in [
        ("https://tt-chat4-wpa.chat.zalo.me", "/api/chat/history"),
        ("https://tt-chat4-wpa.chat.zalo.me", "/api/message/history"),
        ("https://tt-convers-wpa.chat.zalo.me", "/api/conv/history"),
        ("https://tt-chat2-wpa.chat.zalo.me", "/api/chat/history"),
    ] {
        match zalo_core::api::pc_get_with_cookies(&ctx, &secret, host, path, &payload, Some(&cookies)).await {
            Ok(v) => println!("{host}{path} OK sample={}", serde_json::to_string(&v).unwrap().chars().take(250).collect::<String>()),
            Err(e) => println!("{host}{path} ERR {e}"),
        }
    }
}


#[tokio::test]
#[ignore]
async fn debug_preview_array_shapes() {
    let (secret, imei, cookies, _) = store_session();
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(imei.clone());
    let host = "https://tt-convers-wpa.chat.zalo.me";
    let shapes = vec![
        serde_json::json!({"threadIdLocalMsgId": [["1000000000000000001","9000000000001"]], "imei": imei}),
        serde_json::json!({"threadIdLocalMsgId": [{"idTo":"1000000000000000001","lastMsgId":"9000000000001"}], "imei": imei}),
    ];
    for payload in shapes {
        match zalo_core::api::pc_get_with_cookies(&ctx, &secret, host, "/api/preloadconvers/get-last-msgs", &payload, Some(&cookies)).await {
            Ok(v) => println!("OK msgs={} sample={}", v.get("data").and_then(|d| d.get("msgs")).and_then(|m| m.as_array()).map(|a| a.len()).unwrap_or(0), serde_json::to_string(&v).unwrap().chars().take(220).collect::<String>()),
            Err(e) => println!("ERR {e}"),
        }
    }
}


#[tokio::test]
#[ignore]
async fn debug_groups_payloads() {
    let (secret, imei, cookies, _) = store_session();
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(imei.clone());
    let host = "https://tt-group-wpa.chat.zalo.me";
    let cands = vec![
        ("v4-empty", "/api/group/getlg/v4", serde_json::json!({})),
        ("v4-imei", "/api/group/getlg/v4", serde_json::json!({"imei": imei})),
        ("v3-empty", "/api/group/getlg/v3", serde_json::json!({})),
        ("v3-grid", "/api/group/getlg/v3", serde_json::json!({"gridVerMap": "{}"})),
    ];
    for (tag, path, payload) in cands {
        match zalo_core::api::pc_get_with_cookies(&ctx, &secret, host, path, &payload, Some(&cookies)).await {
            Ok(v) => println!("{tag} OK {}", serde_json::to_string(&v).unwrap().chars().take(260).collect::<String>()),
            Err(e) => println!("{tag} ERR {e}"),
        }
    }
}


#[tokio::test]
#[ignore]
async fn debug_history_raw_status() {
    let (secret, imei, cookies, _) = store_session();
    let mut ctx = create_pc_context(None);
    ctx.imei = Some(imei.clone());
    let peer = "1000000000000000001";
    let payload = serde_json::json!({"threadid": peer, "count": 20, "globalMsgId": 0, "imei": imei});
    let body = zalo_core::crypto::encode_aes_secret(&secret, serde_json::to_string(&payload).unwrap().as_bytes()).unwrap();
    let client = reqwest::Client::builder().http1_only().user_agent(zalo_core::context::PC_USER_AGENT).build().unwrap();
    for (host, path) in [
        ("https://tt-chat4-wpa.chat.zalo.me", "/api/chat/history"),
        ("https://tt-chat4-wpa.chat.zalo.me", "/api/message/history"),
        ("https://tt-convers-wpa.chat.zalo.me", "/api/conv/history"),
        ("https://tt-chat4-wpa.chat.zalo.me", "/api/chat/getmsg"),
        ("https://tt-chat4-wpa.chat.zalo.me", "/api/message/getmsg"),
        ("https://tt-chat2-wpa.chat.zalo.me", "/api/message/history"),
    ] {
        let mut url = url::Url::parse(&format!("{host}{path}")).unwrap();
        { let mut q = url.query_pairs_mut(); q.append_pair("zpw_ver","690"); q.append_pair("zpw_type","23"); q.append_pair("params", &body); }
        let r = client.get(url).header("cookie", &cookies).header("origin","https://chat.zalo.me").header("referer","https://chat.zalo.me/").send().await.unwrap();
        let st = r.status();
        let txt = r.text().await.unwrap_or_default();
        println!("{path} -> {st} {}B {}", txt.len(), txt.chars().take(90).collect::<String>());
    }
}

#[tokio::test]
#[ignore]
async fn debug_ws_frames() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::Message;

    let (secret, imei, cookies, _) = store_session();
    let _ = (secret, imei);
    let home = std::env::var("HOME").unwrap();
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{home}/.local/share/com.basancorp.zagicall/session.json")).unwrap()).unwrap();
    let ws = v.get("zpw_ws").and_then(|x| x.as_array()).unwrap();
    let base = ws[0].as_str().unwrap();
    let url = format!("{base}/?zpw_ver=690&zpw_type=23");
    println!("WS_URL={url}");
    let mut req = url.clone().into_client_request().unwrap();
    req.headers_mut().insert("cookie", cookies.parse().unwrap());
    req.headers_mut().insert("origin", "https://chat.zalo.me".parse().unwrap());
    req.headers_mut().insert("user-agent", zalo_core::context::PC_USER_AGENT.parse().unwrap());
    match tokio_tungstenite::connect_async(req).await {
        Ok((mut stream, resp)) => {
            println!("WS_CONNECTED status={}", resp.status());
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(45);
            loop {
                let left = deadline.saturating_duration_since(tokio::time::Instant::now());
                if left.is_zero() { break; }
                match tokio::time::timeout(left, stream.next()).await {
                    Ok(Some(Ok(msg))) => {
                        match msg {
                            Message::Text(t) => println!("WS_TEXT len={} {}", t.len(), &t[..t.len().min(300)]),
                            Message::Binary(b) => {
                            match zalo_core::ws::decode_frame(&b) {
                                Ok(v) => println!("WS_MSG {}", serde_json::to_string(&v).unwrap_or_default().chars().take(600).collect::<String>()),
                                Err(e) => println!("WS_UNDECODED len={} {e}", b.len()),
                            }
                        }
                            Message::Ping(p) => { println!("WS_PING {}B", p.len()); let _ = stream.send(Message::Pong(p)).await; }
                            Message::Pong(_) => println!("WS_PONG"),
                            Message::Close(c) => { println!("WS_CLOSE {c:?}"); break; }
                            _ => {}
                        }
                    }
                    Ok(Some(Err(e))) => { println!("WS_ERR {e}"); break; }
                    Ok(None) => { println!("WS_EOF"); break; }
                    Err(_) => { println!("WS_TIMEOUT"); break; }
                }
            }
        }
        Err(e) => println!("WS_CONNECT_ERR {e}"),
    }
}
