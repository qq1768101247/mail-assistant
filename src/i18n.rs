//! Tiny bilingual (简体中文 / English) string table.

use crate::models::{ErrorKind, Group, Lang, MailFolder, Provider};
use crate::parser::InvalidReason;
use crate::totp::TotpError;

/// Pick the Chinese or English variant.
#[inline]
pub fn tr(lang: Lang, zh: &'static str, en: &'static str) -> &'static str {
    match lang {
        Lang::Zh => zh,
        Lang::En => en,
    }
}

pub fn group_label(lang: Lang, group: Group) -> &'static str {
    match group {
        Group::All => tr(lang, "全部邮箱", "All mailboxes"),
        Group::Outlook => "Outlook",
        Group::Hotmail => "Hotmail",
        Group::LiveMsn => "Live / MSN",
        Group::ICloud => "iCloud",
        Group::Other => tr(lang, "其他", "Other"),
    }
}

pub fn provider_label(lang: Lang, provider: Provider) -> &'static str {
    match provider {
        Provider::Other => tr(lang, "其他", "Other"),
        other => other.label(),
    }
}

pub fn folder_label(lang: Lang, folder: MailFolder) -> &'static str {
    match folder {
        MailFolder::Inbox => tr(lang, "收件箱", "Inbox"),
        MailFolder::Junk => tr(lang, "垃圾邮件", "Junk"),
    }
}

pub fn error_headline(lang: Lang, kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::TokenExpired => tr(
            lang,
            "Refresh token 已失效或过期，请重新获取该账号",
            "Refresh token is expired or revoked",
        ),
        ErrorKind::ConsentRequired => tr(
            lang,
            "该应用需要重新授权（同意权限 / MFA）",
            "The app requires interactive consent or MFA",
        ),
        ErrorKind::ClientInvalid => tr(
            lang,
            "client_id 无效或应用不存在",
            "client_id is invalid or the app does not exist",
        ),
        ErrorKind::ShareInvalid => tr(
            lang,
            "iCloud 分享链接无效或已失效，请更新分享链接",
            "iCloud share link is invalid or expired",
        ),
        ErrorKind::Network => tr(
            lang,
            "网络连接失败（请检查网络或代理设置）",
            "Network error (check your connection or proxy)",
        ),
        ErrorKind::Api => tr(lang, "邮件接口返回错误", "The mail API returned an error"),
        ErrorKind::Parse => tr(
            lang,
            "接口返回的数据无法解析",
            "Unexpected response from the server",
        ),
        ErrorKind::Unknown => tr(lang, "未知错误", "Unknown error"),
    }
}

pub fn invalid_reason_label(lang: Lang, reason: InvalidReason) -> &'static str {
    match reason {
        InvalidReason::MissingSeparator => tr(lang, "缺少 ---- 分隔符", "Missing ---- separator"),
        InvalidReason::TooFewFields => tr(lang, "字段不足（至少 4 项）", "Too few fields (need at least 4)"),
        InvalidReason::InvalidEmail => tr(lang, "邮箱地址无效", "Invalid email address"),
        InvalidReason::MissingClientId => tr(lang, "client_id 为空", "client_id is empty"),
        InvalidReason::MissingRefreshToken => tr(lang, "refresh_token 为空", "refresh_token is empty"),
        InvalidReason::InvalidShareLink => tr(
            lang,
            "分享链接无效（需形如 https://…/messages/邮箱?token=…）",
            "Invalid share link (expected https://…/messages/<email>?token=…)",
        ),
    }
}

pub fn totp_error_label(lang: Lang, err: TotpError) -> &'static str {
    match err {
        TotpError::EmptySecret => tr(lang, "请输入 2FA 密钥", "Enter a 2FA secret"),
        TotpError::InvalidBase32 => tr(
            lang,
            "2FA 密钥格式无效（应为 Base32，如 JBSWY3DPEHPK3PXP）",
            "Invalid 2FA secret (expected Base32, e.g. JBSWY3DPEHPK3PXP)",
        ),
        TotpError::InvalidUri => tr(lang, "otpauth 链接格式无效", "Invalid otpauth URI"),
        TotpError::UnsupportedType => tr(
            lang,
            "仅支持 TOTP（不支持 HOTP）",
            "Only TOTP is supported (HOTP is not)",
        ),
        TotpError::MissingSecret => tr(
            lang,
            "otpauth 链接缺少 secret 参数",
            "otpauth URI is missing the secret parameter",
        ),
        TotpError::InvalidDigits => tr(lang, "位数无效（支持 4–10 位）", "Invalid digits (4–10 supported)"),
        TotpError::InvalidPeriod => tr(
            lang,
            "周期无效（支持 1–3600 秒）",
            "Invalid period (1–3600 seconds)",
        ),
        TotpError::InvalidAlgorithm => tr(
            lang,
            "不支持的算法（仅支持 SHA1 / SHA256 / SHA512）",
            "Unsupported algorithm (SHA1 / SHA256 / SHA512)",
        ),
    }
}

/// Format a unix timestamp as a compact local date-time string.
pub fn format_short_time(lang: Lang, ts: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(dt) = Local.timestamp_opt(ts, 0).single() else {
        return "--".to_string();
    };
    let now = Local::now();
    if dt.date_naive() == now.date_naive() {
        return format!(
            "{} {}",
            tr(lang, "今天", "Today"),
            dt.format("%H:%M")
        );
    }
    if dt.format("%Y").to_string() == now.format("%Y").to_string() {
        if lang == Lang::Zh {
            format!("{}月{}日 {}", dt.format("%-m"), dt.format("%-d"), dt.format("%H:%M"))
        } else {
            dt.format("%b %-d %H:%M").to_string()
        }
    } else if lang == Lang::Zh {
        format!("{}年{}月{}日", dt.format("%Y"), dt.format("%-m"), dt.format("%-d"))
    } else {
        dt.format("%b %-d, %Y").to_string()
    }
}

/// Format a unix timestamp as a full local date-time string.
pub fn format_full_time(ts: i64) -> String {
    use chrono::{Local, TimeZone};
    match Local.timestamp_opt(ts, 0).single() {
        Some(dt) => dt.format("%Y/%m/%d %H:%M").to_string(),
        None => "--".to_string(),
    }
}
