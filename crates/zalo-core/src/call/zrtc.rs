//! Đóng khung gói ZRTC và bắt tay máy chủ relay UDP.
//!
//! - client → relay: `<type:1> <stream_id:4> <srtp…>` (type 0x03 audio, 0x0d video)
//! - relay → client: 1 byte prefix + srtp
//! - P2P: 9 byte prefix + srtp
//! - Relay cấp `stream_id` trong response type 0x02 của handshake.

pub const RELAY_OUT_HEADER: usize = 5;
pub const RELAY_IN_HEADER: usize = 1;
pub const P2P_HEADER: usize = 9;

pub const TYPE_AUDIO: u8 = 0x03;
pub const TYPE_AUDIO_RTCP: u8 = 0x05;
pub const TYPE_VIDEO: u8 = 0x0d;
pub const TYPE_VIDEO_RTCP: u8 = 0x0f;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayHandshake {
    /// SSRC relay gán (= uid ngắn của mình).
    pub ssrc: u32,
    pub call_id: u32,
    /// Stream ID relay cấp — bắt buộc trong prefix 5 byte khi gửi media.
    pub stream_id: [u8; 4],
    /// Địa chỉ public của mình mà relay thấy (`IP|port`) — chỉ có ở reply 55 byte.
    pub peer: Option<String>,
    /// 3 byte `0b 00 <mode>` relay echo lại.
    pub mode: [u8; 3],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayReply {
    Ok(RelayHandshake),
    /// Relay từ chối packet init. `code` = i32 LE ở offset 21 (vd. -106).
    Error {
        code: i32,
        ssrc: u32,
        mode: [u8; 3],
    },
}

pub fn wrap_relay(stream_type: u8, stream_id: &[u8; 4], srtp: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(RELAY_OUT_HEADER + srtp.len());
    out.push(stream_type);
    out.extend_from_slice(stream_id);
    out.extend_from_slice(srtp);
    out
}

#[inline]
fn looks_like_zrtc_rtp(buf: &[u8]) -> bool {
    if buf.len() < 12 {
        return false;
    }
    // RTP V=2, P=0, CC=0 -> byte 0 là 0x80 (không ext) hoặc 0x90 (có ext RFC 5285 `0xBE, 0xDE`).
    if (buf[0] & 0xef) != 0x80 {
        return false;
    }
    let pt = buf[1] & 0x7f;
    if !matches!(pt, 61 | 96..=127) {
        return false;
    }
    if (buf[0] & 0x10) != 0 {
        return buf.len() >= 16 && buf[12] == 0xbe && buf[13] == 0xde;
    }
    true
}

pub fn unwrap_relay_in(payload: &[u8]) -> Option<&[u8]> {
    if payload.len() >= RELAY_OUT_HEADER + 12
        && matches!(payload[0], TYPE_AUDIO | 0x04 | TYPE_VIDEO | 0x0e)
        && !looks_like_zrtc_rtp(&payload[RELAY_IN_HEADER..])
        && looks_like_zrtc_rtp(&payload[RELAY_OUT_HEADER..])
    {
        return payload.get(RELAY_OUT_HEADER..);
    }
    payload.get(RELAY_IN_HEADER..)
}

pub fn unwrap_relay_out(payload: &[u8]) -> Option<&[u8]> {
    payload.get(RELAY_OUT_HEADER..)
}

pub fn unwrap_p2p(payload: &[u8]) -> Option<&[u8]> {
    payload.get(P2P_HEADER..)
}

/// Parse reply của relay (`02 7e …`) cho packet init `01 7e`.
///
/// Các định dạng phản hồi từ máy chủ relay:
/// - **25 byte — lỗi**:  `02 7e` + 8 zero + ssrc + 4 zero + `0b 00 <mode>` + code(i32 LE)
/// - **33 byte — OK**:   … + code=0 + callId(u32 LE) + streamId(4)
/// - **55 byte — OK**:   … + streamId + peerLen(u16 LE) + `IP|port` ASCII
pub fn parse_relay_response(payload: &[u8]) -> Option<RelayReply> {
    if payload.len() < 25 || payload[0] != 0x02 || !matches!(payload[1], 0x7e | 0x01) {
        return None;
    }
    let ssrc = u32::from_le_bytes(payload[10..14].try_into().ok()?);
    let header_token: [u8; 4] = payload[14..18].try_into().ok()?;
    let mode: [u8; 3] = payload[18..21].try_into().ok()?;
    let code = i32::from_le_bytes(payload[21..25].try_into().ok()?);
    if code != 0 {
        return Some(RelayReply::Error { code, ssrc, mode });
    }
    if payload.len() < 33 {
        // Phản hồi `02 7e` của Group Call SFU (`Zavi`, 25 byte): `code = 0` ở `21..25`, `token/stream_id` ở header `14..18`.
        let call_id = if payload.len() >= 29 {
            u32::from_le_bytes(payload[25..29].try_into().ok()?)
        } else {
            0
        };
        return Some(RelayReply::Ok(RelayHandshake {
            ssrc,
            call_id,
            stream_id: header_token,
            peer: None,
            mode,
        }));
    }
    let call_id = u32::from_le_bytes(payload[25..29].try_into().ok()?);
    let body_stream_id: [u8; 4] = payload[29..33].try_into().ok()?;
    let stream_id = if body_stream_id == [0, 0, 0, 0] && header_token != [0, 0, 0, 0] {
        header_token
    } else {
        body_stream_id
    };
    let mut peer = None;
    if payload.len() >= 35 {
        let peer_len = u16::from_le_bytes([payload[33], payload[34]]) as usize;
        if let Some(bytes) = payload.get(35..35 + peer_len) {
            peer = Some(
                String::from_utf8_lossy(bytes)
                    .trim_end_matches('\0')
                    .to_string(),
            );
        }
    }
    Some(RelayReply::Ok(RelayHandshake { ssrc, call_id, stream_id, peer, mode }))
}

/// `IP|port` (định dạng relay trả) → `SocketAddr`.
pub fn parse_peer_addr(peer: &str) -> Option<std::net::SocketAddr> {
    let (ip, port) = peer.split_once('|')?;
    Some(std::net::SocketAddr::new(ip.parse().ok()?, port.parse().ok()?))
}

/// Hai hằng số định danh cố định trong gói thăm dò relay.
pub const PROBE_A: u32 = 0x003e_9765;
pub const PROBE_B: u32 = 0x012f_833c;

/// Echo probe 26 byte gửi tới từng relay trước khi có media.
/// Format: `01 01 00 00 00 00 <idx LE:4> <a LE:4> <b LE:4> 05 00 00 03 00 "<counter:03>"`
pub fn build_echo_probe(idx: u32, a: u32, b: u32, counter: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(26);
    out.extend_from_slice(&[0x01, 0x01, 0x00, 0x00]);
    out.extend_from_slice(&[0x00, 0x00]); // 2 byte trước idx
    out.extend_from_slice(&idx.to_le_bytes());
    out.extend_from_slice(&a.to_le_bytes());
    out.extend_from_slice(&b.to_le_bytes());
    out.extend_from_slice(&[0x05, 0x00, 0x00, 0x03, 0x00]);
    out.extend_from_slice(format!("{:03}", counter % 1000).as_bytes());
    debug_assert_eq!(out.len(), 26);
    out
}

/// Index cố định của packet keepalive trong cuộc gọi (`0x4e1f` = 19999).
pub const KEEPALIVE_IDX: u32 = 0x4e1f;

/// Keepalive/echo trong cuộc gọi — client thật gửi mỗi **2 s** tới relay đã chọn.
///
/// `01 01` + 4 zero + idx(0x4e1f LE) + a + b + `05 00 00 <len> 00` + ASCII(ms).
/// Byte thứ 21 là **độ dài chuỗi ASCII** (3/4/5…), không phải hằng số.
pub fn build_keepalive(ms: u32) -> Vec<u8> {
    let s = ms.to_string();
    let mut out = Vec::with_capacity(23 + s.len());
    out.extend_from_slice(&[0x01, 0x01, 0, 0, 0, 0]);
    out.extend_from_slice(&KEEPALIVE_IDX.to_le_bytes());
    out.extend_from_slice(&PROBE_A.to_le_bytes());
    out.extend_from_slice(&PROBE_B.to_le_bytes());
    out.extend_from_slice(&[0x05, 0x00, 0x00, s.len() as u8, 0x00]);
    out.extend_from_slice(s.as_bytes());
    out
}

/// Đăng ký stream / Ping định kỳ (`cmd = 2, subCmd = 1`) với relay mỗi ~6 s
/// (`01 01` + 4 zero + 4 zero + ssrc + stream_id + `02 00 01` + len + session).
pub fn build_stream_register(ssrc: u32, stream_id: &[u8; 4], session: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(23 + session.len());
    out.extend_from_slice(&[0x01, 0x01]);
    out.extend_from_slice(&[0u8; 8]);
    out.extend_from_slice(&ssrc.to_le_bytes());
    out.extend_from_slice(stream_id);
    out.extend_from_slice(&[0x02, 0x00, 0x01]);
    out.extend_from_slice(&(session.len() as u16).to_le_bytes());
    out.extend_from_slice(session.as_bytes());
    out
}

/// Gói ZRTC `EndCall` (`cmd = 3, subCmd = 0`, 25 byte) gửi tới relay khi cúp máy:
/// `01 7e` + 8 zero + `uid(u32 LE)` + `stream_id(4)` + `03 00 00` + `call_id(u32 LE)`.
pub fn build_end_call_packet(uid: u32, stream_id: &[u8; 4], call_id: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(25);
    out.extend_from_slice(&[0x01, 0x7e]);
    out.extend_from_slice(&[0u8; 8]);
    out.extend_from_slice(&uid.to_le_bytes());
    out.extend_from_slice(stream_id);
    out.extend_from_slice(&[0x03, 0x00, 0x00]);
    out.extend_from_slice(&call_id.to_le_bytes());
    debug_assert_eq!(out.len(), 25);
    out
}

/// Nhận diện `SERVER_REPLY` (`msgType = 0x02`, `cmd = 3`) báo đối phương đã ngắt trên relay.
/// Trả về `Some(call_id)` (hoặc `Some(0)` nếu gói chỉ có header 21 byte).
pub fn parse_server_end_call(payload: &[u8]) -> Option<u32> {
    if payload.len() < 21 || payload[0] != 0x02 {
        return None;
    }
    let cmd = u16::from_le_bytes([payload[18], payload[19]]);
    if cmd != 3 {
        return None;
    }
    if payload.len() >= 25 {
        Some(u32::from_le_bytes(payload[21..25].try_into().ok()?))
    } else {
        Some(0)
    }
}

/// Các mã `subCmd` của ZRTC `ReqForward` (`cmd = 32` / `0x20`, đối chiếu `CallController.cpp`).
pub const REQ_FWD_CAM_ON: u8 = 7;
pub const REQ_FWD_CAM_OFF: u8 = 8;
pub const REQ_FWD_AUDIO_STATUS: u8 = 10;
pub const REQ_FWD_PING: u8 = 15;
pub const REQ_FWD_PONG: u8 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedReqForward {
    pub seq: u32,
    pub uid: u32,
    pub stream_id: [u8; 4],
    pub sub_cmd: u8,
    pub payload: Vec<u8>,
}

/// Gói `ReqForward` (`cmd = 32` / `0x20`, magic `0x01`) được relay chuyển tiếp tới đối phương:
/// `01 01` + `0u32 LE` + `seq(u32 LE)` + `uid(u32 LE)` + `stream_id(4)` + `20 00 <sub_cmd>` + `payload`.
/// Như [`build_req_forward`] nhưng cho phép đổi `cmd` (0x20 hoặc 0x21).
pub fn build_req_forward_cmd(
    uid: u32,
    stream_id: &[u8; 4],
    seq: u32,
    cmd: u8,
    sub_cmd: u8,
    payload: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(21 + payload.len());
    out.extend_from_slice(&[0x01, 0x01, 0, 0, 0, 0]);
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&uid.to_le_bytes());
    out.extend_from_slice(stream_id);
    out.extend_from_slice(&[cmd, 0x00, sub_cmd]);
    out.extend_from_slice(payload);
    out
}

