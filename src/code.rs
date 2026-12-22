//! Verification / login code extraction from mail subject and body text.

use std::sync::LazyLock;

use regex::Regex;

const STRONG_ZH: &str = r"短信验证码|短信驗證碼|验证码|驗證碼|校验码|校驗碼|验证代码|驗證代碼|校验代码|校驗代碼|确认码|確認碼|确认代码|確認代碼|安全代码|安全碼|登录代码|登入代碼|登陆代码|登陸代碼|动态码|動態碼|动态密码|動態密碼|临时密码|臨時密碼|一次性密码|一次性密碼|一次性口令|激活码|激活碼|认证码|認證碼|验证编号|驗證編號";

const STRONG_EN: &str = r"verification\s*code|verify\s*code|verification\s*number|verification\s*pin|security\s*code|login\s*code|log[- ]?in\s*code|sign[- ]?in\s*code|signin\s*code|one[- ]?time\s*(?:code|password|pin|passcode)|confirmation\s*code|confirm\s*code|authentication\s*code|auth\s*code|access\s*code|passcode|pass\s*code|temporary\s*password|temp\s*password|2fa\s*code|mfa\s*code|two[- ]?factor\s*code|\botp\b";

/// Code shapes, in priority order: `G-123456`, `123 456` / `123-456`, digits, alphanumeric.
const CODE: &str = r"([A-Za-z]{1,3}-[0-9]{4,8}|[0-9]{3}[ -][0-9]{3}|[0-9]{4,8}|[A-Za-z0-9]{4,8})";

/// Strong keyword followed by a code: "验证码：123456", "verification code is 123456".
static RE_KEYWORD_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(
        r"(?i)(?:{STRONG_ZH}|{STRONG_EN})\s*(?:is|为|為|是|如下所示|如下)?\s*[:：#]?\s*[\(\[【]?\s*(?:is\s+)?{CODE}"
    );
    Regex::new(&pattern).expect("valid keyword-before regex")
});

/// Code followed by an English strong keyword: "123456 is your Google verification code".
static RE_CODE_BEFORE_EN: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(
        r"(?i)(?:^|[^A-Za-z0-9])([A-Za-z]{{1,3}}-[0-9]{{4,8}}|[0-9]{{4,8}}|[A-Za-z0-9]{{4,8}})\s+(?:is|as)\s+(?:(?:your|the|a|an)\s+)?(?:[A-Za-z0-9&.'’-]+\s+){{0,4}}(?:{STRONG_EN})\b"
    );
    Regex::new(&pattern).expect("valid code-before-en regex")
});

/// Code followed by a Chinese strong keyword: "123456 是您的验证码".
static RE_CODE_BEFORE_ZH: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(
        r"([A-Za-z]{{1,3}}-[0-9]{{4,8}}|[0-9]{{4,8}}|[A-Za-z0-9]{{4,8}})\s*(?:是|为|為|作为|作為)\s*(?:您的|你的|您|你)?\s*(?:[^\s，。,.!?；;：:]{{0,8}})?(?:{STRONG_ZH})"
    );
    Regex::new(&pattern).expect("valid code-before-zh regex")
});

/// Generic "code:" / "code is" / "pin:" (explicit separator).
static RE_GENERIC_STRICT: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(
        r"(?i)\b(?:code|pin|otp)\b(?:\s+(?:below|above|here))?\s*(?:is\s*)?[:：]\s*[\(\[【]?\s*{CODE}"
    );
    Regex::new(&pattern).expect("valid generic-strict regex")
});

/// Generic "code is 123456".
static RE_GENERIC_IS: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(r"(?i)\b(?:code|pin|otp)\b\s+is\s+[\(\[【]?\s*{CODE}");
    Regex::new(&pattern).expect("valid generic-is regex")
});

/// Generic "code 123456" / "code below 123456" / "enter code 123456".
static RE_GENERIC_LOOSE: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(
        r"(?i)\b(?:code|pin|otp)\b(?:\s+(?:below|above|here))?\s+{CODE}"
    );
    Regex::new(&pattern).expect("valid generic-loose regex")
});

