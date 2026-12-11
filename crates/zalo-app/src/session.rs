//! Quản lý phiên đăng nhập, xác thực mã QR và lưu trữ khoá phiên qua OS Keyring.
//!
//! - Secret Service: service `com.basancorp.zagicall`, user `session`.
//! - Fallback plaintext `session.json` chỉ khi keyring không dùng được (có cảnh báo).
//! - Không log `secret_key`/cookie.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use zalo_core::context::{create_pc_context, PC_USER_AGENT};
use zalo_core::qr::{self, HttpClient};

use crate::core::AppCore;

#[cfg(not(test))]
const KEYRING_SERVICE: &str = "com.basancorp.zagicall";
#[cfg(not(test))]
const KEYRING_USER: &str = "session";
const SESSION_FILE: &str = "session.json";
const ACCOUNTS_INDEX_FILE: &str = "accounts_index.json";
pub const MAX_SAVED_ACCOUNTS: usize = 5;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedAccount {
    pub uid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub avatar: String,
    #[serde(default)]
    pub last_used_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SessionFile {
    #[serde(default)]
    uid: String,
    /// Bó `{secret_key, cookies}` đã mã hoá AES-256-GCM bằng `HKDF(master_key, "session-v1")` (AAD = `uid`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encrypted_secrets: Option<String>,
    /// Chỉ còn khi OS Keyring không khả dụng (fallback plaintext hoặc phiên cũ trước khi migrate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secret_key: Option<String>,
    #[serde(default)]
    imei: Option<String>,
    /// Rỗng khi đã mã hoá trong `encrypted_secrets`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    cookies: String,
    #[serde(default)]
    service_map: Value,
    #[serde(default)]
    zpw_ws: Vec<String>,
}

pub fn session_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SESSION_FILE)
}

fn account_session_path(data_dir: &Path, uid: &str) -> PathBuf {
    data_dir.join("accounts").join(uid.trim()).join(SESSION_FILE)
}

fn accounts_index_path(data_dir: &Path) -> PathBuf {
    data_dir.join(ACCOUNTS_INDEX_FILE)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn read_accounts_index(data_dir: &Path) -> Vec<SavedAccount> {
    let Ok(raw) = std::fs::read(accounts_index_path(data_dir)) else {
        return Vec::new();
    };
    let mut list: Vec<SavedAccount> = serde_json::from_slice(&raw).unwrap_or_default();
    list.retain(|a| !a.uid.trim().is_empty());
    list.sort_by(|a, b| b.last_used_ms.cmp(&a.last_used_ms));
    list.truncate(MAX_SAVED_ACCOUNTS);
    list
}

fn write_atomic_0600(path: &Path, raw: &[u8]) -> Result<(), String> {
    use std::io::Write as _;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("tạo {}: {e}", parent.display()))?;
        #[cfg(unix)]
        crate::vault::set_dir_mode_0700(parent);
    }
    let tmp = path.with_extension("json.tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(&tmp)
        .map_err(|e| format!("mở {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Ok(md) = f.metadata() {
            let mut p = md.permissions();
            if p.mode() & 0o777 != 0o600 {
                p.set_mode(0o600);
                let _ = f.set_permissions(p);
            }
        }
    }
    f.write_all(raw)
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("ghi {}: {e}", tmp.display()))?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| format!("đổi tên {}: {e}", path.display()))?;
    Ok(())
}

fn write_accounts_index(data_dir: &Path, list: &[SavedAccount]) -> Result<(), String> {
    let raw = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
    write_atomic_0600(&accounts_index_path(data_dir), &raw)
}

fn upsert_saved_account(data_dir: &Path, uid: &str, name: Option<&str>, avatar: Option<&str>) {
    let clean_uid = uid.trim();
    if clean_uid.is_empty() {
        return;
    }
    let mut list = read_accounts_index(data_dir);
    let ts = now_ms();
    if let Some(existing) = list.iter_mut().find(|a| a.uid == clean_uid) {
        if let Some(n) = name.map(str::trim).filter(|s| !s.is_empty()) {
            existing.name = n.to_string();
        }
        if let Some(av) = avatar.map(str::trim).filter(|s| !s.is_empty()) {
            existing.avatar = av.to_string();
        }
        existing.last_used_ms = ts;
    } else {
        list.push(SavedAccount {
            uid: clean_uid.to_string(),
            name: name.map(str::trim).unwrap_or("").to_string(),
            avatar: avatar.map(str::trim).unwrap_or("").to_string(),
            last_used_ms: ts,
        });
    }
    list.sort_by(|a, b| b.last_used_ms.cmp(&a.last_used_ms));
    list.truncate(MAX_SAVED_ACCOUNTS);
    let _ = write_accounts_index(data_dir, &list);
}

fn remove_from_accounts_index(data_dir: &Path, uid: &str) {
    let clean_uid = uid.trim();
    if clean_uid.is_empty() {
        return;
    }
    let mut list = read_accounts_index(data_dir);
    let before = list.len();
    list.retain(|a| a.uid != clean_uid);
    if list.len() != before {
        let _ = write_accounts_index(data_dir, &list);
    }
}

fn read_account_session(data_dir: &Path, uid: &str) -> Option<SessionFile> {
    let path = account_session_path(data_dir, uid);
    let raw = std::fs::read(&path).ok()?;
    serde_json::from_slice::<SessionFile>(&raw)
        .ok()
        .filter(|s| !s.uid.is_empty())
}

fn write_account_session(data_dir: &Path, uid: &str, sess: &SessionFile) -> Result<(), String> {
    let raw = serde_json::to_vec_pretty(sess).map_err(|e| e.to_string())?;
    write_atomic_0600(&account_session_path(data_dir, uid), &raw)
}

#[cfg(not(test))]
fn keyring_entry() -> Result<keyring::Entry, keyring::Error> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
}

