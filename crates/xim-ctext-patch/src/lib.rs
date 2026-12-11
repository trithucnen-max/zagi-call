//! X11 Compound Text encoder/decoder — patched to support full X11 Compound Text
//! (UTF-8 `ESC % G`, ISO-8859-1 GR / `ESC - A`, mixed ASCII + escape segments,
//! Xlib Extended Segments `ESC % /`, and ISO-2022-JP) without ever returning
//! `Err` that panics `zed-xim`'s `.expect("Encoding Error")` on Vietnamese IMEs
//! (Lotus, Bamboo, Unikey, fcitx5/IBus on Linux Mint X11).

#![no_std]

extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

#[cfg(feature = "std")]
use std::io::{self, Write};

const UTF8_START: &[u8] = &[0x1B, 0x25, 0x47];
const UTF8_END: &[u8] = &[0x1B, 0x25, 0x40];

/// Wrapper for reduced allocation.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct CText<'s> {
    utf8: &'s str,
}

impl<'s> fmt::Debug for CText<'s> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.utf8)
    }
}

impl<'s> fmt::Display for CText<'s> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.utf8)
    }
}

impl<'s> CText<'s> {
    pub const fn new(utf8: &'s str) -> Self {
        Self { utf8 }
    }

    pub const fn len(self) -> usize {
        self.utf8.len() + UTF8_START.len() + UTF8_END.len()
    }

    pub const fn is_empty(self) -> bool {
        self.utf8.is_empty()
    }

    #[cfg(feature = "std")]
    pub fn write(self, mut out: impl Write) -> io::Result<usize> {
        let mut written = 0;
        written += out.write(UTF8_START)?;
        written += out.write(self.utf8.as_bytes())?;
        written += out.write(UTF8_END)?;
        Ok(written)
    }
}

/// Encode UTF-8 string into X11 COMPOUND_TEXT with UTF-8 escape (`ESC % G ... ESC % @`).
pub fn utf8_to_compound_text(text: &str) -> Vec<u8> {
    let mut ret = Vec::with_capacity(text.len() + 6);
    ret.extend_from_slice(UTF8_START);
    ret.extend_from_slice(text.as_bytes());
    ret.extend_from_slice(UTF8_END);
    ret
}

#[derive(Debug, Clone)]
pub enum DecodeError {
    InvalidEncoding,
    UnsupportedEncoding,
    Utf8Error(alloc::string::FromUtf8Error),
}

impl From<alloc::string::FromUtf8Error> for DecodeError {
    fn from(err: alloc::string::FromUtf8Error) -> Self {
        DecodeError::Utf8Error(err)
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEncoding => write!(f, "Invalid compound text"),
            Self::UnsupportedEncoding => write!(f, "This encoding is not supported yet"),
            Self::Utf8Error(e) => write!(f, "Not a valid utf8 {}", e),
        }
    }
}

fn push_utf8_or_latin1(out: &mut String, slice: &[u8]) {
    if slice.is_empty() {
        return;
    }
    if let Ok(s) = core::str::from_utf8(slice) {
        out.push_str(s);
    } else {
        // Default X11 Compound Text G0/G1 charset is ISO-8859-1 (bytes 0xA0..=0xFF map 1:1 to U+00A0..=U+00FF).
        for &b in slice {
            out.push(b as char);
        }
    }
}

