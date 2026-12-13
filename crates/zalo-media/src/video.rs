//! Video: camera → H264 Annex-B (ffmpeg) và H264 → JPEG frames (ffmpeg).
//!
//! - Capture dùng `ffmpeg -f v4l2 ... -f h264 -`; mỗi NAL gửi kèm start code
//!   (Zalo dùng Annex-B trong RTP payload).
//! - Decode dùng `ffmpeg -f h264 -i - -f mjpeg -`; frame JPEG đẩy lên UI.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum VideoError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Msg(String),
}

/// Tách H264 Annex-B thành NAL (giữ nguyên start code 3/4 byte).
#[derive(Default)]
pub struct AnnexBParser {
    buf: Vec<u8>,
}

fn start_positions(buf: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < buf.len() {
        if buf[i] == 0 && buf[i + 1] == 0 && buf[i + 2] == 1 {
            let start = if i > 0 && buf[i - 1] == 0 { i - 1 } else { i };
            out.push(start);
            i = start + 3;
        } else {
            i += 1;
        }
    }
    out
}

impl AnnexBParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Thêm dữ liệu, trả các NAL đã hoàn chỉnh (mỗi NAL gồm start code + payload).
    pub fn push(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(data);
        let starts = start_positions(&self.buf);
        let mut out = Vec::new();
        if starts.len() < 2 {
            // giới hạn buffer nếu ffmpeg không gửi start code (tránh OOM)
            if self.buf.len() > 8 * 1024 * 1024 {
                self.buf.clear();
            }
            return out;
        }
        let last = *starts.last().unwrap();
        let mut prev = starts[0];
        for &s in &starts[1..] {
            out.push(self.buf[prev..s].to_vec());
            prev = s;
        }
        self.buf.drain(..last);
        out
    }

    /// Flush NAL cuối khi stream kết thúc.
    pub fn flush(&mut self) -> Vec<Vec<u8>> {
        if self.buf.is_empty() {
            return Vec::new();
        }
        let out = vec![std::mem::take(&mut self.buf)];
        out
    }
}

/// Tìm đường dẫn thực thi `ffmpeg` / `ffprobe` (ưu tiên binary nằm cạnh `current_exe()`
/// cho bản Windows/macOS đóng gói kèm, sau đó mới fallback về `PATH` hệ thống).
pub fn resolve_media_tool(name: &str) -> std::path::PathBuf {
    #[cfg(target_os = "windows")]
    let file_name = if name.to_ascii_lowercase().ends_with(".exe") {
        name.to_string()
    } else {
        format!("{name}.exe")
    };
    #[cfg(not(target_os = "windows"))]
    let file_name = name.to_string();

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(&file_name);
            if sibling.is_file() {
                return sibling;
            }
            let in_bin = dir.join("bin").join(&file_name);
            if in_bin.is_file() {
                return in_bin;
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let cand = dir.join(&file_name);
                if cand.is_file() {
                    return cand;
                }
            }
        }
        // Fallback các vị trí cài đặt phổ biến trên Windows (WinGet / Chocolatey / Scoop / C:\ffmpeg)
        // phòng trường hợp tiến trình GUI khởi chạy từ shortcut chưa cập nhật PATH mới.
        let mut extra_dirs: Vec<std::path::PathBuf> = vec![
            std::path::PathBuf::from(r"C:\ProgramData\chocolatey\bin"),
            std::path::PathBuf::from(r"C:\ffmpeg\bin"),
        ];
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let local_p = std::path::PathBuf::from(local);
            extra_dirs.push(local_p.join(r"Microsoft\WinGet\Links"));
            let pkgs = local_p.join(r"Microsoft\WinGet\Packages");
            if let Ok(rd) = std::fs::read_dir(&pkgs) {
                for ent in rd.flatten() {
                    let p = ent.path();
                    if p.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.to_ascii_lowercase().contains("ffmpeg"))
                    {
                        if let Ok(sub) = std::fs::read_dir(&p) {
                            for s in sub.flatten() {
                                extra_dirs.push(s.path().join("bin"));
                            }
                        }
                        extra_dirs.push(p.join("bin"));
                    }
                }
            }
        }
        for dir in extra_dirs {
            let cand = dir.join(&file_name);
            if cand.is_file() {
                return cand;
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"] {
            let cand = std::path::Path::new(dir).join(name);
            if cand.is_file() {
                return cand;
            }
        }
    }
    std::path::PathBuf::from(name)
}

