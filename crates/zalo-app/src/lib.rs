//! `zalo-app` — tầng nghiệp vụ trung tâm tách biệt hoàn toàn khỏi giao diện đồ hoạ.
//!
//! Quản lý phiên đăng nhập, kho SQLCipher cục bộ, WebSocket realtime, đồng bộ lịch sử và cuộc gọi.

pub mod ai;
pub mod mcp;
pub mod call;
pub mod call_debug;
pub mod call_engine;
pub mod call_video;
pub mod chat;
pub mod core;
pub mod db;
pub mod group_call;
pub mod group_engine;
pub mod group_media;
pub mod live;
pub mod media;
pub mod rich;
pub mod rtf;
pub mod screen_portal;
pub mod session;
pub mod stickers;
pub mod sync;
pub mod vault;
pub mod video_decode;

pub use core::{default_data_dir, data_dir_from, AppCore, EventTx};
pub use zalo_media::recorder::{
    call_recordings_dir, delete_recording as delete_call_recording,
    is_recording as is_call_recording, list_recordings as list_call_recordings,
    list_recordings_for_name as list_call_recordings_for_name,
    play_recording as play_call_recording, playing_recording_path as playing_call_recording_path,
    reveal_in_folder as reveal_call_recording, start_recording as start_call_recording,
    stop_recording as stop_call_recording, stop_recording_playback as stop_call_recording_playback,
    RecordingEntry,
};
pub use zalo_media::video::resolve_media_tool;

/// Cập nhật mức lọc ồn cuộc gọi (`"off" | "light" | "balanced" | "strong"`) theo thời gian thực.
pub fn set_call_noise_filter(level: &str) {
    let parsed = zalo_media::audio::NoiseFilterLevel::from_str(level);
    zalo_media::audio::set_noise_filter_level(parsed);
}

/// Đọc mức lọc ồn cuộc gọi hiện tại (`"off" | "light" | "balanced" | "strong"`).
pub fn call_noise_filter() -> &'static str {
    zalo_media::audio::noise_filter_level().as_str()
}

/// Thông báo chung cho các module chưa port ở G0.
pub const NOT_SUPPORTED_G0: &str = "chưa hỗ trợ G0";

#[allow(dead_code)]
pub(crate) fn not_supported() -> String {
    NOT_SUPPORTED_G0.to_string()
}
