//! Core data types shared by the store, the mail API client and the UI.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const APP_NAME_ZH: &str = "邮件取件助手";
pub const APP_NAME_EN: &str = "Mail Assistant";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Which mail service an account uses.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    /// Microsoft OAuth2 refresh-token flow (Outlook / Hotmail / Live / MSN / ...).
    #[default]
    Microsoft,
    /// iCloud Hide My Email share link (`https://<host>/messages/<email>?token=...`),
    /// read through the `GET /api/messages` endpoint documented at icloud.mida.vip/docs.
    #[serde(rename = "icloud")]
    ICloud,
}

/// A mailbox account stored locally.
///
/// Microsoft import format (six fields separated by `----`):
/// `email----password----client_id----refresh_token----recovery_email----recovery_password`
///
/// iCloud import format (two fields):
/// `email----https://<host>/messages/<email>?token=<token>`
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Account {
    pub id: String,
    pub email: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub refresh_token: String,
    /// Mail service this account belongs to. Missing in old data → Microsoft.
    #[serde(default)]
    pub service: Service,
    /// iCloud share link (contains the read token). Only used when `service == ICloud`.
    #[serde(default)]
    pub icloud_url: String,
    /// Optional 2FA / TOTP secret (Base32 or `otpauth://totp/...` URI).
    #[serde(default)]
    pub totp_secret: String,
    /// 辅助邮箱 / recovery email.
    #[serde(default)]
    pub recovery_email: String,
    /// 辅助邮箱密码 / recovery email password.
    #[serde(default)]
    pub recovery_password: String,
    /// Unix timestamp (seconds) when the account was first imported.
    #[serde(default)]
    pub created_at: i64,
    /// Unix timestamp (seconds) of the last modification.
    #[serde(default)]
    pub updated_at: i64,
    /// Unix timestamp (seconds) of the last successful mail fetch.
    #[serde(default)]
    pub last_fetched_at: Option<i64>,
    /// Last fetch error, if the most recent fetch failed.
    #[serde(default)]
    pub last_error: Option<AccountError>,
    /// Identifier of the OAuth scope profile that last worked for this account.
    #[serde(default)]
    pub auth_profile: Option<String>,
}

impl Account {
    pub fn is_icloud(&self) -> bool {
        self.service == Service::ICloud
    }

    /// Serialize back to the `----` separated import format.
    ///
    /// iCloud accounts export as `email----share_url`; Microsoft accounts as the
    /// six-field line.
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

    pub fn provider(&self) -> Provider {
        Provider::for_service(&self.email, self.service)
    }

    pub fn email_lower(&self) -> String {
        self.email.to_ascii_lowercase()
    }

    /// A short, safe-to-display version of the refresh token.
    pub fn masked_refresh_token(&self) -> String {
        let t = &self.refresh_token;
        let chars: Vec<char> = t.chars().collect();
        if chars.len() <= 12 {
            return "*".repeat(chars.len());
        }
        let head: String = chars[..6].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}…{tail}")
    }
}

/// Categorized error attached to an account after a failed fetch.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountError {
    pub kind: ErrorKind,
    /// Raw technical detail (server response, HTTP status, ...).
    #[serde(default)]
    pub detail: String,
}

impl AccountError {
    pub fn new(kind: ErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// Refresh token expired / revoked / invalid_grant.
    TokenExpired,
    /// The app requires interactive consent or MFA.
    ConsentRequired,
    /// client_id is invalid or the application does not exist.
    ClientInvalid,
    /// iCloud share link is invalid, revoked or expired (HTTP 401).
    ShareInvalid,
    /// Network / TLS / timeout problem.
    Network,
    /// The mail API rejected the request (HTTP 4xx/5xx).
    Api,
    /// Unexpected response payload.
    Parse,
    Unknown,
}

/// Mail provider derived from the email domain (and the account service).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    Outlook,
    Hotmail,
    Live,
    Msn,
    ICloud,
    Other,
}

impl Provider {
    /// Provider implied by an iCloud / Apple mail address.
    pub fn from_email(email: &str) -> Self {
        let domain = email
            .rsplit_once('@')
            .map(|(_, d)| d.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if domain.starts_with("outlook.") {
            Provider::Outlook
        } else if domain.starts_with("hotmail.") {
            Provider::Hotmail
        } else if domain == "live.com" || domain.starts_with("live.") {
            Provider::Live
        } else if domain.starts_with("msn.") {
            Provider::Msn
        } else if matches!(domain.as_str(), "icloud.com" | "me.com" | "mac.com") {
            Provider::ICloud
        } else {
            Provider::Other
        }
    }

    /// Provider for an account, taking its service into account.
    pub fn for_service(email: &str, service: Service) -> Self {
        match service {
            Service::ICloud => Provider::ICloud,
            Service::Microsoft => Provider::from_email(email),
        }
    }

    /// Brand name shown in badges. (`Other` is localized by the UI.)
    pub fn label(self) -> &'static str {
        match self {
            Provider::Outlook => "Outlook",
            Provider::Hotmail => "Hotmail",
            Provider::Live => "Live",
            Provider::Msn => "MSN",
            Provider::ICloud => "iCloud",
            Provider::Other => "Other",
        }
    }

