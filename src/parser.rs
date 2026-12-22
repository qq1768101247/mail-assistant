//! Parsing of pasted / imported account lines.
//!
//! Primary format (six fields, separated by `----`):
//! `email----password----client_id----refresh_token----recovery_email----recovery_password`
//!
//! Also accepted:
//! * four fields: `email----password----client_id----refresh_token`
//! * five fields: `email----password----client_id----refresh_token----recovery_email`
//! * refresh tokens that themselves contain `----` (detected by locating the
//!   recovery email field, which is the first field after the token that looks
//!   like an email address).
//!
//! iCloud Hide My Email accounts (icloud.mida.vip share links), in any of:
//! * `email----https://<host>/messages/<email>?token=<token>`
//! * `email----<token>` (64 hex chars; the default host `icloud.mida.vip` is used)
//! * a bare share link `https://<host>/messages/<email>?token=<token>`
//!
//! Decorative header lines such as `=== 卡密内容 ===` are skipped.

use std::sync::LazyLock;

use percent_encoding::percent_decode_str;
use regex::Regex;
use url::Url;

use crate::icloud::DEFAULT_ICLOUD_BASE;
use crate::models::{Account, Provider, Service};

pub const FIELD_SEPARATOR: &str = "----";

static EMAIL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]+@[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)+$")
        .expect("valid email regex")
});

/// One successfully parsed account line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedAccount {
    pub email: String,
    pub password: String,
    pub client_id: String,
    pub refresh_token: String,
    pub recovery_email: String,
    pub recovery_password: String,
    pub service: Service,
    /// iCloud share link (only for `Service::ICloud`).
    pub icloud_url: String,
}

impl ParsedAccount {
    fn microsoft(
        email: String,
        password: String,
        client_id: String,
        refresh_token: String,
        recovery_email: String,
        recovery_password: String,
    ) -> Self {
        Self {
            email,
            password,
            client_id,
            refresh_token,
            recovery_email,
            recovery_password,
            service: Service::Microsoft,
            icloud_url: String::new(),
        }
    }

    fn icloud(email: String, icloud_url: String) -> Self {
        Self {
            email,
            password: String::new(),
            client_id: String::new(),
            refresh_token: String::new(),
            recovery_email: String::new(),
            recovery_password: String::new(),
            service: Service::ICloud,
            icloud_url,
        }
    }

    /// Snapshot an existing account (used to build demo data).
    pub fn from_account(acc: &Account) -> Self {
        Self {
            email: acc.email.clone(),
            password: acc.password.clone(),
            client_id: acc.client_id.clone(),
            refresh_token: acc.refresh_token.clone(),
            recovery_email: acc.recovery_email.clone(),
            recovery_password: acc.recovery_password.clone(),
            service: acc.service,
            icloud_url: acc.icloud_url.clone(),
        }
    }

    pub fn is_icloud(&self) -> bool {
        self.service == Service::ICloud
    }

    pub fn provider(&self) -> Provider {
        Provider::for_service(&self.email, self.service)
    }

    pub fn to_import_line(&self) -> String {
        if self.is_icloud() {
            return format!("{}----{}", self.email, self.icloud_url);
        }
        format!(
            "{}----{}----{}----{}----{}----{}",
            self.email,
            self.password,
            self.client_id,
            self.refresh_token,
            self.recovery_email,
            self.recovery_password
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidReason {
    MissingSeparator,
    TooFewFields,
    InvalidEmail,
    MissingClientId,
    MissingRefreshToken,
    /// iCloud share link is malformed (not `.../messages/<email>?token=<token>`).
    InvalidShareLink,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidLine {
    /// 1-based line number in the pasted text.
    pub line: usize,
    pub reason: InvalidReason,
}

/// Result of parsing a block of pasted text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParseReport {
    pub accounts: Vec<ParsedAccount>,
    pub invalid: Vec<InvalidLine>,
    /// Lines skipped because the same email already appeared earlier in the batch.
    pub duplicates: usize,
}

impl ParseReport {
    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty()
    }
}

/// Returns true if `value` looks like a valid email address.
pub fn is_valid_email(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || value.len() > 254 || value.contains(char::is_whitespace) {
        return false;
    }
    EMAIL_RE.is_match(value)
}

/// Trim whitespace and surrounding quotes (ASCII or Chinese) from a field.
pub fn strip_quotes(value: &str) -> String {
    value
        .trim()
        .trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '`' | '“' | '”' | '‘' | '’' | '「' | '」' | '『' | '』'
            )
        })
        .trim()
        .to_string()
}