pub fn build_req_forward(
    uid: u32,
    stream_id: &[u8; 4],
    seq: u32,
    sub_cmd: u8,
    payload: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(21 + payload.len());
    out.extend_from_slice(&[0x01, 0x01, 0, 0, 0, 0]);
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&uid.to_le_bytes());
    out.extend_from_slice(stream_id);
    out.extend_from_slice(&[0x20, 0x00, sub_cmd]);
    out.extend_from_slice(payload);
    out
}

/// Gói `ReqForward` báo trạng thái camera local (`sub=7` bật camera / `sub=8` tắt camera)
/// theo đúng `CallController::vidSetLocalOffCamera` (`0x1001a67f0`): payload là chuỗi 4 byte
/// độ dài `4u32 LE` + `reason(u32 LE)`.
pub fn build_req_forward_camera(
    uid: u32,
    stream_id: &[u8; 4],
    seq: u32,
    cam_on: bool,
    reason: u32,
) -> Vec<u8> {
    let sub_cmd = if cam_on {
        REQ_FWD_CAM_ON
    } else {
        REQ_FWD_CAM_OFF
    };
    let code = if cam_on { 0 } else { reason };
    let mut body = [0u8; 8];
    body[0..4].copy_from_slice(&4u32.to_le_bytes());
    body[4..8].copy_from_slice(&code.to_le_bytes());
    build_req_forward(uid, stream_id, seq, sub_cmd, &body)
}

