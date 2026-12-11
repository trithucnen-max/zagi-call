//! Sinh mã QR chuyển khoản ngân hàng chuẩn EMVCo / NAPAS 247 100% OFFLINE bằng Rust thuần:
//! - Không gửi mã BIN, số tài khoản hay tên chủ thẻ ra bất kỳ máy chủ bên thứ ba nào.
//! - Mã hoá mức sửa lỗi `QrCodeEcc::High` (khôi phục tới 30% dữ liệu) và ghép logo Zagi Call
//!   (`assets/zagi-call.png`) gọn ở chính giữa (~19% cạnh QR, kèm viền trắng bo góc) nên mọi ứng dụng
//!   ngân hàng Việt Nam quét nhạy tức thì mà vẫn giữ diện mạo đồng bộ.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Mutex, OnceLock};

use base64::Engine as _;
use image::imageops::FilterType;
use image::{ImageBuffer, ImageFormat, Rgba, RgbaImage};
use qrcodegen::{QrCode, QrCodeEcc};

const ZAGI_LOGO_PNG: &[u8] = include_bytes!("../../assets/zagi-call.png");

fn tlv(tag: &str, value: &str) -> String {
    format!("{tag}{:02}{value}", value.len())
}

/// CRC-16/CCITT-FALSE (đa thức 0x1021, giá trị khởi đầu 0xFFFF) theo chuẩn EMVCo QR.
pub fn crc16_ccitt_false(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Xây chuỗi payload QR chuyển khoản tĩnh chuẩn NAPAS 247 (`QRIBFTTA` — chuyển nhanh đến tài khoản).
pub fn build_bank_qr_payload(bin: &str, account_no: &str) -> Option<String> {
    let clean_bin = bin.trim();
    let clean_acc = account_no.trim();
    if clean_bin.len() != 6
        || !clean_bin.bytes().all(|b| b.is_ascii_digit())
        || clean_acc.is_empty()
        || clean_acc.len() > 32
        || !clean_acc.is_ascii()
    {
        return None;
    }
    // Tag 38: Merchant Account Information cho chuyển khoản NAPAS 247 (GUID A000000727).
    let beneficiary = format!("{}{}", tlv("00", clean_bin), tlv("01", clean_acc));
    let merchant_acct = format!(
        "{}{}{}",
        tlv("00", "A000000727"),
        tlv("01", &beneficiary),
        tlv("02", "QRIBFTTA")
    );
    let body = format!(
        "{}{}{}{}{}6304",
        tlv("00", "01"),
        tlv("01", "11"),
        tlv("38", &merchant_acct),
        tlv("53", "704"),
        tlv("58", "VN"),
    );
    let crc = crc16_ccitt_false(body.as_bytes());
    Some(format!("{body}{crc:04X}"))
}

fn decoded_zagi_logo() -> Option<&'static RgbaImage> {
    static LOGO: OnceLock<Option<RgbaImage>> = OnceLock::new();
    LOGO.get_or_init(|| {
        image::load_from_memory(ZAGI_LOGO_PNG)
            .ok()
            .map(|img| img.to_rgba8())
    })
    .as_ref()
}

fn in_rounded_rect(dx: f32, dy: f32, half: f32, radius: f32) -> bool {
    let ax = dx.abs();
    let ay = dy.abs();
    if ax > half || ay > half {
        return false;
    }
    let inner = (half - radius).max(0.0);
    if ax <= inner || ay <= inner {
        return true;
    }
    let cx = ax - inner;
    let cy = ay - inner;
    cx * cx + cy * cy <= radius * radius
}

fn alpha_blend(dst: Rgba<u8>, src: Rgba<u8>) -> Rgba<u8> {
    let sa = src[3] as u32;
    if sa == 0 {
        return dst;
    }
    if sa == 255 {
        return src;
    }
    let inv = 255 - sa;
    Rgba([
        ((src[0] as u32 * sa + dst[0] as u32 * inv + 127) / 255) as u8,
        ((src[1] as u32 * sa + dst[1] as u32 * inv + 127) / 255) as u8,
        ((src[2] as u32 * sa + dst[2] as u32 * inv + 127) / 255) as u8,
        255,
    ])
}