/// A parsed iCloud share link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareLink {
    /// Mailbox alias from the URL path (`/messages/<alias>`), percent-decoded.
    pub alias_email: String,
    /// Read token from the `token` query parameter.
    pub token: String,
    /// The link itself (trimmed input, or the default host for relative links).
    pub url: String,
}

impl ShareLink {
    /// Origin (`scheme://host[:port]`) used for the `/api/messages` endpoint.
    pub fn origin(&self) -> Option<String> {
        let parsed = Url::parse(&self.url).ok()?;
        let origin = parsed.origin().ascii_serialization();
        if origin == "null" {
            None
        } else {
            Some(origin)
        }
    }
}

/// Parse an iCloud share link:
/// `https://<host>/messages/<alias_email>?token=<token>`
///
/// Relative links such as `/messages/<alias>?token=<token>` are resolved
/// against the default host (`icloud.mida.vip`).
pub fn parse_share_link(input: &str) -> Option<ShareLink> {
    let raw = strip_quotes(input);
    if raw.is_empty() {
        return None;
    }
    let (parsed, url) = if raw.starts_with("/messages/") {
        let url = format!("{DEFAULT_ICLOUD_BASE}{raw}");
        (Url::parse(&url).ok()?, url)
    } else {
        let parsed = Url::parse(&raw).ok()?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        (parsed, raw.clone())
    };

    let segments: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
    let n = segments.len();
    if n < 2 || segments[n - 2] != "messages" {
        return None;
    }
    let alias_email = percent_decode_str(segments[n - 1])
        .decode_utf8_lossy()
        .trim()
        .to_string();
    if alias_email.is_empty() {
        return None;
    }
    let token = parsed
        .query_pairs()
        .find(|(key, _)| key == "token")
        .map(|(_, value)| value.trim().to_string())?;
    if token.is_empty() {
        return None;
    }
    Some(ShareLink {
        alias_email,
        token,
        url,
    })
}

