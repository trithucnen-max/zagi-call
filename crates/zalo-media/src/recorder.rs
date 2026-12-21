//! Pure-Rust 16 kHz mono 16-bit PCM WAV call recorder (mixes near-end mic + far-end speaker).
//!
//! Zero external codec/FFmpeg dependencies, lock-free fast path when idle, and automatic
//! header finalization on stop or call hangup.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

const SAMPLE_RATE: u32 = 16_000;
const CHANNELS: u16 = 1;
const BITS_PER_SAMPLE: u16 = 16;

static RECORDING_ACTIVE: AtomicBool = AtomicBool::new(false);

enum RecMsg {
    Near(Vec<i16>),
    Far(Vec<i16>),
    Stop,
}

struct ActiveRecorder {
    path: PathBuf,
    tx: SyncSender<RecMsg>,
    handle: Option<JoinHandle<()>>,
}

static RECORDER: OnceLock<Mutex<Option<ActiveRecorder>>> = OnceLock::new();

fn state() -> &'static Mutex<Option<ActiveRecorder>> {
    RECORDER.get_or_init(|| Mutex::new(None))
}

/// Dedicated folder where Zagi Call stores call recordings (`~/Documents/ZagiCall Recordings`).
pub fn call_recordings_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("Documents").join("ZagiCall Recordings")
}

/// Sanitizes a Zalo display name for safe cross-platform filenames while preserving Vietnamese diacritics.
pub fn sanitize_zalo_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.trim().chars() {
        if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || ch.is_control() {
            out.push('-');
        } else {
            out.push(ch);
        }
    }
    let cleaned = out.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "CuocGoiZalo".to_string()
    } else {
        cleaned.chars().take(64).collect()
    }
}

/// Local `(year, month, day, hour, minute, second)` for human-readable recording filenames.
fn local_ymdhms() -> (i32, u32, u32, u32, u32, u32) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    #[cfg(unix)]
    unsafe {
        let t = secs as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if !libc::localtime_r(&t, &mut tm).is_null() {
            return (
                tm.tm_year + 1900,
                (tm.tm_mon + 1) as u32,
                tm.tm_mday as u32,
                tm.tm_hour as u32,
                tm.tm_min as u32,
                tm.tm_sec as u32,
            );
        }
    }
    // Fallback (UTC) on non-Unix
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = (rem / 3600) as u32;
    let min = ((rem % 3600) / 60) as u32;
    let sec = (rem % 60) as u32;
    (1970 + (days / 365) as i32, 1, 1, hour, min, sec)
}

/// Builds filename according to rule: `Tên zalo _ Ngày _ giờ _ phút _ giây.wav`.
pub fn build_recording_filename(zalo_name: &str) -> String {
    let safe = sanitize_zalo_name(zalo_name);
    let (y, mo, d, h, mi, s) = local_ymdhms();
    format!("{safe}_{y:04}-{mo:02}-{d:02}_{h:02}_{mi:02}_{s:02}.wav")
}

/// Returns true if a call recording is currently active.
#[inline]
pub fn is_recording() -> bool {
    RECORDING_ACTIVE.load(Ordering::Relaxed)
}

/// Starts recording into `~/Documents/ZagiCall Recordings/<Tên zalo>_<Ngày>_<giờ>_<phút>_<giây>.wav`.
pub fn start_recording(zalo_name: &str) -> Result<PathBuf, String> {
    start_recording_in_dir(&call_recordings_dir(), zalo_name)
}

/// Starts recording in a specified directory (also used by unit tests).
pub fn start_recording_in_dir(dir: &Path, zalo_name: &str) -> Result<PathBuf, String> {
    let _ = stop_recording();
    fs::create_dir_all(dir).map_err(|e| format!("Không tạo được thư mục ghi âm: {e}"))?;
    let path = dir.join(build_recording_filename(zalo_name));
    let file = File::create(&path).map_err(|e| format!("Không tạo được file ghi âm: {e}"))?;

    let (tx, rx) = mpsc::sync_channel::<RecMsg>(256);
    let path_bg = path.clone();

    let handle = thread::Builder::new()
        .name("zagi-call-rec".into())
        .spawn(move || {
            let _ = run_wav_writer(file, rx);
            let _ = path_bg;
        })
        .map_err(|e| format!("Không khởi chạy được luồng ghi âm: {e}"))?;

    let mut guard = state().lock().map_err(|_| "recorder lock poisoned".to_string())?;
    *guard = Some(ActiveRecorder {
        path: path.clone(),
        tx,
        handle: Some(handle),
    });
    RECORDING_ACTIVE.store(true, Ordering::Release);
    Ok(path)
}

