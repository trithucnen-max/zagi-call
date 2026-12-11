//! Native Linux ScreenCast portal qua D-Bus (`org.freedesktop.portal.ScreenCast`)
//! dùng `zbus` có sẵn (không cần header `pipewire-devel`, không link cứng `libpipewire`).
//!
//! Luồng:
//! 1. `CreateSession` → tạo phiên portal.
//! 2. `SelectSources` → cho phép chọn Màn hình hoặc Cửa sổ kèm con trỏ chuột (Embedded).
//! 3. `Start` → hiện hộp chọn chuẩn của KDE Plasma / GNOME / wlroots.
//! 4. `OpenPipeWireRemote` → lấy `OwnedFd` + `node_id` PipeWire cấp cho `gst-launch-1.0 pipewiresrc`.

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;
    use std::os::unix::io::OwnedFd;
    use std::sync::atomic::{AtomicU64, Ordering};

    use futures_lite::StreamExt;
    use zbus::zvariant::DynamicType;
    use zbus::{Connection, ObjectPath, OwnedFd as ZOwnedFd, OwnedObjectPath, OwnedVariant as OwnedValue, Variant as Value};

    static REQ_SEQ: AtomicU64 = AtomicU64::new(1);

    pub struct PortalCastSession {
        pub node_id: u32,
        pub pipewire_fd: Option<OwnedFd>,
        session_path: OwnedObjectPath,
        conn: Connection,
    }

    impl PortalCastSession {
        pub fn take_fd(&mut self) -> Option<OwnedFd> {
            self.pipewire_fd.take()
        }

        pub async fn close(self) {
            close_session_handle(&self.conn, &self.session_path).await;
        }
    }

    async fn close_session_handle(conn: &Connection, session_path: &OwnedObjectPath) {
        let _ = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                session_path.as_str(),
                Some("org.freedesktop.portal.Session"),
                "Close",
                &(),
            )
            .await;
    }

    fn unique_token(prefix: &str) -> String {
        let n = REQ_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("zagi-call_{prefix}_{}_{n}", std::process::id())
    }

    fn sender_token(conn: &Connection) -> Result<String, String> {
        let name = conn
            .unique_name()
            .ok_or_else(|| "D-Bus chưa có unique_name".to_string())?;
        Ok(name.as_str().trim_start_matches(':').replace('.', "_"))
    }

    async fn call_portal_request<B: serde::Serialize + DynamicType>(
        conn: &Connection,
        token: &str,
        method: &str,
        body: &B,
    ) -> Result<HashMap<String, OwnedValue>, String> {
        let sender = sender_token(conn)?;
        let req_path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
        let req_obj = ObjectPath::try_from(req_path.as_str())
            .map_err(|e| format!("portal request path: {e}"))?;
        let proxy = zbus::Proxy::new(
            conn,
            "org.freedesktop.portal.Desktop",
            req_obj,
            "org.freedesktop.portal.Request",
        )
        .await
        .map_err(|e| format!("portal proxy: {e}"))?;

        let mut stream = proxy
            .receive_signal("Response")
            .await
            .map_err(|e| format!("đăng ký signal Response: {e}"))?;

        conn.call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.ScreenCast"),
            method,
            body,
        )
        .await
        .map_err(|e| format!("ScreenCast.{method}: {e}"))?;

        let sig = match tokio::time::timeout(std::time::Duration::from_secs(120), stream.next()).await {
            Ok(Some(sig)) => sig,
            Ok(None) => return Err("portal đóng kết nối".to_string()),
            Err(_) => {
                // Đóng request đang mở trên portal để hộp thoại chọn màn hình tự tắt khi quá hạn.
                let _ = proxy.call_method("Close", &()).await;
                return Err("hết thời gian chờ chọn màn hình".to_string());
            }
        };

        let (code, results): (u32, HashMap<String, OwnedValue>) = sig
            .body()
            .deserialize()
            .map_err(|e| format!("giải mã Response {method}: {e}"))?;
        match code {
            0 => Ok(results),
            1 => Err("Đã huỷ chọn màn hình".to_string()),
            other => Err(format!("Portal ScreenCast từ chối (code={other})")),
        }
    }

    pub async fn open_portal_stream() -> Result<PortalCastSession, String> {
        let conn = Connection::session()
            .await
            .map_err(|e| format!("kết nối D-Bus session: {e}"))?;

        // 1) CreateSession
        let req_tok = unique_token("create");
        let sess_tok = unique_token("sess");
        let mut create_opts: HashMap<&str, Value<'_>> = HashMap::new();
        create_opts.insert("handle_token", Value::from(req_tok.as_str()));
        create_opts.insert("session_handle_token", Value::from(sess_tok.as_str()));
        let create_res =
            call_portal_request(&conn, &req_tok, "CreateSession", &(create_opts,)).await?;
        let sess_str = create_res
            .get("session_handle")
            .and_then(|v| <&str>::try_from(v).ok())
            .map(str::to_string)
            .ok_or_else(|| "portal không trả session_handle".to_string())?;
        let session_path = OwnedObjectPath::try_from(sess_str.as_str())
            .map_err(|e| format!("session_handle không hợp lệ: {e}"))?;

        // 2) SelectSources: Monitor(1) | Window(2), single source, cursor Embedded(2)
        let sel_tok = unique_token("select");
        let mut sel_opts: HashMap<&str, Value<'_>> = HashMap::new();
        sel_opts.insert("handle_token", Value::from(sel_tok.as_str()));
        sel_opts.insert("types", Value::from(3u32));
        sel_opts.insert("multiple", Value::from(false));
        sel_opts.insert("cursor_mode", Value::from(2u32));
        if let Err(e) = call_portal_request(
            &conn,
            &sel_tok,
            "SelectSources",
            &(session_path.as_ref(), sel_opts),
        )
        .await
        {
            close_session_handle(&conn, &session_path).await;
            return Err(e);
        }

        // 3) Start → mở hộp chọn màn hình/cửa sổ gốc của hệ điều hành
        let start_tok = unique_token("start");
        let mut start_opts: HashMap<&str, Value<'_>> = HashMap::new();
        start_opts.insert("handle_token", Value::from(start_tok.as_str()));
        let start_res = match call_portal_request(
            &conn,
            &start_tok,
            "Start",
            &(session_path.as_ref(), "", start_opts),
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                close_session_handle(&conn, &session_path).await;
                return Err(e);
            }
        };

        let (node_id, pipewire_fd) = match open_pipewire_from_start(&conn, &session_path, &start_res).await {
            Ok(v) => v,
            Err(e) => {
                close_session_handle(&conn, &session_path).await;
                return Err(e);
            }
        };

        Ok(PortalCastSession {
            node_id,
            pipewire_fd: Some(pipewire_fd),
            session_path,
            conn,
        })
    }

    async fn open_pipewire_from_start(
        conn: &Connection,
        session_path: &OwnedObjectPath,
        start_res: &HashMap<String, OwnedValue>,
    ) -> Result<(u32, OwnedFd), String> {
        let streams_val = start_res
            .get("streams")
            .ok_or_else(|| "portal không trả danh sách stream".to_string())?;
        let streams: Vec<(u32, HashMap<String, OwnedValue>)> =
            TryFrom::try_from(streams_val.try_clone().map_err(|e| format!("clone streams: {e}"))?)
                .map_err(|e| format!("parse streams portal: {e}"))?;
        let node_id = streams
            .first()
            .map(|(id, _)| *id)
            .ok_or_else(|| "không có nguồn màn hình nào được chọn".to_string())?;

        // 4) OpenPipeWireRemote → lấy fd PipeWire
        let pw_opts: HashMap<&str, Value<'_>> = HashMap::new();
        let reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.ScreenCast"),
                "OpenPipeWireRemote",
                &(session_path.as_ref(), pw_opts),
            )
            .await
            .map_err(|e| format!("OpenPipeWireRemote: {e}"))?;
        let zfd: ZOwnedFd = reply
            .body()
            .deserialize()
            .map_err(|e| format!("giải mã PipeWire fd: {e}"))?;
        let pipewire_fd: OwnedFd = zfd.into();
        Ok((node_id, pipewire_fd))
    }
}

#[cfg(target_os = "linux")]
pub use linux::{open_portal_stream, PortalCastSession};

#[cfg(not(target_os = "linux"))]
pub struct PortalCastSession;

#[cfg(not(target_os = "linux"))]
impl PortalCastSession {
    pub async fn close(self) {}
}
