//! Media transport: RTP → SRTP → relay + P2P (và chiều nhận kèm ROC, khử trùng lặp, RTCP TWCC/SR/RR/PLI).
//!
//! Outbound dùng session của mình (`requestcall.sessId`); inbound dùng `sessId` của peer
//! (`answer.sessId`). SSRC out trên relay = `init.ssrc`, trên P2P = uid ngắn của mình;
//! SSRC in = uid ngắn của đối phương (dùng chung cho cả Audio PT 112 lẫn Video PT 97/98).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::error::{Result, ZaloApiError};

use super::relay::RelayClient;
use super::rtp::{
    parse_rtp, parse_rtp_twcc_seq, RtpPacket, RtpPacketizer, AUDIO_CLOCK, PT_H264, PT_H264_PARAM,
    PT_HEVC, PT_HEVC_PARAM, PT_OPUS, PT_VIDEO_STATS, VIDEO_CLOCK,
};
use super::srtp::SrtpKey;
use super::zrtc::{TYPE_AUDIO, TYPE_VIDEO};

const DEDUP_WINDOW: usize = 256;
const NTP_EPOCH_OFFSET: u64 = 2_208_988_800;
const MAX_TWCC_PACKETS: i64 = 400;
const VIDEO_PACE_BURST: usize = 4;

/// Theo dõi Rollover Counter (ROC) theo RFC 3711 §3.3.1 cho từng dòng RTP riêng biệt.
#[derive(Default)]
struct RocTracker {
    initialized: bool,
    s_l: u16,
    roc: u32,
}

impl RocTracker {
    fn estimate(&self, seq: u16) -> u32 {
        if !self.initialized {
            return 0;
        }
        if self.s_l < 0x8000 {
            if seq > self.s_l && (seq - self.s_l) > 0x8000 {
                self.roc.saturating_sub(1)
            } else {
                self.roc
            }
        } else if self.s_l > 0x8000 && seq < (self.s_l - 0x8000) {
            self.roc.wrapping_add(1)
        } else {
            self.roc
        }
    }

    fn commit(&mut self, seq: u16, v: u32) {
        if !self.initialized {
            self.initialized = true;
            self.s_l = seq;
            self.roc = 0;
        } else if v == self.roc {
            if seq > self.s_l {
                self.s_l = seq;
            }
        } else if v == self.roc.wrapping_add(1) {
            self.roc = v;
            self.s_l = seq;
        }
    }
}

/// Bộ ghi nhận `tw_seq` để đóng gói RTCP Transport-Wide Congestion Control (`PT 205, fmt 15`).
#[derive(Default)]
struct TwccRecorder {
    arrivals: BTreeMap<i64, i64>,
    top: Option<i64>,
    next: Option<i64>,
    fb_count: u8,
}

impl TwccRecorder {
    fn unwrap_seq(&self, seq: u16) -> i64 {
        let s = seq as i64;
        let Some(top) = self.top else {
            return s;
        };
        let mut u = s + (top - (top & 0xffff));
        if u - top > 0x8000 {
            u -= 0x1_0000;
        } else if top - u > 0x8000 {
            u += 0x1_0000;
        }
        u
    }

    fn add(&mut self, seq: u16, elapsed_ms: f64) {
        let u = self.unwrap_seq(seq);
        let next = *self.next.get_or_insert(u);
        if u < next || self.arrivals.contains_key(&u) {
            return;
        }
        let q = (elapsed_ms * 4.0).round() as i64; // đơn vị 250 µs
        self.arrivals.insert(u, q);
        if self.top.map(|t| u > t).unwrap_or(true) {
            self.top = Some(u);
        }
    }

    fn build(&mut self, sender_ssrc: u32, media_ssrc: u32) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let (Some(base), Some(top)) = (self.next, self.top) {
            if top < base {
                break;
            }
            let end = top.min(base + MAX_TWCC_PACKETS - 1);
            let first_q = (base..=end).find_map(|s| self.arrivals.get(&s).copied());
            let Some(first_q) = first_q else {
                self.next = Some(end + 1);
                continue;
            };
            let fb = self.fb_count;
            self.fb_count = self.fb_count.wrapping_add(1);
            out.push(encode_twcc(
                sender_ssrc,
                media_ssrc,
                base,
                end,
                first_q,
                &self.arrivals,
                fb,
            ));
            for s in base..=end {
                self.arrivals.remove(&s);
            }
            self.next = Some(end + 1);
        }
        out
    }
}

fn encode_twcc(
    sender_ssrc: u32,
    media_ssrc: u32,
    base: i64,
    end: i64,
    first_q: i64,
    arrivals: &BTreeMap<i64, i64>,
    fb_count: u8,
) -> Vec<u8> {
    let count = (end - base + 1) as u16;
    let ref_units = first_q.div_euclid(256); // đơn vị 64 ms
    let mut prev_q = ref_units * 256;
    let mut symbols: Vec<u16> = Vec::with_capacity(count as usize);
    let mut deltas: Vec<i16> = Vec::with_capacity(count as usize);
    for s in base..=end {
        if let Some(&q) = arrivals.get(&s) {
            let d = q - prev_q;
            prev_q = q;
            if (0..=255).contains(&d) {
                symbols.push(1);
                deltas.push(d as i16);
            } else {
                symbols.push(2);
                deltas.push(d.clamp(-32768, 32767) as i16);
            }
        } else {
            symbols.push(0);
        }
    }

    let mut chunks: Vec<u16> = Vec::new();
    let mut i = 0usize;
    while i < symbols.len() {
        let mut run = 1usize;
        while i + run < symbols.len() && symbols[i + run] == symbols[i] && run < 0x1fff {
            run += 1;
        }
        if run >= 8 {
            chunks.push((symbols[i] << 13) | (run as u16));
            i += run;
            continue;
        }
        let mut v = 0xc000u16;
        for k in 0..7 {
            let sym = symbols.get(i + k).copied().unwrap_or(0);
            v |= sym << (12 - 2 * k);
        }
        chunks.push(v);
        i += 7;
    }

    let delta_bytes: usize = symbols
        .iter()
        .map(|&s| if s == 1 { 1 } else if s == 2 { 2 } else { 0 })
        .sum();
    let raw_len = 20 + 2 * chunks.len() + delta_bytes;
    let padded = (raw_len + 3) & !3;
    let mut b = vec![0u8; padded];
    b[0] = 0x8f; // V=2, FMT=15
    b[1] = 205; // RTPFB
    let words_minus_1 = ((padded / 4) - 1) as u16;
    b[2..4].copy_from_slice(&words_minus_1.to_be_bytes());
    b[4..8].copy_from_slice(&sender_ssrc.to_be_bytes());
    b[8..12].copy_from_slice(&media_ssrc.to_be_bytes());
    b[12..14].copy_from_slice(&((base as u16).to_be_bytes()));
    b[14..16].copy_from_slice(&count.to_be_bytes());
    let ru = (ref_units as u32) & 0x00ff_ffff;
    b[16] = ((ru >> 16) & 0xff) as u8;
    b[17] = ((ru >> 8) & 0xff) as u8;
    b[18] = (ru & 0xff) as u8;
    b[19] = fb_count;

    let mut o = 20usize;
    for c in chunks {
        b[o..o + 2].copy_from_slice(&c.to_be_bytes());
        o += 2;
    }
    let mut di = 0usize;
    for s in symbols {
        if s == 1 {
            b[o] = deltas[di] as u8;
            di += 1;
            o += 1;
        } else if s == 2 {
            b[o..o + 2].copy_from_slice(&deltas[di].to_be_bytes());
            di += 1;
            o += 2;
        }
    }
    b
}

#[derive(Clone, Copy)]
struct ReportBlock {
    ssrc: u32,
    fraction_lost: u8,
    cum_lost: i32,
    ext_high_seq: u32,
    jitter: u32,
    lsr: u32,
    dlsr: u32,
}

impl ReportBlock {
    fn write_into(&self, out: &mut [u8]) {
        out[0..4].copy_from_slice(&self.ssrc.to_be_bytes());
        out[4] = self.fraction_lost;
        let cl = self.cum_lost.clamp(-0x80_0000, 0x7f_ffff);
        out[5] = ((cl >> 16) & 0xff) as u8;
        out[6] = ((cl >> 8) & 0xff) as u8;
        out[7] = (cl & 0xff) as u8;
        out[8..12].copy_from_slice(&self.ext_high_seq.to_be_bytes());
        out[12..16].copy_from_slice(&self.jitter.to_be_bytes());
        out[16..20].copy_from_slice(&self.lsr.to_be_bytes());
        out[20..24].copy_from_slice(&self.dlsr.to_be_bytes());
    }
}

/// Thống kê chất lượng luồng nhận theo RFC 3550 (cho RTCP SR/RR).
struct RxStats {
    clock_hz: f64,
    started: bool,
    ssrc: u32,
    base_seq: u16,
    max_seq: u16,
    cycles: u64,
    received: u64,
    expected_prior: u64,
    received_prior: u64,
    jitter: f64,
    transit: Option<f64>,
    seen: HashSet<u64>,
    seen_order: VecDeque<u64>,
}