/// Stops active recording (if any), finalizes the WAV header, and returns the saved file path.
pub fn stop_recording() -> Option<PathBuf> {
    if !RECORDING_ACTIVE.swap(false, Ordering::AcqRel) {
        return None;
    }
    let rec = state().lock().ok().and_then(|mut g| g.take())?;
    let _ = rec.tx.send(RecMsg::Stop);
    if let Some(h) = rec.handle {
        let _ = h.join();
    }
    Some(rec.path)
}

/// Fast-path tap for near-end (local microphone) 16 kHz mono PCM frame.
#[inline]
pub fn push_near_pcm(pcm: &[i16]) {
    if !RECORDING_ACTIVE.load(Ordering::Relaxed) || pcm.is_empty() {
        return;
    }
    if let Ok(guard) = state().try_lock() {
        if let Some(rec) = guard.as_ref() {
            let _ = rec.tx.try_send(RecMsg::Near(pcm.to_vec()));
        }
    }
}

/// Fast-path tap for far-end (remote peer speaker) 16 kHz mono PCM frame.
#[inline]
pub fn push_far_pcm(pcm: &[i16]) {
    if !RECORDING_ACTIVE.load(Ordering::Relaxed) || pcm.is_empty() {
        return;
    }
    if let Ok(guard) = state().try_lock() {
        if let Some(rec) = guard.as_ref() {
            let _ = rec.tx.try_send(RecMsg::Far(pcm.to_vec()));
        }
    }
}

fn write_wav_header<W: Write>(w: &mut W, data_bytes: u32) -> std::io::Result<()> {
    let byte_rate = SAMPLE_RATE * u32::from(CHANNELS) * u32::from(BITS_PER_SAMPLE / 8);
    let block_align = CHANNELS * (BITS_PER_SAMPLE / 8);
    let chunk_size = 36u32.saturating_add(data_bytes);

    w.write_all(b"RIFF")?;
    w.write_all(&chunk_size.to_le_bytes())?;
    w.write_all(b"WAVE")?;
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?; // PCM
    w.write_all(&CHANNELS.to_le_bytes())?;
    w.write_all(&SAMPLE_RATE.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&BITS_PER_SAMPLE.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_bytes.to_le_bytes())?;
    Ok(())
}

fn frame_rms(pcm: &[i16]) -> f32 {
    if pcm.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = pcm.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum_sq / pcm.len() as f64).sqrt() as f32
}

/// Soft-knee peak limiter preventing harsh digital clipping during loud double-talk.
#[inline]
fn soft_limit_i16(x: f32) -> i16 {
    const KNEE: f32 = 28_000.0;
    const CEIL: f32 = 32_767.0;
    let ax = x.abs();
    let y = if ax <= KNEE {
        x
    } else {
        let excess = (ax - KNEE) / (CEIL - KNEE);
        let compressed = KNEE + (CEIL - KNEE) * (excess / (1.0 + excess));
        compressed.copysign(x)
    };
    y.clamp(-32_768.0, 32_767.0) as i16
}

/// Computes target near-end gain given current `near_rms` and peak `far_tail_rms` over the last 200 ms.
#[inline]
fn echo_gate_target_gain(near_rms: f32, far_tail_rms: f32) -> f32 {
    if far_tail_rms > 300.0 && near_rms < far_tail_rms * 0.55 && near_rms < 1_800.0 {
        0.04 // -28 dB residual echo suppression
    } else {
        1.0
    }
}

