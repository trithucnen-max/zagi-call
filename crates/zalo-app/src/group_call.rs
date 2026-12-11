//! Cuộc gọi nhóm **đến** (giai đoạn 1: chỉ đổ chuông / huỷ / bỏ lỡ, chưa join media).
//!
//! Cấu trúc dữ liệu sự kiện `group_request` trên kênh VoIP:
//! `{act_type:"voip", act:"group_request", data:{ id, groupId, groupName, groupAvatar, hostCall,
//!   fromId, receiverId, callType, partnerInfo:[{userId,name,avatar,audioState,videoState,callState,
//!   timeJoinCall,lastActivate}], callSetting:{servers:[{rtpaddr,rtcpaddr,…}], session, zrtcConfig},
//!   mapNoiseId, maxUsers, pingTimeout, interval, … }}`.
//! `group_cancel`: `data:{id, hostCall, userId, receiverId, ts, status:3}`.
//! `group_ring_ring`: `data:{id, fromId, receiverId, ts, status:0}`.

use serde_json::{json, Value};

/// Thông tin kết nối ZRTC media của phòng gọi nhóm (`callSetting` trong `group_request` / `12433` / `12043`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GroupMediaInfo {
    /// Danh sách địa chỉ UDP relay (`IP|port` hoặc `IP:port`) từ `callSetting.servers[*].rtpaddr`.
    pub servers: Vec<String>,
    /// Địa chỉ RTCP (`servers[*].rtcpaddr`) — Zavi SFU nhận RR/PLI/TWCC ở cổng riêng.
    pub rtcp_servers: Vec<String>,
    /// Chuỗi `session` (~154 ký tự) cấp cho cuộc gọi nhóm.
    pub session: String,
    /// Khóa SRTP 30 byte riêng trong `callSetting.zrtcConfig.srtpKey` (nếu có).
    pub srtp_key: String,
    /// Địa chỉ server đầu tiên giữ nguyên chuỗi gốc (`IP:port`) — `12434.data` cần
    /// `rtpAddress`/`rtcpAddress`/IPv6 để server dựng `group_request` cho callee.
    pub rtp_addr_raw: String,
    pub rtcp_addr_raw: String,
    pub rtp_addr_v6: String,
    pub rtcp_addr_v6: String,
    pub call_id_u32: u32,
    pub my_ssrc: u32,
    pub host_ssrc: u32,
}

impl GroupMediaInfo {
    fn push_addr(out: &mut Vec<String>, s: &str) {
        let trimmed = s.trim();
        if !trimmed.is_empty() && !out.iter().any(|x| x == trimmed) {
            out.push(trimmed.to_string());
        }
    }

    pub fn absorb_from(&mut self, v: &Value) {
        self.absorb_depth(v, 0);
    }

    fn absorb_depth(&mut self, v: &Value, depth: u8) {
        if depth > 4 {
            return;
        }
        let obj = unwrap_json(v);
        if !obj.is_object() {
            return;
        }
        for sub_key in ["data", "params", "callSetting"] {
            if let Some(sub) = obj.get(sub_key) {
                self.absorb_depth(sub, depth + 1);
            }
        }
        self.absorb_flat(&obj);
    }

    fn absorb_flat(&mut self, obj: &Value) {
        if let Some(cs) = obj.get("callSetting") {
            let cs_obj = unwrap_json(cs);
            if cs_obj.is_object() {
                self.absorb_flat(&cs_obj);
            }
        }
        if let Some(arr) = obj.get("servers").and_then(Value::as_array) {
            for item in arr {
                if let Some(s) = item.as_str() {
                    Self::push_addr(&mut self.servers, s);
                } else if item.is_object() {
                    for k in ["rtpaddr", "rtpAddr", "rtpAddress", "addr"] {
                        let v = scalar(item.get(k));
                        if !v.is_empty() {
                            Self::push_addr(&mut self.servers, &v);
                            break;
                        }
                    }
                    for k in ["rtcpaddr", "rtcpAddr", "rtcpAddress"] {
                        let v = scalar(item.get(k));
                        if !v.is_empty() {
                            Self::push_addr(&mut self.rtcp_servers, &v);
                            break;
                        }
                    }
                    // Giữ chuỗi gốc của server đầu tiên cho `12434.data`.
                    if self.rtp_addr_raw.is_empty() {
                        self.rtp_addr_raw = scalar(
                            item.get("rtpaddr")
                                .or_else(|| item.get("rtpAddr"))
                                .or_else(|| item.get("rtpAddress")),
                        );
                    }
                    if self.rtcp_addr_raw.is_empty() {
                        self.rtcp_addr_raw = scalar(
                            item.get("rtcpaddr")
                                .or_else(|| item.get("rtcpAddr"))
                                .or_else(|| item.get("rtcpAddress")),
                        );
                    }
                    if self.rtp_addr_v6.is_empty() {
                        self.rtp_addr_v6 = scalar(
                            item.get("rtpaddrIPv6")
                                .or_else(|| item.get("rtpAddrIPv6"))
                                .or_else(|| item.get("rtpIPv6")),
                        );
                    }
                    if self.rtcp_addr_v6.is_empty() {
                        self.rtcp_addr_v6 = scalar(
                            item.get("rtcpaddrIPv6")
                                .or_else(|| item.get("rtcpAddrIPv6"))
                                .or_else(|| item.get("rtcpIPv6")),
                        );
                    }
                }
            }
        }
        for k in ["rtpaddr", "rtpAddr", "rtpAddress"] {
            let v = scalar(obj.get(k));
            if !v.is_empty() {
                Self::push_addr(&mut self.servers, &v);
            }
        }
        let sess = scalar(obj.get("session").or_else(|| obj.get("sessId")));
        if sess.len() > self.session.len() {
            self.session = sess;
        }
        if let Some(zc) = obj.get("zrtcConfig") {
            let zc_obj = unwrap_json(zc);
            for k in ["srtpKey", "srtp_key", "key"] {
                let sk = scalar(zc_obj.get(k));
                if sk.len() >= 30 {
                    self.srtp_key = sk;
                    break;
                }
            }
        }
        let top_sk = scalar(obj.get("srtpKey").or_else(|| obj.get("srtp_key")));
        if top_sk.len() >= 30 {
            self.srtp_key = top_sk;
        }
    }

    pub fn has_viable_session(&self) -> bool {
        !self.servers.is_empty() && (self.session.len() >= 30 || self.srtp_key.len() >= 30)
    }
}

/// Cuộc gọi nhóm đang đổ chuông trên máy này.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupRing {
    pub call_id: String,
    pub group_id: String,
    /// ID nhóm 18 chữ số (`groupNoiseId` trong `group_request`, trùng với `g<id>` của cuộc trò chuyện).
    pub group_noise_id: String,
    pub host: String,
    pub receiver: String,
    pub name: String,
    pub avatar: String,
    pub video: bool,
    pub members: usize,
    pub host_name: String,
    /// UID 64-bit của người gọi (`mapNoiseId` ánh xạ ngược về `hostCall`) để hiển thị đúng avatar/tên trong khung chat nhóm.
    pub host_uid64: String,
    /// Toàn bộ ánh xạ `uid dài (noise) -> uid ngắn` của người đang trong cuộc gọi.
    pub noise_map: Vec<(String, String)>,
    /// `callType` gốc từ event (nhóm: 1 = video, 0/5 = thoại; 3/6 domain 1-1) —
    /// gửi lại nguyên giá trị cho server.
    pub call_type: u64,
    /// UID dài của người được mời (dùng cho `12434` — server đòi `partners` dạng uid dài).
    pub long_partners: Vec<String>,
    /// `maxUsers` server cấp trong phản hồi `12433` (mặc định 10).
    pub max_users: u64,
    /// uid các thành viên trong `partnerInfo` (làm `partners` khi thử answer/endcall).
    pub partner_ids: Vec<String>,
    /// Trạng thái của chính mình trong `partnerInfo` (callState, audioState, videoState).
    pub my_call_state: Option<u64>,
    pub my_audio_state: Option<u64>,
    pub my_video_state: Option<u64>,
    /// Toàn bộ `partnerInfo` (tên/avatar/trạng thái) để dựng lưới thành viên.
    pub partners: Vec<GroupMember>,
    /// Chu kỳ `group/ping` (giây, 3..=30; `interval` từ server — nhận cả giây lẫn ms).
    pub ping_interval_secs: u64,
    /// Cấu hình ZRTC relay + SRTP của phòng gọi nhóm.
    pub media: GroupMediaInfo,
}

/// Một thành viên trong cuộc gọi nhóm (tên/avatar lấy từ `group_request.partnerInfo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupMember {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub call_state: Option<u64>,
    pub audio: Option<u64>,
    pub video: Option<u64>,
    /// `timeJoinCall` server cấp cho thành viên (dùng làm `joinTime` khi log kết thúc).
    pub join_time: Option<u64>,
}

impl GroupMember {
    fn from_value(p: &Value) -> Option<Self> {
        let id = scalar(p.get("userId"));
        if id.is_empty() {
            return None;
        }
        Some(Self {
            id,
            name: scalar(p.get("name")),
            avatar: scalar(p.get("avatar")),
            call_state: num_of(p.get("callState")),
            audio: num_of(p.get("audioState").or_else(|| p.get("audiostate"))),
            video: num_of(p.get("videoState").or_else(|| p.get("videostate"))),
            join_time: num_of(p.get("timeJoinCall")),
        })
    }

    /// Dạng JSON cho `state.members` của `call.js` (`{id,src,name,avatar,muted,video}`).
    pub fn ui_json(&self) -> Value {
        json!({
            "id": id_value(&self.id),
            "src": self.id,
            "name": self.name,
            "avatar": self.avatar,
            "muted": self.audio == Some(1),
            // Wire `videoState` nghịch đảo với "camera bật" (0 = đang gửi hình).
            // UI dùng `video` theo nghĩa thường, nên đảo lại ở đây.
            "video": self.video == Some(0),
            "callState": self.call_state.map(|v| json!(v)).unwrap_or(Value::Null),
        })
    }
}

