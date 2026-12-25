//! Media codecs/devices cho Zalo Lite.
//!
//! - Audio: Opus 16 kHz mono, 20 ms frame (320 sample) — đúng tham số Zalo.
//! - Video: thêm ở module `video` (H264).

mod aec;
pub mod audio;
pub mod denoise;
pub mod recorder;
mod resample;
pub mod video;