fn run_wav_writer(mut file: File, rx: mpsc::Receiver<RecMsg>) -> std::io::Result<()> {
    write_wav_header(&mut file, 0)?;
    let mut writer = BufWriter::with_capacity(32 * 1024, file);
    let mut far_q: VecDeque<i16> = VecDeque::with_capacity(2048);
    // Sliding 200 ms (10 x 20 ms frames) window of far-end RMS to cover speaker->room->mic echo tail.
    let mut far_rms_hist: VecDeque<f32> = VecDeque::from(vec![0.0; 10]);
    let mut near_gain: f32 = 1.0;
    let mut last_far: f32 = 0.0;
    let mut underrun_fade_in: u8 = 0;
    let mut data_bytes: u32 = 0;

    // Smoothly splice overflow instead of hard-chopping mid-waveform (prevents click/crackle).
    const MAX_FAR_LAG_SAMPLES: usize = 1_280; // 80 ms high-water mark
    const TARGET_FAR_LAG_SAMPLES: usize = 480; // 30 ms target after smooth crossfade
    const XFADE_LEN: usize = 32; // 2 ms linear crossfade splice

    while let Ok(msg) = rx.recv() {
        match msg {
            RecMsg::Far(pcm) => {
                let rms = frame_rms(&pcm);
                far_rms_hist.pop_front();
                far_rms_hist.push_back(rms);
                far_q.extend(pcm);
                if far_q.len() > MAX_FAR_LAG_SAMPLES {
                    let drop_n = far_q.len() - TARGET_FAR_LAG_SAMPLES;
                    if drop_n >= XFADE_LEN && far_q.len() > drop_n + XFADE_LEN {
                        // Crossfade current head into new spliced head so waveform stays continuous.
                        let mut head = [0i16; XFADE_LEN];
                        for slot in &mut head {
                            *slot = far_q.pop_front().unwrap_or(0);
                        }
                        let skip = drop_n - XFADE_LEN;
                        far_q.drain(..skip);
                        for (i, &old_s) in head.iter().enumerate() {
                            if let Some(new_s) = far_q.get_mut(i) {
                                let t = (i as f32) / (XFADE_LEN as f32);
                                let blended = (old_s as f32) * (1.0 - t) + (*new_s as f32) * t;
                                *new_s = blended.clamp(-32_768.0, 32_767.0) as i16;
                            }
                        }
                    } else {
                        far_q.drain(..drop_n);
                    }
                }
            }
            RecMsg::Near(near_pcm) => {
                // Master 20 ms clock driven by continuous near-end capture (unmuted or silence).
                let near_rms = frame_rms(&near_pcm);
                let far_tail_rms = far_rms_hist
                    .iter()
                    .copied()
                    .fold(0.0f32, f32::max);
                let target_gain = echo_gate_target_gain(near_rms, far_tail_rms);

                // If far-end has been silent for this tick, decay history smoothly.
                if far_q.is_empty() {
                    far_rms_hist.pop_front();
                    far_rms_hist.push_back(0.0);
                }

                for &n_sample in &near_pcm {
                    // Fast attack (~1 ms) to clamp echo immediately, smooth release (~30 ms) to avoid pumping.
                    let alpha = if target_gain < near_gain { 0.08 } else { 0.002 };
                    near_gain += (target_gain - near_gain) * alpha;
                    let f_sample = if let Some(s) = far_q.pop_front() {
                        let raw_f = s as f32;
                        let out_f = if underrun_fade_in > 0 {
                            let t = (16 - underrun_fade_in) as f32 / 16.0;
                            underrun_fade_in -= 1;
                            last_far * (1.0 - t) + raw_f * t
                        } else {
                            raw_f
                        };
                        last_far = out_f;
                        out_f
                    } else {
                        // Smooth exponential decay on underrun instead of abrupt jump to 0 (no crackle).
                        last_far *= 0.90;
                        underrun_fade_in = 16;
                        last_far
                    };
                    let mixed = (n_sample as f32) * near_gain + f_sample;
                    writer.write_all(&soft_limit_i16(mixed).to_le_bytes())?;
                    data_bytes = data_bytes.saturating_add(2);
                }
            }
            RecMsg::Stop => break,
        }
    }

    // Drain any remaining far-end audio cleanly on stop.
    while let Some(f_sample) = far_q.pop_front() {
        writer.write_all(&f_sample.to_le_bytes())?;
        data_bytes = data_bytes.saturating_add(2);
    }

    writer.flush()?;
    let mut file = writer.into_inner().map_err(|e| e.into_error())?;
    file.seek(SeekFrom::Start(0))?;
    write_wav_header(&mut file, data_bytes)?;
    file.flush()?;
    Ok(())
}