impl RxStats {
    fn new(clock_hz: u32) -> Self {
        Self {
            clock_hz: clock_hz as f64,
            started: false,
            ssrc: 0,
            base_seq: 0,
            max_seq: 0,
            cycles: 0,
            received: 0,
            expected_prior: 0,
            received_prior: 0,
            jitter: 0.0,
            transit: None,
            seen: HashSet::with_capacity(512),
            seen_order: VecDeque::with_capacity(512),
        }
    }

    fn matches_seq_window(&self, ssrc: u32, seq: u16, window: u16) -> bool {
        if !self.started || self.ssrc != ssrc {
            return false;
        }
        let fwd = seq.wrapping_sub(self.max_seq);
        let bwd = self.max_seq.wrapping_sub(seq);
        fwd <= window || bwd <= window
    }

    fn on_packet(&mut self, ssrc: u32, seq: u16, ts: u32, elapsed_ms: f64) {
        if !self.started {
            self.started = true;
            self.ssrc = ssrc;
            self.base_seq = seq;
            self.max_seq = seq;
        } else {
            let d = seq.wrapping_sub(self.max_seq);
            if d != 0 && d < 0x8000 {
                if seq < self.max_seq {
                    self.cycles += 0x1_0000;
                }
                self.max_seq = seq;
            }
        }
        let ext = self.cycles + seq as u64;
        if !self.seen.insert(ext) {
            return;
        }
        self.seen_order.push_back(ext);
        if self.seen_order.len() > 512 {
            if let Some(old) = self.seen_order.pop_front() {
                self.seen.remove(&old);
            }
        }
        self.received += 1;
        let arrival = (elapsed_ms * self.clock_hz) / 1000.0;
        let transit = arrival - (ts as f64);
        if let Some(prev) = self.transit {
            let dd = (transit - prev).abs();
            self.jitter += (dd - self.jitter) / 16.0;
        }
        self.transit = Some(transit);
    }

    fn block(&mut self, lsr: u32, dlsr: u32) -> Option<ReportBlock> {
        if !self.started {
            return None;
        }
        let ext_high = self.cycles + self.max_seq as u64;
        let expected = ext_high.saturating_sub(self.base_seq as u64) + 1;
        let lost = (expected as i64) - (self.received as i64);
        let exp_int = (expected as i64) - (self.expected_prior as i64);
        let rec_int = (self.received as i64) - (self.received_prior as i64);
        self.expected_prior = expected;
        self.received_prior = self.received;
        let lost_int = exp_int - rec_int;
        let fraction = if exp_int <= 0 || lost_int <= 0 {
            0
        } else {
            ((lost_int * 256) / exp_int).min(255) as u8
        };
        Some(ReportBlock {
            ssrc: self.ssrc,
            fraction_lost: fraction,
            cum_lost: lost.clamp(-0x80_0000, 0x7f_ffff) as i32,
            ext_high_seq: ext_high as u32,
            jitter: self.jitter.round().max(0.0) as u32,
            lsr,
            dlsr,
        })
    }
}

/// `(msw, lsw)` NTP 64-bit của thời điểm hiện tại — dùng chung cho RTCP `PT 200`
/// và extension `ID 13` của RTP gọi nhóm (client thật phát cùng một mốc NTP).
pub(crate) fn ntp_now() -> (u32, u32) {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    let msw = (dur.as_secs() + NTP_EPOCH_OFFSET) as u32;
    let lsw = (((dur.subsec_millis() as u64) * 4_294_967_296) / 1000) as u32;
    (msw, lsw)
}

fn build_sdes(ssrc: u32) -> [u8; 12] {
    let mut b = [0u8; 12];
    b[0] = 0x81;
    b[1] = 202;
    b[2..4].copy_from_slice(&2u16.to_be_bytes());
    b[4..8].copy_from_slice(&ssrc.to_be_bytes());
    b[8] = 1; // CNAME rỗng + end-of-list
    b
}

fn build_sr_compound(
    ssrc: u32,
    rtp_ts: u32,
    packets: u32,
    octets: u32,
    blk: Option<ReportBlock>,
) -> Vec<u8> {
    let rc = usize::from(blk.is_some());
    let sr_len = 28 + 24 * rc;
    let mut out = vec![0u8; sr_len + 12];
    out[0] = 0x80 | (rc as u8);
    out[1] = 200;
    out[2..4].copy_from_slice(&(((sr_len / 4) - 1) as u16).to_be_bytes());
    out[4..8].copy_from_slice(&ssrc.to_be_bytes());
    let (msw, lsw) = ntp_now();
    out[8..12].copy_from_slice(&msw.to_be_bytes());
    out[12..16].copy_from_slice(&lsw.to_be_bytes());
    out[16..20].copy_from_slice(&rtp_ts.to_be_bytes());
    out[20..24].copy_from_slice(&packets.to_be_bytes());
    out[24..28].copy_from_slice(&octets.to_be_bytes());
    if let Some(b) = blk {
        b.write_into(&mut out[28..52]);
    }
    out[sr_len..sr_len + 12].copy_from_slice(&build_sdes(ssrc));
    out
}

fn build_rr_compound(ssrc: u32, blk: ReportBlock) -> Vec<u8> {
    let rr_len = 8 + 24;
    let mut out = vec![0u8; rr_len + 12];
    out[0] = 0x81;
    out[1] = 201;
    out[2..4].copy_from_slice(&(((rr_len / 4) - 1) as u16).to_be_bytes());
    out[4..8].copy_from_slice(&ssrc.to_be_bytes());
    blk.write_into(&mut out[8..32]);
    out[rr_len..rr_len + 12].copy_from_slice(&build_sdes(ssrc));
    out
}

pub fn build_pli_packet(sender_ssrc: u32, media_ssrc: u32) -> [u8; 12] {
    let mut b = [0u8; 12];
    b[0] = 0x81;
    b[1] = 206;
    b[2..4].copy_from_slice(&2u16.to_be_bytes());
    b[4..8].copy_from_slice(&sender_ssrc.to_be_bytes());
    b[8..12].copy_from_slice(&media_ssrc.to_be_bytes());
    b
}

/// RTCP BYE (RFC 3550 §6.6, PT=203, SC=1, length=1 word = 8 byte).
fn build_rtcp_bye(ssrc: u32) -> [u8; 8] {
    let mut b = [0u8; 8];
    b[0] = 0x81; // V=2, P=0, SC=1
    b[1] = 203;  // PT=203 (BYE)
    b[2..4].copy_from_slice(&1u16.to_be_bytes());
    b[4..8].copy_from_slice(&ssrc.to_be_bytes());
    b
}

pub struct MediaTransport {
    relay: Arc<RelayClient>,
    relay_addr: SocketAddr,
    local: Mutex<SrtpKey>,
    remote: Mutex<Option<SrtpKey>>,
    remote_alt: Mutex<Option<SrtpKey>>,
    /// Danh sách khóa ứng viên `(label_không_bí_mật, key)` để tự dò khi đối phương dùng
    /// `srtpKey` / base64 / offset khác hoặc tag `HMAC-SHA1-32` (4 byte).
    rx_candidates: Mutex<Vec<(String, SrtpKey)>>,
    active_tag4: AtomicBool,
    ssrc_in: Mutex<Option<u32>>,
    multi_ssrc: AtomicBool,
    /// SSRC cho media qua relay = `init.ssrc`.
    ssrc_relay: u32,
    /// SSRC cho media P2P / RTCP sender = uid ngắn của chính mình.
    ssrc_p2p: u32,
    packetizer: Mutex<RtpPacketizer>,
    /// Khử trùng lặp `(is_video, ssrc, roc, seq)` khi cùng 1 gói đi cả đường P2P lẫn Relay.
    seen_seq: Mutex<VecDeque<(bool, u32, u32, u16)>>,
    audio_rx_roc: Mutex<RocTracker>,
    peer_audio_roc: Mutex<HashMap<u32, (RocTracker, RxStats)>>,
    video_rx_roc: Mutex<RocTracker>,
    twcc: Mutex<TwccRecorder>,
    audio_rx_stats: Mutex<RxStats>,
    video_rx_stats: Mutex<RxStats>,
    peer_ssrc: AtomicU32,
    peer_video_ssrc: AtomicU32,
    tx_total: AtomicU32,
    rx_total: AtomicU32,
    tx_video_pkts: AtomicU32,
    rx_video_pkts: AtomicU32,
    rx_audio_second: AtomicU32,
    last_pli_at: Mutex<Option<Instant>>,
    last_rx_video_at: Mutex<Option<Instant>>,
    skipped_video_seqs: Mutex<VecDeque<u64>>,
    started_at: Instant,
    /// Đếm gói thô nhận được (chẩn đoán chiều vào).
    dbg_seen: AtomicU32,
    /// Bộ đếm chẩn đoán chiều nhận ghi ra `call.log` (raw / bỏ PT / bỏ SSRC / lỗi SRTP).
    rx_raw_pkts: std::sync::atomic::AtomicU64,
    rx_drop_pt: std::sync::atomic::AtomicU64,
    rx_drop_ssrc: std::sync::atomic::AtomicU64,
    rx_drop_decrypt: std::sync::atomic::AtomicU64,
    last_rx_diag: Mutex<String>,
    /// Nhóm dùng SRTP `aes_cm_128_null_auth` (không tag HMAC).
    null_auth: AtomicBool,
    /// Nhóm: Zavi SFU dùng `0x04` cho audio và `0x0e` cho video (log `relay media type in`).
    group_stream_types: AtomicBool,
    /// Cổng RTCP riêng của SFU (RR/PLI/TWCC phải gửi tới đây, không phải cổng RTP).
    rtcp_addr: Mutex<Option<SocketAddr>>,
    /// Nhóm Zavi SFU: audio plaintext; video có SRTP riêng `srtpNoSeq` (IV bỏ
    /// `seq`, không tag HMAC). Chỉ bật trên đường video nhóm.
    plain_media: AtomicBool,
    /// Nhóm: video SRTP mode `srtpNoSeq` (zrtcConfig `srtpNoSeq`/`audSrtpNoSeq`).
    video_noseq: AtomicBool,
    /// Nhóm: audio TX SRTP mode `audSrtpNoSeq = 1` (mặc định `false` để gọi 1-1 không đổi).
    audio_noseq: AtomicBool,
}

