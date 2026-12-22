//! iCloud Hide My Email support through the public share-link API
//! (`GET /api/messages`, documented at <https://icloud.mida.vip/docs>).
//!
//! Accounts are described by a share link
//! `https://<host>/messages/<alias_email>?token=<token>`. The link's origin is
//! used as the API host:
//!
//! ```text
//! GET {origin}/api/messages?alias_email=<email>&token=<token>&range=all
//! ```
//!
//! Successful responses look like:
//!
//! ```json
//! {
//!   "ok": true,
//!   "data": {
//!     "aliasEmail": "...", "expiresAt": "...", "shareStatus": "active",
//!     "notices": [{"level": "info", "message": "..."}],
//!     "emails": [{ "id": 1, "fromName": "...", "subject": "...",
//!                  "textContent": "...", "htmlContent": "...",
//!                  "receivedAt": "...", "hasAttachments": false,
//!                  "verificationCode": null, ... }],
//!     "checkedAt": "..."
//!   },
//!   "meta": {"requestId": "...", "timestamp": "..."}
//! }
//! ```
//!
//! Errors use `{"ok": false, "error": {"code": "...", "message": "..."}}`;
//! HTTP 401 (`UNAUTHORIZED`) means the share link is invalid, revoked or
//! expired. Expired shares still return 200 with historical mail plus a notice.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::api::{ApiError, FetchResult};
use crate::code::extract_verification_code;
use crate::htmltext::html_to_text;
use crate::models::{Account, ErrorKind, Mail, MailFolder};
use crate::parser::parse_share_link;

/// Default share-link host used for `email----token` imports and relative links.
pub const DEFAULT_ICLOUD_BASE: &str = "https://icloud.mida.vip";
/// Profile identifier stored on iCloud accounts after a successful fetch.
pub const ICLOUD_PROFILE_ID: &str = "icloud";

