//! Bộ chuyển đổi nhanh mã biểu cảm Zalo trong ô soạn tin (`:o`, `:D`, `:))`, `:)`, `:(`,
//! `:-h`, `/-heart`, `<3`, `:grinning:`…) sang emoji Unicode mượt mà khi đang gõ.
//!
//! Quy tắc nhận diện ranh giới từ:
//! - Chỉ đổi khi đứng đầu chuỗi, sau khoảng trắng (`' '`, `'\n'`, `'\t'`) hoặc ngay sau 1 emoji khác;
//! - Chỉ đổi khi kết thúc bằng dấu cách/xuống dòng (lúc gõ) hoặc hết chuỗi (lúc gửi),
//!   nhờ đó `"12:30"`, `"http://..."`, `"foo:bar"` KHÔNG BAO GIỜ bị đổi nhầm!

/// Bảng ánh xạ mã biểu cảm Zalo (case-insensitive) sang ký tự Unicode tương ứng
/// (Unicode này khi hiển thị trong chat cũng khớp ngược về sprite Zalo trong `emoji-map.json`).
const EMOTICONS: &[(&str, &str)] = &[
    // Cười / vui
    (":))", "😂"),
    (":)))", "😂"),
    (":-))", "😂"),
    (":d", "😄"),
    (":-d", "😄"),
    (";d", "😜"),
    (";-d", "😜"),
    (":)", "🙂"),
    (":-)", "🙂"),
    (":>", "😆"),
    (":->", "😆"),
    (";-)", "😉"),
    (";)", "😉"),
    ("x-)", "😆"),
    ("8-)", "😎"),
    ("b-)", "😎"),
    ("$-)", "🤑"),
    // Buồn / khóc / ngại / bất ngờ
    (":((", "😭"),
    (":(((", "😭"),
    (":-((", "😭"),
    (":')", "😢"),
    (":(", "🙁"),
    (":-(", "🙁"),
    (":~", "😣"),
    (":o", "😮"),
    (":-o", "😮"),
    (";o", "😲"),
    (":p", "😛"),
    (":-p", "😛"),
    (";p", "😜"),
    (":3", "😗"),
    (":*", "😘"),
    (":-*", "😘"),
    (":$", "😳"),
    (":|", "😐"),
    (":-|", "😐"),
    (":v", "😏"),
    (":x", "😶"),
    (":z", "😴"),
    ("|-)", "😪"),
    (":b", "😋"),
    (":!", "😬"),
    (":q", "😤"),
    (":t", "😖"),
    (":l", "😓"),
    (":-l", "😓"),
    (":-r", "🤪"),
    (":-<", "😒"),
    (":-f", "😵"),
    (":-h", "😡"),
    ("&-(", "😫"),
    ("p-(", "😠"),
    (":--|", "😑"),
    (">-|", "😠"),
    (";?", "🤔"),
    (";!", "😱"),
    (";-!", "😱"),
    (";s", "😰"),
    (";-s", "😰"),
    (";x", "🤐"),
    (";-x", "🤐"),
    (";xx", "😵"),
    (";-/", "😕"),
    ("--b", "🙄"),
    (":wipe", "😅"),
    (":-dig", "🤭"),
    (":handclap", "👏"),
    (":-bye", "👋"),
    // Biểu tượng Zalo `/-...` và `<3`
    ("<3", "❤️"),
    ("</3", "💔"),
    ("/-heart", "❤️"),
    ("/-break", "💔"),
    ("/-showlove", "😍"),
    ("/-loveu", "🥰"),
    ("/-strong", "👍"),
    ("/-weak", "👎"),
    ("/-ok", "👌"),
    ("/-v", "✌️"),
    ("/-thanks", "🙏"),
    ("/-punch", "👊"),
    ("/-no", "🙅"),
    ("/-bad", "👎"),
    ("/-rose", "🌹"),
    ("/-fade", "🥀"),
    ("/-beer", "🍺"),
    ("/-coffee", "☕"),
    ("/-cake", "🎂"),
    ("/-bd", "🎁"),
    ("/-bome", "💣"),
    ("/-shit", "💩"),
    ("/-flag", "🚩"),
    ("/-li", "⚡"),
    ("/-share", "🤝"),
    ("_()_", "🙇"),
];