fn dbg(line: &str) {
    if std::env::var_os("ZCALL_DEBUG_MEDIA").is_none() {
        return;
    }
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::temp_dir().join("zalo-media-debug.log"))
    {
        let _ = writeln!(f, "{line}");
    }
}

impl MediaTransport {
    /// `ssrc_p2p` = uid ngắn của mình; `ssrc_relay` = `init.ssrc` (relay echo).
    pub fn new(
        relay: Arc<RelayClient>,
        relay_addr: SocketAddr,
        local_session: &str,
        ssrc_p2p: u32,
        ssrc_relay: u32,
    ) -> Result<Self> {
        let local = SrtpKey::from_session_blob(local_session)?;
        let audio_seq = rand::random::<u16>() & 0x3fff;
        let video_seq = rand::random::<u16>() & 0x3fff;
        Ok(Self {
            relay,
            relay_addr,
            local: Mutex::new(local),
            remote: Mutex::new(None),
            remote_alt: Mutex::new(None),
            rx_candidates: Mutex::new(Vec::new()),
            active_tag4: AtomicBool::new(false),
            ssrc_in: Mutex::new(None),
            multi_ssrc: AtomicBool::new(false),
            ssrc_relay,
            ssrc_p2p,
            packetizer: Mutex::new(RtpPacketizer::new_split(ssrc_relay, audio_seq, video_seq, 1)),
            seen_seq: Mutex::new(VecDeque::with_capacity(DEDUP_WINDOW)),
            audio_rx_roc: Mutex::new(RocTracker::default()),
            peer_audio_roc: Mutex::new(HashMap::new()),
            video_rx_stats: Mutex::new(RxStats::new(VIDEO_CLOCK)),
            video_rx_roc: Mutex::new(RocTracker::default()),
            twcc: Mutex::new(TwccRecorder::default()),
            audio_rx_stats: Mutex::new(RxStats::new(AUDIO_CLOCK)),
            peer_ssrc: AtomicU32::new(0),
            peer_video_ssrc: AtomicU32::new(0),
            tx_total: AtomicU32::new(0),
            rx_total: AtomicU32::new(0),
            tx_video_pkts: AtomicU32::new(0),
            rx_video_pkts: AtomicU32::new(0),
            rx_audio_second: AtomicU32::new(0),
            last_pli_at: Mutex::new(None),
            last_rx_video_at: Mutex::new(None),
            skipped_video_seqs: Mutex::new(VecDeque::with_capacity(64)),
            started_at: Instant::now(),
            dbg_seen: AtomicU32::new(0),
            rx_raw_pkts: std::sync::atomic::AtomicU64::new(0),
            rx_drop_pt: std::sync::atomic::AtomicU64::new(0),
            rx_drop_ssrc: std::sync::atomic::AtomicU64::new(0),
            rx_drop_decrypt: std::sync::atomic::AtomicU64::new(0),
            last_rx_diag: Mutex::new(String::new()),
            null_auth: AtomicBool::new(false),
            plain_media: AtomicBool::new(false),
            video_noseq: AtomicBool::new(false),
            audio_noseq: AtomicBool::new(false),
            rtcp_addr: Mutex::new(None),
            group_stream_types: AtomicBool::new(false),
        })
    }

    /// Bật SRTP không auth tag (policy `aes_cm_128_null_auth`) — dùng cho gọi nhóm.
    pub fn enable_null_auth(&self) {
        self.null_auth.store(true, Ordering::Relaxed);
    }

    /// Dùng loại stream của Zavi SFU cho cuộc gọi nhóm (`0x04` audio, `0x0e` video).
    pub fn enable_group_stream_types(&self) {
        self.group_stream_types.store(true, Ordering::Relaxed);
    }

    /// Bật extension RTP video 5 word (ID 3/5/12/13) khớp client iPhone thật.
    pub fn enable_group_video_ext(&self) {
        self.packetizer.lock().unwrap().enable_group_video_ext();
    }

    /// Địa chỉ RTCP riêng (`callSetting.servers[*].rtcpaddr`).
    pub fn set_rtcp_addr(&self, addr: SocketAddr) {
        *self.rtcp_addr.lock().unwrap() = Some(addr);
    }

    fn rtcp_target(&self) -> SocketAddr {
        self.rtcp_addr
            .lock()
            .unwrap()
            .unwrap_or(self.relay_addr)
    }

    /// Gọi nhóm qua Zavi SFU: nhánh RTP thoại mặc định chạy ở chế độ không mã hoá (`plain_media`:
    /// payload Opus/NAL đọc được nguyên bản).
    pub fn enable_plain_media(&self) {
        self.plain_media.store(true, Ordering::Relaxed);
    }

    fn protect(&self, rtp: &[u8], roc: u32) -> Result<Vec<u8>> {
        let local = self.local.lock().unwrap().clone();
        if self.null_auth.load(Ordering::Relaxed) {
            local.protect_unauth(rtp, roc)
        } else if self.active_tag4.load(Ordering::Relaxed) {
            local.protect_tag4(rtp, roc)
        } else {
            local.protect(rtp, roc)
        }
    }

    /// Bật mode Zavi nhóm cho **video**: SRTP `srtpNoSeq` (IV bỏ `seq`,
    /// không tag HMAC). Audio vẫn đi plaintext qua `plain_media` trừ khi bật `enable_audio_noseq`.
    pub fn enable_video_noseq(&self) {
        self.video_noseq.store(true, Ordering::Relaxed);
    }

    /// Bật mode Zavi nhóm cho **audio gửi đi**: SRTP `audSrtpNoSeq = 1` (IV bỏ `seq`,
    /// không tag HMAC). Chỉ gọi trong `GroupMediaRunner`, giữ nguyên gọi 1-1.
    pub fn enable_audio_noseq(&self) {
        self.audio_noseq.store(true, Ordering::Relaxed);
    }

    fn unprotect_key(&self, key: &SrtpKey, srtp: &[u8], roc: u32) -> Result<Vec<u8>> {
        if self.null_auth.load(Ordering::Relaxed) {
            key.unprotect_unauth(srtp, roc)
        } else if self.active_tag4.load(Ordering::Relaxed) {
            key.unprotect_tag4(srtp, roc)
        } else {
            key.unprotect(srtp, roc)
        }
    }

    /// Đăng ký các ứng viên khóa SRTP hợp lệ từ `session` và `srtpKey` (nếu có) để tự dò khi đối phương
    /// dùng `srtpKey` riêng, giải mã base64, offset khác trong chuỗi 152 ký tự hoặc tag 4-byte HMAC-SHA1-32.
    pub fn register_session_candidates(&self, session: &str, extra_key: Option<&str>) {
        let mut cands = self.rx_candidates.lock().unwrap();
        let mut push_blob = |label: &str, blob: &str| {
            if let Ok(k) = SrtpKey::from_session_blob(blob) {
                cands.push((label.to_string(), k));
            }
            if let Ok(k) = SrtpKey::from_base64_blob(blob) {
                cands.push((format!("{label}_b64"), k));
            }
        };
        if let Some(ek) = extra_key.filter(|s| s.len() >= super::srtp::SESSION_KEY_LEN) {
            push_blob("srtp_key", ek);
        }
        if let Ok(k) = SrtpKey::from_base64_blob(session) {
            cands.push(("sess_b64".to_string(), k));
        }
        let b = session.as_bytes();
        if b.len() >= 60 {
            if let Ok(k) = SrtpKey::new(&b[30..60]) {
                cands.push(("sess_off30".to_string(), k));
            }
        }
        if b.len() >= 90 {
            if let Ok(k) = SrtpKey::new(&b[60..90]) {
                cands.push(("sess_off60".to_string(), k));
            }
        }
        if b.len() > 30 {
            if let Ok(k) = SrtpKey::new(&b[b.len() - 30..]) {
                cands.push(("sess_tail30".to_string(), k));
            }
        }
    }