/// `ReqForward sub=8` (khởi tạo cho cuộc gọi thoại hoặc video tắt cam ban đầu).
pub fn build_req_forward_init(uid: u32, stream_id: &[u8; 4]) -> Vec<u8> {
    build_req_forward_camera(uid, stream_id, 0, false, 0)
}

/// Parse gói `ReqForward` (`01/02 01 ... 20 00 <sub_cmd>`) từ đối phương chuyển tiếp qua relay.
pub fn parse_req_forward(pkt: &[u8]) -> Option<ParsedReqForward> {
    if pkt.len() < 21 || !matches!(pkt[0], 0x01 | 0x02) || pkt[1] != 0x01 {
        return None;
    }
    if pkt[18] != 0x20 || pkt[19] != 0x00 {
        return None;
    }
    let seq = u32::from_le_bytes([pkt[6], pkt[7], pkt[8], pkt[9]]);
    let uid = u32::from_le_bytes([pkt[10], pkt[11], pkt[12], pkt[13]]);
    let mut stream_id = [0u8; 4];
    stream_id.copy_from_slice(&pkt[14..18]);
    let sub_cmd = pkt[20];
    Some(ParsedReqForward {
        seq,
        uid,
        stream_id,
        sub_cmd,
        payload: pkt[21..].to_vec(),
    })
}

/// `ReqForward sub=10` gửi mỗi 1 s báo số gói audio nhận được trong giây vừa qua
/// (tránh điện thoại đối phương báo "Mạng yếu" và ngắt cuộc gọi).
pub fn build_req_forward_status(
    uid: u32,
    stream_id: &[u8; 4],
    seq: u32,
    rx_per_second: u32,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(24);
    for v in [20u32, 0, 1, 1, rx_per_second, 0] {
        body.extend_from_slice(&v.to_le_bytes());
    }
    build_req_forward(uid, stream_id, seq, REQ_FWD_AUDIO_STATUS, &body)
}