#[derive(Deserialize, Default)]
#[serde(default)]
struct Envelope {
    ok: bool,
    data: Option<Data>,
    error: Option<ApiErrorBody>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ApiErrorBody {
    code: String,
    message: String,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Data {
    #[allow(dead_code)]
    alias_email: String,
    #[allow(dead_code)]
    expires_at: Option<String>,
    share_status: Option<String>,
    notices: Vec<Notice>,
    emails: Vec<RawEmail>,
    #[allow(dead_code)]
    checked_at: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Notice {
    #[allow(dead_code)]
    level: String,
    message: String,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
#[allow(dead_code)]
struct RawEmail {
    id: serde_json::Value,
    alias_email_id: serde_json::Value,
    forward_mailbox: Option<String>,
    from_name: Option<String>,
    from_address: Option<String>,
    to_name: Option<String>,
    to_address: Option<String>,
    subject: Option<String>,
    text_content: Option<String>,
    html_content: Option<String>,
    message_id: Option<String>,
    received_at: Option<String>,
    has_attachments: Option<bool>,
    hop_delay_ms: Option<i64>,
    created_at: Option<String>,
    updated_at: Option<String>,
    deleted_at: Option<String>,
    verification_code: Option<String>,
}

/// Fetch messages for an iCloud account via its share link.
///
/// `range=all` is requested (the API has no pagination) and the newest `top`
/// messages are returned, matching the "latest one / N mails" behaviour of the
/// Microsoft fetcher. All iCloud messages are reported as `MailFolder::Inbox`.
pub fn fetch_icloud(
    http: &reqwest::blocking::Client,
    account: &Account,
    top: usize,
) -> Result<FetchResult, ApiError> {
    let top = top.clamp(1, 100);
    let Some(link) = parse_share_link(&account.icloud_url) else {
        return Err(ApiError::new(
            ErrorKind::ShareInvalid,
            "iCloud share link is missing or invalid",
            true,
        ));
    };
    let Some(origin) = link.origin() else {
        return Err(ApiError::new(
            ErrorKind::ShareInvalid,
            "iCloud share link has no usable origin",
            true,
        ));
    };
    let endpoint = format!("{origin}/api/messages");
    let alias_email = {
        let email = account.email.trim();
        if email.is_empty() {
            link.alias_email.as_str()
        } else {
            email
        }
    };

    let response = http
        .get(&endpoint)
        .header("Accept", "application/json")
        .query(&[
            ("alias_email", alias_email),
            ("token", link.token.as_str()),
            ("range", "all"),
        ])
        .send()
        .map_err(|err| ApiError::new(ErrorKind::Network, format!("iCloud request failed: {err}"), true))?;
    let status = response.status().as_u16();
    let body = response
        .text()
        .map_err(|err| ApiError::new(ErrorKind::Network, format!("iCloud response read failed: {err}"), true))?;
    parse_messages_response(status, &body, top)
}

fn parse_messages_response(status: u16, body: &str, top: usize) -> Result<FetchResult, ApiError> {
    let success = (200..300).contains(&status);
    let Some(envelope) = serde_json::from_str::<Envelope>(body).ok() else {
        return if success {
            Err(ApiError::new(
                ErrorKind::Parse,
                "iCloud response is not valid JSON",
                true,
            ))
        } else {
            Err(ApiError::new(
                ErrorKind::Api,
                format!("HTTP {status}: {}", truncate_chars(body.trim(), 300)),
                true,
            ))
        };
    };

    if !success || !envelope.ok {
        let err = envelope.error.unwrap_or_default();
        let code = err.code.trim();
        let message = err.message.trim();
        let detail = match (code.is_empty(), message.is_empty()) {
            (true, true) => format!("HTTP {status}: {}", truncate_chars(body.trim(), 300)),
            (false, true) => format!("HTTP {status} {code}"),
            (true, false) => format!("HTTP {status}: {message}"),
            (false, false) => format!("HTTP {status} {code}: {message}"),
        };
        let kind = if status == 401 || status == 403 || code.eq_ignore_ascii_case("UNAUTHORIZED") {
            ErrorKind::ShareInvalid
        } else {
            ErrorKind::Api
        };
        return Err(ApiError::new(kind, detail, true));
    }

    let Some(data) = envelope.data else {
        return Err(ApiError::new(
            ErrorKind::Parse,
            "iCloud response has no data",
            true,
        ));
    };

    let mut notices: Vec<String> = data
        .notices
        .into_iter()
        .map(|n| n.message.trim().to_string())
        .filter(|m| !m.is_empty())
        .collect();
    if data.share_status.as_deref() == Some("expired")
        && !notices
            .iter()
            .any(|n| n.contains("过期") || n.to_ascii_lowercase().contains("expired"))
    {
        notices.push("分享已过期，仅支持查看历史邮件，不再接收新邮件".to_string());
    }

    let mut mails: Vec<Mail> = data.emails.into_iter().map(convert_email).collect();
    let mut seen: HashSet<String> = HashSet::new();
    mails.retain(|mail| seen.insert(mail.id.clone()));
    mails.sort_by(|a, b| b.received_at.cmp(&a.received_at));
    mails.truncate(top);

    Ok(FetchResult {
        mails,
        refresh_token: None,
        profile_id: ICLOUD_PROFILE_ID.to_string(),
        notices,
    })
}

fn convert_email(raw: RawEmail) -> Mail {
    let id_text = match &raw.id {
        serde_json::Value::String(s) => s.trim().to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let id = if !id_text.is_empty() {
        format!("icloud-{id_text}")
    } else if let Some(message_id) = raw.message_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        format!("icloud-msg-{message_id}")
    } else {
        "icloud-unknown".to_string()
    };

    let subject = raw.subject.unwrap_or_default().trim().to_string();
    let from_name = raw.from_name.unwrap_or_default().trim().to_string();
    let from_address = raw.from_address.unwrap_or_default().trim().to_string();
    let to = {
        let address = raw.to_address.unwrap_or_default().trim().to_string();
        if address.is_empty() {
            raw.to_name.unwrap_or_default().trim().to_string()
        } else {
            address
        }
    };

    let received_at = parse_time(raw.received_at.as_deref()).or_else(|| parse_time(raw.created_at.as_deref()));

    let text = raw.text_content.unwrap_or_default();
    let html = raw.html_content.unwrap_or_default();
    let body_text = if !text.trim().is_empty() {
        cleanup_plain_text(&text)
    } else if !html.trim().is_empty() {
        cleanup_plain_text(&html_to_text(&html))
    } else {
        String::new()
    };
    let preview = make_preview(&body_text, 180);

    let api_code = raw.verification_code.unwrap_or_default().trim().to_string();
    let verification_code = if api_code.is_empty() {
        extract_verification_code(&subject, &body_text)
    } else {
        Some(api_code)
    };

    Mail {
        id,
        folder: MailFolder::Inbox,
        subject,
        from_name,
        from_address,
        to,
        received_at,
        preview,
        body_text,
        is_read: true,
        has_attachments: raw.has_attachments.unwrap_or(false),
        web_link: None,
        verification_code,
    }
}

fn parse_time(value: Option<&str>) -> Option<DateTime<Utc>> {
    let value = value?.trim();
    if value.is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

/// Remove invisible format characters that marketing mail (e.g. GitHub) uses as
/// preheader padding, then normalize line endings and blank lines.
fn cleanup_plain_text(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut cleaned = String::with_capacity(normalized.len().min(200_000));
    for ch in normalized.chars() {
        match ch {
            '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}' => continue,
            other => cleaned.push(other),
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut blank = 0usize;
    for line in cleaned.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 || out.is_empty() {
                continue;
            }
            out.push(String::new());
        } else {
            blank = 0;
            out.push(line.to_string());
        }
    }
    while out.last().map(|l| l.is_empty()).unwrap_or(false) {
        out.pop();
    }
    let joined = out.join("\n");
    if joined.chars().count() > 200_000 {
        let mut cut: String = joined.chars().take(200_000).collect();
        cut.push('…');
        cut
    } else {
        joined
    }
}

fn make_preview(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let mut cut: String = collapsed.chars().take(max_chars).collect();
    cut.push('…');
    cut
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut cut: String = text.chars().take(max_chars).collect();
        cut.push('…');
        cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_email(id: u64, subject: &str, text: Option<&str>, html: Option<&str>, received: &str, code: Option<&str>) -> String {
        let text_json = text.map(|t| serde_json::to_string(t).unwrap()).unwrap_or_else(|| "null".into());
        let html_json = html.map(|h| serde_json::to_string(h).unwrap()).unwrap_or_else(|| "null".into());
        let code_json = code.map(|c| serde_json::to_string(c).unwrap()).unwrap_or_else(|| "null".into());
        format!(
            r#"{{
                "id": {id}, "aliasEmailId": 1, "forwardMailbox": "fwd@example.com",
                "fromName": "GitHub", "fromAddress": "no-reply@example.com",
                "toName": "Hide My Email", "toAddress": "alias@icloud.com",
                "subject": {subject}, "textContent": {text_json}, "htmlContent": {html_json},
                "messageId": "<m{id}@example.com>", "receivedAt": {received},
                "hasAttachments": false, "hopDelayMs": null,
                "createdAt": {received}, "updatedAt": {received}, "deletedAt": null,
                "verificationCode": {code_json}
            }}"#,
            subject = serde_json::to_string(subject).unwrap(),
            received = serde_json::to_string(received).unwrap(),
        )
    }

    fn envelope(share_status: &str, notices: &str, emails: &[String]) -> String {
        format!(
            r#"{{"ok":true,"data":{{"aliasEmail":"alias@icloud.com","expiresAt":"2027-01-20T08:57:38.417Z","shareStatus":"{share_status}","notices":[{notices}],"emails":[{}],"checkedAt":"2026-12-22T07:00:00.000Z"}},"meta":{{"requestId":"req_1","timestamp":"2026-12-22T07:00:00.000Z"}}}}"#,
            emails.join(",")
        )
    }

    #[test]
    fn converts_text_html_and_extracts_codes() {
        let body = envelope(
            "active",
            "",
            &[
                sample_email(101, "Old newsletter", Some("No code in this one."), None, "2026-12-21T08:00:00.000Z", None),
                sample_email(
                    102,
                    "🚀 Your GitHub launch code",
                    Some("\u{034F}\u{200C} \u{034F}\u{200C} \n\nHere's your GitHub launch code!\n\nContinue signing up for GitHub by entering the code below:\n\n92674488\n\nYou can enter it by visiting the link below:\n\nhttps://github.com/account_verifications?verification=88333392-79a1-4c12-8348-64bfebd2df8c&via_launch_code_email=true\n"),
                    Some("<p>ignored html</p>"),
                    "2026-12-22T05:06:18.000Z",
                    None,
                ),
                sample_email(
                    103,
                    "Your login code",
                    None,
                    Some("<p>Your verification code is <b>482913</b></p><script>evil()</script>"),
                    "2026-12-22T06:00:00.000Z",
                    Some("482913"),
                ),
                sample_email(
                    104,
                    "API provided code",
                    Some("Use 111222 to continue"),
                    None,
                    "2026-12-22T06:30:00.000Z",
                    Some("999000"),
                ),
            ],
        );
        let result = parse_messages_response(200, &body, 10).expect("should parse");
        assert_eq!(result.profile_id, "icloud");
        assert!(result.refresh_token.is_none());
        assert!(result.notices.is_empty());
        assert_eq!(result.mails.len(), 4);

        // Newest first: 104 (06:30), 103 (06:00), 102 (05:06), 101 (previous day).
        let m0 = &result.mails[0];
        assert_eq!(m0.id, "icloud-104");
        assert_eq!(m0.verification_code.as_deref(), Some("999000"), "API code wins");
        assert_eq!(m0.from_display(), "GitHub <no-reply@example.com>");
        assert_eq!(m0.to, "alias@icloud.com");
        assert_eq!(m0.folder, MailFolder::Inbox);

        let m1 = &result.mails[1];
        assert_eq!(m1.id, "icloud-103");
        assert_eq!(m1.body_text, "Your verification code is 482913");
        assert_eq!(m1.verification_code.as_deref(), Some("482913"));

        let m2 = &result.mails[2];
        assert_eq!(m2.id, "icloud-102");
        assert!(m2.body_text.starts_with("Here's your GitHub launch code!"), "body: {:?}", &m2.body_text[..40.min(m2.body_text.len())]);
        assert!(!m2.body_text.contains('\u{200C}') && !m2.body_text.contains('\u{034F}'));
        assert_eq!(m2.verification_code.as_deref(), Some("92674488"));
        assert!(m2.preview.starts_with("Here's your GitHub launch code!"));
        assert!(m2.received_at.is_some());

        assert_eq!(result.mails[3].verification_code, None);
        assert!(result.mails[3].body_text.contains("No code in this one."));
    }

    #[test]
    fn truncates_to_top_and_dedupes() {
        let body = envelope(
            "active",
            "",
            &[
                sample_email(1, "A", Some("first"), None, "2026-12-20T08:00:00Z", None),
                sample_email(2, "B", Some("second"), None, "2026-12-22T08:00:00Z", None),
                sample_email(2, "B duplicate", Some("second"), None, "2026-12-22T08:00:00Z", None),
                sample_email(3, "C", Some("third"), None, "2026-12-21T08:00:00Z", None),
            ],
        );
        let result = parse_messages_response(200, &body, 2).unwrap();
        assert_eq!(result.mails.len(), 2);
        assert_eq!(result.mails[0].id, "icloud-2");
        assert_eq!(result.mails[1].id, "icloud-3");

        let one = parse_messages_response(200, &body, 1).unwrap();
        assert_eq!(one.mails.len(), 1);
        assert_eq!(one.mails[0].id, "icloud-2");
    }

    #[test]
    fn collects_notices_and_expired_hint() {
        let body = envelope(
            "expired",
            r#"{"level":"info","message":"分享已过期，仅支持查看历史邮件，不再接收新邮件"}"#,
            &[sample_email(1, "A", Some("x"), None, "2026-12-20T08:00:00Z", None)],
        );
        let result = parse_messages_response(200, &body, 10).unwrap();
        assert_eq!(result.notices.len(), 1);
        assert!(result.notices[0].contains("过期"));

        // Expired without an explicit notice still yields the standard hint.
        let body = envelope("expired", "", &[]);
        let result = parse_messages_response(200, &body, 10).unwrap();
        assert_eq!(result.notices.len(), 1);
        assert!(result.mails.is_empty());

        // Warning notices are passed through.
        let body = envelope(
            "active",
            r#"{"level":"warning","message":"邮件接收功能受限，等待恢复或联系管理员检查"}"#,
            &[],
        );
        let result = parse_messages_response(200, &body, 10).unwrap();
        assert_eq!(result.notices, vec!["邮件接收功能受限，等待恢复或联系管理员检查".to_string()]);
    }

    #[test]
    fn classifies_errors() {
        let unauthorized = r#"{"ok":false,"error":{"code":"UNAUTHORIZED","message":"分享链接无效或已失效"},"meta":{"requestId":"req_x"}}"#;
        let err = parse_messages_response(401, unauthorized, 10).unwrap_err();
        assert_eq!(err.kind, ErrorKind::ShareInvalid);
        assert!(err.stop);
        assert!(err.detail.contains("401"));
        assert!(err.detail.contains("分享链接无效或已失效"));

        let validation = r#"{"ok":false,"error":{"code":"VALIDATION_ERROR","message":"range 必须是 latest / 3d / all"}}"#;
        let err = parse_messages_response(400, validation, 10).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Api);
        assert!(err.detail.contains("VALIDATION_ERROR"));

        let err = parse_messages_response(500, r#"{"ok":false,"error":{"code":"INTERNAL_ERROR","message":"服务器出错"}}"#, 10).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Api);
        assert!(err.detail.contains("INTERNAL_ERROR"));

        let err = parse_messages_response(502, "<html>Bad Gateway</html>", 10).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Api);
        assert!(err.detail.contains("502"));

        let err = parse_messages_response(200, "not json", 10).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Parse);

        let err = parse_messages_response(200, r#"{"ok":true}"#, 10).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Parse);
    }

    #[test]
    fn missing_or_malformed_link_is_share_invalid() {
        let http = reqwest::blocking::Client::new();
        let account = Account {
            id: "x".into(),
            email: "a@icloud.com".into(),
            service: crate::models::Service::ICloud,
            icloud_url: "not a link".into(),
            ..Default::default()
        };
        let err = fetch_icloud(&http, &account, 10).unwrap_err();
        assert_eq!(err.kind, ErrorKind::ShareInvalid);
        assert!(err.stop);
    }
}