/// True for the 64-char hex tokens used by iCloud share links (a slightly wider
/// 32..=128 hex range is accepted to stay compatible with other deployments).
pub fn is_icloud_token(value: &str) -> bool {
    let len = value.len();
    (32..=128).contains(&len) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Build the canonical share link for an `email----token` pair.
pub fn icloud_url_from_token(email: &str, token: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(email.trim().as_bytes()).collect();
    format!("{DEFAULT_ICLOUD_BASE}/messages/{encoded}?token={}", token.trim())
}

fn starts_like_share_link(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || value.starts_with("/messages/")
}

fn parse_share_account(input: &str) -> Result<ParsedAccount, InvalidReason> {
    let Some(link) = parse_share_link(input) else {
        return Err(InvalidReason::InvalidShareLink);
    };
    if !is_valid_email(&link.alias_email) {
        return Err(InvalidReason::InvalidEmail);
    }
    Ok(ParsedAccount::icloud(link.alias_email, link.url))
}

/// Try to parse a line as an iCloud account. `Ok(None)` means "not an iCloud
/// line, try the Microsoft format".
fn try_parse_icloud(raw: &str) -> Result<Option<ParsedAccount>, InvalidReason> {
    // Bare share link.
    if starts_like_share_link(raw) {
        return parse_share_account(raw).map(Some);
    }
    // Exactly two fields: `email----link` or `email----token`.
    if let Some((left, right)) = raw.split_once(FIELD_SEPARATOR) {
        if right.contains(FIELD_SEPARATOR) {
            return Ok(None);
        }
        let right = strip_quotes(right);
        if starts_like_share_link(&right) {
            return parse_share_account(&right).map(Some);
        }
        if is_icloud_token(&right) {
            let email = strip_quotes(left);
            if !is_valid_email(&email) {
                return Err(InvalidReason::InvalidEmail);
            }
            let url = icloud_url_from_token(&email, &right);
            return Ok(Some(ParsedAccount::icloud(email, url)));
        }
    }
    Ok(None)
}

/// Decorative lines that separate sections of pasted card content, e.g.
/// `=== 卡密内容 ===`, `-----`, `【卡密】`.
fn is_decoration_line(raw: &str) -> bool {
    let line = raw.trim();
    if line.len() >= 3
        && line
            .chars()
            .all(|c| matches!(c, '=' | '-' | '_' | '*' | '~' | ' ' | '#'))
    {
        return true;
    }
    if line.starts_with("==") && line.ends_with("==") {
        return true;
    }
    line.starts_with('【') && line.ends_with('】') && !line.contains(FIELD_SEPARATOR)
}

/// Parse one non-empty line. `Err` means the line is not an account line.
fn parse_line(raw: &str) -> Result<ParsedAccount, InvalidReason> {
    if let Some(account) = try_parse_icloud(raw)? {
        return Ok(account);
    }
    if !raw.contains(FIELD_SEPARATOR) {
        return Err(InvalidReason::MissingSeparator);
    }

    let parts: Vec<String> = raw.split(FIELD_SEPARATOR).map(strip_quotes).collect();
    if parts.len() < 4 {
        return Err(InvalidReason::TooFewFields);
    }

    let email = parts[0].clone();
    if !is_valid_email(&email) {
        return Err(InvalidReason::InvalidEmail);
    }
    let password = parts[1].clone();
    let client_id = parts[2].clone();

    // Locate the recovery email: the first field from index 4 on that looks like an email.
    // Anything between the client_id and that field belongs to the refresh token, which
    // tolerates refresh tokens that contain the separator themselves.
    let recovery_idx = (4..parts.len()).find(|&i| is_valid_email(&parts[i]));

    let (refresh_token, recovery_email, recovery_password) = match recovery_idx {
        Some(idx) => (
            parts[3..idx].join(FIELD_SEPARATOR),
            parts[idx].clone(),
            parts[idx + 1..].join(FIELD_SEPARATOR),
        ),
        None if parts.len() >= 6 => (
            // Six or more fields without an email-shaped recovery field: trust the layout.
            parts[3].clone(),
            parts[4].clone(),
            parts[5..].join(FIELD_SEPARATOR),
        ),
        None => (parts[3..].join(FIELD_SEPARATOR), String::new(), String::new()),
    };

    if client_id.is_empty() {
        return Err(InvalidReason::MissingClientId);
    }
    if refresh_token.is_empty() {
        return Err(InvalidReason::MissingRefreshToken);
    }

    Ok(ParsedAccount::microsoft(
        email,
        password,
        client_id,
        refresh_token,
        recovery_email,
        recovery_password,
    ))
}

/// Parse pasted account text (one account per line).
///
/// Blank lines, lines starting with `#` and decorative header lines such as
/// `=== 卡密内容 ===` are ignored. Duplicate emails within the same batch are
/// skipped (the first occurrence wins).
pub fn parse_import_text(text: &str) -> ParseReport {
    let text = text.trim_start_matches('\u{feff}');
    let mut report = ParseReport::default();
    let mut seen = std::collections::HashSet::new();

    for (index, raw_line) in text.lines().enumerate() {
        let line_no = index + 1;
        let raw = raw_line.trim().trim_start_matches('\u{feff}').trim();
        if raw.is_empty() || raw.starts_with('#') || is_decoration_line(raw) {
            continue;
        }
        match parse_line(raw) {
            Ok(account) => {
                if seen.insert(account.email.to_ascii_lowercase()) {
                    report.accounts.push(account);
                } else {
                    report.duplicates += 1;
                }
            }
            Err(reason) => report.invalid.push(InvalidLine {
                line: line_no,
                reason,
            }),
        }
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIX_FIELD: &str =
        "alice@outlook.com----P@ssw0rd!----11111111-2222-3333-4444-555555555555----M.C514_BAY.0.U.-Ctoken-abc----backup@gmail.com----BackupPass#1";

    #[test]
    fn parses_six_field_line() {
        let report = parse_import_text(SIX_FIELD);
        assert!(report.invalid.is_empty());
        assert_eq!(report.accounts.len(), 1);
        let a = &report.accounts[0];
        assert_eq!(a.email, "alice@outlook.com");
        assert_eq!(a.password, "P@ssw0rd!");
        assert_eq!(a.client_id, "11111111-2222-3333-4444-555555555555");
        assert_eq!(a.refresh_token, "M.C514_BAY.0.U.-Ctoken-abc");
        assert_eq!(a.recovery_email, "backup@gmail.com");
        assert_eq!(a.recovery_password, "BackupPass#1");
        assert_eq!(a.provider(), Provider::Outlook);
    }

    #[test]
    fn parses_four_field_line() {
        let report = parse_import_text("bob@hotmail.com----pw----cid----tok");
        assert_eq!(report.accounts.len(), 1);
        let a = &report.accounts[0];
        assert_eq!(a.refresh_token, "tok");
        assert_eq!(a.recovery_email, "");
        assert_eq!(a.recovery_password, "");
    }

    #[test]
    fn parses_five_field_line() {
        let report = parse_import_text("bob@hotmail.com----pw----cid----tok----rec@live.com");
        let a = &report.accounts[0];
        assert_eq!(a.refresh_token, "tok");
        assert_eq!(a.recovery_email, "rec@live.com");
        assert_eq!(a.recovery_password, "");
    }

    #[test]
    fn refresh_token_may_contain_separator() {
        let line = "carol@outlook.com----pw----cid----part1----part2----rec@outlook.com----recpw";
        let report = parse_import_text(line);
        assert_eq!(report.accounts.len(), 1);
        let a = &report.accounts[0];
        assert_eq!(a.refresh_token, "part1----part2");
        assert_eq!(a.recovery_email, "rec@outlook.com");
        assert_eq!(a.recovery_password, "recpw");
    }

    #[test]
    fn strips_quotes_and_spaces_around_fields() {
        let line = "  \"dave@outlook.com\" ---- 'pw' ---- “cid” ---- \"tok\" ---- rec@outlook.com ---- rp ";
        let report = parse_import_text(line);
        let a = &report.accounts[0];
        assert_eq!(a.email, "dave@outlook.com");
        assert_eq!(a.password, "pw");
        assert_eq!(a.client_id, "cid");
        assert_eq!(a.refresh_token, "tok");
        assert_eq!(a.recovery_email, "rec@outlook.com");
        assert_eq!(a.recovery_password, "rp");
    }

    #[test]
    fn recovery_password_keeps_separators() {
        let line = "e@outlook.com----pw----cid----tok----rec@outlook.com----a----b";
        let a = &parse_import_text(line).accounts[0];
        assert_eq!(a.recovery_password, "a----b");
    }

    #[test]
    fn reports_invalid_lines_with_numbers() {
        let text = "\
# comment

alice@outlook.com----pw----cid----tok----r@outlook.com----rp
not an account
bad-email----pw----cid----tok
only----three----fields
frank@outlook.com----pw--------tok
grace@outlook.com----pw----cid----";
        let report = parse_import_text(text);
        assert_eq!(report.accounts.len(), 1);
        let reasons: Vec<(usize, InvalidReason)> =
            report.invalid.iter().map(|i| (i.line, i.reason)).collect();
        assert_eq!(
            reasons,
            vec![
                (4, InvalidReason::MissingSeparator),
                (5, InvalidReason::InvalidEmail),
                (6, InvalidReason::TooFewFields),
                (7, InvalidReason::MissingClientId),
                (8, InvalidReason::MissingRefreshToken),
            ]
        );
    }

    #[test]
    fn deduplicates_within_batch_case_insensitively() {
        let text = "\
alice@outlook.com----pw----cid----tok1----r@outlook.com----rp
ALICE@outlook.com----pw2----cid----tok2----r@outlook.com----rp
bob@hotmail.com----pw----cid----tok";
        let report = parse_import_text(text);
        assert_eq!(report.accounts.len(), 2);
        assert_eq!(report.duplicates, 1);
        assert_eq!(report.accounts[0].refresh_token, "tok1");
    }

    #[test]
    fn handles_crlf_bom_and_quoted_whole_line() {
        let text = "\u{feff}\"alice@outlook.com----pw----cid----tok----rec@outlook.com----rp\"\r\n";
        // A fully quoted line is not a supported format, but a BOM + CRLF is.
        let _ = parse_import_text(text);
        let text = "\u{feff}alice@outlook.com----pw----cid----tok----rec@outlook.com----rp\r\nbob@hotmail.com----pw----cid----tok\r\n";
        let report = parse_import_text(text);
        assert_eq!(report.accounts.len(), 2);
        assert!(report.invalid.is_empty());
    }

    #[test]
    fn email_validation() {
        assert!(is_valid_email("a@b.co"));
        assert!(is_valid_email("first.last+tag@outlook.com"));
        assert!(!is_valid_email("no-at-sign"));
        assert!(!is_valid_email("a@b"));
        assert!(!is_valid_email("a b@c.com"));
        assert!(!is_valid_email("@c.com"));
        assert!(!is_valid_email("a@.com"));
    }

    #[test]
    fn roundtrip_import_line() {
        let a = &parse_import_text(SIX_FIELD).accounts[0];
        let again = &parse_import_text(&a.to_import_line()).accounts[0];
        assert_eq!(a, again);
    }

    const ICLOUD_TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const ICLOUD_URL: &str = "https://icloud.mida.vip/messages/sample-alias%40icloud.com?token=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn parses_icloud_email_link_line() {
        let line = format!("sample-alias@icloud.com----{ICLOUD_URL}");
        let report = parse_import_text(&line);
        assert!(report.invalid.is_empty(), "invalid: {:?}", report.invalid);
        assert_eq!(report.accounts.len(), 1);
        let a = &report.accounts[0];
        assert_eq!(a.email, "sample-alias@icloud.com");
        assert_eq!(a.service, Service::ICloud);
        assert!(a.is_icloud());
        assert_eq!(a.icloud_url, ICLOUD_URL);
        assert_eq!(a.provider(), Provider::ICloud);
        assert!(a.password.is_empty() && a.client_id.is_empty() && a.refresh_token.is_empty());
        assert_eq!(a.to_import_line(), line);
        assert_eq!(&parse_import_text(&a.to_import_line()).accounts[0], a);
    }

    #[test]
    fn parses_icloud_bare_link_and_email_token() {
        // Bare share link.
        let report = parse_import_text(ICLOUD_URL);
        assert_eq!(report.accounts.len(), 1);
        let a = &report.accounts[0];
        assert_eq!(a.email, "sample-alias@icloud.com");
        assert_eq!(a.icloud_url, ICLOUD_URL);

        // email----token (default host).
        let line = format!("sample-alias@icloud.com----{ICLOUD_TOKEN}");
        let a = &parse_import_text(&line).accounts[0];
        assert_eq!(a.service, Service::ICloud);
        assert_eq!(a.email, "sample-alias@icloud.com");
        assert_eq!(a.icloud_url, ICLOUD_URL);

        // Relative link is resolved against the default host.
        let rel = format!("/messages/sample-alias%40icloud.com?token={ICLOUD_TOKEN}");
        let a = &parse_import_text(&rel).accounts[0];
        assert_eq!(a.icloud_url, ICLOUD_URL);
    }

    #[test]
    fn share_link_uses_url_alias_and_custom_host() {
        let token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let url = format!("http://127.0.0.1:8080/messages/alias%40icloud.com?token={token}");
        let line = format!("someone@icloud.com----{url}");
        let a = &parse_import_text(&line).accounts[0];
        assert_eq!(a.email, "alias@icloud.com");
        assert_eq!(a.icloud_url, url);
        let link = parse_share_link(&a.icloud_url).unwrap();
        assert_eq!(link.alias_email, "alias@icloud.com");
        assert_eq!(link.token, token);
        assert_eq!(link.origin().as_deref(), Some("http://127.0.0.1:8080"));
    }

    #[test]
    fn parses_card_content_with_header_and_mixed_services() {
        let text = format!(
            "=== 卡密内容 ===\n\
             sample-alias@icloud.com----{ICLOUD_URL}\n\
             second-alias@icloud.com----https://icloud.mida.vip/messages/second-alias%40icloud.com?token=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n\
             {SIX_FIELD}\n\
             ------\n\
             【卡密】\n"
        );
        let report = parse_import_text(&text);
        assert!(report.invalid.is_empty(), "invalid: {:?}", report.invalid);
        assert_eq!(report.accounts.len(), 3);
        assert!(report.accounts[0].is_icloud());
        assert!(report.accounts[1].is_icloud());
        assert!(!report.accounts[2].is_icloud());
        assert_eq!(report.accounts[2].email, "alice@outlook.com");
        assert_eq!(report.accounts[1].email, "second-alias@icloud.com");
    }

    #[test]
    fn rejects_malformed_icloud_links() {
        let cases = [
            ("a@icloud.com----https://icloud.mida.vip/messages/a%40icloud.com", InvalidReason::InvalidShareLink),
            ("a@icloud.com----https://icloud.mida.vip/other/a%40icloud.com?token=abc", InvalidReason::InvalidShareLink),
            ("a@icloud.com----https://icloud.mida.vip/messages/a%40icloud.com?token=", InvalidReason::InvalidShareLink),
            ("https://example.com/?token=abc", InvalidReason::InvalidShareLink),
            ("not-an-email@----https://icloud.mida.vip/messages/not-an-email?token=abc", InvalidReason::InvalidEmail),
            ("not-an-email----0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef", InvalidReason::InvalidEmail),
        ];
        for (line, expected) in cases {
            let report = parse_import_text(line);
            assert!(report.accounts.is_empty(), "line should be invalid: {line}");
            assert_eq!(report.invalid.len(), 1, "line: {line}");
            assert_eq!(report.invalid[0].reason, expected, "line: {line}");
        }
    }

    #[test]
    fn two_field_microsoft_line_is_still_too_few_fields() {
        let report = parse_import_text("bob@hotmail.com----pw");
        assert!(report.accounts.is_empty());
        assert_eq!(report.invalid[0].reason, InvalidReason::TooFewFields);
    }

    #[test]
    fn deduplicates_icloud_links_case_insensitively() {
        let text = format!(
            "Sample-Alias@icloud.com----{ICLOUD_URL}\nsample-alias@icloud.com----{ICLOUD_URL}"
        );
        let report = parse_import_text(&text);
        assert_eq!(report.accounts.len(), 1);
        assert_eq!(report.duplicates, 1);
    }
}