/// Đọc secret bản cũ (`user="session"`) từ keyring để migrate mượt sang `master_key_v1`.
fn load_legacy_secret() -> Option<String> {
    #[cfg(test)]
    {
        return None;
    }
    #[cfg(not(test))]
    {
        let entry = keyring_entry().ok()?;
        match entry.get_password() {
            Ok(s) if !s.is_empty() => Some(s),
            _ => None,
        }
    }
}

fn clear_legacy_secret() {
    #[cfg(not(test))]
    {
        if let Ok(e) = keyring_entry() {
            let _ = e.delete_credential();
        }
    }
}

pub(crate) fn peek_session_uid(data_dir: &Path) -> Option<String> {
    read_session(data_dir)
        .map(|s| s.uid)
        .filter(|u| !u.trim().is_empty())
}

fn read_session(data_dir: &Path) -> Option<SessionFile> {
    let path = session_path(data_dir);
    let raw = std::fs::read(&path).ok()?;
    match serde_json::from_slice::<SessionFile>(&raw) {
        Ok(s) if !s.uid.is_empty() => Some(s),
        Ok(_) => None,
        Err(e) => {
            // Không in nội dung file (có thể chứa secret/cookie).
            eprintln!("[session] session.json không hợp lệ: {e}");
            None
        }
    }
}

fn write_session(data_dir: &Path, sess: &SessionFile) -> Result<(), String> {
    use std::io::Write as _;

    let path = session_path(data_dir);
    let tmp = data_dir.join(format!("{SESSION_FILE}.tmp"));
    let raw = serde_json::to_vec_pretty(sess).map_err(|e| e.to_string())?;
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(&tmp)
        .map_err(|e| format!("mở {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Ok(md) = f.metadata() {
            let mut p = md.permissions();
            if p.mode() & 0o777 != 0o600 {
                p.set_mode(0o600);
                let _ = f.set_permissions(p);
            }
        }
    }
    f.write_all(&raw)
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("ghi {}: {e}", tmp.display()))?;
    drop(f);
    std::fs::rename(&tmp, &path).map_err(|e| format!("đổi tên {}: {e}", path.display()))?;
    Ok(())
}

impl AppCore {
    pub async fn qr_status(&self) -> Value {
        self.last_status_value()
    }

    pub async fn qr_cancel(&self) -> Result<(), String> {
        self.set_cancel(true);
        Ok(())
    }

    /// Bắt đầu quy trình đăng nhập bằng mã QR (tương thích ngược với luồng `qr_start`).
    pub async fn login_qr(&self) -> Result<Value, String> {
        Err("dùng qr_start (màn hình QR mới)".into())
    }