/// Đường dẫn `ffmpeg` ưu tiên cạnh binary hiện tại rồi fallback `PATH`.
pub fn ffmpeg_executable() -> std::path::PathBuf {
    resolve_media_tool("ffmpeg")
}

/// Ẩn cửa sổ CMD khi chạy tiến trình con `ffmpeg` trên Windows GUI (`windows_subsystem = "windows"`).
fn apply_no_window(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = cmd;
}

/// Sinh cặp tham số đầu vào camera + bộ lọc scale của `ffmpeg` tương thích từng OS:
/// - `linux`: `-f v4l2 -video_size WxH -i <dev>` (giữ nguyên hành vi V4L2 đã tinh chỉnh).
/// - `windows`: `-f dshow -rtbufsize 64M -i video=<name>` + scale/pad về `WxH` `yuv420p`
///   (không ép `-video_size` trên `dshow` vì webcam UVC Windows 720p/1080p-only sẽ từ chối `640x480`).
/// - `macos`: `-f avfoundation -framerate 30 -i <idx>:none` + scale/pad về `WxH` `yuv420p`.
pub fn camera_input_and_filter_args(
    os: &str,
    device: &str,
    width: u32,
    height: u32,
    realtime_pts: bool,
) -> (Vec<String>, Option<String>) {
    let scale_pad = format!(
        "scale={width}:{height}:force_original_aspect_ratio=decrease,\
pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,format=yuv420p{}",
        if realtime_pts {
            ",setpts=PTS-STARTPTS"
        } else {
            ""
        }
    );
    match os {
        "windows" => {
            let clean = device.trim();
            let dshow_in = if clean.starts_with("video=") {
                clean.to_string()
            } else if clean.is_empty() || clean.starts_with("/dev/") {
                "video=Integrated Camera".to_string()
            } else {
                format!("video={clean}")
            };
            (
                vec![
                    "-f".into(),
                    "dshow".into(),
                    "-rtbufsize".into(),
                    "64M".into(),
                    "-i".into(),
                    dshow_in,
                ],
                Some(scale_pad),
            )
        }
        "macos" => {
            let clean = device.trim();
            let av_in = if clean.is_empty() || clean.starts_with("/dev/") {
                "0:none".to_string()
            } else if clean.contains(':') {
                clean.to_string()
            } else {
                format!("{clean}:none")
            };
            (
                vec![
                    "-f".into(),
                    "avfoundation".into(),
                    "-framerate".into(),
                    "30".into(),
                    "-pixel_format".into(),
                    "uyvy422".into(),
                    "-i".into(),
                    av_in,
                ],
                Some(scale_pad),
            )
        }
        _ => (
            vec![
                "-f".into(),
                "v4l2".into(),
                "-video_size".into(),
                format!("{width}x{height}"),
                "-i".into(),
                device.to_string(),
            ],
            if realtime_pts {
                Some("setpts=PTS-STARTPTS".into())
            } else {
                None
            },
        ),
    }
}