/// Metadata for a saved call recording `.wav` file.
#[derive(Clone, Debug)]
pub struct RecordingEntry {
    pub filename: String,
    pub path: PathBuf,
    pub zalo_name: String,
    pub date_str: String,
    pub time_str: String,
    pub size_bytes: u64,
    pub duration_secs: u64,
    pub modified_ms: i64,
}

impl RecordingEntry {
    pub fn duration_label(&self) -> String {
        let m = self.duration_secs / 60;
        let s = self.duration_secs % 60;
        format!("{m:02}:{s:02}")
    }
}

/// Parses `<Tên zalo>_<YYYY-MM-DD>_<HH>_<MM>_<SS>.wav` into `(zalo_name, date, time)`.
fn parse_recording_filename(filename: &str) -> (String, String, String) {
    let stem = filename.strip_suffix(".wav").unwrap_or(filename);
    let parts: Vec<&str> = stem.rsplitn(5, '_').collect();
    // rsplitn(5, '_') yields [SS, MM, HH, YYYY-MM-DD, zalo_name]
    if parts.len() == 5 && parts[3].len() == 10 && parts[3].contains('-') {
        let zalo_name = parts[4].to_string();
        let date = parts[3].to_string();
        let time = format!("{}:{}:{}", parts[2], parts[1], parts[0]);
        return (zalo_name, date, time);
    }
    (stem.to_string(), String::new(), String::new())
}

/// Lists all saved `.wav` call recordings in `dir`, ordered chronologically (newest first).
pub fn list_recordings_in_dir(dir: &Path) -> Vec<RecordingEntry> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("wav") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let filename = entry.file_name().to_string_lossy().to_string();
        let (zalo_name, date_str, time_str) = parse_recording_filename(&filename);
        let size_bytes = meta.len();
        let pcm_bytes = size_bytes.saturating_sub(44);
        let duration_secs = pcm_bytes / (u64::from(SAMPLE_RATE) * 2);
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        entries.push(RecordingEntry {
            filename,
            path,
            zalo_name,
            date_str,
            time_str,
            size_bytes,
            duration_secs,
            modified_ms,
        });
    }
    entries.sort_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| b.filename.cmp(&a.filename))
    });
    entries
}

/// Lists all recordings in `~/Documents/ZagiCall Recordings`, newest first.
pub fn list_recordings() -> Vec<RecordingEntry> {
    list_recordings_in_dir(&call_recordings_dir())
}

/// Lists recordings belonging to a specific Zalo contact/group name, newest first.
pub fn list_recordings_for_name(zalo_name: &str) -> Vec<RecordingEntry> {
    let target = sanitize_zalo_name(zalo_name).to_lowercase();
    if target.is_empty() {
        return Vec::new();
    }
    list_recordings()
        .into_iter()
        .filter(|e| {
            let n = e.zalo_name.to_lowercase();
            n == target || n.contains(&target) || target.contains(&n)
        })
        .collect()
}

/// Deletes a recording file safely (only inside `call_recordings_dir()`).
pub fn delete_recording(path: &Path) -> Result<(), String> {
    let root = call_recordings_dir();
    if path.parent() != Some(root.as_path()) {
        return Err("Chỉ cho phép xoá tệp trong thư mục ZagiCall Recordings".into());
    }
    if playing_recording_path().as_deref() == Some(path) {
        stop_recording_playback();
    }
    fs::remove_file(path).map_err(|e| format!("Không xoá được file ghi âm: {e}"))
}

// --- Native in-app WAV playback (macOS `afplay` / Linux `aplay` / Windows PowerShell) ---

struct PlaybackHandle {
    path: PathBuf,
    child: Child,
}

static PLAYBACK: OnceLock<Mutex<Option<PlaybackHandle>>> = OnceLock::new();

fn playback_state() -> &'static Mutex<Option<PlaybackHandle>> {
    PLAYBACK.get_or_init(|| Mutex::new(None))
}

/// Returns the path of the currently playing recording (cleans up finished process automatically).
pub fn playing_recording_path() -> Option<PathBuf> {
    let mut guard = playback_state().lock().ok()?;
    if let Some(h) = guard.as_mut() {
        if let Ok(Some(_)) = h.child.try_wait() {
            *guard = None;
            return None;
        }
        return Some(h.path.clone());
    }
    None
}