/// Giải JSON-string lồng nhau (server hay trả `data`/`params` dạng chuỗi JSON).
fn unwrap_json(v: &Value) -> Value {
    match v {
        Value::String(s) => serde_json::from_str::<Value>(s.trim()).unwrap_or(Value::Null),
        other => other.clone(),
    }
}

/// Kết quả phân tích phản hồi `group/ping` (12097).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PingInfo {
    pub members: Vec<GroupMember>,
    /// `true` chỉ khi phản hồi thực sự có mảng `partnerInfo` (phân biệt với keepalive rỗng).
    pub has_roster: bool,
    /// `num_members` server báo (nếu có) — dùng để phát hiện người đã rời phòng.
    pub num_members: Option<u64>,
    /// `error != 0` trong body hoặc lỗi HTTP chuyển tiếp (`__error`).
    pub failed: bool,
}

/// `recvSignal 12097.data`: `{data:<json|string>, message}`, `{data:{params:<json|string>}}` hoặc `{__error:{…}}`.
pub fn parse_ping_response(data: &Value) -> PingInfo {
    if data.get("__error").is_some() {
        return PingInfo {
            members: Vec::new(),
            has_roster: false,
            num_members: None,
            failed: true,
        };
    }
    let mut objects: Vec<Value> = Vec::new();
    fn collect_ping_objs(v: &Value, depth: u8, out: &mut Vec<Value>) {
        if depth > 4 {
            return;
        }
        let obj = unwrap_json(v);
        if !obj.is_object() {
            return;
        }
        for k in ["params", "data"] {
            if let Some(sub) = obj.get(k) {
                collect_ping_objs(sub, depth + 1, out);
            }
        }
        out.push(obj);
    }
    collect_ping_objs(data, 0, &mut objects);
    let mut members: Vec<GroupMember> = Vec::new();
    let mut has_roster = false;
    let mut failed = false;
    let mut num_members = None;
    for obj in &objects {
        if !has_roster {
            if let Some(arr) = obj.get("partnerInfo").and_then(Value::as_array) {
                members = arr.iter().filter_map(GroupMember::from_value).collect();
                has_roster = true;
            }
        }
        if num_members.is_none() {
            num_members = num_of(obj.get("num_members").or_else(|| obj.get("numMembers")));
        }
        if let Some(e) = num_of(obj.get("error").or_else(|| obj.get("error_code"))) {
            // `-3` ("List incall empty") là trạng thái bình thường lúc mới gọi đi, không phải lỗi rớt phòng.
            if e != 0 {
                failed = true;
            }
        }
    }
    PingInfo {
        members,
        has_roster,
        num_members,
        failed,
    }
}

/// Cuộc gọi nhóm đã `answer`+`join`, đang ở lại phòng (chưa có media).
#[derive(Debug, Clone)]
pub struct GroupCall {
    pub ring: GroupRing,
    pub members: Vec<GroupMember>,
    pub started_at_ms: u64,
    pub ping_failures: u8,
}

impl GroupCall {
    pub fn new(ring: GroupRing, started_at_ms: u64) -> Self {
        let members = ring.partners.clone();
        Self { ring, members, started_at_ms, ping_failures: 0 }
    }

    /// Gộp trạng thái mới (giữ tên/avatar đã biết). `true` nếu có thay đổi.
    pub fn merge(&mut self, incoming: &[GroupMember]) -> bool {
        let mut changed = false;
        for m in incoming {
            match self.members.iter_mut().find(|x| x.id == m.id) {
                Some(cur) => {
                    let before = cur.clone();
                    if cur.name.is_empty() && !m.name.is_empty() { cur.name = m.name.clone(); }
                    if cur.avatar.is_empty() && !m.avatar.is_empty() { cur.avatar = m.avatar.clone(); }
                    if m.call_state.is_some() { cur.call_state = m.call_state; }
                    if m.audio.is_some() { cur.audio = m.audio; }
                    if m.video.is_some() { cur.video = m.video; }
                    if m.join_time.is_some() { cur.join_time = m.join_time; }
                    changed |= *cur != before;
                }
                None => {
                    self.members.push(m.clone());
                    changed = true;
                }
            }
        }
        changed
    }