/// "Here it is: 12345678" — only used when the subject already mentions a code
/// (e.g. GitHub's "Your GitHub launch code").
static RE_HERE_IT_IS: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(r"(?i)\bhere it is\s*[:：]?\s*{CODE}");
    Regex::new(&pattern).expect("valid here-it-is regex")
});

/// Subject words that suggest the mail carries a code.
static RE_SUBJECT_MENTIONS_CODE: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(r"(?i)(?:{STRONG_ZH}|{STRONG_EN}|\bcode\b|代码|代碼|口令)");
    Regex::new(&pattern).expect("valid subject-mentions-code regex")
});

/// Words that commonly precede a non-verification "code" (zip code, promo code, ...).
const EXCLUDED_PRECEDING_WORDS: &[&str] = &[
    "zip", "postal", "postcode", "promo", "promotion", "coupon", "discount", "referral", "refer",
    "area", "country", "region", "source", "error", "status", "return", "qr", "bar", "currency",
    "language", "tax", "product", "item", "order", "ticket", "invite", "invitation", "voucher",
    "gift", "share", "sharing", "color", "colour", "exit", "sort", "dial",
];

/// Normalize text before matching: full-width ASCII → half-width, drop invisible
/// format characters, collapse all whitespace runs into single spaces.
pub fn normalize_text(text: &str) -> String {
    // Decode HTML entities first so obfuscated codes (e.g. `12&#8203;34`) reassemble.
    let decoded = crate::htmltext::decode_entities(text);
    let text = decoded.as_str();
    let mut out = String::with_capacity(text.len());
    let mut last_space = true;
    for ch in text.chars() {
        let ch = match ch {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(ch as u32 - 0xFEE0).unwrap_or(ch),
            '\u{3000}' => ' ',
            '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{2060}' | '\u{FEFF}' | '\u{00AD}' => continue,
            other => other,
        };
        if ch.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    out.trim().to_string()
}

/// Extract the most likely verification code from a mail's subject and body.
pub fn extract_verification_code(subject: &str, body: &str) -> Option<String> {
    let subject_norm = normalize_text(subject);
    if let Some(code) = find_best(&subject_norm, false) {
        return Some(code);
    }
    let body_norm = normalize_text(body);
    let subject_mentions_code = RE_SUBJECT_MENTIONS_CODE.is_match(&subject_norm);
    find_best(&body_norm, subject_mentions_code)
}

#[derive(Debug)]
struct Candidate {
    tier: u8,
    score: u8,
    pos: usize,
    code: String,
}

fn find_best(text: &str, subject_mentions_code: bool) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let mut candidates: Vec<Candidate> = Vec::new();

    for caps in RE_KEYWORD_BEFORE.captures_iter(text) {
        consider(&mut candidates, text, &caps, 1, 1, false);
    }
    for caps in RE_CODE_BEFORE_EN.captures_iter(text) {
        consider(&mut candidates, text, &caps, 1, 1, false);
    }
    for caps in RE_CODE_BEFORE_ZH.captures_iter(text) {
        consider(&mut candidates, text, &caps, 1, 1, false);
    }
    for caps in RE_GENERIC_STRICT.captures_iter(text) {
        consider(&mut candidates, text, &caps, 1, 2, true);
    }
    for caps in RE_GENERIC_IS.captures_iter(text) {
        consider(&mut candidates, text, &caps, 1, 2, true);
    }
    for caps in RE_GENERIC_LOOSE.captures_iter(text) {
        consider(&mut candidates, text, &caps, 1, 3, true);
    }
    if subject_mentions_code {
        for caps in RE_HERE_IT_IS.captures_iter(text) {
            consider(&mut candidates, text, &caps, 1, 2, false);
        }
    }

    candidates.sort_by_key(|c| (c.tier, c.score, c.pos));
    candidates.into_iter().next().map(|c| c.code)
}