/// Tra mã emoticon ASCII (không phân biệt hoa/thường) hoặc `:colon:` (tra tiếp qua `emoji-map.json`).
pub fn lookup_shortcode(token: &str) -> Option<String> {
    if token.is_empty() {
        return None;
    }
    let low = token.to_ascii_lowercase();
    for (code, uni) in EMOTICONS {
        if *code == low {
            return Some((*uni).to_string());
        }
    }
    // Mã `:colon:` (vd `:grinning:`, `:joy:`, `:fire:`) → tra trực tiếp qua sprite map chung của Zalo.
    if low.len() >= 3 && low.starts_with(':') && low.ends_with(':') {
        if let Some(pos) = crate::api::emoji_pos(&low) {
            if let Some(uni) = crate::api::emoji_unicode_for_pos(&pos) {
                return Some(uni);
            }
        }
    }
    None
}

/// Khi click 1 ô trong Emoji Picker: nếu là mã `:colon:` → trả Unicode thật để `<textarea>`
/// hiển thị emoji ngay (không chèn chữ `:grinning:` thô); mã Zalo bản địa (`:)`, `/-heart`) giữ
/// Unicode tương ứng để nhất quán và mượt trên mọi máy nhận.
pub fn resolve_picker_insert(code: &str, pos: &str) -> String {
    let trimmed = code.trim();
    if !trimmed.is_ascii() {
        return trimmed.to_string();
    }
    if trimmed.starts_with(':') && trimmed.ends_with(':') && trimmed.len() >= 3 {
        if let Some(uni) = crate::api::emoji_unicode_for_pos(pos) {
            return uni;
        }
    }
    if let Some(uni) = lookup_shortcode(trimmed) {
        return uni;
    }
    if let Some(uni) = crate::api::emoji_unicode_for_pos(pos) {
        return uni;
    }
    trimmed.to_string()
}

fn is_emoji_char(ch: char) -> bool {
    let cp = ch as u32;
    (0x1F300..=0x1FAFF).contains(&cp)
        || (0x2600..=0x27BF).contains(&cp)
        || cp == 0xFE0F
        || cp == 0x200D
}

/// Ranh giới trái hợp lệ cho shortcode: đầu chuỗi, khoảng trắng, hoặc ký tự emoji đứng ngay trước.
fn valid_left_boundary(prefix: &str) -> bool {
    match prefix.chars().next_back() {
        None => true,
        Some(c) => c.is_whitespace() || is_emoji_char(c),
    }
}

/// Tự động đổi mã shortcode ngay lập tức khi vừa gõ xong ký tự cuối (KHÔNG cần bấm Space!),
/// tuân thủ ranh giới từ để `"12:30"`, `"http://..."`, `"foo:bar"` không bị đổi nhầm,
/// và hỗ trợ gõ nối chuỗi tiền tố `:)` → `🙂` rồi gõ tiếp `)` → `😂` (`:))`), `:(` → `🙁` + `(` → `😭` (`:((`).
pub fn convert_instant_shortcode(draft: &str) -> Option<String> {
    if draft.is_empty() {
        return None;
    }
    // 1) Nếu kết thúc bằng dấu cách / xuống dòng → dùng bộ chuyển truyền thống.
    if let Some(conv) = convert_trailing_shortcode(draft) {
        return Some(conv);
    }
    // 2) Nâng cấp chuỗi tiền tố tức thì: `🙂)` -> `😂` (`:))`), `🙁(` -> `😭` (`:((`).
    if let Some(prefix) = draft.strip_suffix("🙂)") {
        // Không nâng cấp nếu đang nằm trong ngoặc mở `(hi 🙂)`
        let opens = prefix.chars().filter(|&c| c == '(').count();
        let closes = prefix.chars().filter(|&c| c == ')').count();
        if opens <= closes {
            return Some(format!("{prefix}😂"));
        }
    }
    if let Some(prefix) = draft.strip_suffix("🙁(") {
        return Some(format!("{prefix}😭"));
    }
    // 3) Khớp token cuối cùng ngay khi vừa hoàn thành ký tự cuối của shortcode.
    let mut tok_start = draft.len();
    for (idx, ch) in draft.char_indices().rev() {
        if ch.is_whitespace() || is_emoji_char(ch) {
            break;
        }
        tok_start = idx;
    }
    let token = &draft[tok_start..];
    if token.is_empty() || token.len() > 24 {
        return None;
    }
    let prefix = &draft[..tok_start];
    if !valid_left_boundary(prefix) {
        return None;
    }
    let uni = lookup_shortcode(token)?;
    let mut out = String::with_capacity(prefix.len() + uni.len());
    out.push_str(prefix);
    out.push_str(&uni);
    Some(out)
}