    /// Single letter used in the round avatar.
    pub fn initial(self) -> &'static str {
        match self {
            Provider::Outlook => "O",
            Provider::Hotmail => "H",
            Provider::Live => "L",
            Provider::Msn => "M",
            Provider::ICloud => "☁",
            Provider::Other => "@",
        }
    }
}

/// Left-hand account groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    #[default]
    All,
    Outlook,
    Hotmail,
    LiveMsn,
    #[serde(rename = "icloud")]
    ICloud,
    Other,
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::All,
        Group::Outlook,
        Group::Hotmail,
        Group::LiveMsn,
        Group::ICloud,
        Group::Other,
    ];

    pub fn matches(self, provider: Provider) -> bool {
        match self {
            Group::All => true,
            Group::Outlook => provider == Provider::Outlook,
            Group::Hotmail => provider == Provider::Hotmail,
            Group::LiveMsn => matches!(provider, Provider::Live | Provider::Msn),
            Group::ICloud => provider == Provider::ICloud,
            Group::Other => provider == Provider::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Group::All => "All",
            Group::Outlook => "Outlook",
            Group::Hotmail => "Hotmail",
            Group::LiveMsn => "Live / MSN",
            Group::ICloud => "iCloud",
            Group::Other => "Other",
        }
    }
}

/// Mail folders we can query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MailFolder {
    Inbox,
    Junk,
}

impl MailFolder {
    /// Folder id used by Microsoft Graph.
    pub fn graph_id(self) -> &'static str {
        match self {
            MailFolder::Inbox => "inbox",
            MailFolder::Junk => "junkemail",
        }
    }

    /// Folder id used by the legacy Outlook REST API.
    pub fn outlook_id(self) -> &'static str {
        match self {
            MailFolder::Inbox => "Inbox",
            MailFolder::Junk => "JunkEmail",
        }
    }
}

/// A message fetched from a mailbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mail {
    pub id: String,
    pub folder: MailFolder,
    pub subject: String,
    pub from_name: String,
    pub from_address: String,
    pub to: String,
    pub received_at: Option<DateTime<Utc>>,
    /// Plain-text preview supplied by the server (or derived from the body).
    pub preview: String,
    /// Readable plain-text body (HTML bodies are converted to text).
    pub body_text: String,
    pub is_read: bool,
    pub has_attachments: bool,
    pub web_link: Option<String>,
    /// Verification / login code extracted from subject and body.
    pub verification_code: Option<String>,
}

impl Mail {
    /// Sender formatted for display: `Name <address>` or just the address.
    pub fn from_display(&self) -> String {
        match (self.from_name.trim(), self.from_address.trim()) {
            ("", "") => String::new(),
            ("", addr) => addr.to_string(),
            (name, "") => name.to_string(),
            (name, addr) if name.eq_ignore_ascii_case(addr) => name.to_string(),
            (name, addr) => format!("{name} <{addr}>"),
        }
    }
}

/// UI language.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Lang {
    #[default]
    Zh,
    En,
}

impl Lang {
    pub fn toggled(self) -> Self {
        match self {
            Lang::Zh => Lang::En,
            Lang::En => Lang::Zh,
        }
    }
}

/// Color theme.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

impl Theme {
    pub fn toggled(self) -> Self {
        match self {
            Theme::Light => Theme::Dark,
            Theme::Dark => Theme::Light,
        }
    }
}

/// Account list ordering.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    /// Import order.
    #[default]
    Input,
    /// Alphabetical by email address.
    Email,
}

/// Main page shown in the application window.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AppView {
    #[default]
    Mail,
    Totp,
}

/// A saved 2FA authenticator entry (Ente Auth style).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TotpEntry {
    pub id: String,
    /// Service / issuer name shown on the card.
    pub name: String,
    /// Optional account label, e.g. an email address.
    pub account: String,
    /// Base32 secret or `otpauth://totp/...` URI.
    pub secret: String,
    /// User note / remark.
    pub note: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// FNV-1a based deterministic id generator for new 2FA entries.
pub fn make_totp_entry_id(seed: u64) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in seed.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("totp-{hash:016x}")
}

