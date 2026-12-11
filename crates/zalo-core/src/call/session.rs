//! State machine cuộc gọi 1-1 (thuần logic, không I/O).
//!
//! Caller: Idle → Dialing → Ringing (ring_ring) → Connecting (answer) → Connected
//! Callee: Idle → Ringing (request) → Connecting (answer) → Connected
//! Bất kỳ: end_call → Ended.

use serde_json::Value;

use super::events::VoipEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallRole {
    Caller,
    Callee,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallState {
    Idle,
    Dialing,
    Ringing,
    Connecting,
    Connected,
    Ended,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CallAction {
    None,
    /// Callee cần gửi ring_ring cho caller.
    SendRingRing,
    /// Caller cần gửi answerack.
    SendAnswerAck,
    /// Bắt đầu media: relay + key của phía bên kia.
    StartMedia { relay: String, remote_session: String },
    /// Kết thúc, gọi endcall/logendcall.
    Ended,
}

#[derive(Debug, Clone)]
pub struct CallSession {
    pub call_id: String,
    pub peer_uid: String,
    pub role: CallRole,
    pub state: CallState,
    /// Session/key của mình (30 ký tự đầu dùng làm SRTP key).
    pub local_session: Option<String>,
    /// Session/key của peer (từ answer.sessId hoặc request).
    pub remote_session: Option<String>,
    pub relay: Option<String>,
    pub stream_id: Option<[u8; 4]>,
}

impl CallSession {
    pub fn caller(call_id: impl Into<String>, peer_uid: impl Into<String>) -> Self {
        Self {
            call_id: call_id.into(),
            peer_uid: peer_uid.into(),
            role: CallRole::Caller,
            state: CallState::Dialing,
            local_session: None,
            remote_session: None,
            relay: None,
            stream_id: None,
        }
    }

    pub fn callee(call_id: impl Into<String>, peer_uid: impl Into<String>) -> Self {
        Self {
            call_id: call_id.into(),
            peer_uid: peer_uid.into(),
            role: CallRole::Callee,
            state: CallState::Ringing,
            local_session: None,
            remote_session: None,
            relay: None,
            stream_id: None,
        }
    }

    pub fn set_local_session(&mut self, session: String, relay: Option<String>) {
        self.local_session = Some(session);
        if relay.is_some() {
            self.relay = relay;
        }
    }

    /// Xử lý 1 event voip; trả action cần thực hiện.
    pub fn on_event(&mut self, ev: &VoipEvent) -> CallAction {
        // chỉ quan tâm event của cuộc gọi này
        if let Some(cid) = &ev.call_id {
            if !self.call_id.is_empty() && *cid != self.call_id {
                return CallAction::None;
            }
        }
        match ev.act.as_str() {
            "ring_ring" => {
                if self.role == CallRole::Caller {
                    self.state = CallState::Ringing;
                }
                CallAction::None
            }
            "request" => {
                if self.role == CallRole::Callee {
                    self.state = CallState::Ringing;
                    return CallAction::SendRingRing;
                }
                CallAction::None
            }
            "answer" => {
                if self.role != CallRole::Caller {
                    return CallAction::None;
                }
                let remote = ev
                    .str_param("sessId")
                    .or_else(|| ev.str_param("session"))
                    .unwrap_or_default()
                    .to_string();
                let relay = ev
                    .str_param("rtpSerIp")
                    .or_else(|| ev.str_param("rtpIP"))
                    .or_else(|| ev.str_param("rtpAddress"))
                    .unwrap_or_default()
                    .to_string();
                if !remote.is_empty() {
                    self.remote_session = Some(remote.clone());
                }
                if !relay.is_empty() {
                    self.relay = Some(relay.clone());
                }
                self.state = CallState::Connecting;
                if remote.is_empty() || relay.is_empty() {
                    return CallAction::SendAnswerAck;
                }
                CallAction::StartMedia { relay, remote_session: remote }
            }
            "end_call" | "cancel" | "logendcall" => {
                self.state = CallState::Ended;
                CallAction::Ended
            }
            _ => CallAction::None,
        }
    }

    pub fn mark_connected(&mut self) {
        self.state = CallState::Connected;
    }
}

/// Dữ liệu lấy từ response HTTP `requestcall`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RequestCallData {
    pub session: Option<String>,
    pub rtp: Option<String>,
    pub extend_data: Option<String>,
    /// Các relay server (`data.servers[].rtpaddr`) để echo probe.
    pub servers: Vec<String>,
    /// uid ngắn của caller/callee (voicecall API dùng các id này).
    pub from_id: Option<String>,
    pub to_id: Option<String>,
    /// `zrtc_config.srtpKey` — server sinh key media và trả cho caller ngay trong
    /// response (callee nhận cùng key qua event `request`). Xác minh từ ZCall Web
    /// (extension Chrome đọc `zrtc_config.srtpKey`) + log response thật.
    pub srtp_key: Option<String>,
}

fn find_str(v: &Value, keys: &[&str]) -> Option<String> {
    match v {
        Value::Object(m) => {
            for k in keys {
                if let Some(s) = m.get(*k).and_then(|x| x.as_str()) {
                    if !s.is_empty() {
                        return Some(s.to_string());
                    }
                }
            }
            for x in m.values() {
                if let Some(s) = find_str(x, keys) {
                    return Some(s);
                }
            }
            None
        }
        Value::Array(a) => a.iter().find_map(|x| find_str(x, keys)),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                serde_json::from_str::<Value>(trimmed)
                    .ok()
                    .and_then(|parsed| find_str(&parsed, keys))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Tìm session/relay trong response (hỗ trợ cả envelope `/data/...` khi gọi HTTP
/// trực tiếp lẫn object phẳng `/...` sau khi đã gỡ lớp bọc `data`).
pub fn parse_request_call_response(v: &Value) -> RequestCallData {
    let parsed_str;
    let root = match v {
        Value::String(s) => {
            parsed_str = serde_json::from_str::<Value>(s.trim()).unwrap_or(Value::Null);
            &parsed_str
        }
        other => other,
    };

    let mut servers = Vec::new();
    let srv_arr = root
        .pointer("/data/servers")
        .or_else(|| root.pointer("/servers"))
        .and_then(|x| x.as_array());
    if let Some(arr) = srv_arr {
        for s in arr {
            let addr = s
                .get("rtpaddr")
                .or_else(|| s.get("rtp"))
                .and_then(|x| x.as_str());
            if let Some(addr) = addr {
                if !addr.is_empty() && !servers.iter().any(|x| x == addr) {
                    servers.push(addr.to_string());
                }
            }
        }
    }
    fn id_field(v: &Value, key: &str) -> Option<String> {
        v.pointer(&format!("/data/{key}"))
            .or_else(|| v.pointer(&format!("/{key}")))
            .and_then(|x| {
                x.as_str()
                    .map(str::to_string)
                    .or_else(|| x.as_u64().map(|n| n.to_string()))
                    .or_else(|| x.as_i64().map(|n| n.to_string()))
            })
    }
    RequestCallData {
        session: find_str(root, &["session", "session_id", "sessId"]),
        rtp: find_str(root, &["rtpSerIp", "rtpAddress", "rtpIP", "rtpaddr", "rtp"]),
        extend_data: find_str(root, &["extendData", "extraData"]),
        servers,
        from_id: id_field(root, "fromId"),
        to_id: id_field(root, "toId"),
        // key media nằm trong `zrtc_config` (object lồng) — đi cụ thể pointer,
        // không dùng find_str vì có thể đụng field trùng tên khác.
        srtp_key: root
            .pointer("/data/zrtc_config/srtpKey")
            .or_else(|| root.pointer("/zrtc_config/srtpKey"))
            .and_then(|x| x.as_str())
            .filter(|s| s.len() >= 30)
            .map(str::to_string),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ev(act: &str, params: Value) -> VoipEvent {
        VoipEvent {
            act: act.into(),
            call_id: Some("123".into()),
            uid_from: "999".into(),
            uid_n: "888".into(),
            data: json!({}),
            params,
        }
    }

    #[test]
    fn caller_flow() {
        let mut c = CallSession::caller("123", "999");
        assert_eq!(c.on_event(&ev("ring_ring", json!({}))), CallAction::None);
        assert_eq!(c.state, CallState::Ringing);
        let a = c.on_event(&ev(
            "answer",
            json!({"sessId": "abc", "rtpSerIp": "203.0.113.7:4200"}),
        ));
        assert_eq!(
            a,
            CallAction::StartMedia {
                relay: "203.0.113.7:4200".into(),
                remote_session: "abc".into()
            }
        );
        assert_eq!(c.state, CallState::Connecting);
        c.mark_connected();
        assert_eq!(c.state, CallState::Connected);
        assert_eq!(c.on_event(&ev("end_call", json!({}))), CallAction::Ended);
        assert_eq!(c.state, CallState::Ended);
    }

    #[test]
    fn callee_flow() {
        let mut c = CallSession::callee("123", "999");
        assert_eq!(c.on_event(&ev("request", json!({}))), CallAction::SendRingRing);
        assert_eq!(c.state, CallState::Ringing);
        c.set_local_session("localkey".into(), Some("198.51.100.1:4200".into()));
        assert_eq!(c.local_session.as_deref(), Some("localkey"));
        assert_eq!(c.relay.as_deref(), Some("198.51.100.1:4200"));
    }

    #[test]
    fn ignore_other_call() {
        let mut c = CallSession::caller("123", "999");
        let mut e = ev("answer", json!({"sessId": "x", "rtpSerIp": "y"}));
        e.call_id = Some("999".into());
        assert_eq!(c.on_event(&e), CallAction::None);
        assert_eq!(c.state, CallState::Dialing);
    }

    #[test]
    fn parse_response() {
        let v = json!({"data":{"session":"abc","rtpSerIp":"203.0.113.7:4200","extendData":"{}"}});
        let d = parse_request_call_response(&v);
        assert_eq!(d.session.as_deref(), Some("abc"));
        assert_eq!(d.rtp.as_deref(), Some("203.0.113.7:4200"));
        assert_eq!(d.extend_data.as_deref(), Some("{}"));
    }

    #[test]
    fn parse_unwrapped_ipc_response() {
        let v = json!({
            "sessId": "sess-152",
            "rtpIP": "203.0.113.7:4200",
            "servers": [{"rtpaddr": "203.0.113.8:4200", "rtcpaddr": "203.0.113.8:4200"}],
            "fromId": 100589984,
            "toId": 200689985
        });
        let d = parse_request_call_response(&v);
        assert_eq!(d.session.as_deref(), Some("sess-152"));
        assert_eq!(d.rtp.as_deref(), Some("203.0.113.7:4200"));
        assert_eq!(d.servers, vec!["203.0.113.8:4200"]);
        assert_eq!(d.from_id.as_deref(), Some("100589984"));
        assert_eq!(d.to_id.as_deref(), Some("200689985"));
    }

    #[test]
    fn random_session_shape() {
        let s = random_session(152);
        assert_eq!(s.len(), 152);
        assert!(s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
        assert_ne!(random_session(152), s);
        assert!(crate::call::srtp::SrtpKey::from_session_blob(&s).is_ok());
    }
}

/// Sinh session phía **callee** (bên nhận) — 30 ký tự đầu là khoá SRTP.
///
/// Caller lấy session từ `requestcall`; callee không có API tương đương nên
/// tự sinh (cùng bảng ký tự, cùng độ dài 152) rồi gửi trong `answer`.
pub fn random_session(len: usize) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";
    let bytes: Vec<u8> = (0..len).map(|_| CHARS[rand::random::<usize>() % CHARS.len()]).collect();
    String::from_utf8(bytes).expect("ascii")
}