/// Stops any active recording playback.
pub fn stop_recording_playback() {
    if let Ok(mut guard) = playback_state().lock() {
        if let Some(mut h) = guard.take() {
            let _ = h.child.kill();
            let _ = h.child.wait();
        }
    }
}

/// Plays a saved `.wav` recording directly without leaving Zagi Call.
pub fn play_recording(path: &Path) -> Result<(), String> {
    stop_recording_playback();
    if !path.is_file() {
        return Err("Không tìm thấy file ghi âm".into());
    }
    #[cfg(target_os = "macos")]
    let child = Command::new("afplay")
        .arg(path)
        .spawn()
        .map_err(|e| format!("Không phát được file ghi âm: {e}"))?;
    #[cfg(target_os = "linux")]
    let child = Command::new("aplay")
        .arg("-q")
        .arg(path)
        .spawn()
        .map_err(|e| format!("Không phát được file ghi âm: {e}"))?;
    #[cfg(target_os = "windows")]
    let child = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "(New-Object Media.SoundPlayer '{}').PlaySync()",
                path.display().to_string().replace('\'', "''")
            ),
        ])
        .spawn()
        .map_err(|e| format!("Không phát được file ghi âm: {e}"))?;

    if let Ok(mut guard) = playback_state().lock() {
        *guard = Some(PlaybackHandle {
            path: path.to_path_buf(),
            child,
        });
    }
    Ok(())
}

/// Opens the recording file in Finder / Explorer (or opens the recordings folder).
pub fn reveal_in_folder(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        if path.is_file() {
            let _ = Command::new("open").args(["-R"]).arg(path).spawn();
        } else {
            let _ = fs::create_dir_all(path);
            let _ = Command::new("open").arg(path).spawn();
        }
    }
    #[cfg(target_os = "windows")]
    {
        if path.is_file() {
            let _ = Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .spawn();
        } else {
            let _ = fs::create_dir_all(path);
            let _ = Command::new("explorer").arg(path).spawn();
        }
    }
    #[cfg(target_os = "linux")]
    {
        let target = if path.is_file() {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        let _ = fs::create_dir_all(target);
        let _ = Command::new("xdg-open").arg(target).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_follows_zalo_date_time_rule_and_sanitizes() {
        let f = build_recording_filename("Vợ Hiền / Nhóm: A*B");
        assert!(f.starts_with("Vợ Hiền - Nhóm- A-B_"));
        assert!(f.ends_with(".wav"));
        assert!(!f.contains('/'));
        assert!(!f.contains(':'));
        assert!(!f.contains('*'));
    }

    #[test]
    fn records_mixed_near_and_far_pcm_to_valid_wav() {
        let dir = std::env::temp_dir().join(format!("zagi-rec-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = start_recording_in_dir(&dir, "Hien Le").expect("start");
        assert!(is_recording());
        // Push far first, then strong near (double-talk: near_rms 2500 >= 1800) so both mix at full gain
        push_far_pcm(&[2000i16; 320]);
        push_near_pcm(&[2500i16; 320]);
        let saved = stop_recording().expect("stop");
        assert!(!is_recording());
        assert_eq!(saved, path);

        let bytes = fs::read(&saved).expect("read wav");
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(bytes.len(), 44 + 320 * 2);
        // First mixed sample should be 2500 + 2000 = 4500
        let first_sample = i16::from_le_bytes([bytes[44], bytes[45]]);
        assert_eq!(first_sample, 4500);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn suppresses_residual_far_end_echo_while_preserving_double_talk() {
        // Residual acoustic bleed (near 600 vs far 4000) -> attenuated to 0.04 (-28 dB)
        assert!((echo_gate_target_gain(600.0, 4000.0) - 0.04).abs() < 1e-4);
        // True double-talk (near 3500 vs far 4000) -> preserved at 1.0
        assert!((echo_gate_target_gain(3500.0, 4000.0) - 1.0).abs() < 1e-4);
        // Far-end silent -> near preserved at 1.0
        assert!((echo_gate_target_gain(500.0, 50.0) - 1.0).abs() < 1e-4);
    }
}