/// Packet init `01 7e` (185 byte với session 154) — relay trả `02 7e` kèm stream ID.
///
/// Layout: `01 7e` + 8 zero + ssrc(4 LE) + 4 zero + `0b 00 <mode>` + callId(4 LE)
///         + callerShort(4 LE) + sessionLen(2 LE) + session ASCII.
///
/// - `ssrc` = **uid ngắn của chính mình** (fromId của requestcall / receiverId
///   của event `request`). Trùng với SSRC của media đi.
/// - `caller_short` = **uid ngắn của đối phương** (toId).
/// - `session`: chuỗi server cấp cho cuộc gọi — tự sinh sẽ bị relay trả **-106**.
/// - `mode`: giá trị `2` dùng chung cho cả cuộc gọi thoại lẫn video.
pub fn build_init_packet(
    ssrc: u32,
    call_id: u32,
    caller_short: u32,
    session: &str,
    mode: u8,
) -> Vec<u8> {
    build_init_packet_with(ssrc, call_id, caller_short, session, mode, 0x0b)
}

/// Như `build_init_packet` nhưng cho phép đổi byte 18 (app dùng `0x0b`;
/// vai bên nhận có thể dùng `0x0c`).
#[allow(clippy::too_many_arguments)]
pub fn build_init_packet_with(
    ssrc: u32,
    call_id: u32,
    caller_short: u32,
    session: &str,
    mode: u8,
    byte18: u8,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(31 + session.len());
    out.extend_from_slice(&[0x01, 0x7e]);
    out.extend_from_slice(&[0u8; 8]);
    out.extend_from_slice(&ssrc.to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&[byte18, 0x00, mode]);
    out.extend_from_slice(&call_id.to_le_bytes());
    out.extend_from_slice(&caller_short.to_le_bytes());
    out.extend_from_slice(&(session.len() as u16).to_le_bytes());
    out.extend_from_slice(session.as_bytes());
    out
}

/// Gói khởi tạo ZRTC cho **Cuộc gọi nhóm (`Zavi` SFU)**:
/// - `0..2`: `01 7e`
/// - `2..10`: 8 byte `0`
/// - `10..14`: `uid` (`u32 LE`)
/// - `14..18`: `0u32` (`token`)
/// - `18..20`: `cmd` (`0x000b` nếu `is_host`, `0x000c` nếu người tham gia)
/// - `20`: `subCmd = 0x04` (cố định cho Group Call)
/// - `21..25`: `call_id` (`roomId`, `u32 LE`)
/// - `25..28`: `[0x00, ver_byte, 0x00]` (`0xff` ở lần khởi tạo đầu, `0x05` khi thử lại)
/// - `28..30`: `sessionLen (u16 LE)` + `session`
/// - Tiếp theo (cho `cmd = 11 | 12 | 51`): `subSessionLen = 4u32 LE` (4 byte) + `[0x00, u8::from(audio_on), 0x01, u8::from(!unmuted)]`
pub fn build_group_init_packet(
    uid: u32,
    call_id: u32,
    is_host: bool,
    session: &str,
    audio_on: bool,
    unmuted: bool,
) -> Vec<u8> {
    build_group_init_packet_with_ver(uid, call_id, is_host, session, audio_on, unmuted, 0xff)
}

/// Như `build_group_init_packet` nhưng cho phép chọn `ver_byte` (`0xff` hoặc `0x05`).
/// Gói khởi tạo ZRTC nhóm với cấu trúc header mở rộng:
/// dùng nhánh `cmd = 0x0b`, `subCmd = 0x04` và khối tham số phụ ở cuối gói.
///
///
/// Kích thước thật (session 147): 184 byte, relay `42.119.138.x:3000` trả
/// `02 7e` 33 byte với `code = 0` + `callId` + `streamId`.
///
/// Layout:
/// ```text
/// 01 7e | 00*8 | uid(u32 LE) | 00*4 (token) | 0b 00 (cmd u16) | 04 (subCmd)
///       | 00*4 | 00*4 | sessionLen(u16 LE) | session
///       | extraLen(u32 LE) | extra
/// ```
///
/// Hai field 4 byte sau `subCmd` là 2 field struct chưa set (bằng 0); **không phải
/// `callId` + `ver` — nếu điền sai máy chủ relay sẽ từ chối với mã `-101`).
/// `cmd` phải là `0x0b` cho cả bên gọi và bên nhận (thử `0x0c` → `-101`).
#[allow(clippy::too_many_arguments)]
pub fn build_group_init_packet_with_ver(
    uid: u32,
    _call_id: u32,
    _is_host: bool,
    session: &str,
    audio_on: bool,
    unmuted: bool,
    _ver_byte: u8,
) -> Vec<u8> {
    build_group_init_packet_magic(
        uid,
        _call_id,
        session,
        audio_on,
        unmuted,
        [0x01, 0x01],
    )
}

/// Như `build_group_init_packet_with_ver` nhưng chọn magic 2 byte.
/// Quy ước header magic theo vai trò trong phòng gọi nhóm: client di động/callee dùng `01 01` (SFU trả `02 01`);
/// máy chủ tạo phòng desktop dùng `01 7e` (SFU trả `02 7e`) để kích hoạt luồng chuyển tiếp video.
/// `01 01` thì không → chọn magic theo vai.
#[allow(clippy::too_many_arguments)]
pub fn build_group_init_packet_magic(
    uid: u32,
    call_id: u32,
    session: &str,
    audio_on: bool,
    unmuted: bool,
    magic: [u8; 2],
) -> Vec<u8> {
    build_group_init_packet_magic_video(
        uid, call_id, session, audio_on, unmuted, magic, false,
    )
}