    /// Đặt key/SSRC nhận từ đối phương (1-1).
    pub fn set_remote(&self, remote_session: &str, ssrc_in: u32) -> Result<()> {
        let key = SrtpKey::from_session_blob(remote_session)?;
        *self.remote.lock().unwrap() = Some(key);
        *self.remote_alt.lock().unwrap() = None;
        *self.ssrc_in.lock().unwrap() = Some(ssrc_in);
        self.multi_ssrc.store(false, Ordering::Relaxed);
        if ssrc_in != 0 {
            self.peer_ssrc.store(ssrc_in, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Đặt khoá SRTP dự phòng (ví dụ `remote_session` từ event `answer` khác với `session` ban đầu).
    pub fn set_remote_alt(&self, alt_session: &str) {
        if alt_session.len() >= super::srtp::SESSION_KEY_LEN {
            if let Ok(key) = SrtpKey::from_session_blob(alt_session) {
                *self.remote_alt.lock().unwrap() = Some(key);
            }
        }
    }

    /// Tóm tắt chẩn đoán chiều nhận SRTP để ghi định kỳ vào `call.log`.
    pub fn rx_diag_summary(&self) -> String {
        let last = self
            .last_rx_diag
            .lock()
            .ok()
            .map(|g| g.clone())
            .unwrap_or_default();
        if last.is_empty() {
            format!(
                "rx_diag[raw={} drop_pt={} drop_ssrc={} drop_dec={}]",
                self.rx_raw_pkts.load(Ordering::Relaxed),
                self.rx_drop_pt.load(Ordering::Relaxed),
                self.rx_drop_ssrc.load(Ordering::Relaxed),
                self.rx_drop_decrypt.load(Ordering::Relaxed),
            )
        } else {
            format!(
                "rx_diag[raw={} drop_pt={} drop_ssrc={} drop_dec={} last={}]",
                self.rx_raw_pkts.load(Ordering::Relaxed),
                self.rx_drop_pt.load(Ordering::Relaxed),
                self.rx_drop_ssrc.load(Ordering::Relaxed),
                self.rx_drop_decrypt.load(Ordering::Relaxed),
                last,
            )
        }
    }

    /// Bật chế độ nhận đa-SSRC cho cuộc gọi nhóm (mọi thành viên khác SSRC của mình, mỗi SSRC giữ ROC riêng).
    pub fn enable_multi_ssrc_remote(
        &self,
        primary_session_or_key: &str,
        fallback_session_or_key: Option<&str>,
    ) -> Result<()> {
        let key = SrtpKey::from_session_blob(primary_session_or_key)?;
        let alt = fallback_session_or_key
            .filter(|s| s.len() >= super::srtp::SESSION_KEY_LEN && *s != primary_session_or_key)
            .and_then(|s| SrtpKey::from_session_blob(s).ok());
        *self.remote.lock().unwrap() = Some(key);
        *self.remote_alt.lock().unwrap() = alt;
        *self.ssrc_in.lock().unwrap() = None;
        self.multi_ssrc.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Đổi SSRC trong header RTP (byte 8..12, big-endian).
    fn with_ssrc(mut rtp: Vec<u8>, ssrc: u32) -> Vec<u8> {
        if rtp.len() >= 12 {
            rtp[8..12].copy_from_slice(&ssrc.to_be_bytes());
        }
        rtp
    }

    /// Gửi 1 gói RTP kèm ROC tương ứng ra cả 2 đường: relay và P2P (nếu đã mở).
    fn send_both(&self, stream_type: u8, rtp: Vec<u8>, roc: u32, label: &str, noseq: bool) -> Result<()> {
        let plain = self.plain_media.load(Ordering::Relaxed);
        let relay_srtp = if plain && !noseq {
            Self::with_ssrc(rtp.clone(), self.ssrc_relay)
        } else if noseq {
            // Zavi nhóm: video `srtpNoSeq` — mã hoá cùng mode để SFU giải được.
            self.protect_noseq(&Self::with_ssrc(rtp.clone(), self.ssrc_relay), roc)?
        } else {
            self.protect(&Self::with_ssrc(rtp.clone(), self.ssrc_relay), roc)?
        };
        self.relay
            .send_media_relay(stream_type, &relay_srtp, self.relay_addr)
            .map_err(|e| ZaloApiError::Message(format!("relay send {label}: {e}")))?;

        if self.relay.p2p_peer().is_some() {
            let p2p_srtp = if plain && !noseq {
                Self::with_ssrc(rtp, self.ssrc_p2p)
            } else if noseq {
                self.protect_noseq(&Self::with_ssrc(rtp, self.ssrc_p2p), roc)?
            } else {
                self.protect(&Self::with_ssrc(rtp, self.ssrc_p2p), roc)?
            };
            let _ = self.relay.send_media_p2p(stream_type, &p2p_srtp);
        }
        self.tx_total.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// Mã hoá theo mode video nhóm (`srtpNoSeq`: IV bỏ `seq`, không tag).
    fn protect_noseq(&self, rtp: &[u8], roc: u32) -> Result<Vec<u8>> {
        let local = self.local.lock().unwrap().clone();
        local.protect_noseq(rtp, roc)
    }

    pub fn send_audio(&self, opus: &[u8]) -> Result<()> {
        let (rtp, roc) = self.packetizer.lock().unwrap().audio_with_roc(opus);
        let ty = if self.group_stream_types.load(Ordering::Relaxed) {
            0x04
        } else {
            TYPE_AUDIO
        };
        let noseq = self.audio_noseq.load(Ordering::Relaxed);
        self.send_both(ty, rtp, roc, "audio", noseq)
    }

    /// Gửi 1 access unit H.264 Annex-B (keyframe PT 98 / delta PT 97) kèm `capture_us` gốc và micro-pacing mượt
    /// đồng thời trên cả Relay (`0x0d`, `ssrc_relay`) và P2P (`0x08`, `ssrc_p2p`) để giữ SSRC bất biến trên từng nhánh
    /// và tránh mất hình khi NAT chặn các gói UDP video lớn (~1200B) trên nhánh P2P.
    pub fn send_video_annexb_at_us(
        &self,
        annexb: &[u8],
        key: bool,
        capture_us: Option<u64>,
    ) -> Result<()> {
        let elapsed_ms = self.started_at.elapsed().as_millis() as u64;
        let packets = self
            .packetizer
            .lock()
            .unwrap()
            .video_annexb_at_us(annexb, key, capture_us, Some(elapsed_ms));
        for (i, (rtp, roc)) in packets.into_iter().enumerate() {
            if i > 0 && i % VIDEO_PACE_BURST == 0 {
                std::thread::sleep(Duration::from_micros(250));
            }
            let ty = if self.group_stream_types.load(Ordering::Relaxed) {
                0x0e
            } else {
                TYPE_VIDEO
            };
            static TX_VIDEO_DBG: AtomicU32 = AtomicU32::new(0);
            let n = TX_VIDEO_DBG.fetch_add(1, Ordering::Relaxed);
            if n < 6 {
                let head: String = rtp
                    .iter()
                    .take(24)
                    .map(|b| format!("{b:02x}"))
                    .collect::<Vec<_>>()
                    .join("");
                dbg(&format!(
                    "SEND_VIDEO ty={ty:#04x} len={} key={key} ssrc_relay={} head={head}",
                    rtp.len(),
                    self.ssrc_relay
                ));
            }
            let noseq = self.video_noseq.load(Ordering::Relaxed);
            self.send_both(ty, rtp, roc, "video", noseq)?;
            self.tx_video_pkts.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Gửi 1 access unit H.264 Annex-B (keyframe PT 98 / delta PT 97) có điều tiết burst.
    pub fn send_video_annexb(&self, annexb: &[u8], key: bool) -> Result<()> {
        self.send_video_annexb_at_us(annexb, key, None)
    }

    /// Gửi gói stats video `PT 100` (client thật gửi ~2 gói/s khi đang bật camera).
    pub fn send_video_stats(&self, capture_us: u64, payload: &[u8]) -> Result<()> {
        let (rtp, roc) = self
            .packetizer
            .lock()
            .unwrap()
            .video_stats(capture_us, payload);
        let ty = if self.group_stream_types.load(Ordering::Relaxed) {
            0x0e
        } else {
            TYPE_VIDEO
        };
        self.send_both(ty, rtp, roc, "video-stats", false)
    }

    /// Gửi khung hình video H.264 tương thích với bộ mã hoá `zalo-media`.
    pub fn send_video_frame(&self, nals: &[Vec<u8>]) -> Result<()> {
        let mut annexb = Vec::new();
        let mut key = false;
        for nal in nals {
            if nal.is_empty() {
                continue;
            }
            let raw = if nal.starts_with(&[0, 0, 0, 1]) {
                &nal[4..]
            } else if nal.starts_with(&[0, 0, 1]) {
                &nal[3..]
            } else {
                nal.as_slice()
            };
            if let Some(&hdr) = raw.first() {
                if matches!(hdr & 0x1f, 5 | 7) {
                    key = true;
                }
            }
            if nal.starts_with(&[0, 0, 0, 1]) || nal.starts_with(&[0, 0, 1]) {
                annexb.extend_from_slice(nal);
            } else {
                annexb.extend_from_slice(&[0, 0, 0, 1]);
                annexb.extend_from_slice(nal);
            }
        }
        self.send_video_annexb(&annexb, key)
    }

    /// Lấy số gói audio nhận được trong chu kỳ 1 giây vừa qua (cho `ReqForward sub=10`).
    pub fn take_rx_audio_second(&self) -> u32 {
        self.rx_audio_second.swap(0, Ordering::Relaxed)
    }

    /// Tổng `(rx_video_pkt, tx_video_pkt)` của cuộc gọi (phục vụ kiểm thử & chẩn đoán luồng hình).
    pub fn video_stats(&self) -> (u32, u32) {
        (
            self.rx_video_pkts.load(Ordering::Relaxed),
            self.tx_video_pkts.load(Ordering::Relaxed),
        )
    }

    /// Đã nhận được ít nhất 1 gói RTP video hợp lệ từ đối phương hay chưa.
    pub fn has_rx_video(&self) -> bool {
        self.rx_video_pkts.load(Ordering::Relaxed) > 0
    }

    /// Thời gian im lặng kể từ gói RTP video hợp lệ cuối cùng (`None` nếu chưa nhận gói video nào).
    pub fn rx_video_idle_for(&self) -> Option<Duration> {
        self.last_rx_video_at
            .lock()
            .ok()
            .and_then(|g| g.map(|t| t.elapsed()))
    }

    /// Lấy các chỉ số `(roc << 16) | seq` của gói `PT 100` dùng chung không gian `video_seq`
    /// để `H264Assembler` không báo giả mất mảnh khi gói stats/probe xen giữa 1 khung hình lớn.
    pub fn take_video_skipped_seqs(&self) -> Vec<u64> {
        let Ok(mut q) = self.skipped_video_seqs.lock() else {
            return Vec::new();
        };
        q.drain(..).collect()
    }

    /// Tổng `(rx_total_pkt, tx_total_pkt)` của cuộc gọi (cho signal `406 logendcall`).
    pub fn stats(&self) -> (u32, u32) {
        (
            self.rx_total.load(Ordering::Relaxed),
            self.tx_total.load(Ordering::Relaxed),
        )
    }

    /// Gửi các gói RTCP TWCC (`PT 205, fmt 15`) cho mọi gói RTP nhận được từ lần gọi trước (~100 ms/lần).
    pub fn send_twcc(&self) {
        let peer_ssrc = self.peer_ssrc.load(Ordering::Relaxed);
        if peer_ssrc == 0 {
            return;
        }
        let pkts = self.twcc.lock().unwrap().build(self.ssrc_p2p, peer_ssrc);
        for pkt in pkts {
            let _ = self.relay.send_rtcp(false, &pkt, self.rtcp_target());
        }
    }

    /// Gửi riêng báo cáo RTCP **video** (`0x0f`).
    /// `0x0f` (video) cần dày hơn `0x05` (audio): ~6 gói/s so với ~0.7 gói/s;
    /// engine cũ gửi ngược lại (audio 10/s, video 1/s).
    pub fn send_video_rtcp(&self) {
        let vid_tx = self.packetizer.lock().unwrap().video_sender_stats();
        let video_blk = self.video_rx_stats.lock().unwrap().block(0, 0);
        if let Some((v_ts, v_pkts, v_oct)) = vid_tx {
            let video_compound = build_sr_compound(self.ssrc_p2p, v_ts, v_pkts, v_oct, video_blk);
            let _ = self.relay.send_rtcp(true, &video_compound, self.rtcp_target());
        } else if let Some(v_blk) = video_blk {
            let video_compound = build_rr_compound(self.ssrc_p2p, v_blk);
            let _ = self.relay.send_rtcp(true, &video_compound, self.rtcp_target());
        }
    }

    /// Gửi báo cáo RTCP định kỳ (~1 s/lần): Audio SR + SDES và Video SR/RR + SDES.
    pub fn send_rtcp_reports(&self) {
        let (rtp_ts, tx_pkts, tx_octets) = self.packetizer.lock().unwrap().audio_sender_stats();
        let (lsr, dlsr) = self.relay.peer_audio_lsr();
        let audio_blk = self.audio_rx_stats.lock().unwrap().block(lsr, dlsr);
        let audio_compound =
            build_sr_compound(self.ssrc_p2p, rtp_ts, tx_pkts, tx_octets, audio_blk);
        let _ = self
            .relay
            .send_rtcp(false, &audio_compound, self.rtcp_target());
        self.send_video_rtcp();
    }

    /// Gửi RTCP PLI (`PT 206, fmt 1`) xin đối phương phát keyframe H.264 mới (ưu tiên đúng `peer_video_ssrc`, giới hạn 1 gói / 600 ms).
    pub fn send_pli(&self) {
        let v_ssrc = self.peer_video_ssrc.load(Ordering::Relaxed);
        let peer_ssrc = if v_ssrc != 0 {
            v_ssrc
        } else {
            self.peer_ssrc.load(Ordering::Relaxed)
        };
        if peer_ssrc == 0 {
            return;
        }
        {
            let mut last = self.last_pli_at.lock().unwrap();
            if let Some(t) = *last {
                if t.elapsed() < Duration::from_millis(600) {
                    return;
                }
            }
            *last = Some(Instant::now());
        }
        let pli = build_pli_packet(self.ssrc_p2p, peer_ssrc);
        let _ = self.relay.send_rtcp(true, &pli, self.rtcp_target());
    }

    /// Gửi RTCP BYE (`PT 203`) trên cả kênh Audio (`0x05`/`0x07`) và Video (`0x0f`/`0x09`)
    /// khi ngắt máy để ZRTC engine của đối phương giải phóng phiên tức thì.
    pub fn send_bye(&self) {
        for ssrc in [self.ssrc_p2p, self.ssrc_relay] {
            if ssrc == 0 {
                continue;
            }
            let bye = build_rtcp_bye(ssrc);
            let _ = self.relay.send_rtcp(false, &bye, self.relay_addr);
            let _ = self.relay.send_rtcp(true, &bye, self.relay_addr);
            if self.ssrc_relay == self.ssrc_p2p {
                break;
            }
        }
    }

    /// Nhận 1 gói RTP media đã xác thực SRTP kèm `roc` (khử trùng lặp P2P + Relay tách Audio/Video).
    pub fn try_recv_packet_with_roc(&self) -> Result<Option<(RtpPacket, u32)>> {
        let mut buf = [0u8; 4096];
        let srtp = match self.relay.recv_media(&mut buf) {
            Ok(Some(s)) => s,
            Ok(None) => return Ok(None),
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Ok(None)
            }
            Err(e) => return Err(ZaloApiError::Message(format!("relay recv: {e}"))),
        };
        let seen = self.dbg_seen.fetch_add(1, Ordering::Relaxed);
        self.rx_raw_pkts.fetch_add(1, Ordering::Relaxed);
        if seen < 40 {
            let hex: String = srtp.iter().take(16).map(|b| format!("{b:02x}")).collect();
            dbg(&format!("recv#{seen} len={} head={hex}", srtp.len()));
        }
        // Dump toàn bộ SRTP nhận được để phân tích key/auth offline (chỉ khi bật env ở bản debug).
        if cfg!(debug_assertions) && std::env::var_os("ZCALL_DUMP_SRTP").is_some() && seen < 200 {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(std::env::temp_dir().join("zalo-srtp-in.log"))
            {
                let full: String = srtp.iter().map(|b| format!("{b:02x}")).collect();
                let _ = writeln!(f, "{}", full);
            }
        }
        if srtp.len() < 12 || srtp[0] >> 6 != 2 {
            return Ok(None);
        }
        let header_pt = srtp[1] & 0x7f;
        let header_seq = u16::from_be_bytes([srtp[2], srtp[3]]);
        let header_ts = u32::from_be_bytes([srtp[4], srtp[5], srtp[6], srtp[7]]);
        let header_ssrc = u32::from_be_bytes([srtp[8], srtp[9], srtp[10], srtp[11]]);

        let is_multi = self.multi_ssrc.load(Ordering::Relaxed);
        let expected_ssrc = *self.ssrc_in.lock().unwrap();
        // Lọc gói tự dội của chính mình trước khi ghi TWCC / giải mã; KHÔNG loại gói âm thanh đối phương
        // chỉ vì lệch `expected_ssrc` trước khi xác thực HMAC-SHA1-80 SRTP (vì relay/mobile đôi khi
        // đổi SSRC động — chỉ học lại SSRC sau khi HMAC giải mã thành công).
        if header_ssrc == 0
            || (self.ssrc_p2p != 0 && expected_ssrc != Some(self.ssrc_p2p) && header_ssrc == self.ssrc_p2p)
            || (is_multi && self.ssrc_relay != 0 && header_ssrc == self.ssrc_relay)
            || (!is_multi && expected_ssrc != Some(self.ssrc_relay) && self.ssrc_relay != 0 && header_ssrc == self.ssrc_relay)
        {
            self.rx_drop_ssrc.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut g) = self.last_rx_diag.lock() {
                *g = format!("self_echo_ssrc={header_ssrc}");
            }
            return Ok(None);
        }

        // Lọc sớm theo PT trên plaintext RTP header (tránh gói PT 100 stats/probe/FEC làm lệch ROC
        // giải mã Audio/Video). TUY NHIÊN phải trích `ID 5 (tw_seq)` đưa vào TWCC TRƯỚC khi bỏ qua:
        // Zalo ZRTC (`gccSuspendVideoLowBitrate: true`) dùng `PT 100` mang `tw_seq` để thăm dò băng thông
        // khi tạm ngưng video — nếu bỏ qua không ghi TWCC, đối phương thấy 100% gói probe bị mất và
        // khoá cứng video mãi mãi.
        // Group call (`Zavi` SFU) dùng thêm `PT 61` (`groupcall.codec = 61`) và `PT 109` cho Opus.
        if !matches!(
            header_pt,
            PT_OPUS | 61 | 109 | PT_H264 | PT_H264_PARAM | PT_HEVC | PT_HEVC_PARAM
        ) {
            let elapsed_ms = self.started_at.elapsed().as_secs_f64() * 1000.0;
            let mut recorded_twcc = false;
            if let Some(tw_seq) = parse_rtp_twcc_seq(srtp) {
                if self.peer_ssrc.load(Ordering::Relaxed) == 0 {
                    self.peer_ssrc.store(header_ssrc, Ordering::Relaxed);
                }
                self.twcc.lock().unwrap().add(tw_seq, elapsed_ms);
                recorded_twcc = true;
            }
            // Nếu `PT 100` dùng chung SSRC & cửa sổ `video_seq` với luồng video đang chạy,
            // ghi nhận vào `video_rx_stats` (tránh báo giả `fraction_lost` trong RTCP RR)
            // và báo `H264Assembler` bỏ qua lỗ 1-seq này khi ghép khung hình lớn.
            if header_pt == PT_VIDEO_STATS {
                let mut vstats = self.video_rx_stats.lock().unwrap();
                if vstats.matches_seq_window(header_ssrc, header_seq, 64) {
                    vstats.on_packet(header_ssrc, header_seq, header_ts, elapsed_ms);
                    drop(vstats);
                    let vroc = self.video_rx_roc.lock().unwrap().estimate(header_seq);
                    let idx = ((vroc as u64) << 16) | (header_seq as u64);
                    if let Ok(mut q) = self.skipped_video_seqs.lock() {
                        if q.len() >= 128 {
                            q.pop_front();
                        }
                        q.push_back(idx);
                    }
                }
            }
            self.rx_drop_pt.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut g) = self.last_rx_diag.lock() {
                *g = if recorded_twcc {
                    format!("drop_pt={header_pt}(twcc)")
                } else {
                    format!("drop_pt={header_pt}")
                };
            }
            return Ok(None);
        }
        let is_video = matches!(
            header_pt,
            PT_H264 | PT_H264_PARAM | PT_HEVC | PT_HEVC_PARAM
        );

        let roc = if is_video {
            self.video_rx_roc.lock().unwrap().estimate(header_seq)
        } else if is_multi {
            self.peer_audio_roc
                .lock()
                .unwrap()
                .get(&header_ssrc)
                .map(|(r, _)| r.estimate(header_seq))
                .unwrap_or(0)
        } else {
            self.audio_rx_roc.lock().unwrap().estimate(header_seq)
        };

        let primary_key = self.remote.lock().unwrap().clone();
        let Some(key) = primary_key else {
            return Ok(None);
        };
        let plain = self.plain_media.load(Ordering::Relaxed);
        let video_noseq = is_video && self.video_noseq.load(Ordering::Relaxed);
        // Ưu tiên nhánh video trước: plain_media chỉ áp cho audio (Zavi nhóm
        // gửi audio plaintext, video là SRTP `srtpNoSeq`).
        let rtp = if video_noseq {
            // Zavi nhóm: video SRTP `srtpNoSeq` — IV bỏ `seq`, không tag HMAC
            // giải mã trực tiếp ra luồng NAL Annex-B cho bộ giải mã video.
            match key.unprotect_noseq(srtp, roc) {
                Ok(r) => r,
                Err(e) => {
                    self.rx_drop_decrypt.fetch_add(1, Ordering::Relaxed);
                    let hl = SrtpKey::rtp_header_len(srtp).unwrap_or(0);
                    if let Ok(mut g) = self.last_rx_diag.lock() {
                        *g = format!(
                            "dec_fail_noseq(pt={header_pt},ssrc={header_ssrc},len={},hl={hl},roc={roc})",
                            srtp.len()
                        );
                    }
                    if seen < 40 {
                        dbg(&format!(
                            "recv#{seen} decrypt FAIL noseq (pt={header_pt} ssrc={header_ssrc} len={} hl={hl} roc={roc}): {e}",
                            srtp.len()
                        ));
                    }
                    return Ok(None);
                }
            }
        } else if plain {
            srtp.to_vec()
        } else {
            match self.unprotect_key(&key, srtp, roc) {
                Ok(r) => r,
                Err(e) => {
                    let alt_key = self.remote_alt.lock().unwrap().clone();
                    if let Some((ak, tag4, r)) = alt_key.and_then(|ak| {
                        self.unprotect_key(&ak, srtp, roc)
                            .ok()
                            .map(|r| (ak.clone(), self.active_tag4.load(Ordering::Relaxed), r))
                            .or_else(|| {
                                if !self.null_auth.load(Ordering::Relaxed) && !self.active_tag4.load(Ordering::Relaxed) {
                                    ak.unprotect_tag4(srtp, roc).ok().map(|r| (ak, true, r))
                                } else {
                                    None
                                }
                            })
                    }) {
                        // Khóa đối phương thực tế dùng `remote_alt` (ví dụ `srtpKey` 30 byte khác `session`):
                        // PHẢI đồng bộ lên cả `remote` (RX) lẫn `local` (TX) để chiều gửi của mình mã hóa đúng khóa,
                        // tránh tình trạng nghe được nhưng đối phương không giải mã được → tự ngắt sau ~15s!
                        if !is_multi {
                            *self.remote.lock().unwrap() = Some(ak.clone());
                            *self.local.lock().unwrap() = ak;
                            self.active_tag4.store(tag4, Ordering::Relaxed);
                            let tag_n = if tag4 { 4 } else { 10 };
                            if let Ok(mut g) = self.last_rx_diag.lock() {
                                *g = format!("SRTP_LOCKED(remote_alt,tag={tag_n})");
                            }
                            dbg(&format!("SRTP_LOCKED variant=remote_alt tag={tag_n} pt={header_pt} ssrc={header_ssrc}"));
                        }
                        r
                    } else if !self.null_auth.load(Ordering::Relaxed) {
                        // Tự dò các biến thể xác thực HMAC (HMAC-SHA1-32 4 byte, srtpKey riêng,
                        // base64 session, offset khóa khác) — chỉ khóa khi xác thực HMAC hợp lệ!
                        let mut matched: Option<(String, SrtpKey, bool, Vec<u8>)> = None;
                        if !self.active_tag4.load(Ordering::Relaxed) {
                            if let Ok(r) = key.unprotect_tag4(srtp, roc) {
                                matched = Some(("primary".to_string(), key.clone(), true, r));
                            }
                        }
                        if matched.is_none() {
                            let cands = self.rx_candidates.lock().unwrap().clone();
                            for (label, ck) in cands {
                                if let Ok(r) = ck.unprotect(srtp, roc) {
                                    matched = Some((label, ck, false, r));
                                    break;
                                }
                                if let Ok(r) = ck.unprotect_tag4(srtp, roc) {
                                    matched = Some((label, ck, true, r));
                                    break;
                                }
                            }
                        }
                        if let Some((label, ck, tag4, r)) = matched {
                            *self.remote.lock().unwrap() = Some(ck.clone());
                            *self.local.lock().unwrap() = ck;
                            self.active_tag4.store(tag4, Ordering::Relaxed);
                            let tag_n = if tag4 { 4 } else { 10 };
                            if let Ok(mut g) = self.last_rx_diag.lock() {
                                *g = format!("SRTP_LOCKED({label},tag={tag_n})");
                            }
                            dbg(&format!("SRTP_LOCKED variant={label} tag={tag_n} pt={header_pt} ssrc={header_ssrc}"));
                            r
                        } else {
                            self.rx_drop_decrypt.fetch_add(1, Ordering::Relaxed);
                            let hl = SrtpKey::rtp_header_len(srtp).unwrap_or(0);
                            if let Ok(mut g) = self.last_rx_diag.lock() {
                                *g = format!(
                                    "dec_fail(pt={header_pt},ssrc={header_ssrc},len={},hl={hl},roc={roc})",
                                    srtp.len()
                                );
                            }
                            if seen < 40 {
                                dbg(&format!(
                                    "recv#{seen} decrypt FAIL (pt={header_pt} ssrc={header_ssrc} len={} hl={hl} roc={roc}): {e}",
                                    srtp.len()
                                ));
                            }
                            return Ok(None);
                        }
                    } else {
                        self.rx_drop_decrypt.fetch_add(1, Ordering::Relaxed);
                        if let Ok(mut g) = self.last_rx_diag.lock() {
                            *g = format!("dec_fail(pt={header_pt},ssrc={header_ssrc},roc={roc})");
                        }
                        return Ok(None);
                    }
                }
            }
        };

        // Gói đã xác thực SRTP thành công: học SSRC thật của đối phương nếu khác dự kiến (1-1).
        if !is_multi && !is_video && header_ssrc != 0 && expected_ssrc != Some(header_ssrc) {
            *self.ssrc_in.lock().unwrap() = Some(header_ssrc);
            self.peer_ssrc.store(header_ssrc, Ordering::Relaxed);
            if let Ok(mut g) = self.last_rx_diag.lock() {
                *g = format!("learned_ssrc={header_ssrc}(exp={expected_ssrc:?})");
            }
        }

        if is_video {
            self.video_rx_roc.lock().unwrap().commit(header_seq, roc);
        } else if is_multi {
            let mut map = self.peer_audio_roc.lock().unwrap();
            if map.contains_key(&header_ssrc) || map.len() < 64 {
                map.entry(header_ssrc)
                    .or_insert_with(|| (RocTracker::default(), RxStats::new(AUDIO_CLOCK)))
                    .0
                    .commit(header_seq, roc);
            }
        } else {
            self.audio_rx_roc.lock().unwrap().commit(header_seq, roc);
        }

        let has_ext = (rtp[0] & 0x10) != 0;
        let p = parse_rtp(&rtp)?;
        if seen < 40 {
            dbg(&format!(
                "recv#{seen} decrypt ok ssrc={} pt={} seq={} roc={} m={} len={}",
                p.ssrc,
                p.payload_type,
                p.seq,
                roc,
                p.marker,
                p.payload.len()
            ));
        }

        {
            let mut ring = self.seen_seq.lock().unwrap();
            let key_seq = (is_video, p.ssrc, roc, p.seq);
            if ring.contains(&key_seq) {
                return Ok(None);
            }
            if ring.len() >= DEDUP_WINDOW {
                ring.pop_front();
            }
            ring.push_back(key_seq);
        }

        let elapsed_ms = self.started_at.elapsed().as_secs_f64() * 1000.0;
        if self.peer_ssrc.load(Ordering::Relaxed) == 0 {
            self.peer_ssrc.store(p.ssrc, Ordering::Relaxed);
        }
        if has_ext {
            self.twcc.lock().unwrap().add(p.ext_counter, elapsed_ms);
        }
        if is_video {
            self.peer_video_ssrc.store(p.ssrc, Ordering::Relaxed);
            self.rx_video_pkts.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut g) = self.last_rx_video_at.lock() {
                *g = Some(Instant::now());
            }
            self.video_rx_stats
                .lock()
                .unwrap()
                .on_packet(p.ssrc, p.seq, p.timestamp, elapsed_ms);
        } else {
            self.rx_audio_second.fetch_add(1, Ordering::Relaxed);
            if is_multi {
                let mut map = self.peer_audio_roc.lock().unwrap();
                if let Some((_, stats)) = map.get_mut(&p.ssrc) {
                    stats.on_packet(p.ssrc, p.seq, p.timestamp, elapsed_ms);
                }
            } else {
                self.audio_rx_stats
                    .lock()
                    .unwrap()
                    .on_packet(p.ssrc, p.seq, p.timestamp, elapsed_ms);
            }
        }
        self.rx_total.fetch_add(1, Ordering::Relaxed);

        Ok(Some((p, roc)))
    }

    /// Nhận 1 gói RTP media đã xác thực SRTP (khử trùng lặp P2P + Relay).
    pub fn try_recv_packet(&self) -> Result<Option<RtpPacket>> {
        Ok(self.try_recv_packet_with_roc()?.map(|(p, _)| p))
    }

    /// Nhận 1 payload media `(payload_type, payload)` (tương thích ngược).
    pub fn try_recv(&self) -> Result<Option<(u8, Vec<u8>)>> {
        Ok(self.try_recv_packet()?.map(|p| (p.payload_type, p.payload)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::rtp::build_rtp_packet;
    use crate::call::zrtc::{RELAY_OUT_HEADER, TYPE_AUDIO_RTCP, TYPE_VIDEO_RTCP};
    use std::net::{IpAddr, Ipv4Addr, UdpSocket};

    const TEST_KEY: &str = "0123456789abcdefghijklmnopqrst";

    #[test]
    fn send_audio_over_udp_without_duplicate() {
        let recv = UdpSocket::bind("127.0.0.1:0").unwrap();
        recv.set_read_timeout(Some(Duration::from_millis(80))).unwrap();
        let addr = recv.local_addr().unwrap();

        let mut relay = RelayClient::bind().unwrap();
        relay.set_stream_id([1, 2, 3, 4]);
        let transport =
            MediaTransport::new(Arc::new(relay), addr, TEST_KEY, 0x1122_3344, 0x5566_7788)
                .unwrap();
        transport.send_audio(&[9, 8, 7, 6]).unwrap();

        let mut buf = [0u8; 2048];
        let (n, _) = recv.recv_from(&mut buf).unwrap();
        assert_eq!(buf[0], TYPE_AUDIO);
        assert_eq!(&buf[1..5], &[1, 2, 3, 4]);
        let key = SrtpKey::from_session_blob(TEST_KEY).unwrap();
        let rtp = key.unprotect(&buf[RELAY_OUT_HEADER..n], 0).unwrap();
        assert_eq!(parse_rtp(&rtp).unwrap().payload, vec![9, 8, 7, 6]);
        // Đảm bảo không còn gói relay thứ 2 bị bắn lặp gây lệch SRTP.
        assert!(recv.recv_from(&mut buf).is_err());
    }

    #[test]
    fn audio_and_video_same_ssrc_same_seq_not_dropped_and_rtcp_sent() {
        let relay_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        relay_sock
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let relay_addr = relay_sock.local_addr().unwrap();

        let mut client = RelayClient::bind().unwrap();
        client.set_stream_id([0xaa, 0xbb, 0xcc, 0xdd]);
        client.set_server(relay_addr);
        let client_addr =
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), client.local_port().unwrap());

        let transport =
            MediaTransport::new(Arc::new(client), relay_addr, TEST_KEY, 1001, 1001).unwrap();
        transport.set_remote(TEST_KEY, 2002).unwrap();

        let key = SrtpKey::from_session_blob(TEST_KEY).unwrap();
        // Gửi 1 gói Audio (PT 112) và 1 gói Video (PT 98) CÙNG SSRC=2002 và CÙNG seq=42!
        let a_rtp = build_rtp_packet(PT_OPUS, false, 42, 320, 2002, 10, &[1, 2, 3]);
        let v_rtp = build_rtp_packet(
            PT_H264_PARAM,
            true,
            42,
            9000,
            2002,
            11,
            &[0, 0, 0, 1, 0x67, 0x42, 0xe0, 0x1f],
        );
        let mut a_wire = vec![0x04];
        a_wire.extend_from_slice(&key.protect(&a_rtp, 0).unwrap());
        let mut v_wire = vec![0x0e];
        v_wire.extend_from_slice(&key.protect(&v_rtp, 0).unwrap());

        relay_sock.send_to(&a_wire, client_addr).unwrap();
        relay_sock.send_to(&v_wire, client_addr).unwrap();

        let p1 = transport.try_recv_packet().unwrap().unwrap();
        let p2 = transport.try_recv_packet().unwrap().unwrap();
        assert_eq!(p1.payload_type, PT_OPUS);
        assert_eq!(p2.payload_type, PT_H264_PARAM);
        assert_eq!(transport.take_rx_audio_second(), 1);
        assert_eq!(transport.stats(), (2, 0));

        // Gửi TWCC + Reports + PLI -> kiểm tra relay nhận đúng framing 0x05 và 0x0f.
        transport.send_twcc();
        let mut buf = [0u8; 512];
        let (_n, _) = relay_sock.recv_from(&mut buf).unwrap();
        assert_eq!(buf[0], TYPE_AUDIO_RTCP);
        assert_eq!(&buf[5..7], &[0x8f, 205]);

        transport.send_pli();
        let (n2, _) = relay_sock.recv_from(&mut buf).unwrap();
        assert_eq!(n2, 5 + 12);
        assert_eq!(buf[0], TYPE_VIDEO_RTCP);
        assert_eq!(&buf[5..7], &[0x81, 206]);
    }

    #[test]
    fn one_to_one_video_uses_standard_srtp_and_group_uses_noseq() {
        let relay_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        relay_sock
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let relay_addr = relay_sock.local_addr().unwrap();

        let mut client = RelayClient::bind().unwrap();
        client.set_stream_id([0x11, 0x22, 0x33, 0x44]);
        client.set_server(relay_addr);
        let transport =
            MediaTransport::new(Arc::new(client), relay_addr, TEST_KEY, 1001, 1001).unwrap();
        let key = SrtpKey::from_session_blob(TEST_KEY).unwrap();
        let sample_au = [0, 0, 0, 1, 0x67, 0x42, 0xe0, 0x1f, 0, 0, 0, 1, 0x65, 0x88, 0x84];

        // 1:1 call (video_noseq = false): PHẢI dùng SRTP chuẩn (unprotect có HMAC-SHA1-80).
        transport.send_video_annexb_at_us(&sample_au, true, Some(1000)).unwrap();
        let mut buf = [0u8; 2048];
        let (n, _) = relay_sock.recv_from(&mut buf).unwrap();
        assert_eq!(buf[0], TYPE_VIDEO);
        let rtp = key.unprotect(&buf[5..n], 0).expect("1:1 video must use standard SRTP");
        assert_eq!(rtp[1] & 0x7f, PT_H264_PARAM);

        // Group call (enable_video_noseq): dùng srtpNoSeq để Zavi SFU giải được.
        transport.enable_video_noseq();
        transport.enable_group_stream_types();
        transport.send_video_annexb_at_us(&sample_au, true, Some(40_000)).unwrap();
        let (n2, _) = relay_sock.recv_from(&mut buf).unwrap();
        assert_eq!(buf[0], 0x0e);
        let rtp2 = key
            .unprotect_noseq(&buf[5..n2], 0)
            .expect("group video must use srtpNoSeq");
        assert_eq!(rtp2[1] & 0x7f, PT_H264_PARAM);
    }

    #[test]
    fn multi_ssrc_concurrent_speakers_decrypt_without_roc_collision() {
        let relay_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        relay_sock
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let relay_addr = relay_sock.local_addr().unwrap();

        let mut client = RelayClient::bind().unwrap();
        client.set_stream_id([0x10, 0x20, 0x30, 0x40]);
        client.set_server(relay_addr);
        let client_addr =
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), client.local_port().unwrap());

        const ALT_KEY: &str = "abcdefghijklmnopqrst0123456789";
        let transport =
            MediaTransport::new(Arc::new(client), relay_addr, TEST_KEY, 2002, 2002).unwrap();
        transport
            .enable_multi_ssrc_remote(TEST_KEY, Some(ALT_KEY))
            .unwrap();

        let k1 = SrtpKey::from_session_blob(TEST_KEY).unwrap();
        let k2 = SrtpKey::from_session_blob(ALT_KEY).unwrap();

        // 1. Gói tự dội SSRC=2002 (của chính mình) phải bị lọc bỏ.
        let echo_rtp = build_rtp_packet(PT_OPUS, false, 10, 320, 2002, 1, &[9, 9]);
        let mut echo_wire = vec![0x04];
        echo_wire.extend_from_slice(&k1.protect(&echo_rtp, 0).unwrap());
        relay_sock.send_to(&echo_wire, client_addr).unwrap();
        assert!(transport.try_recv_packet().unwrap().is_none());

        // 2. Ba thành viên nói xen kẽ ở vùng seq cách xa nhau (> 0x8000) + rollover 65535 -> 0 (ROC=1):
        //    SSRC 1001 seq=52000 (ROC 0), SSRC 3003 seq=500 (ROC 0, mã hoá bằng ALT_KEY),
        //    SSRC 4004 seq=65535 (ROC 0) rồi seq=0 (ROC 1, khung relay 5 byte).
        let send_opus = |ssrc: u32, seq: u16, roc: u32, payload: &[u8], key: &SrtpKey, five_byte: bool| {
            let rtp = build_rtp_packet(PT_OPUS, false, seq, (seq as u32) * 320, ssrc, seq, payload);
            let srtp = key.protect(&rtp, roc).unwrap();
            let mut wire = if five_byte {
                vec![0x04, 0x10, 0x20, 0x30, 0x40]
            } else {
                vec![0x04]
            };
            wire.extend_from_slice(&srtp);
            relay_sock.send_to(&wire, client_addr).unwrap();
        };

        send_opus(1001, 52_000, 0, &[0xaa, 1], &k1, false);
        send_opus(3003, 500, 0, &[0xbb, 2], &k2, false);
        send_opus(4004, 65_535, 0, &[0xcc, 3], &k1, false);
        send_opus(4004, 0, 1, &[0xcc, 4], &k1, true);
        send_opus(1001, 52_001, 0, &[0xaa, 5], &k1, false);

        let r1 = transport.try_recv_packet().unwrap().unwrap();
        let r2 = transport.try_recv_packet().unwrap().unwrap();
        let r3 = transport.try_recv_packet().unwrap().unwrap();
        let (r4, roc4) = transport.try_recv_packet_with_roc().unwrap().unwrap();
        let r5 = transport.try_recv_packet().unwrap().unwrap();

        assert_eq!((r1.ssrc, r1.payload.as_slice()), (1001, &[0xaa, 1][..]));
        assert_eq!((r2.ssrc, r2.payload.as_slice()), (3003, &[0xbb, 2][..]));
        assert_eq!((r3.ssrc, r3.payload.as_slice()), (4004, &[0xcc, 3][..]));
        assert_eq!((r4.ssrc, roc4, r4.payload.as_slice()), (4004, 1, &[0xcc, 4][..]));
        assert_eq!((r5.ssrc, r5.payload.as_slice()), (1001, &[0xaa, 5][..]));
        assert_eq!(transport.take_rx_audio_second(), 5);
    }

    #[test]
    fn accepts_authenticated_audio_with_dynamic_peer_ssrc_and_alt_key() {
        let relay_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        relay_sock
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let relay_addr = relay_sock.local_addr().unwrap();

        let mut client = RelayClient::bind().unwrap();
        client.set_stream_id([0x11, 0x22, 0x33, 0x44]);
        client.set_server(relay_addr);
        let client_addr =
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), client.local_port().unwrap());

        const ALT_KEY: &str = "zyxwvutsrqponmlkjihgfedcba9876";
        let transport =
            MediaTransport::new(Arc::new(client), relay_addr, TEST_KEY, 1001, 1001).unwrap();
        transport.set_remote(TEST_KEY, 2002).unwrap();
        transport.set_remote_alt(ALT_KEY);

        // Gói âm thanh hợp lệ mã hoá bằng ALT_KEY với SSRC động 9009 != 2002 phải được giải mã & học SSRC.
        let k_alt = SrtpKey::from_session_blob(ALT_KEY).unwrap();
        let rtp = build_rtp_packet(PT_OPUS, false, 7, 320, 9009, 1, &[0x48, 0x12, 0x34]);
        let mut wire = vec![0x04];
        wire.extend_from_slice(&k_alt.protect(&rtp, 0).unwrap());
        relay_sock.send_to(&wire, client_addr).unwrap();

        let got = transport.try_recv_packet().unwrap().unwrap();
        assert_eq!(got.ssrc, 9009);
        assert_eq!(got.payload, vec![0x48, 0x12, 0x34]);
        assert!(transport.rx_diag_summary().contains("learned_ssrc=9009"));

        // Sau khi giải mã bằng ALT_KEY, chiều gửi (TX) phải tự đồng bộ sang ALT_KEY để đối phương nghe được.
        transport.send_audio(&[0xbe, 0xef]).unwrap();
        let mut buf = [0u8; 2048];
        let (n, _) = relay_sock.recv_from(&mut buf).unwrap();
        let dec = k_alt
            .unprotect(&buf[RELAY_OUT_HEADER..n], 0)
            .expect("peer must decrypt TX with promoted ALT_KEY");
        assert_eq!(parse_rtp(&dec).unwrap().payload, vec![0xbe, 0xef]);
    }