/// Kết xuất PNG RGBA sắc nét (mức sửa lỗi `High` 30%, vùng đệm trắng 3 module, logo Zagi Call ở tâm).
pub fn render_bank_qr_png_bytes(bin: &str, account_no: &str, module_px: u32) -> Option<Vec<u8>> {
    let payload = build_bank_qr_payload(bin, account_no)?;
    let qr = QrCode::encode_text(&payload, QrCodeEcc::High).ok()?;
    let size = qr.size();
    let border: i32 = 3;
    let total_modules = (size + border * 2) as u32;
    let scale = module_px.max(2);
    let img_px = total_modules * scale;

    let dark = Rgba([15u8, 23u8, 42u8, 255u8]);
    let white = Rgba([255u8, 255u8, 255u8, 255u8]);
    let mut img: RgbaImage = ImageBuffer::from_fn(img_px, img_px, |x, y| {
        let mx = (x / scale) as i32 - border;
        let my = (y / scale) as i32 - border;
        if mx >= 0 && my >= 0 && mx < size && my < size && qr.get_module(mx, my) {
            dark
        } else {
            white
        }
    });

    // Ghép logo Zagi Call gọn (~19% chiều rộng ma trận QR, < 4% diện tích tổng, an toàn tuyệt đối dưới mức ECC High 30%).
    if let Some(logo_src) = decoded_zagi_logo() {
        let qr_inner_px = (size as u32) * scale;
        let logo_px = ((qr_inner_px as f32) * 0.19).round().clamp(16.0, 96.0) as u32;
        let pad = (scale / 2).clamp(3, 8);
        let badge_px = logo_px + pad * 2;
        let center = (img_px as f32) * 0.5;
        let half = (badge_px as f32) * 0.5;
        let radius = (badge_px as f32) * 0.22;

        let bx0 = (center - half).floor().max(0.0) as u32;
        let by0 = (center - half).floor().max(0.0) as u32;
        let bx1 = (center + half).ceil().min(img_px as f32) as u32;
        let by1 = (center + half).ceil().min(img_px as f32) as u32;
        for y in by0..by1 {
            for x in bx0..bx1 {
                if in_rounded_rect(x as f32 + 0.5 - center, y as f32 + 0.5 - center, half, radius) {
                    img.put_pixel(x, y, white);
                }
            }
        }

        let resized = image::imageops::resize(logo_src, logo_px, logo_px, FilterType::Lanczos3);
        let lx0 = (img_px.saturating_sub(logo_px)) / 2;
        let ly0 = (img_px.saturating_sub(logo_px)) / 2;
        let logo_half = (logo_px as f32) * 0.5;
        let logo_r = (logo_px as f32) * 0.20;
        for y in 0..logo_px {
            for x in 0..logo_px {
                if !in_rounded_rect(
                    x as f32 + 0.5 - logo_half,
                    y as f32 + 0.5 - logo_half,
                    logo_half,
                    logo_r,
                ) {
                    continue;
                }
                let px_x = lx0 + x;
                let px_y = ly0 + y;
                if px_x < img_px && px_y < img_px {
                    let dst = *img.get_pixel(px_x, px_y);
                    let src = *resized.get_pixel(x, y);
                    img.put_pixel(px_x, px_y, alpha_blend(dst, src));
                }
            }
        }
    }

    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png).ok()?;
    Some(buf.into_inner())
}

fn qr_cache() -> &'static Mutex<HashMap<(String, String), String>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, String), String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Sinh và đệm trong RAM chuỗi `data:image/png;base64,...` của mã QR chuyển khoản offline (kèm logo Zagi Call).
/// Trả chuỗi rỗng nếu `bin` hoặc `account_no` không hợp lệ.
pub fn bank_qr_png_data_uri(bin: &str, account_no: &str) -> String {
    let key = (bin.trim().to_string(), account_no.trim().to_string());
    if key.0.is_empty() || key.1.is_empty() {
        return String::new();
    }
    if let Ok(cache) = qr_cache().lock() {
        if let Some(hit) = cache.get(&key) {
            return hit.clone();
        }
    }
    let Some(png) = render_bank_qr_png_bytes(&key.0, &key.1, 8) else {
        return String::new();
    };
    let uri = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&png)
    );
    if let Ok(mut cache) = qr_cache().lock() {
        if cache.len() >= 128 {
            cache.clear();
        }
        cache.insert(key, uri.clone());
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc16_matches_standard_emvco_check_value() {
        // Vector kiểm chuẩn quốc tế của CRC-16/CCITT-FALSE cho "123456789" = 0x29B1.
        assert_eq!(crc16_ccitt_false(b"123456789"), 0x29B1);
    }

    #[test]
    fn build_bank_qr_payload_produces_valid_napas_tlv_and_crc() {
        let payload = build_bank_qr_payload("970436", "0123456789").expect("valid payload");
        assert!(payload.starts_with("00020101021138"));
        assert!(payload.contains("A000000727"));
        assert!(payload.contains("0006970436"));
        assert!(payload.contains("01100123456789"));
        assert!(payload.contains("0208QRIBFTTA"));
        assert!(payload.contains("53037045802VN6304"));
        let (body, crc_hex) = payload.split_at(payload.len() - 4);
        assert_eq!(format!("{:04X}", crc16_ccitt_false(body.as_bytes())), crc_hex);
    }

    #[test]
    fn bank_qr_png_data_uri_renders_offline_png_with_centered_zagi_logo() {
        let uri = bank_qr_png_data_uri("970436", "0123456789");
        assert!(uri.starts_with("data:image/png;base64,"));
        let raw = base64::engine::general_purpose::STANDARD
            .decode(uri.trim_start_matches("data:image/png;base64,"))
            .expect("valid base64");
        assert!(raw.starts_with(&[0x89, b'P', b'N', b'G']));
        let decoded = image::load_from_memory(&raw).expect("valid png").to_rgba8();
        let (w, h) = decoded.dimensions();
        assert_eq!(w, h);
        // Góc ngoài vùng đệm (quiet zone) phải là nền trắng.
        assert_eq!(*decoded.get_pixel(0, 0), Rgba([255, 255, 255, 255]));
        // Vùng tâm có pixel màu từ logo Zagi Call (không chỉ thuần đen/trắng).
        let cx = w / 2;
        let cy = h / 2;
        let has_colored_logo_pixel = ((cy - 12)..=(cy + 12)).any(|y| {
            ((cx - 12)..=(cx + 12)).any(|x| {
                let p = decoded.get_pixel(x, y);
                p[2] > p[0].saturating_add(25)
            })
        });
        assert!(has_colored_logo_pixel, "Logo Zagi Call phải được ghép màu vào tâm mã QR");
    }
}
