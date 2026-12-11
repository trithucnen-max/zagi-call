//! Chuẩn bị audio tin thoại ở luồng nền; khóa E2EE chỉ tồn tại trong bộ nhớ.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MAX_VOICE_BYTES: u64 = 10 * 1024 * 1024;

pub struct VoiceClip {
    path: PathBuf,
}

impl VoiceClip {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for VoiceClip {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub struct VoiceSource {
    pub download_url: String,
    key: Option<Vec<u8>>,
}

impl VoiceSource {
    pub fn parse(url: &str) -> Result<Self, String> {
        if url.len() > 8192 {
            return Err("Link tin thoại không hợp lệ".into());
        }
        let parsed = reqwest::Url::parse(url).map_err(|_| "Link tin thoại không hợp lệ")?;
        if parsed.scheme() != "https" {
            return Err("Tin thoại chỉ hỗ trợ link HTTPS".into());
        }
        let mut sessions = parsed.query_pairs().filter(|(k, _)| k == "e2esession");
        let Some((_, encoded)) = sessions.next() else {
            return Ok(Self {
                download_url: url.to_string(),
                key: None,
            });
        };
        if encoded.len() > 128 {
            return Err("Khóa tin thoại không hợp lệ".into());
        }
        if sessions.next().is_some() {
            return Err("Khóa tin thoại không hợp lệ".into());
        }
        if parsed
            .query_pairs()
            .any(|(k, v)| k == "version" && v != "1")
        {
            return Err("Chưa hỗ trợ phiên bản mã hóa tin thoại này".into());
        }
        // Query của Zalo chứa Base64 chuẩn; dấu '+' không phải khoảng trắng.
        let key = B64
            .decode(encoded.replace(' ', "+"))
            .map_err(|_| "Khóa tin thoại không hợp lệ")?;
        if key.len() != 60 {
            return Err("Khóa tin thoại không hợp lệ".into());
        }
        // Gỡ e2esession & version khỏi URL tải để không gửi khóa lên CDN,
        // đồng thời vẫn giữ các query parameter khác nếu có (vd token CDN).
        let remaining_pairs: Vec<(String, String)> = parsed
            .query_pairs()
            .filter(|(k, _)| k != "e2esession" && k != "version")
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let mut clean = parsed.clone();
        if remaining_pairs.is_empty() {
            clean.set_query(None);
        } else {
            clean.query_pairs_mut().clear().extend_pairs(remaining_pairs);
        }
        Ok(Self {
            download_url: clean.into(),
            key: Some(key),
        })
    }

    fn decode(&self, mut data: Vec<u8>) -> Result<Vec<u8>, String> {
        let Some(material) = &self.key else {
            return Ok(data);
        };
        // e2esession = AES-256 key (32) + nonce (12) + detached GCM tag (16).
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, &material[..32])
            .map_err(|_| "Khóa tin thoại không hợp lệ")?;
        let nonce = aead::Nonce::try_assume_unique_for_key(&material[32..44])
            .map_err(|_| "Khóa tin thoại không hợp lệ")?;
        data.extend_from_slice(&material[44..]);
        let plain_len = aead::LessSafeKey::new(key)
            .open_in_place(nonce, aead::Aad::empty(), &mut data)
            .map_err(|_| "Không xác thực được dữ liệu tin thoại")?
            .len();
        data.truncate(plain_len);
        Ok(data)
    }

