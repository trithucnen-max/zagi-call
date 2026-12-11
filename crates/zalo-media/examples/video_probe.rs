//! Kiểm tra camera: lấy 10 NAL H264 rồi dừng.
//! Chạy: cargo run -p zalo-media --example video_probe -- /dev/video0
use std::time::Duration;
use zalo_media::video::VideoCapture;

fn main() {
    let dev = std::env::args().nth(1).unwrap_or_else(|| "/dev/video0".into());
    let cap = VideoCapture::start(&dev, 640, 480, 15).expect("camera");
    for i in 0..10 {
        match cap.nals.recv_timeout(Duration::from_secs(3)) {
            Ok(n) => println!("nal {i}: {} bytes head={:02x?}", n.len(), &n[..n.len().min(6)]),
            Err(e) => {
                println!("recv error: {e}");
                break;
            }
        }
    }
    cap.stop();
    println!("done");
}
