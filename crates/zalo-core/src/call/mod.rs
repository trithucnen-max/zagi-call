//! Điều phối tín hiệu cuộc gọi (Call Signalling) và truyền tải media ZRTC.

pub mod events;
pub mod relay;
pub mod rtp;
pub mod session;
pub mod signalling;
pub mod srtp;
pub mod transport;
pub mod zrtc;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CallState {
    Idle,
    Ringing,
    Connecting,
    Connected,
    Ended,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallSignal {
    pub call_id: String,
    pub peer_uid: String,
    pub state: CallState,
    /// SDP offer/answer (plaintext sau Frida hook) — UNKNOWN
    pub sdp: Option<String>,
    /// ICE candidates — UNKNOWN
    pub ice: Vec<String>,
}