fn consider(
    out: &mut Vec<Candidate>,
    text: &str,
    caps: &regex::Captures<'_>,
    group: usize,
    tier: u8,
    generic: bool,
) {
    let Some(m) = caps.get(group) else {
        return;
    };
    let raw = m.as_str();
    let Some(code) = clean_code(raw) else {
        return;
    };
    if !after_ok(text, m.end(), raw) {
        return;
    }
    if generic {
        let whole = caps.get(0).map(|w| w.start()).unwrap_or(m.start());
        if !generic_context_ok(text, whole) {
            return;
        }
    }
    let Some(score) = score_code(&code, tier) else {
        return;
    };
    out.push(Candidate {
        tier,
        score,
        pos: m.start(),
        code,
    });
}

/// Normalize a captured token and reject tokens without digits.
fn clean_code(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    // "123 456" or "123-456" → "123456"
    if bytes.len() == 7
        && bytes[0..3].iter().all(u8::is_ascii_digit)
        && matches!(bytes[3], b' ' | b'-')
        && bytes[4..7].iter().all(u8::is_ascii_digit)
    {
        return Some(format!("{}{}", &raw[0..3], &raw[4..7]));
    }
    if !raw.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    if !raw
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return None;
    }
    Some(raw.to_string())
}

/// Validate what follows the captured code: it must not be part of a longer
/// number / identifier (e.g. "123456789", "1234-5678", "400-123-4567").
fn after_ok(text: &str, end: usize, raw: &str) -> bool {
    let rest = &text[end..];
    let mut chars = rest.chars();
    match chars.next() {
        None => true,
        Some(c) if c.is_ascii_alphanumeric() => false,
        Some(c) if c == '-' || c == '.' || c == ':' => {
            !matches!(chars.next(), Some(d) if d.is_ascii_digit())
        }
        Some(c) if c == ' ' && raw.contains(' ') => {
            !matches!(chars.next(), Some(d) if d.is_ascii_digit())
        }
        _ => true,
    }
}

fn generic_context_ok(text: &str, match_start: usize) -> bool {
    let prefix = text[..match_start].trim_end();
    let word: String = prefix
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>()
        .to_ascii_lowercase();
    if word.is_empty() {
        return true;
    }
    !EXCLUDED_PRECEDING_WORDS.contains(&word.as_str())
}