    /// Gọi trong spawn_bg: đọc có giới hạn, giải mã rồi tạo tệp phát riêng tư, tự dọn khi thả.
    pub fn prepare(&self, cached: &Path) -> Result<VoiceClip, String> {
        let file = fs::File::open(cached).map_err(|_| "Không đọc được tệp tin thoại")?;
        let mut bytes = Vec::new();
        file.take(MAX_VOICE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Không đọc được tệp tin thoại")?;
        if bytes.len() as u64 > MAX_VOICE_BYTES {
            return Err("Tệp tin thoại quá lớn".into());
        }
        let bytes = self.decode(bytes)?;
        let ext = if bytes.get(4..8) == Some(b"ftyp") {
            "m4a"
        } else if bytes.starts_with(b"RIFF") {
            "wav"
        } else if bytes.starts_with(b"OggS") {
            "ogg"
        } else if bytes.starts_with(b"#!AMR") {
            "amr"
        } else if bytes.len() >= 2 && bytes[0] == 0xff && bytes[1] & 0xf6 == 0xf0 {
            "aac"
        } else if bytes.starts_with(b"ID3")
            || (bytes.len() >= 2 && bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0)
        {
            "mp3"
        } else {
            return Err("Không nhận diện được định dạng tin thoại".into());
        };
        let mut random = [0u8; 16];
        SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| "Không tạo được tệp phát tin thoại")?;
        let name: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let path = std::env::temp_dir().join(format!("zagi-call-voice-{name}.{ext}"));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&path)
            .map_err(|_| "Không tạo được tệp phát tin thoại")?;
        let clip = VoiceClip { path };
        let written = file.write_all(&bytes);
        drop(file);
        written.map_err(|_| "Không ghi được tệp phát tin thoại")?;
        Ok(clip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encrypted_voice() -> (String, Vec<u8>, Vec<u8>) {
        let key = [0xfb; 32];
        let nonce = [0xff; 12];
        let plain = b"\0\0\0\x1cftypM4A \0\0\0\0voice fixture".to_vec();
        let mut encrypted = plain.clone();
        let cipher =
            aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, &key).unwrap());
        let tag = cipher
            .seal_in_place_separate_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::empty(),
                &mut encrypted,
            )
            .unwrap();
        let mut material = key.to_vec();
        material.extend_from_slice(&nonce);
        material.extend_from_slice(tag.as_ref());
        (
            format!(
                "https://voice.zdn.vn/clip.aac?e2esession={}",
                B64.encode(material)
            ),
            encrypted,
            plain,
        )
    }

    #[test]
    fn voice_e2ee_strips_key_before_download_and_authenticates_audio() {
        let (url, encrypted, plain) = encrypted_voice();
        let source = VoiceSource::parse(&url).unwrap();
        assert_eq!(source.download_url, "https://voice.zdn.vn/clip.aac");
        assert_eq!(source.decode(encrypted.clone()).unwrap(), plain);
        let mut altered = encrypted;
        altered[0] ^= 1;
        assert!(source.decode(altered).is_err());
    }

    #[test]
    fn voice_e2ee_preserves_other_query_params_when_stripping_key() {
        let (url, _, _) = encrypted_voice();
        let (_, query) = url.split_once('?').unwrap();
        let with_token = format!("https://voice.zdn.vn/clip.aac?token=abc&{query}&version=1");
        let source = VoiceSource::parse(&with_token).unwrap();
        assert_eq!(
            source.download_url,
            "https://voice.zdn.vn/clip.aac?token=abc"
        );
    }

    #[test]
    fn voice_e2ee_rejects_bad_key_and_unsupported_version() {
        for url in [
            "https://voice.zdn.vn/a.aac?e2esession=invalid",
            "https://voice.zdn.vn/a.aac?e2esession=",
        ] {
            assert!(VoiceSource::parse(url).is_err());
        }
        let (url, _, _) = encrypted_voice();
        assert!(VoiceSource::parse(&format!("{url}&version=2")).is_err());
        assert!(VoiceSource::parse(&format!("{url}&e2esession=invalid")).is_err());
        assert!(VoiceSource::parse("http://voice.zdn.vn/a.aac").is_err());
    }

    #[test]
    fn voice_plain_url_and_audio_are_preserved() {
        let url = "https://voice.zdn.vn/a.aac?token=example";
        let source = VoiceSource::parse(url).unwrap();
        assert_eq!(source.download_url, url);
        assert_eq!(source.decode(vec![1, 2, 3]).unwrap(), vec![1, 2, 3]);
    }

    #[test]
    fn voice_clip_uses_content_extension_and_removes_plaintext_on_drop() {
        let (url, encrypted, plain) = encrypted_voice();
        let source = VoiceSource::parse(&url).unwrap();
        let cached =
            std::env::temp_dir().join(format!("zagi-call-voice-test-{}.aac", std::process::id()));
        fs::write(&cached, &encrypted).unwrap();
        let clip = source.prepare(&cached).unwrap();
        let path = clip.path().to_path_buf();
        assert_eq!(path.extension().unwrap(), "m4a");
        assert_eq!(fs::read(&path).unwrap(), plain);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        drop(clip);
        assert!(!path.exists());
        assert_eq!(fs::read(&cached).unwrap(), encrypted);
        fs::remove_file(cached).unwrap();
    }
}