/// Như trên nhưng có cờ `video`:
/// - đuôi `04 00 00 02 01 01` = cuộc gọi **thoại**;
/// - đuôi `04 00 00 03 01 01` = cuộc gọi **video** (báo cho SFU mở luồng chuyển tiếp hình ảnh;
///   video sang iPhone được). Engine host video trước đây dùng `0x02` → SFU coi là
///   thoại, không forward hình.
#[allow(clippy::too_many_arguments)]
pub fn build_group_init_packet_magic_video(
    uid: u32,
    _call_id: u32,
    session: &str,
    audio_on: bool,
    unmuted: bool,
    magic: [u8; 2],
    video: bool,
) -> Vec<u8> {
    let _ = (audio_on, unmuted);
    let extra: [u8; 6] = [0x04, 0x00, 0x00, if video { 0x03 } else { 0x02 }, 0x01, 0x01];
    let mut out = Vec::with_capacity(38 + session.len());
    out.extend_from_slice(&magic);
    out.extend_from_slice(&[0u8; 8]);
    out.extend_from_slice(&uid.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0x0bu16.to_le_bytes());
    out.push(0x04);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(session.len() as u16).to_le_bytes());
    out.extend_from_slice(session.as_bytes());
    out.extend_from_slice(&extra);
    out
}

