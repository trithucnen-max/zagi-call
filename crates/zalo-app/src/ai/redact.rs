//! Pure-Rust Vietnamese PII redactor (zero regex-engine overhead, preserves NFC/NFD diacritics).
//!
//! Redacts Vietnamese phone numbers, email addresses, OTP codes, and bank account numbers
//! before chat text is sent to any AI provider.

use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct RedactionMap {
    pub replacements: HashMap<String, String>,
    phone_seq: usize,
    email_seq: usize,
    otp_seq: usize,
    bank_seq: usize,
}

impl RedactionMap {
    fn next_token(&mut self, kind: &str, original: &str) -> String {
        for (tok, val) in &self.replacements {
            if val == original {
                return tok.clone();
            }
        }
        let seq = match kind {
            "PHONE" => {
                self.phone_seq += 1;
                self.phone_seq
            }
            "EMAIL" => {
                self.email_seq += 1;
                self.email_seq
            }
            "OTP" => {
                self.otp_seq += 1;
                self.otp_seq
            }
            _ => {
                self.bank_seq += 1;
                self.bank_seq
            }
        };
        let token = format!("[{kind}_{seq}]");
        self.replacements.insert(token.clone(), original.to_string());
        token
    }

    /// Redacts sensitive PII tokens from `input` while keeping Vietnamese text intact.
    pub fn redact(&mut self, input: &str) -> String {
        let step1 = self.redact_emails(input);
        let step2 = self.redact_phones(&step1);
        let step3 = self.redact_contextual_numbers(&step2);
        step3
    }

    fn redact_emails(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut idx = 0;
        let bytes = text.as_bytes();
        while idx < bytes.len() {
            if let Some(at_rel) = text[idx..].find('@') {
                let at = idx + at_rel;
                // Expand left for local part
                let mut left = at;
                while left > idx && is_email_local(bytes[left - 1]) {
                    left -= 1;
                }
                // Expand right for domain
                let mut right = at + 1;
                while right < bytes.len() && is_email_domain(bytes[right]) {
                    right += 1;
                }
                while right > at + 1 && bytes[right - 1] == b'.' {
                    right -= 1;
                }
                let local = &text[left..at];
                let domain = &text[at + 1..right];
                if !local.is_empty() && domain.contains('.') && domain.len() >= 4 {
                    out.push_str(&text[idx..left]);
                    let token = self.next_token("EMAIL", &text[left..right]);
                    out.push_str(&token);
                    idx = right;
                } else {
                    out.push_str(&text[idx..=at]);
                    idx = at + 1;
                }
            } else {
                out.push_str(&text[idx..]);
                break;
            }
        }
        out
    }

    fn redact_phones(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            // Match Vietnamese phone start: `+84`, `84` (preceded by non-digit), or `0` (preceded by non-digit)
            let prev_is_alnum = i > 0 && (bytes[i - 1].is_ascii_alphanumeric());
            if !prev_is_alnum && (bytes[i] == b'+' || bytes[i] == b'0' || bytes[i] == b'8') {
                if let Some((end, digits)) = scan_vn_phone(bytes, i) {
                    if is_valid_vn_phone_digits(&digits) {
                        let token = self.next_token("PHONE", &text[i..end]);
                        out.push_str(&token);
                        i = end;
                        continue;
                    }
                }
            }
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }

    fn redact_contextual_numbers(&mut self, text: &str) -> String {
        let lower = text.to_lowercase();
        let has_otp_ctx = contains_any(&lower, &["otp", "mã xác thực", "mã xác nhận", "ma xac thuc", "verification code", "pin"]);
        let has_bank_ctx = contains_any(
            &lower,
            &[
                "stk", "số tài khoản", "so tai khoan", "tài khoản", "tai khoan", "chuyển khoản",
                "chuyen khoan", "vietcombank", "vcb", "techcombank", "tcb", "mb bank", "mbbank",
                "acb", "bidv", "tpbank", "vpbank", "agribank", "vietinbank", "sacombank",
            ],
        );
        if !has_otp_ctx && !has_bank_ctx {
            return text.to_string();
        }

        let mut out = String::with_capacity(text.len());
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let run = &text[start..i];
                let len = run.len();
                let inside_bracket = start > 0 && bytes[start - 1] == b'_';
                if !inside_bracket && has_bank_ctx && (8..=16).contains(&len) {
                    let token = self.next_token("BANK", run);
                    out.push_str(&token);
                } else if !inside_bracket && has_otp_ctx && (4..=8).contains(&len) {
                    let token = self.next_token("OTP", run);
                    out.push_str(&token);
                } else {
                    out.push_str(run);
                }
            } else {
                let ch = text[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out
    }
}

fn is_email_local(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')
}

fn scan_vn_phone(bytes: &[u8], start: usize) -> Option<(usize, String)> {
    let mut i = start;
    let mut digits = String::new();
    if bytes[i] == b'+' {
        i += 1;
    }
    let mut last_digit_end = start;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            digits.push(b as char);
            i += 1;
            last_digit_end = i;
            if digits.len() > 13 {
                return None;
            }
        } else if matches!(b, b' ' | b'.' | b'-') && !digits.is_empty() {
            i += 1;
        } else {
            break;
        }
    }
    if last_digit_end < bytes.len() && bytes[last_digit_end].is_ascii_alphanumeric() {
        return None;
    }
    Some((last_digit_end, digits))
}

fn is_valid_vn_phone_digits(digits: &str) -> bool {
    // 0[3|5|7|8|9]xxxxxxxx (10 digits) or 84[3|5|7|8|9]xxxxxxxx (11 digits)
    let b = digits.as_bytes();
    if b.len() == 10 && b[0] == b'0' && matches!(b[1], b'3' | b'5' | b'7' | b'8' | b'9' | b'2') {
        return true;
    }
    if b.len() == 11
        && b[0] == b'8'
        && b[1] == b'4'
        && matches!(b[2], b'3' | b'5' | b'7' | b'8' | b'9' | b'2')
    {
        return true;
    }
    false
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}