    /// Cập nhật từ phản hồi ping. Trả `true` nếu roster đổi. Đếm lỗi liên tiếp.
    pub fn apply_ping(&mut self, data: &Value) -> bool {
        let info = parse_ping_response(data);
        if info.failed {
            self.ping_failures = self.ping_failures.saturating_add(1);
            return false;
        }
        self.ping_failures = 0;
        let mut changed = self.merge(&info.members);
        // Chỉ đánh dấu vắng mặt khi phản hồi ping thực sự gửi kèm `partnerInfo` đầy đủ.
        // Phản hồi keepalive rỗng (không chứa `partnerInfo`) TUYỆT ĐỐI KHÔNG được đẩy
        // đối phương đang gọi về `call_state = 4` (từng làm mất khung video sau 10s).
        if info.has_roster {
            let reported = info.num_members.unwrap_or(info.members.len() as u64) as usize;
            if reported < self.members.len() {
                let me = self.ring.receiver.clone();
                let present: Vec<String> = info.members.iter().map(|m| m.id.clone()).collect();
                for m in self.members.iter_mut() {
                    if m.id == me || present.contains(&m.id) {
                        continue;
                    }
                    let next = if m.join_time.is_some() { 0 } else { 4 };
                    if m.call_state != Some(next) {
                        m.call_state = Some(next);
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// Gộp toàn bộ danh sách thành viên từ sự kiện `group_add_user`:
    /// `{id, fromId, hostCall, groupId, toId, addType, mapNoiseId, partnerInfo:[{userId,name,
    /// avatar,callState,audioState,videoState,timeJoinCall,lastActivate}]}`.
    ///
    /// Đây là event duy nhất mang **tên + avatar** của thành viên mới được mời; trước đây
    /// engine bỏ qua nên tile mới chỉ có uid và không có avatar.
    pub fn apply_roster_event(&mut self, ev: &Value) -> bool {
        let d = inner(ev);
        let cid = scalar(d.get("callId").or_else(|| d.get("id")));
        if !cid.is_empty() && cid != self.ring.call_id {
            return false;
        }
        // Phản hồi HTTP `12435` bọc payload trong `params` (chuỗi JSON) và dùng khoá
        // `noise` thay cho `mapNoiseId`.
        let sub = d
            .get("params")
            .map(unwrap_json)
            .filter(|v| v.is_object());
        let root = sub.as_ref().unwrap_or(d);
        let mut changed = false;
        if let Some(map) = root
            .get("mapNoiseId")
            .or_else(|| root.get("noise"))
            .and_then(Value::as_object)
        {
            for (long, short) in map {
                let short = scalar(Some(short));
                // `-1` = server không ánh xạ được / người không hợp lệ.
                let long = long.trim();
                if long.is_empty() {
                    continue;
                }
                if !self.ring.noise_map.iter().any(|(l, _)| l == long) {
                    self.ring.noise_map.push((long.to_string(), short.clone()));
                    changed = true;
                }
            }
        }
        if let Some(arr) = root.get("partnerInfo").and_then(Value::as_array) {
            let incoming: Vec<GroupMember> =
                arr.iter().filter_map(GroupMember::from_value).collect();
            for m in &incoming {
                if !self.ring.partner_ids.iter().any(|x| x == &m.id) {
                    self.ring.partner_ids.push(m.id.clone());
                    changed = true;
                }
            }
            changed |= self.merge(&incoming);
            self.ring.members = self.ring.members.max(self.members.len());
        }
        // `toId` đôi khi là nguồn duy nhất báo thành viên mới (partnerInfo có thể rỗng).
        if let Some(to) = root.get("toId").and_then(Value::as_array) {
            let fresh: Vec<GroupMember> = to
                .iter()
                .filter_map(|v| {
                    let id = scalar(Some(v));
                    if id.is_empty() || self.members.iter().any(|m| m.id == id) {
                        return None;
                    }
                    Some(GroupMember {
                        id,
                        name: String::new(),
                        avatar: String::new(),
                        call_state: Some(1),
                        audio: Some(0),
                        video: Some(0),
                        join_time: None,
                    })
                })
                .collect();
            changed |= self.merge(&fresh);
        }
        changed
    }

    /// Thành viên khác bấm trả lời (`group_answer`: `fromId` là uid ngắn vừa vào phòng).
    pub fn apply_member_answer(&mut self, ev: &Value) -> bool {
        let d = inner(ev);
        let cid = scalar(d.get("callId").or_else(|| d.get("id")));
        if !cid.is_empty() && cid != self.ring.call_id {
            return false;
        }
        let from = scalar(d.get("fromId").or_else(|| d.get("userId")));
        if from.is_empty() || (!self.ring.receiver.is_empty() && from == self.ring.receiver) {
            return false;
        }
        if !self.ring.partner_ids.iter().any(|x| x == &from) {
            self.ring.partner_ids.push(from.clone());
        }
        self.merge(&[GroupMember {
            id: from,
            name: String::new(),
            avatar: String::new(),
            call_state: Some(3),
            audio: Some(0),
            video: Some(0),
            join_time: None,
        }])
    }

    /// Một thành viên (không phải chủ phòng) rời cuộc gọi. Trả `true` nếu roster đổi;
    /// `false` khi event là chủ phòng kết thúc cả cuộc gọi (để caller xử lý `leave`).
    pub fn apply_member_left(&mut self, ev: &Value) -> bool {
        let d = inner(ev);
        let cid = scalar(d.get("callId").or_else(|| d.get("id")));
        if !cid.is_empty() && cid != self.ring.call_id {
            return false;
        }
        let from = scalar(d.get("fromId").or_else(|| d.get("userId")));
        if from.is_empty() {
            return false;
        }
        if !self.ring.host.is_empty() && from == self.ring.host {
            return false;
        }
        if let Some(m) = self.members.iter_mut().find(|m| m.id == from) {
            if m.call_state == Some(0) {
                return false;
            }
            m.call_state = Some(0);
            m.audio = Some(1);
            m.video = Some(0);
            return true;
        }
        false
    }

    /// Cập nhật từ event `group_broadcast` (`userId,audioState,videoState,callState`). Chỉ khi đúng cuộc gọi.
    pub fn apply_broadcast(&mut self, ev: &Value) -> bool {
        let d = inner(ev);
        let cid = scalar(d.get("callId").or_else(|| d.get("id")));
        if !cid.is_empty() && cid != self.ring.call_id {
            return false;
        }
        match GroupMember::from_value(d) {
            Some(m) => self.merge(&[m]),
            None => false,
        }
    }

    /// `sendSignal 12446` (`group/finish`): log kết thúc của riêng mình (như `logendcall` của 1-1).
    /// `joinTime` lấy `timeJoinCall` server cấp cho mình; thiếu thì dùng thời điểm vào phòng (ms).
    pub fn finish_payload(&self, duration_secs: u64) -> Value {
        let me = self.ring.receiver.as_str();
        let join_time = self
            .members
            .iter()
            .find(|m| !me.is_empty() && m.id == me)
            .and_then(|m| m.join_time)
            .unwrap_or(self.started_at_ms);
        json!({
            "callId": id_value(&self.ring.call_id),
            "callType": self.ring.call_type,
            "data": json!({"Codec": "opus/16000/1", "NewZRTC": 1, "SrtpMode": 1, "sysInfo": "zcall-engine", "Group": 1}).to_string(),
            "duration": duration_secs,
            "hostCall": id_value(&self.ring.host),
            "partners": Value::Array(self.ring.partner_ids.iter().map(|p| id_value(p)).collect()),
            // 50 = cuộc gọi có thời lượng (giống logendcall 1-1), 103 = không trả lời/không vào được.
            "status": if duration_secs > 0 { 50 } else { 103 },
            "joinTime": join_time,
        })
    }

    /// Tuổi cuộc gọi (ms) tại thời điểm `now_ms`.
    pub fn started_age_ms(&self, now_ms: u64) -> u64 {
        now_ms.saturating_sub(self.started_at_ms)
    }

    /// Thành viên cho UI: chủ phòng đứng đầu, bản thân đứng cuối (cờ `self`), còn lại giữ thứ tự server.
    pub fn ui_members(&self) -> Vec<Value> {
        let host = self.ring.host.as_str();
        let me = self.ring.receiver.as_str();
        let rank = |m: &GroupMember| -> u8 {
            if !host.is_empty() && m.id == host { 0 } else if !me.is_empty() && m.id == me { 2 } else { 1 }
        };
        let mut sorted: Vec<&GroupMember> = self.members.iter().collect();
        sorted.sort_by_key(|m| rank(m)); // sort ổn định
        sorted
            .into_iter()
            .map(|m| {
                let mut v = m.ui_json();
                if !me.is_empty() && m.id == me {
                    v["self"] = json!(true);
                }
                v
            })
            .collect()
    }

    /// Event kết thúc phía server thuộc cuộc gọi này?
    pub fn is_ended_by(&self, ev: &Value) -> bool {
        let d = inner(ev);
        let cid = scalar(d.get("callId").or_else(|| d.get("id")));
        !cid.is_empty() && cid == self.ring.call_id
    }

    /// Đồng bộ trạng thái mic/cam/callState của chính mình trong roster `members`.
    pub fn set_self_media_state(&mut self, muted: bool, cam_on: bool, call_state: u64) -> bool {
        let me = self.ring.receiver.as_str();
        if me.is_empty() {
            return false;
        }
        let next_audio = Some(if muted { 1 } else { 0 });
        // `video` lưu giá trị **wire** của `videoState`: nghịch đảo với cam bật
        // (0 = đang gửi hình). Nhờ vậy `my_video_state`/`ui_json` nhất quán.
        let next_video = Some(if cam_on { 0 } else { 1 });
        let next_cs = Some(call_state);
        if let Some(cur) = self.members.iter_mut().find(|m| m.id == me) {
            let changed = cur.audio != next_audio || cur.video != next_video || cur.call_state != next_cs;
            cur.audio = next_audio;
            cur.video = next_video;
            cur.call_state = next_cs;
            changed
        } else {
            self.members.push(GroupMember {
                id: me.to_string(),
                name: "Tôi".to_string(),
                avatar: String::new(),
                call_state: next_cs,
                audio: next_audio,
                video: next_video,
                join_time: Some(self.started_at_ms),
            });
            true
        }
    }
}

/// `callState` khi đã `answer` vào phòng nhưng chưa có media (quan sát: 1 mời, 2 đã vào, 3 media).
pub const IN_ROOM_CALL_STATE: u64 = 2;
/// `callState` khi luồng ZRTC media nhóm đã kết nối.
pub const ACTIVE_MEDIA_CALL_STATE: u64 = 3;

/// Số nếu chuỗi toàn chữ số (giữ kiểu JSON number như event gốc), ngược lại giữ chuỗi.
pub fn id_value(s: &str) -> Value {
    s.parse::<u64>().map(Value::from).unwrap_or_else(|_| Value::String(s.to_string()))
}

fn num_of(v: Option<&Value>) -> Option<u64> {
    v.and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.trim().parse().ok())))
}

fn scalar(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// `data` của event; chấp nhận cả event đã bóc vỏ.
fn inner(ev: &Value) -> &Value {
    match ev.get("data") {
        Some(d) if d.is_object() => d,
        _ => ev,
    }
}

impl GroupRing {
    /// Dựng từ event `group_request`. `None` nếu thiếu `id` (không thể theo dõi huỷ/nhỡ).
    pub fn from_event(ev: &Value) -> Option<Self> {
        let d = inner(ev);
        let call_id = scalar(d.get("id"));
        if call_id.is_empty() {
            return None;
        }
        let host = scalar(d.get("hostCall"));
        let partners = d.get("partnerInfo").and_then(Value::as_array);
        let host_name = partners
            .and_then(|a| {
                a.iter()
                    .find(|p| !host.is_empty() && scalar(p.get("userId")) == host)
                    .map(|p| scalar(p.get("name")))
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| scalar(d.get("Dname")));
        let host_uid64 = d
            .get("mapNoiseId")
            .and_then(Value::as_object)
            .and_then(|m| {
                m.iter()
                    .find(|(_, v)| !host.is_empty() && scalar(Some(*v)) == host)
                    .map(|(k, _)| k.trim().to_string())
            })
            .unwrap_or_default();
        let noise_map: Vec<(String, String)> = d
            .get("mapNoiseId")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .map(|(k, v)| (k.trim().to_string(), scalar(Some(v))))
                    .filter(|(k, v)| !k.is_empty() && !v.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let name = {
            let n = scalar(d.get("groupName"));
            if n.is_empty() {
                let dn = scalar(d.get("Dname"));
                if dn.is_empty() { "Cuộc gọi nhóm".to_string() } else { dn }
            } else {
                n
            }
        };
        let avatar = {
            let a = scalar(d.get("groupAvatar"));
            if a.is_empty() { scalar(d.get("avatar")) } else { a }
        };
        // Ngữ nghĩa `callType` cho CUỘC GỌI NHÓM (đối chiếu ZCall Web group.js:447 —
        // bản gọi nhóm hoạt động thật): `1 = video`, `0 = thoại`. Giữ 3/6 là video
        // (một số event server vẫn trả theo domain 1-1). 5 = nhóm thoại.
        let call_type = num_of(d.get("callType")).unwrap_or(1);
        let video = matches!(call_type, 1 | 3 | 6);
        let receiver = scalar(d.get("receiverId"));
        let me = partners.and_then(|a| {
            a.iter()
                .find(|p| !receiver.is_empty() && scalar(p.get("userId")) == receiver)
        });
        let partner_list: Vec<GroupMember> = partners
            .map(|a| a.iter().filter_map(GroupMember::from_value).collect())
            .unwrap_or_default();
        let ping_interval_secs = match num_of(d.get("interval")) {
            Some(v) if v >= 1000 => (v / 1000).clamp(3, 30),
            Some(v) if v > 0 => v.clamp(3, 30),
            _ => 10,
        };
        let partner_ids: Vec<String> = partners
            .map(|a| a.iter().map(|p| scalar(p.get("userId"))).filter(|x| !x.is_empty()).collect())
            .unwrap_or_default();
        let mut media = GroupMediaInfo {
            servers: Vec::new(),
            rtcp_servers: Vec::new(),
            session: String::new(),
            srtp_key: String::new(),
            rtp_addr_raw: String::new(),
            rtcp_addr_raw: String::new(),
            rtp_addr_v6: String::new(),
            rtcp_addr_v6: String::new(),
            call_id_u32: call_id.parse::<u64>().unwrap_or(0) as u32,
            my_ssrc: receiver.parse::<u64>().unwrap_or(0) as u32,
            host_ssrc: host.parse::<u64>().unwrap_or(0) as u32,
        };
        media.absorb_from(d);
        Some(Self {
            call_id,
            group_id: scalar(d.get("groupId")),
            group_noise_id: scalar(d.get("groupNoiseId")),
            host,
            receiver,
            name,
            avatar,
            video,
            members: partners.map(Vec::len).unwrap_or(0),
            host_name,
            host_uid64,
            long_partners: noise_map.iter().map(|(l, _)| l.clone()).collect(),
            max_users: num_of(d.get("maxUsers")).unwrap_or(10),
            noise_map,
            call_type,
            partner_ids,
            my_call_state: me.and_then(|p| num_of(p.get("callState"))),
            my_audio_state: me.and_then(|p| num_of(p.get("audioState"))),
            my_video_state: me.and_then(|p| num_of(p.get("videoState"))),
            partners: partner_list,
            ping_interval_secs,
            media,
        })
    }

    /// Khởi tạo thông tin cuộc gọi nhóm **đi** do chính máy này tạo (`makeCall` type 5/6).
    pub fn new_outgoing(
        call_id: u64,
        group_id: String,
        name: String,
        avatar: String,
        own_uid: u32,
        video: bool,
        invited: Vec<GroupMember>,
    ) -> Self {
        let me = if own_uid != 0 {
            own_uid.to_string()
        } else {
            String::new()
        };
        let mut partner_ids: Vec<String> = invited
            .iter()
            .map(|m| m.id.clone())
            .filter(|id| !id.is_empty())
            .collect();
        if !me.is_empty() && !partner_ids.iter().any(|x| x == &me) {
            partner_ids.push(me.clone());
        }
        let mut partners = invited;
        if !me.is_empty() && !partners.iter().any(|m| m.id == me) {
            partners.push(GroupMember {
                id: me.clone(),
                name: "Tôi".to_string(),
                avatar: String::new(),
                call_state: Some(IN_ROOM_CALL_STATE),
                audio: Some(0),
                // Wire `videoState`: 0 = camera bật, 1 = camera tắt (khớp `set_self_media_state` và `ui_json`).
                video: Some(if video { 0 } else { 1 }),
                join_time: None,
            });
        }
        let members = partners.len();
        Self {
            call_id: call_id.to_string(),
            group_id: group_id.clone(),
            group_noise_id: group_id,
            host: me.clone(),
            receiver: me,
            name: if name.trim().is_empty() {
                "Cuộc gọi nhóm".to_string()
            } else {
                name
            },
            avatar,
            video,
            members,
            host_name: String::new(),
            host_uid64: String::new(),
            long_partners: Vec::new(),
            max_users: 10,
            noise_map: Vec::new(),
            // Nhóm đi: callType domain nhóm — 1 = video, 0 = thoại (ZCall Web).
            call_type: if video { 1 } else { 0 },
            partner_ids,
            my_call_state: Some(IN_ROOM_CALL_STATE),
            my_audio_state: Some(0),
            // Wire `videoState`: 0 = camera bật, 1 = camera tắt.
            my_video_state: Some(if video { 0 } else { 1 }),
            partners,
            ping_interval_secs: 10,
            media: GroupMediaInfo {
                servers: Vec::new(),
                rtcp_servers: Vec::new(),
                session: String::new(),
                srtp_key: String::new(),
                rtp_addr_raw: String::new(),
                rtcp_addr_raw: String::new(),
                rtp_addr_v6: String::new(),
                rtcp_addr_v6: String::new(),
                call_id_u32: call_id as u32,
                my_ssrc: own_uid,
                host_ssrc: own_uid,
            },
        }
    }

    /// Hấp thụ thêm `callSetting`/`servers`/`session`/`partnerInfo` từ phản hồi `12436`/`12043`/`12433`.
    pub fn absorb_signal_response(&mut self, data: &Value) {
        self.media.absorb_from(data);
        let mut objects: Vec<Value> = Vec::new();
        fn collect_objs(v: &Value, depth: u8, out: &mut Vec<Value>) {
            if depth > 4 {
                return;
            }
            let obj = unwrap_json(v);
            if !obj.is_object() {
                return;
            }
            for k in ["data", "params"] {
                if let Some(sub) = obj.get(k) {
                    collect_objs(sub, depth + 1, out);
                }
            }
            out.push(obj);
        }
        collect_objs(data, 0, &mut objects);
        for obj in &objects {
            if let Some(cid) = num_of(obj.get("callId").or_else(|| obj.get("id"))) {
                if cid > 0 {
                    self.call_id = cid.to_string();
                    self.media.call_id_u32 = cid as u32;
                }
            }
            if let Some(iv) = num_of(obj.get("interval")) {
                if iv > 0 {
                    self.ping_interval_secs = if iv >= 1000 {
                        (iv / 1000).clamp(3, 30)
                    } else {
                        iv.clamp(3, 30)
                    };
                }
            }
            if let Some(m) = num_of(obj.get("maxUsers")) {
                if m > 0 {
                    self.max_users = m;
                }
            }
            // `12433` trả `groupId` là VoIP id 9 số (dạng số).
            if let Some(gid) = num_of(obj.get("groupId")) {
                let s = gid.to_string();
                if !s.is_empty() && s.len() <= 10 {
                    self.group_id = s;
                }
            }
            // `12433` trả `noise`: có thể là object `{uid dài: uid ngắn}` hoặc mảng `[uid dài, ...]` đi cùng `toId`.
            if let Some(map) = obj.get("noise").and_then(Value::as_object) {
                for (long, short) in map {
                    let long = long.trim();
                    let short = scalar(Some(short));
                    if long.is_empty() || short.is_empty() || short == "-1" {
                        continue;
                    }
                    if !self.noise_map.iter().any(|(l, _)| l == long) {
                        self.noise_map.push((long.to_string(), short));
                    }
                }
                let longs: Vec<String> =
                    self.noise_map.iter().map(|(l, _)| l.clone()).collect();
                if !longs.is_empty() {
                    self.long_partners = longs;
                }
            } else if let Some(arr) = obj.get("noise").and_then(Value::as_array) {
                let to_ids: Vec<String> = obj
                    .get("toId")
                    .and_then(|v| {
                        if let Some(a) = v.as_array() {
                            Some(a.clone())
                        } else {
                            unwrap_json(v).as_array().cloned()
                        }
                    })
                    .unwrap_or_default()
                    .iter()
                    .map(|x| scalar(Some(x)))
                    .collect();
                if to_ids.len() == arr.len() {
                    for (long_v, short) in arr.iter().zip(to_ids.iter()) {
                        let long = scalar(Some(long_v));
                        if !long.is_empty()
                            && !short.is_empty()
                            && short != "-1"
                            && !self.noise_map.iter().any(|(l, _)| l == &long)
                        {
                            self.noise_map.push((long, short.clone()));
                        }
                    }
                }
            }
        }
        let info = parse_ping_response(data);
        for m in info.members {
            if !self.partner_ids.iter().any(|x| x == &m.id) {
                self.partner_ids.push(m.id.clone());
            }
            if let Some(cur) = self.partners.iter_mut().find(|x| x.id == m.id) {
                if cur.name.is_empty() && !m.name.is_empty() {
                    cur.name = m.name.clone();
                }
                if cur.avatar.is_empty() && !m.avatar.is_empty() {
                    cur.avatar = m.avatar.clone();
                }
                if m.call_state.is_some() {
                    cur.call_state = m.call_state;
                }
                if m.audio.is_some() {
                    cur.audio = m.audio;
                }
                if m.video.is_some() {
                    cur.video = m.video;
                }
                if m.join_time.is_some() {
                    cur.join_time = m.join_time;
                }
            } else {
                self.partners.push(m);
            }
        }
        self.members = self.partners.len().max(self.members);
    }

    fn partners_json(&self) -> Value {
        Value::Array(self.partner_ids.iter().map(|p| id_value(p)).collect())
    }

    /// `sendSignal 12433` (`group/requestcall`) — host tạo phòng gọi nhóm mới.
    pub fn requestcall_payload(&self, type_request: u64) -> Value {
        let invited: Vec<Value> = self
            .partner_ids
            .iter()
            .filter(|p| p.as_str() != self.receiver.as_str())
            .map(|p| id_value(p))
            .collect();
        json!({
            "groupId": id_value(&self.group_id),
            "callId": id_value(&self.call_id),
            "typeRequest": type_request,
            "data": "",
            "partners": Value::Array(invited),
        })
    }

    /// `sendSignal 12435` (`group/adduser`) — mời **thêm** người vào cuộc gọi nhóm đang diễn ra.
    ///
    /// Cấu trúc payload yêu cầu:
    /// `{calleeId:<uid dài 19 số dạng chuỗi>, callId, callType, hostCall:<uid ngắn chủ phòng>,
    ///   data:"", session, partners:[<uid dài của mọi người>]}`.
    /// Dùng `12434` cho bước này là sai opcode (đó là `group/request` lúc tạo cuộc gọi) và
    /// thiếu `hostCall` khiến server trả `-106`, UI hiện người được mời nhưng máy họ không đổ chuông.
    pub fn add_user_payload(
        &self,
        callee_long: &str,
        partners_long: &[String],
        session: &str,
    ) -> Value {
        json!({
            "calleeId": callee_long,
            "callId": id_value(&self.call_id),
            "callType": self.call_type,
            "hostCall": id_value(&self.host),
            "data": "",
            "session": session,
            "partners": partners_long
                .iter()
                .map(|p| Value::String(p.clone()))
                .collect::<Vec<_>>(),
        })
    }

    /// `12434` mời thêm thành viên vào **cuộc gọi nhóm đang diễn ra**:
    /// `calleeId` = uid ngắn người được mời, `partners` = uid dài (chuỗi) của họ,
    /// `groupId` = ID hội thoại 18 số dạng chuỗi, kèm `session` hiện tại.
    pub fn invite_to_call_payload(
        &self,
        callee_short: &str,
        partner_long: &[String],
        session: &str,
    ) -> Value {
        json!({
            "calleeId": id_value(callee_short),
            "callId": id_value(&self.call_id),
            "callType": self.call_type,
            "data": "",
            "session": session,
            "partners": partner_long
                .iter()
                .map(|p| Value::String(p.clone()))
                .collect::<Vec<_>>(),
            "groupId": self.group_noise_id,
        })
    }

    /// `12433` cho gọi nhóm đi thật: `groupId` phải là **ID hội thoại 18 số dạng chuỗi**
    /// (số sẽ bị JS làm tròn → server trả `-100`), `partners` là **uid dài dạng chuỗi**
    /// (server ánh xạ `noise` về uid ngắn trong phản hồi).
    /// Chuẩn hoá payload kiểu "JsonCpp" mà client Zalo gửi thật: **keys sorted** +
/// **trailing newline**. `12433/12434` với `data`/`partners` dạng object/array
/// thuần bị server trả `err=114` (không đổ chuông cho thành viên).
pub(crate) fn json_cpp(v: &serde_json::Value) -> String {
    fn sort_json(v: &serde_json::Value) -> serde_json::Value {
        match v {
            serde_json::Value::Object(m) => {
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                let mut out = serde_json::Map::new();
                for k in keys {
                    out.insert(k.clone(), sort_json(&m[k]));
                }
                serde_json::Value::Object(out)
            }
            serde_json::Value::Array(a) => {
                serde_json::Value::Array(a.iter().map(sort_json).collect())
            }
            other => other.clone(),
        }
    }
    format!("{}\n", serde_json::to_string(&sort_json(v)).unwrap_or_default())
}

    /// `sendSignal 12433` (`group/requestcall`) cho gọi nhóm đi thật (đối chiếu ZWC `group.js`):
    /// - `groupId`: ID hội thoại 18–19 số dạng chuỗi (bỏ tiền tố `g`).
    /// - `typeRequest`: luôn là `1` (cả thoại lẫn video).
    /// - `data`: `jsonCpp({ extraData:"", groupAvatar, groupId, groupName, maxUsers, noiseId: jsonCpp(partners) })`.
    /// - `partners`: chuỗi `jsonCpp(partners)` (mảng uid dài dạng chuỗi + `\n`).
    pub fn requestcall_payload_long(
        &self,
        type_request: u64,
        group_id_str: &str,
        partners_long: &[String],
    ) -> Value {
        let partners_arr = Value::Array(
            partners_long
                .iter()
                .map(|p| Value::String(p.clone()))
                .collect(),
        );
        let partners_cpp = Self::json_cpp(&partners_arr);
        let data = json!({
            "extraData": "",
            "groupAvatar": self.avatar,
            "groupId": group_id_str,
            "groupName": self.name,
            "maxUsers": self.max_users.max(1),
            "noiseId": partners_cpp,
        });
        json!({
            "groupId": group_id_str,
            "callId": id_value(&self.call_id),
            "typeRequest": type_request,
            "data": Self::json_cpp(&data),
            "partners": partners_cpp,
        })
    }

    /// `sendSignal 12434` (`group/request`) — gọi **1 lần duy nhất** (không kèm `calleeId`,
    /// server tự fan-out tới toàn bộ `partners`) theo đúng wire ZWC `group.js`:
    /// - `callType`: **1 = video, 0 = thoại**.
    /// - `groupId`: chuỗi ID nhóm dài 18–19 số (`group_noise_id`).
    /// - `partners`: chuỗi `jsonCpp` mảng uid dài.
    /// - `data`: chuỗi `jsonCpp({ codec:"", data: jsonCpp(inner), extendData:"", rtcpAddress, rtcpAddressIPv6, rtpAddress, rtpAddressIPv6 })`.
    pub fn request_call_payload(
        &self,
        partners_long: &[String],
        session: &str,
    ) -> Value {
        let group_id_str = if !self.group_noise_id.is_empty() {
            self.group_noise_id.as_str()
        } else {
            self.group_id.as_str()
        };
        let host_val = if !self.host.is_empty() {
            id_value(&self.host)
        } else {
            id_value(&self.receiver)
        };
        let partners_arr = Value::Array(
            partners_long
                .iter()
                .map(|p| Value::String(p.clone()))
                .collect(),
        );
        let inner = json!({
            "groupAvatar": self.avatar,
            "groupName": self.name,
            "hostCall": host_val,
            "maxUsers": self.max_users.max(1),
            "noiseId": partners_arr,
        });
        let rtp = if !self.media.rtp_addr_raw.is_empty() {
            self.media.rtp_addr_raw.clone()
        } else {
            self.media.servers.first().cloned().unwrap_or_default()
        };
        let rtcp = if !self.media.rtcp_addr_raw.is_empty() {
            self.media.rtcp_addr_raw.clone()
        } else {
            self.media.rtcp_servers.first().cloned().unwrap_or_default()
        };
        let data = json!({
            "codec": "",
            "data": Self::json_cpp(&inner),
            "extendData": "",
            "rtcpAddress": rtcp,
            "rtcpAddressIPv6": self.media.rtcp_addr_v6,
            "rtpAddress": rtp,
            "rtpAddressIPv6": self.media.rtp_addr_v6,
        });
        json!({
            "callId": id_value(&self.call_id),
            "callType": if self.video { 1 } else { 0 },
            "data": Self::json_cpp(&data),
            "session": session,
            "partners": Self::json_cpp(&partners_arr),
            "groupId": group_id_str,
        })
    }

    /// `sendSignal 12434` (`group/request`) — gửi lời mời gọi nhóm cho thành viên `callee_id`.
    pub fn invite_payload(&self, callee_id: &str) -> Value {
        json!({
            "calleeId": id_value(callee_id),
            "callId": id_value(&self.call_id),
            "callType": self.call_type,
            "data": "",
            "session": self.media.session,
            "partners": self.partners_json(),
            "groupId": id_value(&self.group_id),
        })
    }

    /// `sendSignal 12437` (`group/cancel`) — host huỷ cuộc gọi nhóm khi chưa ai bắt máy
    /// (đối chiếu ZWC `group.js`: `data` là `jsonCpp({ callType, duration: 0, extraData: "", groupId })`).
    pub fn cancel_payload(&self) -> Value {
        let mut p = self.answer_payload();
        if let Some(obj) = p.as_object_mut() {
            let data = json!({
                "callType": self.call_type,
                "duration": 0,
                "extraData": "",
                "groupId": id_value(&self.group_id),
            });
            obj.insert("data".to_string(), Value::String(Self::json_cpp(&data)));
        }
        p
    }

    /// `sendSignal 12436` (`group/answer`): tên trường đúng như `CallController` của Zalo.
    pub fn answer_payload(&self) -> Value {
        json!({
            "calleeId": id_value(&self.host),
            "callId": id_value(&self.call_id),
            "callType": self.call_type,
            "hostCall": id_value(&self.host),
            "data": "",
            "partners": self.partners_json(),
        })
    }

    /// `sendSignal 12043` (`group/join`) với `srcJoinCall` tuỳ chỉnh (0 = từ chuông, 1 = từ thẻ chat/header).
    pub fn join_payload_with(&self, src_join_call: u64, muted: bool, cam_on: bool) -> Value {
        json!({
            "userId": id_value(&self.receiver),
            "callId": id_value(&self.call_id),
            "hostCall": id_value(&self.host),
            "status": 1,
            "srcJoinCall": src_join_call,
            "audioState": if muted { 1 } else { self.my_audio_state.unwrap_or(0) },
            // `videoState` nghịch đảo với "camera bật" (xem `ping_payload_with`).
            "videoState": if cam_on { 0 } else { 1 },
            "data": "",
        })
    }

    /// `sendSignal 12043` (`group/join`).
    pub fn join_payload(&self) -> Value {
        self.join_payload_with(0, false, false)
    }

    /// `sendSignal 12445` (`group/state`).
    pub fn state_payload(&self) -> Value {
        json!({
            "callId": id_value(&self.call_id),
            "hostCall": id_value(&self.host),
            "callType": self.call_type,
        })
    }

    /// `sendSignal 12097` (`group/ping`) với trạng thái media hiện tại.
    pub fn ping_payload_with(&self, call_state: u64, muted: bool, cam_on: bool) -> Value {
        json!({
            "callId": id_value(&self.call_id),
            "hostCall": id_value(&self.host),
            "userId": id_value(&self.receiver),
            "callState": call_state,
            "audioState": if muted { 1 } else { 0 },
            // `videoState` **nghịch đảo** với "camera bật": máy đang gửi hình
            // giữ `videoState 0`, tắt cam là `1`. Bản cũ gửi 1 khi bật cam nên
            // đầu bên kia vẽ tile thành avatar dù camera vẫn bật.
            "videoState": if cam_on { 0 } else { 1 },
            "params": "",
        })
    }

    /// `sendSignal 12098` (`group/broadcast`) — phát tức thì khi bật/tắt mic hoặc camera trong phòng nhóm.
    pub fn broadcast_payload(&self, call_state: u64, muted: bool, cam_on: bool) -> Value {
        self.ping_payload_with(call_state, muted, cam_on)
    }

    /// `sendSignal 12044` (`group/sharescreen`) — báo bật/tắt chia sẻ màn hình trong phòng nhóm.
    /// Cấu trúc tương tự bản tin tham gia phòng kèm cờ `status` (`1` = bật, `0` = tắt).
    pub fn sharescreen_payload(&self, sharing: bool) -> Value {
        json!({
            "userId": id_value(&self.receiver),
            "callId": id_value(&self.call_id),
            "hostCall": id_value(&self.host),
            "status": if sharing { 1 } else { 0 },
            "audioState": self.my_audio_state.unwrap_or(0),
            "videoState": self.my_video_state.unwrap_or(0),
            "data": "",
        })
    }

    /// `sendSignal 12097` (`group/ping`) mặc định khi chưa có media.
    pub fn ping_payload(&self) -> Value {
        json!({
            "callId": id_value(&self.call_id),
            "hostCall": id_value(&self.host),
            "userId": id_value(&self.receiver),
            // 2 = đã vào phòng (chưa có media); 3 = đang kết nối media (các thành viên có tiếng).
            "callState": IN_ROOM_CALL_STATE,
            "audioState": self.my_audio_state.unwrap_or(0),
            "videoState": self.my_video_state.unwrap_or(0),
            "params": "",
        })
    }

    /// `sendSignal 12438` (`group/endcall`) — rời cuộc gọi.
    pub fn endcall_payload(&self) -> Value {
        self.answer_payload()
    }

    /// Vào phòng chỉ bằng `answer`: server đã tính là đang tham gia, gửi thêm `join` sẽ bị từ chối
    /// (`status 5`: "đang tham gia trên thiết bị khác"). Sau đó ở lại phòng và `ping` định kỳ.
    pub fn setup_steps(&self) -> Vec<(u32, Value)> {
        vec![(12436, self.answer_payload())]
    }

    /// Chuỗi bước thử nghiệm giai đoạn 2a (cũ): `(opcode, payload)`.
    pub fn probe_steps(&self) -> Vec<(u32, Value)> {
        vec![
            (12436, self.answer_payload()),
            (12043, self.join_payload()),
            (12445, self.state_payload()),
            (12097, self.ping_payload()),
            (12097, self.ping_payload()),
            (12438, self.endcall_payload()),
        ]
    }

    /// Dòng phụ hiển thị dưới tên nhóm.
    pub fn subtitle(&self) -> String {
        let kind = if self.video { "video" } else { "thoại" };
        let who = if self.host_name.is_empty() {
            "Có người đang gọi nhóm".to_string()
        } else {
            format!("{} đang gọi nhóm", self.host_name)
        };
        if self.members > 0 {
            format!("{who} {kind} · {} người", self.members)
        } else {
            format!("{who} {kind}")
        }
    }

    /// `group_cancel` thuộc cuộc gọi này (khớp `id`, hoặc cùng `hostCall` khi `id` khác định dạng).
    pub fn matches_cancel(&self, ev: &Value) -> bool {
        let d = inner(ev);
        let id = scalar(d.get("id"));
        if !id.is_empty() && id == self.call_id {
            return true;
        }
        let host = scalar(d.get("hostCall"));
        id.is_empty() && !host.is_empty() && host == self.host
    }

    /// `group_answer` do chính tài khoản này trả lời ở thiết bị khác → tắt chuông ở đây.
    pub fn answered_elsewhere(&self, ev: &Value) -> bool {
        let d = inner(ev);
        let id = scalar(d.get("id"));
        if !id.is_empty() && id != self.call_id {
            return false;
        }
        let from = scalar(d.get("fromId"));
        !self.receiver.is_empty() && from == self.receiver
    }

    /// Kiểm tra `gid` (đã bỏ tiền tố `g`/`g_`) có khớp với `groupId` (32-bit) hoặc `groupNoiseId` (18-digit) của cuộc gọi nhóm.
    pub fn matches_group_id(&self, gid: &str) -> bool {
        gid.is_empty()
            || self.group_id == gid
            || (!self.group_noise_id.is_empty() && self.group_noise_id == gid)
    }

    /// ID nhóm của cuộc trò chuyện (ưu tiên `groupNoiseId` 18 chữ số khi có, dự phòng `groupId`).
    pub fn effective_group_id(&self) -> &str {
        if !self.group_noise_id.is_empty() {
            &self.group_noise_id
        } else {
            &self.group_id
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "act_type": "voip",
            "act": "group_request",
            "data": {
                "id": "777000111",
                "groupId": "424242424",
                "groupName": "Nhóm thử",
                "groupAvatar": "https://example.invalid/g.jpg",
                "hostCall": 1001,
                "fromId": "1001",
                "receiverId": "2002",
                "callType": 1,
                "maxUsers": 8,
                "partnerInfo": [
                    {"userId": 1001, "name": "Chủ phòng", "avatar": "https://example.invalid/a.jpg", "callState": 1},
                    {"userId": 3003, "name": "Bạn B"},
                    {"userId": 2002, "name": "Tôi"}
                ],
                "callSetting": {"servers": [{"rtpaddr": "203.0.113.7|4200"}], "session": "x"}
            }
        })
    }

    #[test]
    fn parses_group_request() {
        let r = GroupRing::from_event(&sample()).expect("ring");
        assert_eq!(r.call_id, "777000111");
        assert_eq!(r.group_id, "424242424");
        assert_eq!(r.name, "Nhóm thử");
        assert_eq!(r.avatar, "https://example.invalid/g.jpg");
        assert_eq!(r.members, 3);
        assert_eq!(r.host_name, "Chủ phòng");
        // Ngữ nghĩa nhóm (ZCall Web): callType 1 = VIDEO, 0 = thoại.
        assert!(r.video, "callType 1 của gọi nhóm phải là video");
        assert_eq!(r.subtitle(), "Chủ phòng đang gọi nhóm video · 3 người");
    }

    #[test]
    fn video_type_and_fallbacks() {
        let mut ev = sample();
        ev["data"]["callType"] = json!(6);
        ev["data"]["groupName"] = json!("");
        ev["data"]["Dname"] = json!("Tên dự phòng");
        ev["data"]["partnerInfo"] = json!([]);
        let r = GroupRing::from_event(&ev).unwrap();
        assert!(r.video);
        assert_eq!(r.name, "Tên dự phòng");
        // `Dname` trong `group_request` thật là tên người gọi (vd. "Minh Anh"),
        // `groupName` mới là tên nhóm → khi partnerInfo rỗng vẫn hiện đúng tên người gọi.
        assert_eq!(r.subtitle(), "Tên dự phòng đang gọi nhóm video");
        assert!(GroupRing::from_event(&json!({"data": {"groupName": "x"}})).is_none());
    }

    #[test]
    fn builds_group_signal_payloads_with_zalo_field_names() {
        let r = GroupRing::from_event(&sample()).unwrap();
        let ans = r.answer_payload();
        for k in ["calleeId", "callId", "callType", "hostCall", "data", "partners"] {
            assert!(ans.get(k).is_some(), "answer thiếu `{k}`");
        }
        assert_eq!(ans["callId"], 777000111u64);
        assert_eq!(ans["hostCall"], 1001u64);
        assert_eq!(ans["calleeId"], 1001u64);
        assert_eq!(ans["callType"], 1u64);
        assert_eq!(ans["partners"], json!([1001u64, 3003u64, 2002u64]));

        let join = r.join_payload();
        for k in ["userId", "callId", "hostCall", "status", "srcJoinCall", "audioState", "videoState", "data"] {
            assert!(join.get(k).is_some(), "join thiếu `{k}`");
        }
        assert_eq!(join["userId"], 2002u64);

        let ping = r.ping_payload();
        for k in ["callId", "hostCall", "userId", "callState", "audioState", "videoState", "params"] {
            assert!(ping.get(k).is_some(), "ping thiếu `{k}`");
        }
        let st = r.state_payload();
        assert_eq!(st.as_object().unwrap().len(), 3);

        let ops: Vec<u32> = r.probe_steps().iter().map(|(o, _)| *o).collect();
        assert_eq!(ops, vec![12436, 12043, 12445, 12097, 12097, 12438], "luôn kết thúc bằng endcall 12438");
        assert_eq!(id_value("abc"), json!("abc"));
    }

    #[test]
    fn own_states_come_from_partner_info() {
        let mut ev = sample();
        ev["data"]["partnerInfo"][2] =
            json!({"userId": 2002, "name": "Tôi", "audioState": 0, "videoState": 1, "callState": 3});
        let r = GroupRing::from_event(&ev).unwrap();
        assert_eq!((r.my_call_state, r.my_audio_state, r.my_video_state), (Some(3), Some(0), Some(1)));
        let join = r.join_payload();
        assert_eq!((join["audioState"].as_u64(), join["videoState"].as_u64()), (Some(0), Some(1)));
    }

    #[test]
    fn finish_payload_uses_zalo_field_names_and_own_join_time() {
        let mut ev = sample();
        ev["data"]["partnerInfo"][2] = json!({"userId": 2002, "name": "Tôi", "timeJoinCall": 1793545771u64, "callState": 2});
        let ring = GroupRing::from_event(&ev).unwrap();
        let call = GroupCall::new(ring, 1_000);
        let f = call.finish_payload(65);
        for k in ["callId", "callType", "data", "duration", "hostCall", "partners", "status", "joinTime"] {
            assert!(f.get(k).is_some(), "finish thiếu `{k}`");
        }
        assert_eq!(f["callId"], 777000111u64);
        assert_eq!(f["duration"], 65u64);
        assert_eq!(f["status"], 50u64);
        assert_eq!(f["joinTime"], 1793545771u64, "joinTime = timeJoinCall của chính mình");
        assert!(f["data"].is_string());
        assert_eq!(call.finish_payload(0)["status"], 103u64);
        // thiếu timeJoinCall → dùng thời điểm vào phòng
        let call2 = GroupCall::new(GroupRing::from_event(&sample()).unwrap(), 4242);
        assert_eq!(call2.finish_payload(1)["joinTime"], 4242u64);
        assert_eq!(call.ring.ping_payload()["callState"], IN_ROOM_CALL_STATE);
    }

    #[test]
    fn interval_accepts_seconds_or_millis_and_clamps() {
        let mut ev = sample();
        assert_eq!(GroupRing::from_event(&ev).unwrap().ping_interval_secs, 10, "mặc định 10s");
        ev["data"]["interval"] = json!(5);
        assert_eq!(GroupRing::from_event(&ev).unwrap().ping_interval_secs, 5);
        ev["data"]["interval"] = json!(7000);
        assert_eq!(GroupRing::from_event(&ev).unwrap().ping_interval_secs, 7);
        ev["data"]["interval"] = json!("1");
        assert_eq!(GroupRing::from_event(&ev).unwrap().ping_interval_secs, 3, "kẹp tối thiểu 3s");
        ev["data"]["interval"] = json!(600_000);
        assert_eq!(GroupRing::from_event(&ev).unwrap().ping_interval_secs, 30, "kẹp tối đa 30s");
    }

    #[test]
    fn ping_response_updates_roster_keeping_names_and_counts_failures() {
        let ring = GroupRing::from_event(&sample()).unwrap();
        let mut call = GroupCall::new(ring, 1);
        assert_eq!(call.members.len(), 3);
        // Phản hồi thật: `data` là JSON-string chứa partnerInfo (không có name).
        let resp = json!({"data": json!({
            "callId": 777000111u64, "num_members": 3, "error": 0, "message": "ok",
            "partnerInfo": [
                {"userId": 1001, "audioState": 0, "videoState": 1, "callState": 2},
                {"userId": 4004, "audioState": 1, "videoState": 0, "callState": 1}
            ]
        }).to_string(), "message": null});
        assert!(call.apply_ping(&resp));
        assert_eq!(call.members.len(), 4, "thành viên mới được thêm");
        let host = call.members.iter().find(|m| m.id == "1001").unwrap();
        assert_eq!(host.name, "Chủ phòng", "giữ tên đã biết");
        assert_eq!((host.audio, host.video, host.call_state), (Some(0), Some(1), Some(2)));
        assert_eq!(host.ui_json()["muted"], false);
        let peer4 = call.members.iter().find(|m| m.id == "4004").unwrap();
        assert_eq!(peer4.ui_json()["muted"], true);
        assert_eq!(call.ping_failures, 0);
        assert!(!call.apply_ping(&resp), "không đổi thì không báo thay đổi");

        // Lỗi liên tiếp được đếm; thành công thì reset.
        assert!(!call.apply_ping(&json!({"__error": {"error_code": -121}})));
        assert!(!call.apply_ping(&json!({"data": json!({"error": 5}).to_string()})));
        assert_eq!(call.ping_failures, 2);
        call.apply_ping(&resp);
        assert_eq!(call.ping_failures, 0);
    }

    #[test]
    fn broadcast_updates_one_member_and_end_events_match_call_id() {
        let ring = GroupRing::from_event(&sample()).unwrap();
        let mut call = GroupCall::new(ring, 1);
        let ev = json!({"act":"group_broadcast","data":{"callId":777000111u64,"userId":3003,"audioState":0,"videoState":0,"callState":2,"hostCall":1001}});
        assert!(call.apply_broadcast(&ev));
        let b = call.members.iter().find(|m| m.id == "3003").unwrap();
        assert_eq!(b.audio, Some(0));
        assert_eq!(b.name, "Bạn B");
        let other = json!({"data":{"callId":1u64,"userId":3003,"audioState":1}});
        assert!(!call.apply_broadcast(&other), "bỏ qua cuộc gọi khác");
        assert!(call.is_ended_by(&json!({"data":{"id":"777000111"}})));
        assert!(!call.is_ended_by(&json!({"data":{"id":"5"}})));
        assert_eq!(call.ui_members().len(), 3);
        assert_eq!(call.ring.setup_steps().iter().map(|(o, _)| *o).collect::<Vec<_>>(), vec![12436], "chỉ answer, không join");
    }

    #[test]
    fn request_call_payload_matches_native_12434_shape() {
        let mut ev = sample();
        ev["data"]["callType"] = json!(6);
        let mut ring = GroupRing::from_event(&ev).unwrap();
        ring.group_noise_id = "133774465141478737".to_string();
        ring.max_users = 8;
        let long = "1000000000000000001".to_string();

        // 12433 requestcall: typeRequest=1, data & partners dạng jsonCpp string.
        let p12433 = ring.requestcall_payload_long(1, "133774465141478737", std::slice::from_ref(&long));
        assert_eq!(p12433["groupId"], "133774465141478737");
        assert_eq!(p12433["typeRequest"], 1);
        assert_eq!(
            p12433["partners"],
            json!(format!("{}\n", r#"["1000000000000000001"]"#))
        );
        let d12433_raw = p12433["data"].as_str().expect("12433 data phải là jsonCpp string");
        assert!(d12433_raw.ends_with('\n'));
        let d12433: Value = serde_json::from_str(d12433_raw).unwrap();
        assert_eq!(d12433["groupId"], "133774465141478737");
        assert_eq!(d12433["groupName"], "Nhóm thử");
        assert_eq!(d12433["maxUsers"], 8u64);
        assert_eq!(
            d12433["noiseId"],
            json!(format!("{}\n", r#"["1000000000000000001"]"#))
        );

        // 12434 request: gửi 1 lần không calleeId, groupId dài dạng chuỗi, codec="", inner dùng jsonCpp.
        let p = ring.request_call_payload(std::slice::from_ref(&long), "sess");
        assert!(p.get("calleeId").is_none(), "12434 không gửi calleeId");
        for k in ["callId", "callType", "data", "session", "partners", "groupId"] {
            assert!(p.get(k).is_some(), "12434 thiếu `{k}`");
        }
        assert_eq!(p["callType"], 1, "12434: 1 = video");
        assert_eq!(
            p["partners"],
            json!(format!("{}\n", r#"["1000000000000000001"]"#))
        );
        assert_eq!(p["groupId"], "133774465141478737");
        let data_raw = p["data"].as_str().unwrap();
        assert!(data_raw.ends_with('\n'));
        let data: Value = serde_json::from_str(data_raw).unwrap();
        assert_eq!(data["codec"], "");
        for k in [
            "codec",
            "extendData",
            "rtpAddress",
            "rtcpAddress",
            "rtpAddressIPv6",
            "rtcpAddressIPv6",
            "data",
        ] {
            assert!(data.get(k).is_some(), "data 12434 thiếu `{k}`");
        }
        let inner_raw = data["data"].as_str().unwrap();
        assert!(inner_raw.ends_with('\n'), "12434 data.data phải qua jsonCpp (có newline)");
        let inner: Value = serde_json::from_str(inner_raw).unwrap();
        assert_eq!(inner["noiseId"], json!(["1000000000000000001"]));
        assert_eq!(inner["maxUsers"], 8u64);
        assert_eq!(inner["groupName"], "Nhóm thử");
        assert_eq!(inner["hostCall"], 1001u64);
        // Server đã chọn phải được đưa vào `data` để callee join SFU.
        assert_eq!(data["rtpAddress"], "203.0.113.7|4200");
        // Thoại → 0.
        ev["data"]["callType"] = json!(5);
        let r2 = GroupRing::from_event(&ev).unwrap();
        assert_eq!(
            r2.request_call_payload(std::slice::from_ref(&long), "s")["callType"],
            0
        );
    }

    #[test]
    fn absorb_nested_12433_params_and_ipv6_fields() {
        let mut ring = GroupRing::new_outgoing(
            1_234_567_890,
            "133774465141478737".to_string(),
            "Dép lào".to_string(),
            String::new(),
            0,
            true,
            vec![GroupMember {
                id: "1199030532497728607".to_string(),
                name: "Minh Anh".to_string(),
                avatar: String::new(),
                call_state: Some(1),
                audio: Some(1),
                video: Some(0),
                join_time: None,
            }],
        );
        let resp = json!({
            "error_code": 0,
            "data": {
                "params": json!({
                    "callId": 1234567890u64,
                    "groupId": 718482615u64,
                    "hostCall": 466795960u64,
                    "maxUsers": 8u64,
                    "toId": [100589984u64],
                    "noise": ["1199030532497728607"],
                    "callSetting": {
                        "session": "ABCDEF0123456789ABCDEF0123456789",
                        "servers": [{
                            "rtpaddr": "171.244.25.87:4200",
                            "rtcpaddr": "171.244.25.87:4201",
                            "rtpIPv6": "2405:4800::1:4200",
                            "rtcpIPv6": "2405:4800::1:4201"
                        }],
                        "zrtcConfig": {"srtpKey": "012345678901234567890123456789"}
                    }
                }).to_string()
            }
        });
        ring.absorb_signal_response(&resp);
        assert_eq!(ring.group_id, "718482615");
        assert_eq!(ring.max_users, 8);
        assert_eq!(ring.media.rtp_addr_raw, "171.244.25.87:4200");
        assert_eq!(ring.media.rtp_addr_v6, "2405:4800::1:4200");
        assert_eq!(ring.media.rtcp_addr_v6, "2405:4800::1:4201");
        assert_eq!(ring.media.srtp_key.len(), 30);
        assert_eq!(
            ring.noise_map,
            vec![("1199030532497728607".to_string(), "100589984".to_string())]
        );
        let cancel = ring.cancel_payload();
        let cancel_data = cancel["data"].as_str().expect("cancel data phải là jsonCpp string");
        assert!(cancel_data.ends_with('\n'));
        let parsed_cancel: Value = serde_json::from_str(cancel_data).unwrap();
        assert_eq!(parsed_cancel["groupId"], 718482615u64);
    }

    #[test]
    fn add_user_payload_matches_12435_capture() {
        let r = GroupRing::from_event(&sample()).unwrap();
        let partners = vec![
            "1000000000000000002".to_string(),
            "1000000000000000001".to_string(),
        ];
        let p = r.add_user_payload("1000000000000000001", &partners, "session-abc");
        for k in [
            "calleeId",
            "callId",
            "callType",
            "hostCall",
            "data",
            "session",
            "partners",
        ] {
            assert!(p.get(k).is_some(), "12435 thiếu `{k}`");
        }
        assert_eq!(p["calleeId"], "1000000000000000001", "uid dài phải giữ dạng chuỗi");
        assert_eq!(p["hostCall"], 1001u64);
        assert_eq!(p["session"], "session-abc");
        assert_eq!(p["partners"][0], "1000000000000000002");
    }

    #[test]
    fn add_user_response_params_noise_merges_roster() {
        let ring = GroupRing::from_event(&sample()).unwrap();
        let mut call = GroupCall::new(ring, 1);
        let resp = json!({
            "status": 0,
            "params": json!({
                "toId": [], "partnerInfo": [], "groupId": 424242424u64,
                "noise": {"1000000000000000003": 4004},
                "failedId": {}, "id": 777000111u64, "fromId": 2002, "status": 1
            }).to_string()
        });
        assert!(call.apply_roster_event(&resp));
        assert!(call
            .ring
            .noise_map
            .iter()
            .any(|(l, s)| l == "1000000000000000003" && s == "4004"));
    }

    #[test]
    fn group_add_user_brings_new_member_name_avatar_and_call_state() {
        // Schema của `group_add_user`.
        let ring = GroupRing::from_event(&sample()).unwrap();
        let mut call = GroupCall::new(ring, 1);
        let ev = json!({
            "act": "group_add_user",
            "data": {
                "id": 777000111u64,
                "groupId": 424242424u64,
                "hostCall": 1001,
                "fromId": 1001,
                "toId": [4004],
                "addType": 0,
                "mapNoiseId": {"1000000000000000003": 4004},
                "partnerInfo": [
                    {"userId": 4004, "name": "Anh Tú Atus", "avatar": "https://example.invalid/tu.jpg",
                     "callState": 1, "audioState": 0, "videoState": 0, "timeJoinCall": -1, "lastActivate": 5},
                    {"userId": 1001, "name": "Chủ phòng", "avatar": "https://example.invalid/a.jpg",
                     "callState": 3, "audioState": 0, "videoState": 0},
                    {"userId": 2002, "name": "Tôi", "callState": 3}
                ]
            }
        });
        assert!(call.apply_roster_event(&ev));
        let member = call.members.iter().find(|m| m.id == "4004").expect("thành viên mới");
        assert_eq!(member.name, "Anh Tú Atus");
        assert_eq!(member.avatar, "https://example.invalid/tu.jpg");
        assert_eq!(member.call_state, Some(1));
        assert!(call.ring.noise_map.iter().any(|(l, s)| l == "1000000000000000003" && s == "4004"));
        assert!(!call.apply_roster_event(&ev), "event lặp không báo đổi");

        // Trả lời → callState 3.
        assert!(call.apply_member_answer(&json!({
            "data": {"callId": 777000111u64, "fromId": 4004}
        })));
        assert_eq!(call.members.iter().find(|m| m.id == "4004").unwrap().call_state, Some(3));

        // Người khác rời → chỉ người đó callState 0; chủ phòng rời thì caller tự xử lý.
        assert!(call.apply_member_left(&json!({"data": {"id": 777000111u64, "fromId": 4004}})));
        assert_eq!(call.members.iter().find(|m| m.id == "4004").unwrap().call_state, Some(0));
        assert!(!call.apply_member_left(&json!({"data": {"id": 777000111u64, "fromId": 1001}})));
    }

    #[test]
    fn cancel_and_answer_matching() {
        let r = GroupRing::from_event(&sample()).unwrap();
        assert!(r.matches_cancel(&json!({"act":"group_cancel","data":{"id":"777000111","hostCall":1001,"status":3}})));
        assert!(r.matches_cancel(&json!({"data":{"hostCall":"1001"}})));
        assert!(!r.matches_cancel(&json!({"data":{"id":"999","hostCall":1001}})));
        assert!(r.answered_elsewhere(&json!({"data":{"id":"777000111","fromId":"2002"}})));
        assert!(!r.answered_elsewhere(&json!({"data":{"id":"777000111","fromId":"3003"}})));
        assert!(!r.answered_elsewhere(&json!({"data":{"id":"other","fromId":"2002"}})));
    }

    #[test]
    fn parses_media_info_broadcast_polarity_and_outgoing_payloads() {
        let mut ev = sample();
        let sess = "A".repeat(154);
        let sk = "K".repeat(30);
        ev["data"]["callSetting"] = json!({
            "servers": [
                {"rtpaddr": "203.0.113.7|4200"},
                {"rtpaddr": "203.0.113.8:4201"}
            ],
            "session": sess,
            "zrtcConfig": {"srtpKey": sk}
        });
        let r = GroupRing::from_event(&ev).unwrap();
        assert!(r.media.has_viable_session());
        assert_eq!(r.media.servers, vec!["203.0.113.7|4200", "203.0.113.8:4201"]);
        assert_eq!(r.media.session.len(), 154);
        assert_eq!(r.media.srtp_key.len(), 30);
        assert_eq!((r.media.call_id_u32, r.media.my_ssrc, r.media.host_ssrc), (777000111, 2002, 1001));

        // Cực tính audioState nhóm: 0 = bật mic (unmuted), 1 = tắt mic (muted).
        // videoState NGHỊCH ĐẢO với camera: cam bật → 0, cam tắt → 1.
        let bc_muted = r.broadcast_payload(ACTIVE_MEDIA_CALL_STATE, true, false);
        assert_eq!(bc_muted["audioState"], 1);
        assert_eq!(bc_muted["videoState"], 1, "cam tắt → videoState 1");
        assert_eq!(bc_muted["callState"], ACTIVE_MEDIA_CALL_STATE);
        let bc_unmuted = r.broadcast_payload(ACTIVE_MEDIA_CALL_STATE, false, true);
        assert_eq!(bc_unmuted["audioState"], 0);
        assert_eq!(bc_unmuted["videoState"], 0, "cam bật → videoState 0");

        let mut call = GroupCall::new(r, 100);
        assert!(call.set_self_media_state(true, false, ACTIVE_MEDIA_CALL_STATE));
        let me_ui = call
            .ui_members()
            .into_iter()
            .find(|m| m["self"] == true)
            .expect("self member");
        assert_eq!(me_ui["muted"], true);

        // Outgoing 12433 / 12434
        let mut out = GroupRing::new_outgoing(
            1_234_567_890,
            "424242424".to_string(),
            "Nhóm Dev".to_string(),
            String::new(),
            2002,
            false,
            vec![GroupMember {
                id: "1001".to_string(),
                name: "Bạn A".to_string(),
                avatar: String::new(),
                call_state: Some(1),
                audio: Some(1),
                video: Some(0),
                join_time: None,
            }],
        );
        let req = out.requestcall_payload(1);
        assert_eq!(req["groupId"], 424242424u64);
        assert_eq!(req["callId"], 1_234_567_890u64);
        assert_eq!(req["partners"], json!([1001u64]));
        out.absorb_signal_response(&json!({
            "data": {
                "servers": [{"rtpaddr": "127.0.0.1|4200"}],
                "session": "S".repeat(64)
            }
        }));
        assert!(out.media.has_viable_session());
        let inv = out.invite_payload("1001");
        assert_eq!(inv["calleeId"], 1001u64);
        assert_eq!(inv["groupId"], 424242424u64);
        assert_eq!(inv["session"].as_str().unwrap().len(), 64);
    }

    #[test]
    fn new_outgoing_sets_wire_video_state_correctly() {
        let vid = GroupRing::new_outgoing(
            1_234_567_891,
            "559422071561687871".to_string(),
            "Dép lào".to_string(),
            String::new(),
            466795960,
            true,
            Vec::new(),
        );
        assert_eq!(vid.my_video_state, Some(0));
        let me_vid = vid.partners.iter().find(|m| m.id == "466795960").unwrap();
        assert_eq!(me_vid.video, Some(0));
        assert_eq!(me_vid.ui_json()["video"], json!(true));

        let voice = GroupRing::new_outgoing(
            1_234_567_892,
            "559422071561687871".to_string(),
            "Dép lào".to_string(),
            String::new(),
            466795960,
            false,
            Vec::new(),
        );
        assert_eq!(voice.my_video_state, Some(1));
        let me_voice = voice.partners.iter().find(|m| m.id == "466795960").unwrap();
        assert_eq!(me_voice.video, Some(1));
        assert_eq!(me_voice.ui_json()["video"], json!(false));
    }

    #[test]
    fn ping_keepalive_without_partner_info_never_evicts_active_peers() {
        let ring = GroupRing::from_event(&sample()).unwrap();
        let mut call = GroupCall::new(ring, 1);
        // Phản hồi 12097 dạng keepalive chỉ có error_code=0, không có partnerInfo.
        let keepalive = json!({"error_code": 0, "data": {"status": 0}});
        assert!(!call.apply_ping(&keepalive));
        for m in &call.members {
            assert_ne!(
                m.call_state,
                Some(4),
                "keepalive không có partnerInfo không được đánh dấu peer vắng mặt"
            );
        }
        // Phản hồi 12097 lồng trong `data.params` (JSON string) phải được giải mã đầy đủ.
        let nested = json!({
            "error_code": 0,
            "data": {
                "params": json!({
                    "num_members": 3,
                    "error": 0,
                    "partnerInfo": [
                        {"userId": 1001, "audioState": 0, "videoState": 0, "callState": 3},
                        {"userId": 2002, "audioState": 0, "videoState": 0, "callState": 3},
                        {"userId": 3003, "audioState": 0, "videoState": 0, "callState": 3}
                    ]
                }).to_string()
            }
        });
        assert!(call.apply_ping(&nested));
        let p3 = call.members.iter().find(|m| m.id == "3003").unwrap();
        assert_eq!(p3.call_state, Some(3));
        assert_eq!(p3.video, Some(0));
    }
}