/// Returns a preference score (lower is better) or `None` if the code is implausible.
fn score_code(code: &str, tier: u8) -> Option<u8> {
    let digits_only = code.chars().all(|c| c.is_ascii_digit());
    if digits_only {
        let len = code.len();
        if !(4..=8).contains(&len) {
            return None;
        }
        if len == 4 && tier >= 2 && (code.starts_with("19") || code.starts_with("20")) {
            return None; // Looks like a year.
        }
        return Some(if len == 6 { 0 } else { 1 });
    }

    // "G-123456" style: short letter prefix, hyphen, digits.
    if let Some((prefix, digits)) = code.split_once('-') {
        if !prefix.is_empty()
            && prefix.len() <= 3
            && prefix.chars().all(|c| c.is_ascii_alphabetic())
            && (4..=8).contains(&digits.len())
            && digits.chars().all(|c| c.is_ascii_digit())
        {
            return Some(2);
        }
        return None;
    }

    let len = code.len();
    let has_letter = code.chars().any(|c| c.is_ascii_alphabetic());
    let has_digit = code.chars().any(|c| c.is_ascii_digit());
    if (4..=8).contains(&len) && has_letter && has_digit {
        Some(3)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code_of(subject: &str, body: &str) -> Option<String> {
        extract_verification_code(subject, body)
    }

    #[test]
    fn chinese_common_patterns() {
        assert_eq!(
            code_of("", "【某某科技】您的验证码是：482913，5分钟内有效。如非本人操作请忽略。"),
            Some("482913".into())
        );
        assert_eq!(code_of("", "尊敬的用户，验证码为 731904，请勿泄露。"), Some("731904".into()));
        assert_eq!(code_of("", "动态密码：A7K9P2（10分钟内有效）"), Some("A7K9P2".into()));
        assert_eq!(code_of("验证码 5566", ""), Some("5566".into()));
        assert_eq!(code_of("", "123456 是您的登录验证码"), Some("123456".into()));
        assert_eq!(code_of("", "您的校验码如下：908172"), Some("908172".into()));
        assert_eq!(code_of("", "验证码：【665544】"), Some("665544".into()));
        assert_eq!(code_of("", "验证码（１２３４５６）"), Some("123456".into()));
    }

    #[test]
    fn microsoft_style() {
        assert_eq!(
            code_of(
                "Microsoft account security code",
                "Please use the following security code for the Microsoft account a***@outlook.com. Security code: 123456"
            ),
            Some("123456".into())
        );
        assert_eq!(
            code_of("", "Use the code 778899 to sign in to your Microsoft account."),
            Some("778899".into())
        );
    }

    #[test]
    fn google_style_prefix_code() {
        assert_eq!(
            code_of("G-123456 is your Google verification code", "This code is valid for 10 minutes."),
            Some("G-123456".into())
        );
    }

    #[test]
    fn english_generic_code_patterns() {
        assert_eq!(
            code_of("Your GitHub launch code", "Here it is: 12345678"),
            Some("12345678".into())
        );
        assert_eq!(
            code_of("", "Your Apple ID Code is: 654321"),
            Some("654321".into())
        );
        assert_eq!(
            code_of("", "Login code: 4821. Don't share it with anyone."),
            Some("4821".into())
        );
        assert_eq!(
            code_of("", "Your one-time code is 884422"),
            Some("884422".into())
        );
        assert_eq!(
            code_of("", "Steam Guard code: ABC12"),
            Some("ABC12".into())
        );
        assert_eq!(
            code_of("", "Enter the code below: 991122"),
            Some("991122".into())
        );
        assert_eq!(
            code_of("", "Enter the confirmation code 4521 to continue"),
            Some("4521".into())
        );
    }

    #[test]
    fn code_with_separators() {
        assert_eq!(code_of("", "Your verification code is 123 456"), Some("123456".into()));
        assert_eq!(code_of("", "验证码：123-456"), Some("123456".into()));
    }

    #[test]
    fn zero_width_and_html_obfuscation() {
        assert_eq!(
            code_of("", "您的验证码：12\u{200B}34\u{200C}56"),
            Some("123456".into())
        );
        assert_eq!(code_of("", "验证码：123&#8203;456"), Some("123456".into()));
    }

    #[test]
    fn ignores_non_code_numbers() {
        // Phone number must not be split into a code.
        assert_eq!(code_of("", "客服电话 400-123-4567，验证码：908070"), Some("908070".into()));
        // Zip code / promo code are not verification codes.
        assert_eq!(code_of("", "Your zip code: 100080"), None);
        assert_eq!(code_of("", "Use promo code: SAVE2026 at checkout"), None);
        // Expiry text without a code.
        assert_eq!(code_of("", "Your verification code expires in 10 minutes."), None);
        // Long numbers are not codes.
        assert_eq!(code_of("", "Order number: 1234567890123"), None);
        // Year-like number after generic "code".
        assert_eq!(code_of("", "The error code: 2024"), None);
    }

    #[test]
    fn prefers_six_digit_codes() {
        let body = "Reference: 2026. Your verification code is 778899. Support code: 1234.";
        assert_eq!(code_of("", body), Some("778899".into()));
    }

    #[test]
    fn subject_takes_precedence() {
        assert_eq!(
            code_of("Your code is 112233", "Some other text with verification code 998877"),
            Some("112233".into())
        );
    }

    #[test]
    fn github_launch_code_8_digits() {
        let body = "Here's your GitHub launch code!\n\nContinue signing up for GitHub by entering the code below:\n\n92674488\n\nYou can enter it by visiting the link below:\n\nhttps://github.com/account_verifications?verification=88333392-79a1-4c12-8348-64bfebd2df8c&via_launch_code_email=true\n";
        assert_eq!(
            code_of("🚀 Your GitHub launch code", body),
            Some("92674488".into())
        );
    }

    #[test]
    fn no_code_returns_none() {
        assert_eq!(code_of("Weekly newsletter", "Hello, here are this week's articles."), None);
        assert_eq!(code_of("", ""), None);
    }
}