pub struct VideoCapture {
    /// NAL H264 (có start code).
    pub nals: Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl VideoCapture {
    pub fn start(device: &str, width: u32, height: u32, fps: u32) -> Result<Self, VideoError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel::<Vec<u8>>(60);
        let child = Arc::new(Mutex::new(None));
        let stop2 = stop.clone();
        let child2 = child.clone();
        let device = device.to_string();
        thread::spawn(move || {
            let gop = (fps * 2).max(15).to_string();
            let fps_s = fps.max(10).to_string();
            let (in_args, vf_opt) = camera_input_and_filter_args(
                std::env::consts::OS,
                &device,
                width,
                height,
                false,
            );
            // Đặt `-r <fps>` ở phía encoder (không ép `-framerate` phía v4l2 để tránh webcam 30fps
            // từ chối 15fps). Bỏ `slice-max-size=1100` (từng chẻ 1 frame thành 8-12 slice gây rách hình
            // khi gửi sang điện thoại) và bật `aud=1:repeat-headers=1` để gom trọn vẹn từng Access Unit;
            // `packetize_zrtc_annexb` sẽ tự phân mảnh chuẩn ZRTC 1140B.
            let mut cmd = Command::new(ffmpeg_executable());
            apply_no_window(&mut cmd);
            cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
            cmd.args(&in_args);
            if let Some(vf) = vf_opt.as_deref() {
                cmd.args(["-vf", vf]);
            }
            cmd.args([
                "-c:v", "libx264",
                "-preset", "ultrafast",
                "-tune", "zerolatency",
                "-profile:v", "baseline",
                "-level", "3.1",
                "-pix_fmt", "yuv420p",
                "-r", &fps_s,
                "-g", &gop,
                "-keyint_min", &fps_s,
                "-x264-params", "aud=1:repeat-headers=1:annexb=1:bframes=0:scenecut=0",
                "-b:v", "700k",
                "-maxrate", "950k",
                "-bufsize", "1200k",
                "-f", "h264", "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
            let c = cmd.spawn();
            let mut c = match c {
                Ok(c) => c,
                Err(_) => return,
            };
            let mut stdout = match c.stdout.take() {
                Some(s) => s,
                None => return,
            };
            *child2.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
            let mut parser = AnnexBParser::new();
            let mut buf = [0u8; 8192];
            loop {
                if stop2.load(Ordering::Relaxed) {
                    break;
                }
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        for nal in parser.push(&buf[..n]) {
                            if tx.send(nal).is_err() {
                                return;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            for nal in parser.flush() {
                let _ = tx.send(nal);
            }
        });
        Ok(Self { nals: rx, stop, child })
    }

    /// Capture H.264 độ trễ thấp riêng cho **cuộc gọi nhóm** (không chạm `VideoCapture::start`
    /// của gọi 1-1): dùng V4L2 raw chuẩn `yuv420p` (tránh `-input_format mjpeg` tạo `yuvj420p` /
    /// `color_range=pc` khiến decoder phần cứng trên điện thoại render đen), truyền khung theo nhịp
    /// thực của webcam (`-use_wallclock_as_timestamps 1` + `-fps_mode passthrough`) để không nhân đôi
    /// khung theo cụm khi camera chạy 10–15 fps, và ép keyframe đều theo **thời gian thực 1.5s**
    /// (`-force_key_frames expr:gte(t,n_forced*1.5)`) giúp điện thoại hồi phục nhanh sau mất gói.
    pub fn start_realtime(device: &str, width: u32, height: u32, fps: u32) -> Result<Self, VideoError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel::<Vec<u8>>(16);
        let child = Arc::new(Mutex::new(None));
        let stop2 = stop.clone();
        let child2 = child.clone();
        let device = device.to_string();
        thread::spawn(move || {
            let fps_clamped = fps.clamp(12, 24);
            // Kết hợp giới hạn GOP theo số khung (`1.5 * fps_clamped`, tối đa 30) với
            // `-force_key_frames expr:gte(t,n_forced*1.5)` để luôn có IDR mỗi 1.5s thật
            // dù webcam đang giao 10 fps hay 24 fps.
            let gop = ((fps_clamped * 3) / 2).clamp(18, 30).to_string();
            let keyint_min = (fps_clamped / 2).clamp(8, 15).to_string();
            let (in_args, vf_opt) = camera_input_and_filter_args(
                std::env::consts::OS,
                &device,
                width,
                height,
                true,
            );
            let fps_s = fps_clamped.to_string();
            let mut cmd = Command::new(ffmpeg_executable());
            apply_no_window(&mut cmd);
            cmd.args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-fflags",
                "nobuffer",
                "-flags",
                "low_delay",
            ]);
            // `-use_wallclock_as_timestamps 1` + `-fps_mode passthrough` chỉ dùng cho Linux V4L2.
            // Trên macOS AVFoundation (timebase 1/1000000), passthrough khiến libx264 tính nhầm
            // framerate = 1.000.000 fps (`MB rate > level limit`), ép QP=51 làm toàn bộ khung hình
            // biến thành khối xám đặc 952 byte!
            #[cfg(target_os = "linux")]
            cmd.args(["-use_wallclock_as_timestamps", "1"]);
            cmd.args(&in_args);
            if let Some(vf) = vf_opt.as_deref() {
                cmd.args(["-vf", vf]);
            }
            cmd.args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-profile:v",
                "baseline",
                "-level",
                "3.1",
                "-pix_fmt",
                "yuv420p",
            ]);
            #[cfg(target_os = "linux")]
            cmd.args(["-fps_mode", "passthrough"]);
            #[cfg(not(target_os = "linux"))]
            cmd.args(["-r", &fps_s]);
            cmd.args([
                "-g",
                &gop,
                "-keyint_min",
                &keyint_min,
                "-force_key_frames",
                "expr:gte(t,n_forced*1.5)",
                "-x264-params",
                "aud=1:repeat-headers=1:annexb=1:bframes=0:scenecut=0:rc-lookahead=0:sync-lookahead=0:slices=1:threads=1:vbv-maxrate=750:vbv-bufsize=400",
                "-b:v",
                "600k",
                "-maxrate",
                "750k",
                "-bufsize",
                "400k",
                "-flush_packets",
                "1",
                "-f",
                "h264",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
            let c = cmd.spawn();
            let mut c = match c {
                Ok(c) => c,
                Err(_) => return,
            };
            let Some(mut stdout) = c.stdout.take() else {
                let _ = c.kill();
                let _ = c.wait();
                return;
            };
            *child2.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
            let mut parser = AnnexBParser::new();
            let mut buf = [0u8; 4096];
            loop {
                if stop2.load(Ordering::Relaxed) {
                    break;
                }
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        for nal in parser.push(&buf[..n]) {
                            if tx.send(nal).is_err() {
                                return;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            for nal in parser.flush() {
                let _ = tx.send(nal);
            }
        });
        Ok(Self { nals: rx, stop, child })
    }

    /// Capture màn hình / cửa sổ Linux qua PipeWire fd + node_id do xdg-desktop-portal
    /// ScreenCast cấp, dùng `gst-launch-1.0 pipewiresrc` → H.264 Annex-B baseline độ trễ thấp.
    #[cfg(target_os = "linux")]
    pub fn start_screen_pipewire(
        fd: std::os::unix::io::OwnedFd,
        node_id: u32,
        max_w: u32,
        fps: u32,
    ) -> Result<Self, VideoError> {
        use std::os::unix::io::AsRawFd;
        use std::os::unix::process::CommandExt;

        let has_plugin = |name: &str| -> bool {
            Command::new("gst-inspect-1.0")
                .arg(name)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };
        if !has_plugin("pipewiresrc") {
            return Err(VideoError::Msg(
                "thiếu plugin GStreamer pipewiresrc (gstreamer1-plugin-pipewire)".into(),
            ));
        }
        let fps = fps.clamp(8, 30);
        let target_w = max_w.clamp(640, 1280) & !15;
        let target_h = ((target_w * 9) / 16) & !15;
        let gop = ((fps * 3) / 2).clamp(15, 30);
        // Thông số tương thích 100% decoder phần cứng Zalo mobile/PC:
        // single-slice (`slices=1`), constrained-baseline, bitrate kẹp VBV 700–900 kbps,
        // keyframe đều mỗi ~1.5s và chèn SPS/PPS trước mọi IDR (`config-interval=-1`).
        let enc_args: Vec<String> = if has_plugin("x264enc") {
            vec![
                "x264enc".into(),
                "tune=zerolatency".into(),
                "speed-preset=ultrafast".into(),
                "bitrate=750".into(),
                "vbv-buf-capacity=400".into(),
                "sliced-threads=false".into(),
                "byte-stream=true".into(),
                format!("key-int-max={gop}"),
                "bframes=0".into(),
                "option-string=repeat-headers=1:aud=1:slices=1:scenecut=0".into(),
            ]
        } else if has_plugin("openh264enc") {
            vec![
                "openh264enc".into(),
                "rate-control=bitrate".into(),
                "bitrate=700000".into(),
                "max-bitrate=900000".into(),
                "complexity=low".into(),
                "multi-thread=1".into(),
                "slice-mode=n-slices".into(),
                "num-slices=1".into(),
                "enable-frame-skip=true".into(),
                format!("gop-size={gop}"),
            ]
        } else {
            return Err(VideoError::Msg(
                "thiếu bộ mã hoá H.264 cho GStreamer (x264enc hoặc openh264enc)".into(),
            ));
        };

        let raw_fd = fd.as_raw_fd();
        let mut cmd = Command::new("gst-launch-1.0");
        cmd.args([
            "-q",
            "pipewiresrc",
            &format!("fd={raw_fd}"),
            &format!("path={node_id}"),
            "do-timestamp=true",
            "keepalive-time=1000",
            "!",
            "videorate",
            "!",
            &format!("video/x-raw,framerate={fps}/1"),
            "!",
            "videoscale",
            "add-borders=true",
            "!",
            &format!("video/x-raw,width={target_w},height={target_h}"),
            "!",
            "videoconvert",
            "!",
            "video/x-raw,format=I420",
            "!",
        ]);
        cmd.args(&enc_args);
        cmd.args([
            "!",
            "h264parse",
            "config-interval=-1",
            "!",
            "video/x-h264,stream-format=byte-stream,alignment=au,profile=constrained-baseline",
            "!",
            "fdsink",
            "fd=1",
        ]);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        // Bỏ FD_CLOEXEC chỉ cho đúng `raw_fd` ngay trước exec để gst-launch-1.0 kế thừa PipeWire fd.
        unsafe {
            cmd.pre_exec(move || {
                let flags = libc::fcntl(raw_fd, libc::F_GETFD);
                if flags >= 0 {
                    libc::fcntl(raw_fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC);
                }
                Ok(())
            });
        }

        let mut c = cmd
            .spawn()
            .map_err(|e| VideoError::Msg(format!("không chạy được gst-launch-1.0: {e}")))?;
        drop(fd);

        let mut stdout = c
            .stdout
            .take()
            .ok_or_else(|| VideoError::Msg("gst-launch-1.0 thiếu stdout".into()))?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel::<Vec<u8>>(16);
        let child = Arc::new(Mutex::new(Some(c)));
        let stop2 = stop.clone();
        thread::spawn(move || {
            let mut parser = AnnexBParser::new();
            let mut buf = [0u8; 8192];
            loop {
                if stop2.load(Ordering::Relaxed) {
                    break;
                }
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        for nal in parser.push(&buf[..n]) {
                            if tx.send(nal).is_err() {
                                return;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            for nal in parser.flush() {
                let _ = tx.send(nal);
            }
        });
        Ok(Self { nals: rx, stop, child })
    }

    /// Fallback capture màn hình X11 (`ffmpeg -f x11grab`) cho môi trường không có portal ScreenCast.
    #[cfg(target_os = "linux")]
    pub fn start_screen_x11(max_w: u32, fps: u32) -> Result<Self, VideoError> {
        let display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0.0".into());
        let fps = fps.clamp(8, 30);
        let max_w = max_w.clamp(640, 1920);
        let gop = (fps * 3).max(30);
        let scale_filter = format!("scale='min({max_w},iw)':-2,format=yuv420p");
        let mut c = Command::new(ffmpeg_executable())
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "x11grab",
                "-framerate",
                &fps.to_string(),
                "-i",
                &display,
                "-vf",
                &scale_filter,
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-profile:v",
                "baseline",
                "-g",
                &gop.to_string(),
                "-b:v",
                "1500k",
                "-f",
                "h264",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| VideoError::Msg(format!("không chạy được ffmpeg x11grab: {e}")))?;

        let mut stdout = c
            .stdout
            .take()
            .ok_or_else(|| VideoError::Msg("ffmpeg x11grab thiếu stdout".into()))?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel::<Vec<u8>>(16);
        let child = Arc::new(Mutex::new(Some(c)));
        let stop2 = stop.clone();
        thread::spawn(move || {
            let mut parser = AnnexBParser::new();
            let mut buf = [0u8; 8192];
            loop {
                if stop2.load(Ordering::Relaxed) {
                    break;
                }
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        for nal in parser.push(&buf[..n]) {
                            if tx.send(nal).is_err() {
                                return;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            for nal in parser.flush() {
                let _ = tx.send(nal);
            }
        });
        Ok(Self { nals: rx, stop, child })
    }

    /// Capture màn hình trên Windows (`ffmpeg -f gdigrab -i desktop`) → H.264 Annex-B baseline single-slice.
    #[cfg(target_os = "windows")]
    pub fn start_screen_windows(max_w: u32, fps: u32) -> Result<Self, VideoError> {
        let fps = fps.clamp(8, 30);
        let max_w = max_w.clamp(640, 1920) & !1;
        let gop = ((fps * 3) / 2).clamp(15, 30).to_string();
        let scale_filter = format!("scale='min({max_w},iw)':-2,format=yuv420p");
        let mut cmd = Command::new(ffmpeg_executable());
        apply_no_window(&mut cmd);
        let c = cmd
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "gdigrab",
                "-framerate",
                &fps.to_string(),
                "-draw_mouse",
                "1",
                "-i",
                "desktop",
                "-vf",
                &scale_filter,
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-profile:v",
                "baseline",
                "-g",
                &gop,
                "-x264-params",
                "aud=1:repeat-headers=1:annexb=1:bframes=0:scenecut=0:slices=1",
                "-b:v",
                "1100k",
                "-maxrate",
                "1400k",
                "-bufsize",
                "800k",
                "-f",
                "h264",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                VideoError::Msg(format!(
                    "không chạy được ffmpeg gdigrab (hãy cài ffmpeg vào PATH): {e}"
                ))
            })?;

        Self::from_spawned_h264_child(c, "ffmpeg gdigrab")
    }

    /// Capture màn hình trên macOS (`ffmpeg -f avfoundation`) → H.264 Annex-B baseline single-slice.
    #[cfg(target_os = "macos")]
    pub fn start_screen_macos(max_w: u32, fps: u32) -> Result<Self, VideoError> {
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGPreflightScreenCaptureAccess() -> bool;
            fn CGRequestScreenCaptureAccess() -> bool;
        }
        // Chủ động kích hoạt hộp thoại xin quyền Ghi màn hình (Screen Recording) của macOS
        // từ tiến trình ZagiCall.app; nếu không gọi, tiến trình con `ffmpeg` sẽ không tự bật
        // hộp thoại cấp quyền mà chỉ ghi ra màn hình nền trống.
        if !unsafe { CGPreflightScreenCaptureAccess() } {
            let granted = unsafe { CGRequestScreenCaptureAccess() };
            if !granted {
                return Err(VideoError::Msg(
                    "Chưa có quyền Ghi màn hình. Hãy bật Zagi Call trong Cài đặt Hệ thống → Quyền riêng tư & Bảo mật → Ghi màn hình & âm thanh hệ thống, sau đó khởi động lại ứng dụng.".into(),
                ));
            }
        }
        let fps = fps.clamp(8, 30);
        let fps_s = fps.to_string();
        let max_w = max_w.clamp(640, 1920) & !1;
        let gop = ((fps * 3) / 2).clamp(15, 30).to_string();
        let keyint_min = (fps / 2).clamp(6, 15).to_string();
        let screen_input = detect_macos_avfoundation_screen_input();
        let scale_filter = format!("scale='min({max_w},iw)':-2,format=yuv420p,setpts=PTS-STARTPTS");
        // Bắt buộc truyền `-r <fps>` cho encoder trên macOS: `avfoundation` có timebase 1/1000000,
        // nếu thiếu `-r` thì `libx264` hiểu nhầm 1.000.000 fps (`MB rate > level limit`) và ép QP=51
        // khiến toàn bộ màn hình biến thành khối xám đặc ~3.4KB.
        let c = Command::new(ffmpeg_executable())
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-fflags",
                "nobuffer",
                "-flags",
                "low_delay",
                "-f",
                "avfoundation",
                "-framerate",
                &fps_s,
                "-pixel_format",
                "uyvy422",
                "-capture_cursor",
                "1",
                "-i",
                &screen_input,
                "-vf",
                &scale_filter,
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-profile:v",
                "baseline",
                "-level",
                "3.1",
                "-pix_fmt",
                "yuv420p",
                "-r",
                &fps_s,
                "-g",
                &gop,
                "-keyint_min",
                &keyint_min,
                "-force_key_frames",
                "expr:gte(t,n_forced*1.5)",
                "-x264-params",
                "aud=1:repeat-headers=1:annexb=1:bframes=0:scenecut=0:rc-lookahead=0:sync-lookahead=0:slices=1:threads=1",
                "-b:v",
                "1100k",
                "-maxrate",
                "1400k",
                "-bufsize",
                "800k",
                "-flush_packets",
                "1",
                "-f",
                "h264",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| VideoError::Msg(format!("không chạy được ffmpeg avfoundation: {e}")))?;

        Self::from_spawned_h264_child(c, "ffmpeg avfoundation")
    }

    #[allow(dead_code)]
    fn from_spawned_h264_child(mut c: Child, label: &str) -> Result<Self, VideoError> {
        let mut stdout = c
            .stdout
            .take()
            .ok_or_else(|| VideoError::Msg(format!("{label} thiếu stdout")))?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel::<Vec<u8>>(16);
        let child = Arc::new(Mutex::new(Some(c)));
        let stop2 = stop.clone();
        thread::spawn(move || {
            let mut parser = AnnexBParser::new();
            let mut buf = [0u8; 8192];
            loop {
                if stop2.load(Ordering::Relaxed) {
                    break;
                }
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        for nal in parser.push(&buf[..n]) {
                            if tx.send(nal).is_err() {
                                return;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            for nal in parser.flush() {
                let _ = tx.send(nal);
            }
        });
        Ok(Self { nals: rx, stop, child })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(mut c) = self.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for VideoCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

pub struct VideoDecoder {
    /// Gửi H264 (Annex-B) vào decoder; `None` sau `finish()`.
    pub incoming: Option<SyncSender<Vec<u8>>>,
    /// JPEG frame ra UI.
    pub frames: Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl VideoDecoder {
    pub fn start() -> Result<Self, VideoError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (in_tx, in_rx) = sync_channel::<Vec<u8>>(60);
        let (out_tx, out_rx) = sync_channel::<Vec<u8>>(10);
        let child = Arc::new(Mutex::new(None));

        // writer
        {
            let stop = stop.clone();
            let child = child.clone();
            thread::spawn(move || {
                let mut cmd = Command::new(ffmpeg_executable());
                apply_no_window(&mut cmd);
                let c = cmd
                    .args([
                        "-hide_banner", "-loglevel", "error",
                        "-f", "h264", "-i", "-",
                        "-f", "mjpeg", "-q:v", "5", "-",
                    ])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn();
                let mut c = match c {
                    Ok(c) => c,
                    Err(_) => return,
                };
                let mut stdin = match c.stdin.take() {
                    Some(s) => s,
                    None => return,
                };
                let mut stdout = match c.stdout.take() {
                    Some(s) => s,
                    None => return,
                };
                *child.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
                // reader thread cho JPEG
                let stop_r = stop.clone();
                thread::spawn(move || {
                    let mut buf = [0u8; 16384];
                    let mut acc = Vec::<u8>::new();
                    loop {
                        if stop_r.load(Ordering::Relaxed) {
                            break;
                        }
                        let n = match stdout.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => n,
                            Err(_) => break,
                        };
                        acc.extend_from_slice(&buf[..n]);
                        // tách JPEG SOI..EOI
                        loop {
                            let soi = acc.windows(2).position(|w| w == [0xFF, 0xD8]);
                            let Some(soi) = soi else {
                                if acc.len() > 1 {
                                    acc.drain(..acc.len() - 1);
                                }
                                break;
                            };
                            if soi > 0 {
                                acc.drain(..soi);
                            }
                            let eoi = acc.windows(2).position(|w| w == [0xFF, 0xD9]);
                            let Some(eoi) = eoi else { break };
                            let end = eoi + 2;
                            let frame = acc[..end].to_vec();
                            acc.drain(..end);
                            if out_tx.send(frame).is_err() {
                                return;
                            }
                        }
                    }
                });
                while !stop.load(Ordering::Relaxed) {
                    match in_rx.recv() {
                        Ok(data) => {
                            if stdin.write_all(&data).is_err() {
                                break;
                            }
                            let _ = stdin.flush();
                        }
                        Err(_) => break,
                    }
                }
            });
        }
        Ok(Self { incoming: Some(in_tx), frames: out_rx, stop, child })
    }

    pub fn send(&self, data: Vec<u8>) -> Result<(), VideoError> {
        self.incoming
            .as_ref()
            .ok_or_else(|| VideoError::Msg("decoder đã finish".into()))?
            .send(data)
            .map_err(|e| VideoError::Msg(format!("decoder send: {e}")))
    }

    /// Đóng input (ffmpeg flush các frame còn lại).
    pub fn finish(&mut self) {
        self.incoming.take();
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(mut c) = self.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for VideoDecoder {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Dò chỉ số `"Capture screen 0"` trong đầu ra `ffmpeg -f avfoundation -list_devices true`.
#[allow(dead_code)]
pub fn parse_avfoundation_screen_index(stderr_text: &str) -> Option<String> {
    let mut in_video = false;
    for line in stderr_text.lines() {
        if line.contains("AVFoundation video devices") {
            in_video = true;
            continue;
        }
        if line.contains("AVFoundation audio devices") {
            break;
        }
        if !in_video {
            continue;
        }
        if line.to_ascii_lowercase().contains("capture screen") {
            if let Some(after) = line.split("] [").nth(1) {
                if let Some((num, _)) = after.split_once(']') {
                    let trimmed = num.trim();
                    if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
                        return Some(format!("{trimmed}:none"));
                    }
                }
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn detect_macos_avfoundation_screen_input() -> String {
    if let Ok(out) = Command::new(ffmpeg_executable())
        .args(["-hide_banner", "-f", "avfoundation", "-list_devices", "true", "-i", ""])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
    {
        let text = String::from_utf8_lossy(&out.stderr);
        if let Some(found) = parse_avfoundation_screen_index(&text) {
            return found;
        }
    }
    "1:none".to_string()
}

/// Chia NAL thành payload RTP ≤ max (giữ start code ở fragment đầu).
pub fn packetize_nal(nal: &[u8], max: usize) -> Vec<Vec<u8>> {
    if nal.len() <= max || max < 8 {
        return vec![nal.to_vec()];
    }
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < nal.len() {
        let end = (pos + max).min(nal.len());
        out.push(nal[pos..end].to_vec());
        pos = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annexb_split() {
        let mut p = AnnexBParser::new();
        let data = [0, 0, 0, 1, 0x67, 0x11, 0, 0, 1, 0x68, 0x22];
        let first = p.push(&data);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0], vec![0, 0, 0, 1, 0x67, 0x11]);
        let rest = p.flush();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0], vec![0, 0, 1, 0x68, 0x22]);
    }

    #[test]
    fn packetize() {
        let nal = vec![0u8; 3000];
        let parts = packetize_nal(&nal, 1200);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].len(), 1200);
        assert_eq!(parts[2].len(), 600);
    }

    #[test]
    fn decode_h264_to_jpeg() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join("zalo-media-test");
        std::fs::create_dir_all(&dir).unwrap();
        let h264 = dir.join("t.h264");
        let st = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "testsrc=size=160x120:rate=5", "-t", "1",
                "-c:v", "libx264", "-preset", "ultrafast", "-f", "h264",
            ])
            .arg(&h264)
            .status()
            .unwrap();
        assert!(st.success());
        let data = std::fs::read(&h264).unwrap();
        let mut dec = VideoDecoder::start().unwrap();
        dec.send(data).unwrap();
        dec.finish();
        let frame = dec.frames.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(&frame[..2], &[0xFF, 0xD8]);
        assert_eq!(&frame[frame.len() - 2..], &[0xFF, 0xD9]);
        dec.stop();
    }

    #[test]
    fn camera_args_per_os_format_cleanly() {
        let (lin, lin_vf) = camera_input_and_filter_args("linux", "/dev/video0", 640, 480, true);
        assert_eq!(
            lin,
            vec!["-f", "v4l2", "-video_size", "640x480", "-i", "/dev/video0"]
        );
        assert_eq!(lin_vf.as_deref(), Some("setpts=PTS-STARTPTS"));

        let (win, win_vf) =
            camera_input_and_filter_args("windows", "HD Pro Webcam C920", 640, 480, true);
        assert_eq!(
            win,
            vec!["-f", "dshow", "-rtbufsize", "64M", "-i", "video=HD Pro Webcam C920"]
        );
        assert!(win_vf.unwrap().contains("scale=640:480"));

        let (mac, mac_vf) = camera_input_and_filter_args("macos", "0", 640, 480, false);
        assert_eq!(
            mac,
            vec![
                "-f",
                "avfoundation",
                "-framerate",
                "30",
                "-pixel_format",
                "uyvy422",
                "-i",
                "0:none"
            ]
        );
        assert!(mac_vf.unwrap().contains("format=yuv420p"));
    }

    #[test]
    fn avfoundation_screen_index_parser_finds_capture_screen() {
        let sample = "\
[AVFoundation indev @ 0x1] AVFoundation video devices:\n\
[AVFoundation indev @ 0x1] [0] FaceTime HD Camera\n\
[AVFoundation indev @ 0x1] [1] Capture screen 0\n\
[AVFoundation indev @ 0x1] AVFoundation audio devices:\n\
[AVFoundation indev @ 0x1] [0] MacBook Pro Microphone\n";
        assert_eq!(
            parse_avfoundation_screen_index(sample).as_deref(),
            Some("1:none")
        );
    }
}
