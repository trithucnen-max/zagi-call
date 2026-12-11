//! Parse event `act_type:"voip"` từ WS Zalo (verified 2026-10-29).
//!
//! WS event: `{"data":{"controls":[{"content":{"act_type":"voip","act":"ring_ring",
//! "data":"<json string>"}}]}}`
//! Trong `data`: `callId`, `uidFrom`, `uidN`, `params` (JSON string).

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct VoipEvent {
    /// ring_ring | answer | request | end_call | mute_audio | cancel | ...
    pub act: String,
    pub call_id: Option<String>,
    pub uid_from: String,
    pub uid_n: String,
    /// JSON đã parse từ `content.data`.
    pub data: Value,
    /// JSON đã parse từ `data.params` (nếu là string JSON).
    pub params: Value,
}

impl VoipEvent {
    pub fn str_param(&self, key: &str) -> Option<&str> {
        self.params.get(key).and_then(|v| v.as_str())
    }

    pub fn u64_param(&self, key: &str) -> Option<u64> {
        self.params
            .get(key)
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
    }
}

fn id_str(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::to_string)
        .or_else(|| v.as_i64().map(|n| n.to_string()))
        .or_else(|| v.as_u64().map(|n| n.to_string()))
}

/// Trả về các event voip trong một WS event.
pub fn parse_voip_events(event: &Value) -> Vec<VoipEvent> {
    let mut out = Vec::new();
    let controls = event
        .pointer("/data/controls")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for c in controls {
        let content = match c.get("content") {
            Some(v) => v,
            None => continue,
        };
        if content.get("act_type").and_then(|v| v.as_str()) != Some("voip") {
            continue;
        }
        let act = content
            .get("act")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let data = content
            .get("data")
            .and_then(|v| v.as_str())
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or(Value::Null);
        let params = data
            .get("params")
            .and_then(|p| p.as_str())
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .or_else(|| {
                data.get("params")
                    .filter(|p| p.is_object())
                    .cloned()
            })
            .unwrap_or(Value::Null);
        let call_id = data.get("callId").and_then(id_str);
        let uid_from = data
            .get("uidFrom")
            .and_then(id_str)
            .unwrap_or_default();
        let uid_n = data.get("uidN").and_then(id_str).unwrap_or_default();
        out.push(VoipEvent { act, call_id, uid_from, uid_n, data, params });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(act: &str) -> Value {
        let data = json!({
            "uidFrom": "111",
            "uidN": "222",
            "callId": "333",
            "params": "{\"rtpSerIp\":\"203.0.113.7:4200\",\"sessId\":\"abc\"}"
        })
        .to_string();
        json!({
            "error_code": 0,
            "data": {
                "controls": [{
                    "content": {"act_type": "voip", "act": act, "data": data}
                }]
            }
        })
    }

    #[test]
    fn parse_ring_ring() {
        let evs = parse_voip_events(&sample("ring_ring"));
        assert_eq!(evs.len(), 1);
        let e = &evs[0];
        assert_eq!(e.act, "ring_ring");
        assert_eq!(e.call_id.as_deref(), Some("333"));
        assert_eq!(e.uid_from, "111");
        assert_eq!(e.uid_n, "222");
        assert_eq!(e.str_param("rtpSerIp"), Some("203.0.113.7:4200"));
    }

    #[test]
    fn ignore_non_voip() {
        let ev = json!({"data":{"controls":[{"content":{"act_type":"typing"}}]}});
        assert!(parse_voip_events(&ev).is_empty());
    }
}