    /// Bắt đầu QR PC flow. Poll loop chạy nền và emit `qr-status`/`qr-done`.
    pub async fn qr_start(&self) -> Result<Value, String> {
        eprintln!("[qr] qr_start (pc flow)");
        // Xoá cookie / HTTP client của phiên trước để không dính phiên cũ khi quét tài khoản khác.
        // Dùng `qr_http_client()` (không bật `cookie_store(true)`) để tránh `reqwest` gửi 2 header `Cookie:`
        // lẫn lộn giữa `wpa.chat.zalo.me` và `qr.id.zalo.me` gây lỗi `getLoginInfo error_code: 102`.
        self.reset_account_caches();
        let client = qr::qr_http_client().map_err(|e| e.to_string())?;
        let mut work_ctx = {
            let mut ctx = Self::lock(&self.ctx)?;
            *ctx = create_pc_context(None);
            ctx.imei = Some(zalo_core::utils::new_imei(PC_USER_AGENT));
            ctx.secret_key = None;
            ctx.uid = None;
            ctx.clone()
        };
        self.set_cancel(false);
        let generation = self.next_qr_generation();
        self.set_last_status(json!({"state": "starting"}));

        let begun = qr::request_qr(&client, &mut work_ctx).await.map_err(|e| {
            eprintln!("[qr] reqqr thất bại: {e}");
            e.to_string()
        })?;
        eprintln!(
            "[qr] pc QR ok img_len={} timeout={}",
            begun.qr_image_b64.len(),
            begun.timeout_secs
        );
        {
            let mut ctx = Self::lock(&self.ctx)?;
            *ctx = work_ctx;
        }

        let image = begun.qr_image_b64.clone();
        let expires_in = begun.timeout_secs;
        let poll_interval = begun.retry_secs.max(2);
        let scan_url = begun.scan_url;
        let confirm_url = begun.confirm_url;
        let timeout_secs = begun.timeout_secs.max(60);
        let interval_secs = begun.retry_secs.max(2);

        // Báo waiting + ảnh NGAY (không đợi poll_scan đầu tiên, vì mạng chậm/timeout
        // sẽ khiến `qr_status` kẹt ở `starting` và UI mất QR).
        self.emit_status(json!({"state": "waiting", "qr_image": image}));

        let core = self.clone();
        tokio::spawn(async move {
            core.qr_poll_loop(
                client,
                scan_url,
                confirm_url,
                timeout_secs,
                interval_secs,
                generation,
            )
            .await;
        });

        Ok(json!({
            "qr_image": image,
            "expires_in": expires_in,
            "poll_interval": poll_interval,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    async fn qr_poll_loop(
        self,
        client: HttpClient,
        mut scan_url: String,
        mut confirm_url: String,
        timeout_secs: i64,
        interval_secs: i64,
        generation: u64,
    ) {
        let mut deadline = Instant::now() + Duration::from_secs(timeout_secs.clamp(60, 150) as u64);
        let mut early_confirm: Option<Value> = None;

        loop {
            if generation != self.current_qr_generation() {
                return;
            }
            if self.cancel_flag() {
                self.emit_status(json!({"state": "cancelled"}));
                return;
            }
            if Instant::now() > deadline {
                self.emit_status(json!({"state": "expired"}));
                return;
            }
            match qr::poll_scan(&client, &scan_url).await {
                Ok(qr::QrStatus::NewQr {
                    qr_image_b64,
                    scan_url: s2,
                    confirm_url: c2,
                }) => {
                    scan_url = s2;
                    if !c2.is_empty() {
                        confirm_url = c2;
                    }
                    deadline = Instant::now() + Duration::from_secs(timeout_secs.clamp(60, 150) as u64);
                    self.emit_status(json!({
                        "state": "waiting",
                        "qr_image": qr_image_b64,
                        "refreshed": true,
                    }));
                }
                Ok(qr::QrStatus::Confirmed(data)) => {
                    early_confirm = Some(data);
                    break;
                }
                Ok(qr::QrStatus::Waiting) => {
                    self.emit_status(json!({"state": "waiting"}));
                }
                Ok(qr::QrStatus::Scanned { avatar, name }) => {
                    self.emit_status(json!({
                        "state": "scanned",
                        "avatar": avatar,
                        "name": name,
                    }));
                    break;
                }
                Ok(qr::QrStatus::Expired) => {
                    self.emit_status(json!({"state": "expired"}));
                    return;
                }
                Err(e) => {
                    eprintln!("[qr] scan poll: {e}");
                    self.emit_status(json!({"state": "waiting"}));
                }
            }
            tokio::time::sleep(Duration::from_secs(interval_secs.max(2) as u64)).await;
        }

        let confirm_data = if let Some(data) = early_confirm {
            data
        } else {
            let confirm_deadline = Instant::now() + Duration::from_secs(90);
            loop {
                if generation != self.current_qr_generation() {
                    return;
                }
                if self.cancel_flag() {
                    self.emit_status(json!({"state": "cancelled"}));
                    return;
                }
                if Instant::now() > confirm_deadline {
                    self.emit_status(json!({"state": "expired"}));
                    return;
                }
                match qr::poll_confirm(&client, &confirm_url).await {
                    Ok(qr::QrStatus::Confirmed(data)) => {
                        break data;
                    }
                    Ok(qr::QrStatus::Expired) | Ok(qr::QrStatus::NewQr { .. }) => {
                        self.emit_status(json!({"state": "expired"}));
                        return;
                    }
                    Ok(_) => {}
                    Err(e) => eprintln!("[qr] confirm poll: {e}"),
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        };

        self.emit_status(json!({"state": "confirmed"}));
        eprintln!("[qr] confirmed -> complete_login");

        let mut work_ctx = match Self::lock(&self.ctx) {
            Ok(ctx) => ctx.clone(),
            Err(e) => {
                self.emit_status(json!({"state": "error", "message": e}));
                return;
            }
        };
        match qr::complete_login(&client, &mut work_ctx).await {
            Ok(sess) => {
                // 1) Dừng ngay vòng lặp WS cũ, nâng `session_gen` và cô lập tuyệt đối theo tài khoản
                // trước khi chuyển SQLite sang `<data_dir>/accounts/<uid>/zalo-lite.db`.
                self.stop_live();
                self.bump_session_gen();
                if let Err(e) = self.db.switch_account(&self.data_dir, &sess.uid) {
                    eprintln!("[session] không chuyển được DB theo uid: {e}");
                    self.emit_status(json!({"state": "error", "message": e}));
                    return;
                }
                let cookies = zalo_core::webqr::cookie_header();
                self.reset_account_caches();
                zalo_core::webqr::seed_cookie_string(&cookies);
                crate::sync::reset_state(&self);

                if let Ok(mut ctx) = Self::lock(&self.ctx) {
                    *ctx = work_ctx.clone();
                }
                let encrypted_secrets = crate::vault::load_or_create_master_key().and_then(|mk| {
                    crate::vault::encrypt_session_secrets(&mk, &sess.uid, &sess.secret_key, &cookies)
                        .ok()
                });
                let sealed = encrypted_secrets.is_some();
                if sealed {
                    clear_legacy_secret();
                }
                let allow_plain = crate::vault::allow_unencrypted_storage();
                let ram_only = !sealed && !allow_plain;
                eprintln!(
                    "[session] lưu phiên uid_len={} sealed_in_vault={} ram_only={} cookies_len={} services={}",
                    sess.uid.len(),
                    sealed,
                    ram_only,
                    cookies.len(),
                    sess.service_map
                        .as_object()
                        .map(|o| o.len())
                        .unwrap_or(0)
                );

                let imei_val = Some(if sess.imei.is_empty() {
                    work_ctx.imei.clone().unwrap_or_default()
                } else {
                    sess.imei.clone()
                });
                if ram_only {
                    // Chính sách an toàn mặc định: khi OS Keyring không khả dụng và người dùng
                    // chưa chủ động bật lưu không mã hoá, TUYỆT ĐỐI không ghi secret/cookie dạng rõ
                    // xuống `session.json` — chỉ giữ phiên trong RAM và cảnh báo rõ lên giao diện.
                    self.emit(
                        "keyring-warning",
                        json!({
                            "ram_only": true,
                            "reason": crate::vault::keyring_unavailable_reason().unwrap_or_default(),
                        }),
                    );
                } else {
                    let file = SessionFile {
                        uid: sess.uid.clone(),
                        encrypted_secrets,
                        secret_key: if sealed {
                            None
                        } else {
                            Some(sess.secret_key.clone())
                        },
                        imei: imei_val.clone(),
                        cookies: if sealed {
                            String::new()
                        } else {
                            cookies.clone()
                        },
                        service_map: sess.service_map.clone(),
                        zpw_ws: sess.zpw_ws.clone(),
                    };
                    if let Err(e) = write_session(&self.data_dir, &file) {
                        // Vẫn dùng được trong RAM; chỉ mất phiên khi khởi động lại.
                        eprintln!("[session] không ghi được session.json: {e}");
                    } else {
                        let _ = write_account_session(&self.data_dir, &sess.uid, &file);
                        let qr_name = confirm_data
                            .get("display_name")
                            .or_else(|| confirm_data.get("name"))
                            .and_then(|v| v.as_str());
                        let qr_av = confirm_data
                            .get("avatar")
                            .and_then(|v| v.as_str());
                        upsert_saved_account(&self.data_dir, &sess.uid, qr_name, qr_av);
                    }
                }

                {
                    if let Ok(mut ctx) = Self::lock(&self.ctx) {
                        ctx.uid = Some(sess.uid.clone());
                        ctx.secret_key = Some(sess.secret_key.clone());
                        ctx.imei = imei_val;
                    }
                    if let Ok(mut c) = Self::lock(&self.cookies) {
                        *c = cookies;
                    }
                    if let Ok(mut sm) = Self::lock(&self.service_map) {
                        *sm = sess.service_map.clone();
                    }
                    if let Ok(mut ws) = Self::lock(&self.zpw_ws) {
                        *ws = sess.zpw_ws.clone();
                    }
                }

                // 1b) Lưu ngay `send2me_id` (Cloud của tôi / My Documents) nếu `getLoginInfo` trả về
                // để tài khoản mới vẫn thấy hội thoại Cloud ngay cả khi `getAllFriends` không trả My Documents.
                if let Some(s2m) = extract_send2me_id(&sess.raw_login_info) {
                    self.db.set_setting("send2me_id", &s2m);
                    self.db
                        .remember_conversation(&s2m, "Cloud của tôi", "", "cloud");
                }

                // 2) Phát hiện tuỳ chọn tick đồng bộ từ điện thoại (hoặc DB tài khoản mới chưa đồng bộ).
                let sync_intent = qr::detect_mobile_sync_intent(&confirm_data, &sess.raw_login_info);
                let fresh_db = self.db.setting("initial_sync_done").is_none()
                    && self.db.message_count() == 0;
                let auto_sync = match sync_intent.enabled {
                    Some(true) => true,
                    Some(false) => {
                        self.db.set_setting("initial_sync_done", "skipped");
                        false
                    }
                    None => fresh_db,
                };
                eprintln!(
                    "[session] qr sync intent: enabled={:?} src={:?} has_temp_key={} fresh_db={} -> auto_sync={}",
                    sync_intent.enabled,
                    sync_intent.source_key,
                    sync_intent.temp_key.is_some(),
                    fresh_db,
                    auto_sync
                );

                self.emit(
                    "qr-done",
                    json!({"uid": sess.uid, "ws": sess.zpw_ws, "auto_sync": auto_sync}),
                );
                // Bắt đầu nhận tin realtime ngay sau khi có phiên.
                let core_arc = Arc::new(self.clone());
                crate::live::start(core_arc.clone());
                if auto_sync {
                    // Luôn truyền `syncType = 0` trong yêu cầu khởi tạo phiên đồng bộ kể cả khi
                    // đồng bộ tự động sau QR với `tempKey = dkey` (`status = 5 BypassConfirmed`).
                    crate::sync::spawn_initial_sync(
                        core_arc,
                        sess.uid.clone(),
                        0,
                        sync_intent.temp_key,
                    );
                }
            }
            Err(e) => {
                eprintln!("[qr] complete_login thất bại: {e}");
                self.emit_status(json!({"state": "error", "message": e.to_string()}));
            }
        }
    }

    /// Trạng thái phiên: RAM → `session.json` (keyring/migrate) → validate API nhẹ.
    /// Cấu trúc trả về: `{logged_in, uid}` / `{logged_in: false}` /
    /// `{logged_in:false, expired:true}`.
    pub async fn session_status(&self) -> Value {
        // 1) Fast path: RAM đã có phiên dùng được.
        {
            let ram_uid = {
                let ctx = match Self::lock(&self.ctx) {
                    Ok(c) => c,
                    Err(_) => return json!({"logged_in": false}),
                };
                match (ctx.uid.clone(), ctx.secret_key.clone()) {
                    (Some(uid), Some(secret)) if !uid.is_empty() && !secret.is_empty() => Some(uid),
                    _ => None,
                }
            };
            if let Some(uid) = ram_uid {
                let cookies_ok = Self::lock(&self.cookies)
                    .map(|c| !c.is_empty())
                    .unwrap_or(false);
                if cookies_ok {
                    crate::live::start(Arc::new(self.clone()));
                    return json!({"logged_in": true, "uid": uid});
                }
            }
        }

        // 2-4) Đọc session.json + keyring + mở SQLite riêng của tài khoản trong `spawn_blocking`
        // để TUYỆT ĐỐI không chặn luồng UI / Tokio khi DB lớn chạy WAL recovery hoặc tạo index.
        let prev_uid = self
            .current_uid()
            .or_else(|| self.db.current_owner_uid());
        let data_dir = self.data_dir.clone();
        let db = self.db.clone();
        let loaded = tokio::task::spawn_blocking(move || {
            let mut sess = read_session(&data_dir)?;
            let master_key = crate::vault::load_or_create_master_key();

            let (secret, cookies) = if let Some(ref enc) = sess.encrypted_secrets {
                let mk = master_key?;
                match crate::vault::decrypt_session_secrets(&mk, &sess.uid, enc) {
                    Ok(pair) => pair,
                    Err(e) => {
                        eprintln!("[session] {e}");
                        return None;
                    }
                }
            } else {
                // Phiên bản cũ (secret trong entry keyring `session` hoặc plaintext + cookies plaintext):
                // tự động migrate nguyên tử sang `encrypted_secrets` (AES-256-GCM) không cần quét QR lại.
                let secret = load_legacy_secret()
                    .or_else(|| sess.secret_key.clone().filter(|s| !s.is_empty()))?;
                let cookies = sess.cookies.clone();
                if cookies.is_empty() {
                    return None;
                }
                if let Some(mk) = master_key {
                    if let Ok(enc) =
                        crate::vault::encrypt_session_secrets(&mk, &sess.uid, &secret, &cookies)
                    {
                        sess.encrypted_secrets = Some(enc);
                        sess.secret_key = None;
                        sess.cookies.clear();
                        if let Err(e) = write_session(&data_dir, &sess) {
                            eprintln!("[session] không ghi được migrate session.json: {e}");
                        } else {
                            clear_legacy_secret();
                            eprintln!("[session] đã nâng cấp session.json sang mã hoá AES-256-GCM (OS Keyring)");
                        }
                    }
                }
                (secret, cookies)
            };

            if secret.is_empty() || cookies.is_empty() {
                return None;
            }
            if let Err(e) = db.switch_account(&data_dir, &sess.uid) {
                eprintln!("[session] không mở được DB riêng cho phiên: {e}");
                return None;
            }
            if !account_session_path(&data_dir, &sess.uid).exists() {
                let _ = write_account_session(&data_dir, &sess.uid, &sess);
            }
            upsert_saved_account(&data_dir, &sess.uid, None, None);
            Some((sess, secret, cookies))
        })
        .await
        .ok()
        .flatten();

        let Some((sess, secret, cookies)) = loaded else {
            return json!({"logged_in": false});
        };

        if prev_uid.as_deref() != Some(sess.uid.as_str()) {
            if prev_uid.is_some() {
                self.stop_live();
                crate::sync::reset_state(self);
            }
            self.bump_session_gen();
            self.reset_account_caches();
        }

        {
            let mut ctx = match Self::lock(&self.ctx) {
                Ok(c) => c,
                Err(_) => return json!({"logged_in": false}),
            };
            ctx.uid = Some(sess.uid.clone());
            ctx.secret_key = Some(secret);
            ctx.imei = sess.imei.clone();
        }
        if let Ok(mut c) = Self::lock(&self.cookies) {
            *c = cookies.clone();
        }
        if let Ok(mut sm) = Self::lock(&self.service_map) {
            *sm = sess.service_map.clone();
        }
        if let Ok(mut ws) = Self::lock(&self.zpw_ws) {
            *ws = sess.zpw_ws.clone();
        }
        zalo_core::webqr::seed_cookie_string(&cookies);

        // Khởi động lạc quan (optimistic startup): trả logged_in ngay lập tức để UI hiện Tầng 1
        // từ SQLite trong < 50ms mà không bị treo chờ HTTP `validate_session()` tới 6 giây.
        // Kiểm tra tính hợp lệ phiên chạy ngầm; nếu server báo hết hạn (code 600) → `force_logout()`
        // tự phát `session-expired` đưa UI về QR.
        let core_arc = Arc::new(self.clone());
        crate::live::start(Arc::clone(&core_arc));
        tokio::spawn(async move {
            if matches!(core_arc.validate_session().await, Some(false)) {
                core_arc.force_logout();
            }
        });
        json!({"logged_in": true, "uid": sess.uid})
    }

    /// Gọi API nhẹ để kiểm tra phiên. `None` = không kết luận được (lỗi mạng).
    pub(crate) async fn validate_session(&self) -> Option<bool> {
        let (secret, cookies, imei, uid) = {
            let ctx = Self::lock(&self.ctx).ok()?;
            let secret = ctx.secret_key.clone()?;
            let imei = ctx.imei.clone().unwrap_or_default();
            let uid = ctx.uid.clone().unwrap_or_default();
            let cookies = Self::lock(&self.cookies).ok()?.clone();
            (secret, cookies, imei, uid)
        };
        if cookies.is_empty() {
            return Some(false);
        }
        let mut ctx = create_pc_context(None);
        ctx.uid = Some(uid);
        ctx.secret_key = Some(secret.clone());
        ctx.imei = Some(imei.clone());
        ctx.user_agent = Some(PC_USER_AGENT.into());
        let params = json!({"threadIdLocalMsgId": "{}", "imei": imei});
        let fut = zalo_core::api::pc_get_with_cookies(
            &ctx,
            &secret,
            "https://tt-convers-wpa.chat.zalo.me",
            "/api/preloadconvers/get-last-msgs",
            &params,
            Some(&cookies),
        );
        match tokio::time::timeout(Duration::from_secs(6), fut).await {
            Ok(Ok(_)) => Some(true),
            Ok(Err(zalo_core::error::ZaloApiError::Coded { code, .. })) if code == 600 => {
                Some(false)
            }
            Ok(Err(zalo_core::error::ZaloApiError::Http(e)))
                if e.status()
                    .is_some_and(|s| matches!(s.as_u16(), 401 | 403)) =>
            {
                Some(false)
            }
            Ok(Err(zalo_core::error::ZaloApiError::Message(msg)))
                if msg.contains("HTTP 401") || msg.contains("HTTP 403") =>
            {
                Some(false)
            }
            _ => None,
        }
    }

    /// Xoá phiên khi server báo hết hạn; emit `session-expired`.
    pub(crate) fn force_logout(&self) {
        let expired_uid = self.current_uid().unwrap_or_default();
        self.bump_session_gen();
        self.set_cancel(true);
        let _ = self.call.hangup();
        crate::group_engine::force_stop(self);
        crate::sync::reset_state(self);
        self.stop_live();
        let _ = self.clear_session_state();
        let _ = self.db.switch_to_empty();
        if !expired_uid.is_empty() {
            let _ = std::fs::remove_file(account_session_path(&self.data_dir, &expired_uid));
            remove_from_accounts_index(&self.data_dir, &expired_uid);
        }
        if let Err(e) = std::fs::remove_file(session_path(&self.data_dir)) {
            if e.kind() != std::io::ErrorKind::NotFound {
                eprintln!("[session] không xoá được session.json: {e}");
            }
        }
        clear_legacy_secret();
        self.emit("session-expired", json!({}));
    }

    /// Đăng xuất. `wipe=true` xoá luôn toàn bộ DB, tệp (`files/`), ảnh đệm (`thumbs/`) và log của tài khoản hiện tại trên máy.
    /// Thiết kế không bao giờ treo trên Windows NTFS:
    /// 1. Dừng sync/WS + gọi `db.interrupt_all()` (lock-free `sqlite3_interrupt()`) ngay lập tức.
    /// 2. Giới hạn `logout_server()` tối đa 2 giây.
    /// 3. Bỏ qua `db.wipe_all()` (`DELETE + VACUUM` hàng trăm nghìn dòng thừa) khi xoá thẳng thư mục `accounts/<uid>/`.
    /// 4. Đóng sạch mọi handle SQLite bằng `switch_to_empty()`, rồi xoá thư mục với cơ chế retry + đổi tên `.trash-*`
    ///    dự phòng nếu Windows Defender đang quét thoáng qua tệp trên NTFS.
    pub async fn logout(&self, wipe: bool) -> Result<(), String> {
        let logout_uid = self.current_uid().unwrap_or_default();
        let acct_dir = self.account_data_dir();
        let data_dir = self.data_dir.clone();

        // 1. Dừng ngay toàn bộ sync, cuộc gọi, và ngắt mọi truy vấn SQLite đang kẹt TRƯỚC khi chờ mạng.
        self.set_cancel(true);
        let _ = self.call.hangup();
        crate::group_engine::force_stop(self);
        crate::sync::reset_state(self);
        self.db.interrupt_all();

        // 2. Báo máy chủ Zalo thu hồi phiên best-effort với timeout cứng 2 giây (tránh treo khi mạng yếu).
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), self.logout_server()).await;

        self.bump_session_gen();
        self.stop_live();
        self.next_qr_generation();
        self.clear_session_state()?;

        let accounts_root = data_dir.join("accounts");
        let is_isolated_account_dir =
            acct_dir != data_dir && acct_dir.starts_with(&accounts_root);

        // 3. Đóng toàn bộ handle SQLite (`conn`, `read_conn`, `bg_read_conn`, `search_conn`) trên `spawn_blocking`.
        //    CHỈ chạy `wipe_all()` khi không có thư mục tài khoản riêng (fallback hiếm trên DB legacy/in-memory).
        let db_close = self.db.clone();
        let wipe_fallback_sql = wipe && !is_isolated_account_dir;
        let _ = tokio::task::spawn_blocking(move || {
            if wipe_fallback_sql {
                let _ = db_close.wipe_all();
            }
            let _ = db_close.switch_to_empty();
        })
        .await;

        // 4. Xoá thư mục tài khoản + tệp tạm trên luồng blocking (an toàn trên Windows NTFS).
        if wipe {
            let acct_rm = acct_dir.clone();
            let data_rm = data_dir.clone();
            let accounts_root_rm = accounts_root.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if is_isolated_account_dir {
                    remove_dir_windows_safe(&acct_rm, &accounts_root_rm);
                }
                for name in [
                    "sync.log",
                    "sync.log.1",
                    "ws.log",
                    "call.log",
                    "call.log.1",
                    "group.log",
                    "ui.log",
                    "app.log.old",
                    "zagi-call-packs.json",
                ] {
                    let _ = std::fs::remove_file(acct_rm.join(name));
                    let _ = std::fs::remove_file(data_rm.join(name));
                }
                // `app.log` đang được stderr của tiến trình ghi vào → cắt rỗng thay vì xoá.
                if let Ok(f) = std::fs::OpenOptions::new()
                    .write(true)
                    .open(data_rm.join("app.log"))
                {
                    let _ = f.set_len(0);
                }
                for sub in ["rich-cache", "paste"] {
                    let _ = std::fs::remove_dir_all(data_rm.join(sub));
                }
            })
            .await;
        }
        if !logout_uid.is_empty() {
            let _ = std::fs::remove_file(account_session_path(&self.data_dir, &logout_uid));
            remove_from_accounts_index(&self.data_dir, &logout_uid);
        }
        match std::fs::remove_file(session_path(&self.data_dir)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("xoá session.json: {e}")),
        }
        clear_legacy_secret();
        if wipe {
            self.emit("data-wiped", json!({}));
        }
        Ok(())
    }

    fn emit_status(&self, value: Value) {
        self.set_last_status(value.clone());
        self.emit("qr-status", value);
    }

    /// Danh sách tối đa 5 tài khoản đã lưu phiên trên máy (sắp xếp theo lần dùng gần nhất).
    pub fn saved_accounts(&self) -> Vec<SavedAccount> {
        read_accounts_index(&self.data_dir)
            .into_iter()
            .filter(|a| account_session_path(&self.data_dir, &a.uid).exists())
            .collect()
    }

    /// Cập nhật tên/avatar hiển thị cho tài khoản đã lưu trong `accounts_index.json`.
    pub fn save_account_profile(&self, uid: &str, name: &str, avatar: &str) {
        if account_session_path(&self.data_dir, uid).exists() {
            upsert_saved_account(&self.data_dir, uid, Some(name), Some(avatar));
        }
    }

    /// Chuyển nhanh sang tài khoản `target_uid` đã đăng nhập trước đó mà không cần quét QR lại.
    pub async fn switch_account(&self, target_uid: &str) -> Result<Value, String> {
        let target_uid = target_uid.trim().to_string();
        if target_uid.is_empty() {
            return Err("UID tài khoản không hợp lệ".into());
        }
        if self.current_uid().as_deref() == Some(target_uid.as_str()) {
            return Ok(json!({"uid": target_uid}));
        }

        self.set_cancel(true);
        let _ = self.call.hangup();
        crate::group_engine::force_stop(self);
        crate::sync::reset_state(self);
        self.db.interrupt_all();
        self.bump_session_gen();
        self.stop_live();
        self.reset_account_caches();

        let data_dir = self.data_dir.clone();
        let db = self.db.clone();
        let uid_clone = target_uid.clone();
        let loaded = tokio::task::spawn_blocking(move || -> Result<(SessionFile, String, String), String> {
            let sess = read_account_session(&data_dir, &uid_clone)
                .ok_or_else(|| "Không tìm thấy phiên đã lưu cho tài khoản này".to_string())?;
            let (secret, cookies) = if let Some(ref enc) = sess.encrypted_secrets {
                let mk = crate::vault::load_or_create_master_key()
                    .ok_or_else(|| "OS Keyring chưa sẵn sàng để giải mã phiên".to_string())?;
                crate::vault::decrypt_session_secrets(&mk, &sess.uid, enc)?
            } else {
                let s = sess.secret_key.clone().unwrap_or_default();
                let c = sess.cookies.clone();
                (s, c)
            };
            if secret.is_empty() || cookies.is_empty() {
                return Err("Phiên tài khoản đã lưu bị thiếu khoá hoặc cookie".into());
            }
            db.switch_account(&data_dir, &sess.uid)?;
            write_session(&data_dir, &sess)?;
            upsert_saved_account(&data_dir, &sess.uid, None, None);
            Ok((sess, secret, cookies))
        })
        .await
        .map_err(|e| format!("switch_account join: {e}"))??;

        let (sess, secret, cookies) = loaded;
        {
            let mut ctx = Self::lock(&self.ctx)?;
            *ctx = create_pc_context(None);
            ctx.uid = Some(sess.uid.clone());
            ctx.secret_key = Some(secret);
            ctx.imei = sess.imei.clone();
        }
        if let Ok(mut c) = Self::lock(&self.cookies) {
            *c = cookies.clone();
        }
        if let Ok(mut sm) = Self::lock(&self.service_map) {
            *sm = sess.service_map.clone();
        }
        if let Ok(mut ws) = Self::lock(&self.zpw_ws) {
            *ws = sess.zpw_ws.clone();
        }
        zalo_core::webqr::seed_cookie_string(&cookies);

        let core_arc = Arc::new(self.clone());
        crate::live::start(Arc::clone(&core_arc));
        tokio::spawn(async move {
            if matches!(core_arc.validate_session().await, Some(false)) {
                core_arc.force_logout();
            }
        });

        self.emit("account-switched", json!({"uid": sess.uid}));
        Ok(json!({"uid": sess.uid}))
    }

    /// Tạm rời tài khoản hiện tại để mở màn quét QR thêm tài khoản mới (giữ nguyên phiên cũ để chuyển lại).
    pub async fn begin_add_account(&self) -> Result<(), String> {
        if self.saved_accounts().len() >= MAX_SAVED_ACCOUNTS {
            return Err(format!(
                "Đã đạt giới hạn tối đa {MAX_SAVED_ACCOUNTS} tài khoản đã lưu"
            ));
        }
        self.set_cancel(true);
        let _ = self.call.hangup();
        crate::group_engine::force_stop(self);
        crate::sync::reset_state(self);
        self.db.interrupt_all();
        self.bump_session_gen();
        self.stop_live();
        let _ = self.clear_session_state();
        let _ = self.db.switch_to_empty();
        let _ = std::fs::remove_file(session_path(&self.data_dir));
        self.emit("logged-out", json!({}));
        Ok(())
    }

    /// Xoá phiên đã lưu của một tài khoản khỏi danh sách chuyển nhanh (không ảnh hưởng tài khoản khác).
    pub fn remove_saved_account(&self, target_uid: &str) {
        let uid = target_uid.trim();
        if uid.is_empty() {
            return;
        }
        let _ = std::fs::remove_file(account_session_path(&self.data_dir, uid));
        remove_from_accounts_index(&self.data_dir, uid);
    }
}

/// Xoá thư mục tài khoản an toàn trên Windows NTFS:
/// thử xoá trực tiếp tối đa 4 nhịp (cách 80ms) để vượt qua khoá tạm của Windows Defender;
/// nếu vẫn vướng handle, đổi tên sang `accounts/.trash-<ts>` rồi dọn ở nền / lần khởi động sau
/// để người dùng thoát ngay trong `< 300ms`.
pub(crate) fn remove_dir_windows_safe(dir: &Path, accounts_root: &Path) {
    if !dir.exists() {
        return;
    }
    for attempt in 0..4 {
        if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
            return;
        }
        if attempt < 3 {
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let stem = dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("acct");
    let trash_dir = accounts_root.join(format!(".trash-{stem}-{ts}"));
    if std::fs::rename(dir, &trash_dir).is_ok() {
        std::thread::spawn(move || {
            for _ in 0..10 {
                std::thread::sleep(std::time::Duration::from_secs(2));
                if std::fs::remove_dir_all(&trash_dir).is_ok() || !trash_dir.exists() {
                    break;
                }
            }
        });
    }
}

/// Dọn mọi thư mục `accounts/.trash-*` còn sót lại từ lượt đăng xuất xoá DB trước (chạy nền lúc khởi động).
pub fn cleanup_trashed_account_dirs(data_dir: &Path) {
    let accounts_root = data_dir.join("accounts");
    let Ok(rd) = std::fs::read_dir(&accounts_root) else {
        return;
    };
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        if name.starts_with(".trash-") {
            let _ = std::fs::remove_dir_all(ent.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_path_is_inside_data_dir() {
        let dir = PathBuf::from("/tmp/zalo-data");
        assert_eq!(session_path(&dir), dir.join("session.json"));
    }

    #[test]
    fn session_file_roundtrip_has_tauri_keys() {
        let dir = std::env::temp_dir().join(format!(
            "zalo-app-session-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let sess = SessionFile {
            uid: "123".into(),
            encrypted_secrets: None,
            secret_key: Some("plain-fallback".into()),
            imei: Some("imei".into()),
            cookies: "a=b".into(),
            service_map: json!({"chat": ["https://example"]}),
            zpw_ws: vec!["wss://ws".into()],
        };
        write_session(&dir, &sess).unwrap();
        let loaded = read_session(&dir).expect("read back");
        assert_eq!(loaded.uid, "123");
        assert_eq!(loaded.cookies, "a=b");
        assert_eq!(loaded.zpw_ws, vec!["wss://ws".to_string()]);
        // Tệp lưu ở dạng JSON object phẳng để đảm bảo tương thích định dạng lưu trữ giữa các phiên bản.
        let raw = std::fs::read_to_string(session_path(&dir)).unwrap();
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert!(v.get("uid").is_some());
        assert!(v.get("cookies").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_session_returns_none() {
        let dir = std::env::temp_dir().join(format!(
            "zalo-app-session-missing-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(read_session(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_session_enforces_mode_0600_atomically() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = std::env::temp_dir().join(format!(
            "zalo-app-session-mode0600-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let sess = SessionFile {
            uid: "u999".into(),
            encrypted_secrets: Some("sealed-payload".into()),
            ..Default::default()
        };
        write_session(&dir, &sess).expect("write_session");
        let md = std::fs::metadata(session_path(&dir)).expect("metadata");
        assert_eq!(md.permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn logout_wipe_removes_account_files_thumbs_and_db_directory() {
        let dir = std::env::temp_dir().join(format!(
            "zalo-app-session-wipe-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let core = AppCore::new(dir.clone(), tx).expect("AppCore::new");

        let uid_a = "1000000001";
        let uid_b = "1000000002";
        core.db
            .switch_account(&dir, uid_a)
            .expect("switch_account uid_a");
        {
            let mut ctx = AppCore::lock(&core.ctx).unwrap();
            ctx.uid = Some(uid_a.to_string());
        }
        write_session(
            &dir,
            &SessionFile {
                uid: uid_a.to_string(),
                secret_key: Some("sk".into()),
                cookies: "a=b".into(),
                ..Default::default()
            },
        )
        .expect("write_session");

        let acct_a = core.account_data_dir();
        assert_eq!(acct_a, dir.join("accounts").join(uid_a));
        let files_dir = acct_a.join("files").join("t1");
        let thumbs_dir = acct_a.join("thumbs");
        std::fs::create_dir_all(&files_dir).unwrap();
        std::fs::create_dir_all(&thumbs_dir).unwrap();
        std::fs::write(files_dir.join("sensitive.pdf"), b"secret-doc").unwrap();
        std::fs::write(thumbs_dir.join("photo-orig.bin"), b"secret-img").unwrap();
        std::fs::write(acct_a.join("sync.log"), b"log").unwrap();

        // Tài khoản khác trên cùng máy phải được bảo toàn tuyệt đối.
        let acct_b = dir.join("accounts").join(uid_b);
        std::fs::create_dir_all(acct_b.join("files")).unwrap();
        std::fs::write(acct_b.join("files").join("keep.txt"), b"keep").unwrap();

        let gen_before = core.current_session_gen();
        core.logout(true).await.expect("logout(wipe=true)");

        assert!(core.current_session_gen() > gen_before);
        assert!(
            !acct_a.exists(),
            "toàn bộ thư mục accounts/<uid> (files, thumbs, .db, -wal, -shm, log) phải bị xoá sạch"
        );
        assert!(!session_path(&dir).exists());
        assert!(
            acct_b.join("files").join("keep.txt").is_file(),
            "không được đụng tới dữ liệu của tài khoản khác"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_send2me_id_reads_root_data_and_extra_variants() {
        assert_eq!(
            extract_send2me_id(&json!({"send2me_id": "24000001"})).as_deref(),
            Some("24000001")
        );
        assert_eq!(
            extract_send2me_id(&json!({"data": {"send2me_id": 24000002}})).as_deref(),
            Some("24000002")
        );
        assert_eq!(
            extract_send2me_id(&json!({"data": {"extra": {"send2me_id": "24000003"}}})).as_deref(),
            Some("24000003")
        );
        assert_eq!(extract_send2me_id(&json!({"send2me_id": "0"})), None);
    }

    #[test]
    fn saved_accounts_index_caps_at_max_and_removes() {
        let dir = std::env::temp_dir().join(format!(
            "zagi_saved_accounts_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        for i in 1..=7 {
            let uid = format!("uid_{i}");
            let name = format!("User {i}");
            upsert_saved_account(&dir, &uid, Some(&name), None);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }

        let list = read_accounts_index(&dir);
        assert_eq!(
            list.len(),
            MAX_SAVED_ACCOUNTS,
            "số tài khoản lưu tối đa phải bị giới hạn ở MAX_SAVED_ACCOUNTS (5)"
        );
        // Hai tài khoản cũ nhất (uid_1, uid_2) bị loại khi vượt quá 5.
        assert!(!list.iter().any(|a| a.uid == "uid_1"));
        assert!(!list.iter().any(|a| a.uid == "uid_2"));
        assert_eq!(list[0].uid, "uid_7");

        // Cập nhật tên của uid_5 không tạo bản ghi trùng.
        upsert_saved_account(&dir, "uid_5", Some("Updated 5"), Some("https://a.png"));
        let list_updated = read_accounts_index(&dir);
        assert_eq!(list_updated.len(), MAX_SAVED_ACCOUNTS);
        let u5 = list_updated.iter().find(|a| a.uid == "uid_5").unwrap();
        assert_eq!(u5.name, "Updated 5");
        assert_eq!(u5.avatar, "https://a.png");

        // Xoá uid_5 khỏi index.
        remove_from_accounts_index(&dir, "uid_5");
        let list_after_rm = read_accounts_index(&dir);
        assert_eq!(list_after_rm.len(), MAX_SAVED_ACCOUNTS - 1);
        assert!(!list_after_rm.iter().any(|a| a.uid == "uid_5"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Trích `send2me_id` (UID hội thoại Cloud của tôi / My Documents) từ payload `getLoginInfo`.
pub(crate) fn extract_send2me_id(raw_login_info: &Value) -> Option<String> {
    let candidates = [
        raw_login_info.get("send2me_id"),
        raw_login_info.get("send2meId"),
        raw_login_info.pointer("/data/send2me_id"),
        raw_login_info.pointer("/data/send2meId"),
        raw_login_info.pointer("/extra/send2me_id"),
        raw_login_info.pointer("/data/extra/send2me_id"),
    ];
    for val in candidates.into_iter().flatten() {
        let s = match val {
            Value::String(s) => s.trim().to_string(),
            Value::Number(n) => n.to_string(),
            _ => continue,
        };
        if !s.is_empty() && s != "0" {
            return Some(s);
        }
    }
    None
}