/// FNV-1a based deterministic id generator for new accounts.
pub fn make_account_id(email: &str, seed: u64) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in email.trim().to_ascii_lowercase().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    for byte in seed.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("acc-{hash:016x}")
}

/// Current unix time in seconds.
pub fn now_secs() -> i64 {
    Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_detection() {
        assert_eq!(Provider::from_email("a@outlook.com"), Provider::Outlook);
        assert_eq!(Provider::from_email("a@outlook.cn"), Provider::Outlook);
        assert_eq!(Provider::from_email("a@hotmail.com"), Provider::Hotmail);
        assert_eq!(Provider::from_email("a@hotmail.co.uk"), Provider::Hotmail);
        assert_eq!(Provider::from_email("a@live.com"), Provider::Live);
        assert_eq!(Provider::from_email("a@msn.com"), Provider::Msn);
        assert_eq!(Provider::from_email("a@example.com"), Provider::Other);
        assert_eq!(Provider::from_email("A@OUTLOOK.COM"), Provider::Outlook);
        assert_eq!(Provider::from_email("a@icloud.com"), Provider::ICloud);
        assert_eq!(Provider::from_email("a@me.com"), Provider::ICloud);
        assert_eq!(Provider::from_email("a@mac.com"), Provider::ICloud);
        assert_eq!(
            Provider::for_service("someone@example.com", Service::ICloud),
            Provider::ICloud
        );
        assert_eq!(
            Provider::for_service("a@outlook.com", Service::Microsoft),
            Provider::Outlook
        );
    }

    #[test]
    fn groups_match_providers() {
        assert!(Group::All.matches(Provider::Other));
        assert!(Group::Outlook.matches(Provider::Outlook));
        assert!(!Group::Outlook.matches(Provider::Hotmail));
        assert!(Group::Hotmail.matches(Provider::Hotmail));
        assert!(Group::LiveMsn.matches(Provider::Live));
        assert!(Group::LiveMsn.matches(Provider::Msn));
        assert!(!Group::LiveMsn.matches(Provider::Outlook));
        assert!(Group::ICloud.matches(Provider::ICloud));
        assert!(!Group::ICloud.matches(Provider::Outlook));
        assert!(!Group::Other.matches(Provider::ICloud));
        assert!(Group::Other.matches(Provider::Other));
        assert_eq!(Group::ALL.len(), 6);
    }

    #[test]
    fn icloud_import_line_roundtrip_and_service_defaults() {
        let url = "https://icloud.mida.vip/messages/a%40icloud.com?token=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let acc = Account {
            email: "a@icloud.com".into(),
            service: Service::ICloud,
            icloud_url: url.into(),
            ..Default::default()
        };
        assert!(acc.is_icloud());
        assert_eq!(acc.provider(), Provider::ICloud);
        assert_eq!(acc.to_import_line(), format!("a@icloud.com----{url}"));

        // Old store.json files have no `service` / `icloud_url` fields.
        let old: Account = serde_json::from_str(r#"{"id":"acc-1","email":"a@outlook.com","password":"p"}"#).unwrap();
        assert_eq!(old.service, Service::Microsoft);
        assert!(old.icloud_url.is_empty());
        assert!(!old.is_icloud());

        let json = serde_json::to_string(&acc).unwrap();
        assert!(json.contains("\"service\":\"icloud\""), "{json}");
        let back: Account = serde_json::from_str(&json).unwrap();
        assert_eq!(back, acc);

        assert_eq!(serde_json::to_string(&Group::ICloud).unwrap(), "\"icloud\"");
        let g: Group = serde_json::from_str("\"icloud\"").unwrap();
        assert_eq!(g, Group::ICloud);
    }

    #[test]
    fn import_line_roundtrip() {
        let acc = Account {
            email: "user@outlook.com".into(),
            password: "p@ss".into(),
            client_id: "cid".into(),
            refresh_token: "M.C514_BAY.0.U.-Cabc".into(),
            recovery_email: "rec@example.com".into(),
            recovery_password: "rp".into(),
            ..Default::default()
        };
        assert_eq!(
            acc.to_import_line(),
            "user@outlook.com----p@ss----cid----M.C514_BAY.0.U.-Cabc----rec@example.com----rp"
        );
    }

    #[test]
    fn masked_token_hides_middle() {
        let acc = Account {
            refresh_token: "M.C514_BAY.0.U.-Cabcdefghijklmnop".into(),
            ..Default::default()
        };
        assert_eq!(acc.masked_refresh_token(), "M.C514…mnop");
    }

    #[test]
    fn account_ids_are_stable_and_unique() {
        let a = make_account_id("User@Outlook.com", 1);
        let b = make_account_id("user@outlook.com", 1);
        let c = make_account_id("user@outlook.com", 2);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.starts_with("acc-"));
    }
}