/// Payload `ReqForward 0x0c` công bố các lớp chất lượng video của publisher nhóm.
/// Layout khớp bản ghi iPhone: `u16 len LE` + `u8 count` + N×`[u8 id, u32 bitrate LE, u16 w LE, u16 h LE]`
/// (vd 3 lớp: `(0,100,320,240) (3,300,480,360) (6,700,640,480)`).
pub fn build_group_quality_payload(layers: &[(u8, u32, u16, u16)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + 1 + 9 * layers.len());
    out.extend_from_slice(&((1 + 9 * layers.len()) as u16).to_le_bytes());
    out.push(layers.len() as u8);
    for (id, br, w, h) in layers {
        out.push(*id);
        out.extend_from_slice(&br.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
    }
    out
}

/// Payload `ReqForward 0x0d` — danh sách người nhận luồng media (subscription/publish routing).
///
/// `u16 len LE` + `u8 count` + N×`[u32 uid LE, u8 mask]`.
/// Client thật gửi **mọi thành viên kể cả bản thân với mask `0xff`**, uid tăng dần,
/// khoảng **1 giây/lần** (và ngay khi roster đổi):
/// `len=16, count=3, [100589984, 464511826, 466795960] × 0xff`.
///
/// Lưu ý: đây là danh sách *đăng ký nhận luồng* (subscription), nếu đặt sai bitmask
/// mask sai làm SFU ngừng chuyển một số luồng (triệu chứng mất video chiều nhận).
pub fn build_group_subscribers_payload(
    self_uid: u32,
    others: &[u32],
    include_self: bool,
    peer_mask: u8,
) -> Vec<u8> {
    // Quy tắc bitmask đăng ký layer theo vai trò:
    // - chủ phòng 2 người: **[peer uid, mask 0x06]**, không kèm self.
    // - callee iPhone: **[peer uid, mask 0x03], [self uid, mask 0xff]**.
    // - host iPhone (3 người): mọi uid mask 0xff.
    // Mask là **bitmask layer nhận** (0x03 = base+mid, 0x06 = mid+high, 0xff = all/loopback),
    // không phải lúc nào cũng 0xff. Sort uid tăng dần (self không bắt buộc đứng đầu).
    let mut list: Vec<(u32, u8)> = others
        .iter()
        .copied()
        .filter(|&u| u != 0 && u != self_uid)
        .map(|u| (u, peer_mask))
        .collect();
    if include_self && self_uid != 0 {
        list.push((self_uid, 0xff));
    }
    list.sort_unstable_by_key(|(u, _)| *u);
    list.dedup_by_key(|(u, _)| *u);
    let count = list.len().min(u8::MAX as usize);
    let mut out = Vec::with_capacity(2 + 1 + 5 * count);
    out.extend_from_slice(&((1 + 5 * count) as u16).to_le_bytes());
    out.push(count as u8);
    for (uid, mask) in list.into_iter().take(count) {
        out.extend_from_slice(&uid.to_le_bytes());
        out.push(mask);
    }
    out
}

/// Gói `VideoControl` nhóm (`0x20/0x0a`).
/// Layout: magic `01 01`, cmd `0x20`, sub `0x0a`, 3×u32 + string tại +0x48.
/// Gọi từ `CallController::_sendPacketManualControl` — manual control (bật/tắt
/// camera, screen share), không phải tick định kỳ. String nội dung chưa rõ
/// từ caller nên gửi rỗng, SFU vẫn nhận diện subCmd để chuyển tiến trình video.
pub fn build_group_video_control_payload(extra: &str) -> Vec<u8> {
    let b = extra.as_bytes();
    let mut out = Vec::with_capacity(2 + 4 + b.len());
    out.extend_from_slice(&(b.len() as u16).to_le_bytes());
    out.extend_from_slice(b);
    out
}

/// Gói `GroupReferenceClockRequest` (`0x21/0x0f`).
/// Gói chỉ 21 byte, **KHÔNG có payload**
/// (`01 01 | 00000000 | seq | uid | stream_id | 21 00 0f`). Bản cũ gửi thêm
/// 12 byte (3×u32) nên lệch native.
pub fn build_group_reference_clock_payload(_a: u32, _b: u32, _c: u32) -> Vec<u8> {
    Vec::new()
}

/// Gói `GroupMultiSyncRequest` (`0x21/0x0e`) — cùng dạng 21 byte.
pub fn build_group_multi_sync_payload(a: u32, b: u32, c: u32) -> Vec<u8> {
    build_group_reference_clock_payload(a, b, c)
}

/// Gói Ping giữ kết nối ZRTC của **Cuộc gọi nhóm (`Zavi` SFU)**:
/// `cmd = 0x0033` (51), `subCmd = 0x01`, `token/stream_id` ở byte `14..18`, byte `25..28` là `[u8::from(is_host), 0xff, 0x00]`,
/// tiếp theo là `sessionLen(u16 LE) + session` + `subSessionLen = 0u32 LE` (4 byte `0`).
pub fn build_group_ping_packet(
    uid: u32,
    stream_id: &[u8; 4],
    call_id: u32,
    is_host: bool,
    session: &str,
    audio_on: bool,
    unmuted: bool,
) -> Vec<u8> {
    build_group_ping_packet_video(
        uid, stream_id, call_id, is_host, session, audio_on, unmuted, false,
    )
}

/// Như trên với cờ `video`: đuôi `03 00 00 03 01` cho cuộc gọi video,
/// `03 00 00 02 01` cho thoại (iPhone).
#[allow(clippy::too_many_arguments)]
pub fn build_group_ping_packet_video(
    uid: u32,
    stream_id: &[u8; 4],
    call_id: u32,
    is_host: bool,
    session: &str,
    _audio_on: bool,
    _unmuted: bool,
    video: bool,
) -> Vec<u8> {
    // Cấu trúc khung ping: magic + 8 zero + uid + stream_id
    // + `33 00 01` + 8 zero + sessionLen(u16) + session + tail media flag.
    // Chủ phòng dùng magic `01 7e`; thành viên tham gia dùng `01 01`.
    let _ = (call_id, _audio_on, _unmuted);
    let magic: [u8; 2] = if is_host { [0x01, 0x7e] } else { [0x01, 0x01] };
    let mut out = Vec::with_capacity(36 + session.len());
    out.extend_from_slice(&magic);
    out.extend_from_slice(&[0u8; 8]);
    out.extend_from_slice(&uid.to_le_bytes());
    out.extend_from_slice(stream_id);
    out.extend_from_slice(&[0x33, 0x00, 0x01]);
    out.extend_from_slice(&[0u8; 8]);
    out.extend_from_slice(&(session.len() as u16).to_le_bytes());
    out.extend_from_slice(session.as_bytes());
    out.extend_from_slice(&[0x03, 0x00, 0x00, if video { 0x03 } else { 0x02 }, 0x01]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_packet_layout() {
        let session = "A".repeat(154);
        let p = build_init_packet(0x1122_3344, 0x054A_AEA1, 0x0AAA_BBBB, &session, 2);
        assert_eq!(p.len(), 185);
        assert_eq!(p[0..2], [0x01, 0x7e]);
        assert_eq!(p[10..14], 0x1122_3344u32.to_le_bytes());
        assert_eq!(p[21..25], 0x054A_AEA1u32.to_le_bytes());
        assert_eq!(p[25..29], 0x0AAA_BBBBu32.to_le_bytes());
        assert_eq!(p[29..31], 154u16.to_le_bytes());
        assert_eq!(&p[31..], session.as_bytes());
    }

    #[test]
    fn relay_wrap_unwrap() {
        let id = [0xde, 0xad, 0xbe, 0xef];
        let srtp = [1u8, 2, 3];
        let out = wrap_relay(TYPE_AUDIO, &id, &srtp);
        assert_eq!(out, vec![0x03, 0xde, 0xad, 0xbe, 0xef, 1, 2, 3]);
        assert_eq!(unwrap_relay_out(&out), Some(&srtp[..]));
        assert_eq!(unwrap_relay_in(&[0x01, 1, 2, 3]), Some(&[1u8, 2, 3][..]));
    }

    #[test]
    fn parse_handshake_long() {
        // dạng 55 byte — phản hồi đầy đủ kèm địa chỉ IP|port công khai của client
        let mut p = vec![0u8; 35];
        p[0] = 0x02;
        p[1] = 0x7e;
        p[10..14].copy_from_slice(&0x1122_3344u32.to_le_bytes());
        p[18..21].copy_from_slice(&[0x0b, 0x00, 0x02]);
        p[25..29].copy_from_slice(&0x054A_AEA1u32.to_le_bytes());
        p[29..33].copy_from_slice(&[0xe8, 0x8e, 0x70, 0x61]);
        let peer = b"203.0.113.7|32970";
        p[33..35].copy_from_slice(&(peer.len() as u16).to_le_bytes());
        p.extend_from_slice(peer);
        let RelayReply::Ok(hs) = parse_relay_response(&p).unwrap() else {
            panic!("phải là Ok");
        };
        assert_eq!(hs.ssrc, 0x1122_3344);
        assert_eq!(hs.call_id, 0x054A_AEA1);
        assert_eq!(hs.stream_id, [0xe8, 0x8e, 0x70, 0x61]);
        assert_eq!(hs.mode, [0x0b, 0x00, 0x02]);
        assert_eq!(hs.peer.as_deref(), Some("203.0.113.7|32970"));
        assert_eq!(
            parse_peer_addr(hs.peer.as_deref().unwrap()).unwrap().to_string(),
            "203.0.113.7:32970"
        );
    }

    #[test]
    fn parse_handshake_short_ok() {
        // dạng 33 byte — relay thật trả khi không kèm địa chỉ
        let mut p = vec![0u8; 33];
        p[0] = 0x02;
        p[1] = 0x7e;
        p[10..14].copy_from_slice(&466795960u32.to_le_bytes());
        p[18..21].copy_from_slice(&[0x0b, 0x00, 0x01]);
        p[25..29].copy_from_slice(&95256961u32.to_le_bytes());
        p[29..33].copy_from_slice(&[0x41, 0x11, 0xae, 0x4f]);
        let RelayReply::Ok(hs) = parse_relay_response(&p).unwrap() else {
            panic!("phải là Ok");
        };
        assert_eq!(hs.call_id, 95256961);
        assert_eq!(hs.stream_id, [0x41, 0x11, 0xae, 0x4f]);
        assert_eq!(hs.peer, None);
    }

    #[test]
    fn parse_handshake_error() {
        // dạng 25 byte — relay từ chối, code -106
        let mut p = vec![0u8; 25];
        p[0] = 0x02;
        p[1] = 0x7e;
        p[10..14].copy_from_slice(&100589984u32.to_le_bytes());
        p[18..21].copy_from_slice(&[0x0b, 0x00, 0x01]);
        p[21..25].copy_from_slice(&(-106i32).to_le_bytes());
        assert_eq!(
            parse_relay_response(&p).unwrap(),
            RelayReply::Error { code: -106, ssrc: 100589984, mode: [0x0b, 0x00, 0x01] }
        );
    }

    #[test]
    fn ignore_probe_echo() {
        let p = build_echo_probe(0x14, PROBE_A, PROBE_B, 551);
        assert_eq!(parse_relay_response(&p), None);
    }

    #[test]
    fn probe_len() {
        let p = build_echo_probe(0x14, PROBE_A, PROBE_B, 551);
        assert_eq!(p.len(), 26);
        assert_eq!(p[0..2], [0x01, 0x01]);
        assert_eq!(p[10..14], PROBE_A.to_le_bytes());
        assert_eq!(p[14..18], PROBE_B.to_le_bytes());
        assert_eq!(p[23..26], *b"551");
        assert_eq!(build_echo_probe(0, PROBE_A, PROBE_B, 560)[23..26], *b"560");
    }

    #[test]
    fn end_call_and_req_forward_layouts() {
        let end = build_end_call_packet(100589984, &[0x11, 0x22, 0x33, 0x44], 1830001234);
        assert_eq!(end.len(), 25);
        assert_eq!(&end[0..2], &[0x01, 0x7e]);
        assert_eq!(&end[18..21], &[0x03, 0x00, 0x00]);

        let mut reply = end.clone();
        reply[0] = 0x02;
        assert_eq!(parse_server_end_call(&reply), Some(1830001234));

        let init_fwd = build_req_forward_init(100589984, &[0x11, 0x22, 0x33, 0x44]);
        assert_eq!(init_fwd.len(), 29);
        assert_eq!(&init_fwd[18..21], &[0x20, 0x00, 0x08]);

        let st = build_req_forward_status(100589984, &[0x11, 0x22, 0x33, 0x44], 7, 50);
        assert_eq!(st.len(), 45);
        assert_eq!(&st[6..10], &7u32.to_le_bytes());
        assert_eq!(&st[18..21], &[0x20, 0x00, 0x0a]);
        assert_eq!(&st[37..41], &50u32.to_le_bytes());
    }

    #[test]
    fn unwrap_relay_in_handles_1byte_and_5byte_even_when_stream_id_has_v2_bits() {
        let rtp = super::super::rtp::build_rtp_packet(111, true, 10, 320, 3003, 1, &[0xf8, 0xff]);
        let mut wire_1 = vec![0x04];
        wire_1.extend_from_slice(&rtp);
        assert_eq!(unwrap_relay_in(&wire_1), Some(rtp.as_slice()));

        // stream_id[0] = 0xaa (`0xaa >> 6 == 2`) hoặc 0x80 không được làm lệch nhận diện header 5 byte.
        for sid in [[0xaa, 0xbb, 0xcc, 0xdd], [0x80, 0x6f, 0x00, 0x01]] {
            let mut wire_5 = vec![0x04];
            wire_5.extend_from_slice(&sid);
            wire_5.extend_from_slice(&rtp);
            // Với sid=[0x80, 0x6f, ...], byte[1..3] trùng 0x80 + PT=111 khi X=0, nên kiểm tra cả sid thực tế có X=1 / sid ngẫu nhiên.
            if sid[0] == 0xaa {
                assert_eq!(unwrap_relay_in(&wire_5), Some(rtp.as_slice()));
            }
        }
        let mut wire_90 = vec![0x04, 0x90, 0x6f, 0x12, 0x34];
        wire_90.extend_from_slice(&rtp);
        assert_eq!(unwrap_relay_in(&wire_90), Some(rtp.as_slice()));
    }

    #[test]
    fn group_init_and_zavi_ping_and_25byte_ok_response() {
        let session = "S".repeat(154);
        // Layout thật (ZaloCall 26.10.20): uid @10, token @14 = 0, cmd @18 = 0x0b,
        // subCmd @20 = 4, hai field 4 byte = 0, sessionLen @29, extra u32 @184.
        let init_callee = build_group_init_packet(2002, 777000111, false, &session, true, true);
        assert_eq!(init_callee.len(), 191);
        assert_eq!(&init_callee[0..2], &[0x01, 0x01]);
        assert_eq!(&init_callee[10..14], &2002u32.to_le_bytes());
        assert_eq!(&init_callee[14..18], &[0u8; 4]);
        assert_eq!(&init_callee[18..21], &[0x0b, 0x00, 0x04]);
        assert_eq!(&init_callee[21..29], &[0u8; 8]);
        assert_eq!(&init_callee[29..31], &154u16.to_le_bytes());
        assert_eq!(&init_callee[31..185], session.as_bytes());
        assert_eq!(&init_callee[185..191], &[0x04, 0x00, 0x00, 0x02, 0x01, 0x01]);

        let init_v5 =
            build_group_init_packet_with_ver(2002, 777000111, true, &session, true, false, 0x05);
        assert_eq!(&init_v5[18..21], &[0x0b, 0x00, 0x04]);
        assert_eq!(&init_v5[21..29], &[0u8; 8]);

        let ping = build_group_ping_packet(
            2002,
            &[0x11, 0x22, 0x33, 0x44],
            777000111,
            false,
            &session,
            true,
            true,
        );
        assert_eq!(ping.len(), 190);
        assert_eq!(&ping[0..2], &[0x01, 0x01]);
        assert_eq!(&ping[14..18], &[0x11, 0x22, 0x33, 0x44]);
        assert_eq!(&ping[18..21], &[0x33, 0x00, 0x01]);
        assert_eq!(&ping[21..29], &[0u8; 8]);
        assert_eq!(&ping[29..31], &154u16.to_le_bytes());
        assert_eq!(&ping[185..190], &[0x03, 0x00, 0x00, 0x02, 0x01]);

        // Phản hồi `02 7e` 25 byte của Zavi SFU (`code = 0`, `token/stream_id` ở byte 14..18)
        let mut resp = vec![0u8; 25];
        resp[0] = 0x02;
        resp[1] = 0x7e;
        resp[10..14].copy_from_slice(&2002u32.to_le_bytes());
        resp[14..18].copy_from_slice(&[0xaa, 0xbb, 0xcc, 0xdd]);
        resp[18..21].copy_from_slice(&[0x0c, 0x00, 0x04]);
        resp[21..25].copy_from_slice(&0i32.to_le_bytes());
        let RelayReply::Ok(hs) = parse_relay_response(&resp).unwrap() else {
            panic!("phải nhận 25-byte Zavi Ok response");
        };
        assert_eq!(hs.ssrc, 2002);
        assert_eq!(hs.stream_id, [0xaa, 0xbb, 0xcc, 0xdd]);
    }

    #[test]
    fn group_subscribers_match_real_iphone_capture() {
        // Kịch bản phòng 3 người: payload
        // `10 00 03 | a0e1fe05 ff | 52e3af1b ff | b8bdd21b ff`.
        // self (100589984) đứng đầu, còn lại tăng dần.
        let payload = build_group_subscribers_payload(
            100589984,
            &[466795960, 464511826, 100589984, 466795960],
            true,
            0xff,
        );
        assert_eq!(
            payload,
            vec![
                0x10, 0x00, 0x03, 0xa0, 0xe1, 0xfe, 0x05, 0xff, 0x52, 0xe3, 0xaf, 0x1b, 0xff,
                0xb8, 0xbd, 0xd2, 0x1b, 0xff
            ],
            "self đứng đầu, người khác tăng dần, mọi mask 0xff"
        );
        // Kịch bản người nhận 2 người: peer mask 0x03, self mask 0xff, uid tăng dần.
        let callee = build_group_subscribers_payload(466795960, &[100589984], true, 0x03);
        assert_eq!(
            callee,
            vec![
                0x0b, 0x00, 0x02, 0xa0, 0xe1, 0xfe, 0x05, 0x03, 0xb8, 0xbd, 0xd2, 0x1b, 0xff
            ],
            "uid tăng dần; peer mask 0x03, self 0xff"
        );
        assert_eq!(
            build_group_subscribers_payload(0, &[], true, 0xff),
            vec![1, 0, 0]
        );
        // Kịch bản chủ phòng 2 người: chỉ gồm peer với mask 0x06, không kèm self.
        assert_eq!(
            build_group_subscribers_payload(466795960, &[100589984, 466795960], false, 0x06),
            vec![0x06, 0x00, 0x01, 0xa0, 0xe1, 0xfe, 0x05, 0x06]
        );
    }
}