/// Đổi ngược các emoji cốt lõi của Zalo (khi gửi đi) sang mã emoticon gốc Zalo (`:o`, `:D`, `:))`,
/// `/-heart`, `/-strong`, `:-h`, `:>`…) để cả Zagi Call lẫn Zalo Mobile/PC phía nhận đều hiển thị
/// đúng bộ biểu cảm Zalo bản địa sắc nét.
pub fn to_zalo_wire_emoticons(text: &str) -> String {
    const WIRE_MAP: &[(&str, &str)] = &[
        ("😂", ":))"),
        ("😄", ":D"),
        ("🙂", ":)"),
        ("😆", ":>"),
        ("😉", ";-)"),
        ("😎", "B-)"),
        ("😭", ":-(( "),
        ("😢", ":')"),
        ("🙁", ":("),
        ("😮", ":o"),
        ("😛", ":P"),
        ("😘", ":*"),
        ("😳", ":$"),
        ("😡", ":-h"),
        ("❤️", "/-heart"),
        ("❤", "/-heart"),
        ("💔", "/-break"),
        ("😍", "/-showlove"),
        ("👍", "/-strong"),
        ("👎", "/-weak"),
        ("👌", "/-ok"),
        ("✌️", "/-v"),
        ("✌", "/-v"),
        ("🙏", "/-thanks"),
        ("👊", "/-punch"),
        ("🌹", "/-rose"),
        ("🥀", "/-fade"),
        ("🍺", "/-beer"),
        ("☕", "/-coffee"),
        ("🎂", "/-cake"),
        ("🎁", "/-bd"),
        ("💣", "/-bome"),
        ("💩", "/-shit"),
        ("⚡", "/-li"),
        ("🤝", "/-share"),
        ("👋", ":-bye"),
        ("👏", ":handclap"),
    ];
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let mut matched = None;
        for &(uni, code) in WIRE_MAP {
            if rest.starts_with(uni) {
                matched = Some((uni.len(), code.trim()));
                break;
            }
        }
        if let Some((len, code)) = matched {
            // Đảm bảo ranh giới gọn nếu trước đó là ký tự ASCII chữ/số.
            if let Some(prev) = out.chars().next_back() {
                if prev.is_ascii_alphanumeric() {
                    out.push(' ');
                }
            }
            out.push_str(code);
            i += len;
        } else {
            let ch = rest.chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Tự động đổi mã shortcode ngay trước dấu cách / xuống dòng vừa gõ (vd `"Chào :D "` → `"Chào 😄 "`).
/// Trả `None` nếu không có gì cần đổi (0 cấp phát thừa khi gõ chữ bình thường).
pub fn convert_trailing_shortcode(draft: &str) -> Option<String> {
    let last = draft.chars().next_back()?;
    if last != ' ' && last != '\n' {
        return None;
    }
    let body = &draft[..draft.len() - last.len_utf8()];
    if body.is_empty() {
        return None;
    }
    // Tách token cuối từ ranh giới khoảng trắng / emoji gần nhất.
    let mut tok_start = body.len();
    for (idx, ch) in body.char_indices().rev() {
        if ch.is_whitespace() || is_emoji_char(ch) {
            break;
        }
        tok_start = idx;
    }
    let token = &body[tok_start..];
    if token.is_empty() || token.len() > 24 {
        return None;
    }
    let prefix = &body[..tok_start];
    if !valid_left_boundary(prefix) {
        return None;
    }
    let uni = lookup_shortcode(token)?;
    let mut out = String::with_capacity(prefix.len() + uni.len() + last.len_utf8());
    out.push_str(prefix);
    out.push_str(&uni);
    out.push(last);
    Some(out)
}

/// Đổi mọi shortcode hợp lệ (có ranh giới từ hợp lệ) trước khi gửi tin — xử lý trường hợp
/// người dùng gõ `"ok :D"` rồi nhấn Enter ngay không gõ dấu cách cuối.
pub fn convert_all_shortcodes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut tok_start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if ch.is_whitespace() || is_emoji_char(ch) {
            if let Some(s) = tok_start.take() {
                let tok = &text[s..idx];
                if let Some(uni) = lookup_shortcode(tok) {
                    out.push_str(&uni);
                } else {
                    out.push_str(tok);
                }
            }
            out.push(ch);
        } else if tok_start.is_none() {
            tok_start = Some(idx);
        }
    }
    if let Some(s) = tok_start {
        let tok = &text[s..];
        if let Some(uni) = lookup_shortcode(tok) {
            out.push_str(&uni);
        } else {
            out.push_str(tok);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_zalo_emoticons_on_space_and_preserves_timestamps_and_urls() {
        assert_eq!(
            convert_trailing_shortcode("Chào bạn :D "),
            Some("Chào bạn 😄 ".to_string())
        );
        assert_eq!(
            convert_trailing_shortcode("Ôi :o "),
            Some("Ôi 😮 ".to_string())
        );
        assert_eq!(
            convert_trailing_shortcode("Haha :)) "),
            Some("Haha 😂 ".to_string())
        );
        assert_eq!(
            convert_trailing_shortcode("Yêu /-heart "),
            Some("Yêu ❤️ ".to_string())
        );
        // Kiểm tra ranh giới từ: KHÔNG đổi giờ giấc hay URL!
        assert_eq!(convert_trailing_shortcode("Hẹn 12:30 "), None);
        assert_eq!(convert_trailing_shortcode("https://zalo.me/abc:d "), None);
        assert_eq!(convert_trailing_shortcode("foo:bar "), None);
        // Chưa gõ dấu cách → chưa đổi để người dùng còn gõ tiếp `:))` từ `:)`.
        assert_eq!(convert_trailing_shortcode("Haha :)"), None);
    }

    #[test]
    fn converts_trailing_emoticon_on_send() {
        assert_eq!(convert_all_shortcodes("ok :D"), "ok 😄");
        assert_eq!(convert_all_shortcodes("Hẹn 12:30 nha :))"), "Hẹn 12:30 nha 😂");
        assert_eq!(convert_all_shortcodes("https://example.com:8080/a"), "https://example.com:8080/a");
    }

    #[test]
    fn converts_instant_shortcodes_without_space_and_upgrades_prefix_chain() {
        assert_eq!(convert_instant_shortcode("Ê :o"), Some("Ê 😮".to_string()));
        assert_eq!(convert_instant_shortcode("Hay :D"), Some("Hay 😄".to_string()));
        assert_eq!(convert_instant_shortcode("Chào :)"), Some("Chào 🙂".to_string()));
        // Gõ thêm `)` ngay sau `🙂` → nâng cấp lên 😂 (`:))`).
        assert_eq!(convert_instant_shortcode("Chào 🙂)"), Some("Chào 😂".to_string()));
        // Gõ thêm `(` ngay sau `🙁` → nâng cấp lên 😭 (`:((`).
        assert_eq!(convert_instant_shortcode("Buồn 🙁("), Some("Buồn 😭".to_string()));
        // Không đổi nhầm giờ giấc / URL.
        assert_eq!(convert_instant_shortcode("12:30"), None);
        assert_eq!(convert_instant_shortcode("https://zalo.me:8080"), None);
        // Wire emoticons khi gửi lên server Zalo.
        assert_eq!(to_zalo_wire_emoticons("Ê 😮 😄 😂 ❤️ 👍"), "Ê :o :D :)) /-heart /-strong");
    }
}