fn decode_iso_2022_jp_into(out: &mut String, bytes: &[u8]) {
    let mut decoder = encoding_rs::ISO_2022_JP.new_decoder_without_bom_handling();
    let mut feed = |chunk: &[u8], last: bool| {
        let mut offset = 0;
        loop {
            let (res, read, _) = decoder.decode_to_string(&chunk[offset..], out, last);
            offset += read;
            match res {
                encoding_rs::CoderResult::InputEmpty => break,
                encoding_rs::CoderResult::OutputFull => {
                    out.reserve(
                        decoder
                            .max_utf8_buffer_length(chunk.len().saturating_sub(offset))
                            .unwrap_or(16)
                            .max(16),
                    );
                }
            }
        }
    };
    feed(&[0x1B, 0x24, 0x42], false);
    feed(bytes, true);
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Decode X11 Compound Text bytes into a UTF-8 `String`.
/// Handles:
/// - Plain ASCII / UTF-8 / ISO-8859-1 (Latin-1 accented Vietnamese like `è`, `á`)
/// - `ESC % G ... [ESC % @]` UTF-8 segments (standalone or mixed with ASCII like `n` + `ESC % G è`)
/// - `ESC % / <N> <M> <L> <encoding> STX <payload>` Xlib Extended Segments (e.g. `ư`, `ơ`, `đ`)
/// - `ESC ( <final>` / `ESC - <final>` G0/G1 charset designations (e.g. `ESC - A` ISO-8859-1)
/// - `ESC $ ( B` ISO-2022-JP
/// Never panics and falls back safely instead of failing on valid XIM sequences.
pub fn compound_text_to_utf8(bytes: &[u8]) -> Result<String, DecodeError> {
    if bytes.is_empty() {
        return Ok(String::new());
    }
    if !bytes.contains(&0x1B) {
        let mut out = String::with_capacity(bytes.len());
        push_utf8_or_latin1(&mut out, bytes);
        return Ok(out);
    }

    let mut out = String::with_capacity(bytes.len());
    let mut i = 0usize;
    let len = bytes.len();

    while i < len {
        if bytes[i] != 0x1B {
            let start = i;
            while i < len && bytes[i] != 0x1B {
                i += 1;
            }
            push_utf8_or_latin1(&mut out, &bytes[start..i]);
            continue;
        }

        // Escape sequence starting at `bytes[i] == 0x1B`.
        // 1. UTF-8 mode: ESC % G (`0x1B 0x25 0x47`) ... optional ESC % @ (`0x1B 0x25 0x40`)
        if i + 2 < len && bytes[i + 1] == 0x25 && bytes[i + 2] == 0x47 {
            i += 3;
            let rest = &bytes[i..];
            if let Some(end_rel) = find_subslice(rest, UTF8_END) {
                out.push_str(&String::from_utf8_lossy(&rest[..end_rel]));
                i += end_rel + UTF8_END.len();
            } else if let Some(next_esc) = rest.iter().position(|&b| b == 0x1B) {
                out.push_str(&String::from_utf8_lossy(&rest[..next_esc]));
                i += next_esc;
            } else {
                out.push_str(&String::from_utf8_lossy(rest));
                i = len;
            }
            continue;
        }

        // 2. Return from UTF-8 mode: ESC % @ (`0x1B 0x25 0x40`)
        if i + 2 < len && bytes[i + 1] == 0x25 && bytes[i + 2] == 0x40 {
            i += 3;
            continue;
        }

        // 3. X11 Extended Segment: ESC % / <N> <M> <L> <encoding> STX <payload>
        if i + 5 < len && bytes[i + 1] == 0x25 && bytes[i + 2] == 0x2F {
            let m = (bytes[i + 4] & 0x7F) as usize;
            let l = (bytes[i + 5] & 0x7F) as usize;
            let seg_len = (m << 7) | l;
            let seg_start = i + 6;
            let seg_end = seg_start.saturating_add(seg_len).min(len);
            let seg = &bytes[seg_start..seg_end];
            if let Some(stx) = seg.iter().position(|&b| b == 0x02) {
                let payload = &seg[stx + 1..];
                out.push_str(&String::from_utf8_lossy(payload));
            } else {
                push_utf8_or_latin1(&mut out, seg);
            }
            i = seg_end;
            continue;
        }

        // 4. ISO-2022-JP: ESC $ ( B (`0x1B 0x24 0x28 0x42`)
        if i + 3 < len && bytes[i + 1] == 0x24 && bytes[i + 2] == 0x28 && bytes[i + 3] == 0x42 {
            i += 4;
            let start = i;
            while i < len && bytes[i] != 0x1B {
                i += 1;
            }
            decode_iso_2022_jp_into(&mut out, &bytes[start..i]);
            continue;
        }

        // 5. Standard 3-byte G0/G1 designation: ESC ( X, ESC ) X, ESC - X, ESC $ X
        if i + 2 < len && matches!(bytes[i + 1], 0x28 | 0x29 | 0x2D) {
            i += 3;
            continue;
        }
        if i + 3 < len && bytes[i + 1] == 0x24 && matches!(bytes[i + 2], 0x28 | 0x29) {
            i += 4;
            continue;
        }

        // Unknown/truncated escape: advance past 0x1B safely without panicking.
        i += 1;
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn korean() {
        const UTF8: &str = "가나다";
        const COMP: &[u8] = &[
            27, 37, 71, 234, 176, 128, 235, 130, 152, 235, 139, 164, 27, 37, 64,
        ];
        assert_eq!(utf8_to_compound_text(UTF8), COMP);
        assert_eq!(compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn iso_2011_jp() {
        const UTF8: &str = "東京";
        const COMP: &[u8] = &[27, 36, 40, 66, 69, 108, 53, 126];
        assert_eq!(compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn vietnamese_latin1_and_mixed_lotus_xim_never_panic() {
        // 1. Raw ISO-8859-1 GR bytes for "nè" and "á" (common on X11 XIM locale C)
        assert_eq!(compound_text_to_utf8(&[b'n', 0xE8]).unwrap(), "nè");
        assert_eq!(compound_text_to_utf8(&[0xE1]).unwrap(), "á");

        // 2. ISO-8859-1 designation ESC - A followed by "nè"
        assert_eq!(
            compound_text_to_utf8(&[0x1B, 0x2D, 0x41, b'n', 0xE8]).unwrap(),
            "nè"
        );

        // 3. Mixed ASCII prefix + ESC % G UTF-8 segment (e.g. "n" + "è")
        let mut mixed = alloc::vec![b'n'];
        mixed.extend_from_slice(&utf8_to_compound_text("è"));
        assert_eq!(compound_text_to_utf8(&mixed).unwrap(), "nè");

        // 4. ESC % G without trailing ESC % @ for short 2-byte UTF-8 "ư" (previously panicked via left.len() - 3 underflow!)
        let mut unclosed = alloc::vec![0x1B, 0x25, 0x47];
        unclosed.extend_from_slice("ư".as_bytes());
        assert_eq!(compound_text_to_utf8(&unclosed).unwrap(), "ư");

        // 5. X11 Extended Segment ESC % / 0 <M> <L> utf8 STX "ư"
        let seg_body = b"utf8\x02\xC6\xB0";
        let mut ext = alloc::vec![
            0x1B,
            0x25,
            0x2F,
            b'0',
            ((seg_body.len() >> 7) as u8) | 0x80,
            ((seg_body.len() & 0x7F) as u8) | 0x80,
        ];
        ext.extend_from_slice(seg_body);
        assert_eq!(compound_text_to_utf8(&ext).unwrap(), "ư");

        // 6. Plain UTF-8 Vietnamese string
        assert_eq!(
            compound_text_to_utf8("nè ư á Tiếng Việt".as_bytes()).unwrap(),
            "nè ư á Tiếng Việt"
        );
    }
}