    #[test]
    fn pt100_probe_records_twcc_and_video_skipped_seq_without_false_loss() {
        let relay_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        relay_sock
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let relay_addr = relay_sock.local_addr().unwrap();

        let mut client = RelayClient::bind().unwrap();
        client.set_stream_id([0xaa, 0xbb, 0xcc, 0xdd]);
        client.set_server(relay_addr);
        let client_addr =
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), client.local_port().unwrap());

        let transport =
            MediaTransport::new(Arc::new(client), relay_addr, TEST_KEY, 1001, 1001).unwrap();
        transport.set_remote(TEST_KEY, 2002).unwrap();
        let k = SrtpKey::from_session_blob(TEST_KEY).unwrap();

        // 1) Gói video H.264 seq=10, tw_seq=500 -> khởi tạo video_rx_stats & peer_video_ssrc.
        let v1 = build_rtp_packet(PT_H264, false, 10, 90_000, 2002, 500, &[0x1c, 0x80, 1, 2]);
        let mut w1 = vec![0x0e];
        w1.extend_from_slice(&k.protect(&v1, 0).unwrap());
        relay_sock.send_to(&w1, client_addr).unwrap();
        assert!(transport.try_recv_packet().unwrap().is_some());
        assert!(transport.rx_video_idle_for().is_some());

        // 2) Gói PT 100 stats/probe dùng chung video_seq=11, tw_seq=501 (mã hoá SRTP):
        //    Phải ghi tw_seq=501 vào TWCC, đưa seq=11 vào skipped_video_seqs, và không làm mất video_rx_stats.
        let p100 = build_rtp_packet(PT_VIDEO_STATS, false, 11, 90_000, 2002, 501, &[0xde, 0xad]);
        let mut w2 = vec![0x0e];
        w2.extend_from_slice(&k.protect(&p100, 0).unwrap());
        relay_sock.send_to(&w2, client_addr).unwrap();
        assert!(transport.try_recv_packet().unwrap().is_none());
        assert!(transport.rx_diag_summary().contains("drop_pt=100(twcc)"));
        assert_eq!(transport.take_video_skipped_seqs(), vec![11]);

        // 3) Gói video H.264 tiếp theo seq=12, tw_seq=502 -> nhận bình thường, không hỏng ROC.
        let v2 = build_rtp_packet(PT_H264, true, 12, 90_000, 2002, 502, &[0x1c, 0x40, 3, 4]);
        let mut w3 = vec![0x0e];
        w3.extend_from_slice(&k.protect(&v2, 0).unwrap());
        relay_sock.send_to(&w3, client_addr).unwrap();
        let got = transport.try_recv_packet().unwrap().unwrap();
        assert_eq!(got.seq, 12);

        // 4) Kiểm tra send_twcc() phải gửi gói TWCC phủ cả 3 tw_seq 500..=502 (không báo mất 501).
        transport.send_twcc();
        let mut buf = [0u8; 2048];
        let (n, _) = relay_sock.recv_from(&mut buf).unwrap();
        assert_eq!(buf[0], TYPE_AUDIO_RTCP);
        let rtcp = &buf[RELAY_OUT_HEADER..n];
        assert_eq!(rtcp[0], 0x8f); // V=2, FMT=15 (TWCC)
        assert_eq!(rtcp[1], 205); // RTPFB
        let base_seq = u16::from_be_bytes([rtcp[12], rtcp[13]]);
        let pkt_count = u16::from_be_bytes([rtcp[14], rtcp[15]]);
        assert_eq!((base_seq, pkt_count), (500, 3));
    }
}
