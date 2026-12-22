//! OAuth2 refresh-token flow and mail fetching (Microsoft Graph / Outlook REST).
//!
//! Accounts are described by `client_id` + `refresh_token`. Depending on the
//! Azure application the token belongs to, different scopes / APIs are usable,
//! so we try a list of scope profiles in order until one succeeds and remember
//! the profile that worked for the account. If the token endpoint rotates the
//! refresh token, the new one is returned so the caller can persist it.

use std::collections::HashSet;
use std::time::Duration;

use base64::Engine as _;
use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::code::extract_verification_code;
use crate::htmltext::html_to_text;
use crate::models::{Account, AccountError, ErrorKind, Mail, MailFolder, APP_VERSION};

pub const DEFAULT_TOKEN_URL: &str =
    "https://login.microsoftonline.com/common/oauth2/v2.0/token";
pub const DEFAULT_GRAPH_BASE: &str = "https://graph.microsoft.com/v1.0";
pub const DEFAULT_OUTLOOK_BASE: &str = "https://outlook.office.com";

pub const ENV_TOKEN_URL: &str = "MAIL_ASSISTANT_TOKEN_URL";
pub const ENV_GRAPH_BASE: &str = "MAIL_ASSISTANT_GRAPH_BASE";
pub const ENV_OUTLOOK_BASE: &str = "MAIL_ASSISTANT_OUTLOOK_BASE";

/// Which mail API a token is meant for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiKind {
    Graph,
    OutlookRest,
    /// Decide by inspecting the access token's `aud` claim (defaults to Graph).
    Auto,
}

#[derive(Clone, Copy, Debug)]
pub struct ScopeProfile {
    pub id: &'static str,
    pub api: ApiKind,
    /// Space separated scopes. Empty means "omit `scope` and reuse the scopes
    /// the refresh token was originally granted".
    pub scope: &'static str,
}

/// Scope profiles tried in order. The first four target Microsoft Graph, the
/// next ones the (legacy) Outlook REST API; the last one lets Microsoft reuse
/// whatever scopes were originally consented.
pub const SCOPE_PROFILES: &[ScopeProfile] = &[
    ScopeProfile {
        id: "graph-rw",
        api: ApiKind::Graph,
        scope: "https://graph.microsoft.com/Mail.ReadWrite https://graph.microsoft.com/Mail.Send offline_access",
    },
    ScopeProfile {
        id: "graph-ro",
        api: ApiKind::Graph,
        scope: "https://graph.microsoft.com/Mail.Read offline_access",
    },
    ScopeProfile {
        id: "graph-default",
        api: ApiKind::Graph,
        scope: "https://graph.microsoft.com/.default",
    },
    ScopeProfile {
        id: "outlook-rw",
        api: ApiKind::OutlookRest,
        scope: "https://outlook.office.com/Mail.ReadWrite https://outlook.office.com/Mail.Send offline_access",
    },
    ScopeProfile {
        id: "outlook-ro",
        api: ApiKind::OutlookRest,
        scope: "https://outlook.office.com/Mail.Read offline_access",
    },
    ScopeProfile {
        id: "outlook-default",
        api: ApiKind::OutlookRest,
        scope: "https://outlook.office.com/.default",
    },
    ScopeProfile {
        id: "no-scope",
        api: ApiKind::Auto,
        scope: "",
    },
];

/// Error returned by the token endpoint or the mail API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiError {
    pub kind: ErrorKind,
    /// Technical detail (server message, HTTP status, ...), possibly truncated.
    pub detail: String,
    /// Whether trying other scope profiles cannot help.
    pub stop: bool,
}

impl ApiError {
    pub(crate) fn new(kind: ErrorKind, detail: impl Into<String>, stop: bool) -> Self {
        Self {
            kind,
            detail: truncate_chars(&detail.into(), 400),
            stop,
        }
    }

    fn network(detail: impl Into<String>) -> Self {
        Self::new(ErrorKind::Network, detail, true)
    }

    pub fn to_account_error(&self) -> AccountError {
        AccountError {
            kind: self.kind,
            detail: self.detail.clone(),
        }
    }
}

/// Result of a successful token refresh.
#[derive(Clone, Debug)]
pub struct TokenOutcome {
    pub access_token: String,
    /// New refresh token if the server rotated it.
    pub refresh_token: Option<String>,
    pub profile_id: &'static str,
    pub api: ApiKind,
}

/// Result of a successful mail fetch.
#[derive(Clone, Debug)]
pub struct FetchResult {
    pub mails: Vec<Mail>,
    pub refresh_token: Option<String>,
    pub profile_id: String,
    /// Service notices to surface to the user (e.g. iCloud share expired).
    pub notices: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    #[allow(dead_code)]
    expires_in: Option<u64>,
    #[allow(dead_code)]
    token_type: Option<String>,
    #[allow(dead_code)]
    scope: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
    error_codes: Option<Vec<i64>>,
}

pub struct MailClient {
    http: reqwest::blocking::Client,
    token_url: String,
    graph_base: String,
    outlook_base: String,
}

impl MailClient {
    /// Build a client using the default Microsoft endpoints (overridable via
    /// `MAIL_ASSISTANT_TOKEN_URL`, `MAIL_ASSISTANT_GRAPH_BASE`,
    /// `MAIL_ASSISTANT_OUTLOOK_BASE`).
    pub fn new() -> Result<Self, ApiError> {
        Self::with_endpoints(
            env_or(ENV_TOKEN_URL, DEFAULT_TOKEN_URL),
            env_or(ENV_GRAPH_BASE, DEFAULT_GRAPH_BASE),
            env_or(ENV_OUTLOOK_BASE, DEFAULT_OUTLOOK_BASE),
        )
    }

    pub fn with_endpoints(
        token_url: impl Into<String>,
        graph_base: impl Into<String>,
        outlook_base: impl Into<String>,
    ) -> Result<Self, ApiError> {
        let http = reqwest::blocking::Client::builder()
            .user_agent(format!("MailAssistant/{APP_VERSION}"))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|err| ApiError::network(format!("HTTP client init failed: {err}")))?;
        Ok(Self {
            http,
            token_url: token_url.into(),
            graph_base: graph_base.into().trim_end_matches('/').to_string(),
            outlook_base: outlook_base.into().trim_end_matches('/').to_string(),
        })
    }

    /// Exchange a refresh token for an access token, trying the scope profiles
    /// in order (starting with `preferred_profile` when it is known).
    pub fn refresh_token(
        &self,
        client_id: &str,
        refresh_token: &str,
        preferred_profile: Option<&str>,
    ) -> Result<TokenOutcome, ApiError> {
        if client_id.trim().is_empty() {
            return Err(ApiError::new(
                ErrorKind::ClientInvalid,
                "client_id is empty",
                true,
            ));
        }
        if refresh_token.trim().is_empty() {
            return Err(ApiError::new(
                ErrorKind::TokenExpired,
                "refresh_token is empty",
                true,
            ));
        }

        let mut profiles: Vec<&ScopeProfile> = SCOPE_PROFILES.iter().collect();
        if let Some(preferred) = preferred_profile {
            if let Some(pos) = profiles.iter().position(|p| p.id == preferred) {
                let profile = profiles.remove(pos);
                profiles.insert(0, profile);
            }
        }

        let mut errors: Vec<ApiError> = Vec::new();
        for profile in profiles {
            match self.try_refresh(client_id, refresh_token, profile) {
                Ok(outcome) => return Ok(outcome),
                Err(err) => {
                    let stop = err.stop;
                    errors.push(err);
                    if stop {
                        break;
                    }
                }
            }
        }
        Err(pick_best_error(errors))
    }

    /// Try one specific scope profile. Exposed for diagnostics; normal callers
    /// should use [`Self::refresh_token`] which tries all profiles in order.
    pub fn try_refresh_with_profile(
        &self,
        client_id: &str,
        refresh_token: &str,
        profile: &ScopeProfile,
    ) -> Result<TokenOutcome, ApiError> {
        self.try_refresh(client_id, refresh_token, profile)
    }

    fn try_refresh(
        &self,
        client_id: &str,
        refresh_token: &str,
        profile: &ScopeProfile,
    ) -> Result<TokenOutcome, ApiError> {
        let mut form: Vec<(&str, &str)> = vec![
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ];
        if !profile.scope.is_empty() {
            form.push(("scope", profile.scope));
        }

        let response = self
            .http
            .post(&self.token_url)
            .form(&form)
            .send()
            .map_err(|err| ApiError::network(format!("token request failed: {err}")))?;
        let status = response.status();
        let body = response
            .text()
            .map_err(|err| ApiError::network(format!("token response read failed: {err}")))?;
        let parsed: TokenResponse = serde_json::from_str(&body).unwrap_or_default();

        if status.is_success() {
            if let Some(access_token) = parsed
                .access_token
                .as_deref()
                .filter(|t| !t.is_empty())
                .map(str::to_string)
            {
                let api = match profile.api {
                    ApiKind::Auto => api_from_token(&access_token),
                    fixed => fixed,
                };
                return Ok(TokenOutcome {
                    access_token,
                    refresh_token: parsed
                        .refresh_token
                        .as_deref()
                        .filter(|t| !t.is_empty())
                        .map(str::to_string),
                    profile_id: profile.id,
                    api,
                });
            }
        }

        Err(classify_token_error(status.as_u16(), &parsed, &body))
    }

    /// Refresh the token and fetch messages from the given folders.
    ///
    /// `top` is the number of messages requested per folder (1..=100); the
    /// merged result is sorted newest-first and truncated to `top`.
    ///
    /// iCloud accounts (`account.is_icloud()`) are fetched through their share
    /// link instead (see [`crate::icloud::fetch_icloud`]); `folders` is ignored
    /// for them and all messages are reported as `MailFolder::Inbox`.
    pub fn fetch(
        &self,
        account: &Account,
        folders: &[MailFolder],
        top: usize,
    ) -> Result<FetchResult, ApiError> {
        let top = top.clamp(1, 100);
        if account.is_icloud() {
            return crate::icloud::fetch_icloud(&self.http, account, top);
        }
        let token = self.refresh_token(
            &account.client_id,
            &account.refresh_token,
            account.auth_profile.as_deref(),
        )?;

        let mut mails: Vec<Mail> = Vec::new();
        let mut errors: Vec<ApiError> = Vec::new();
        let mut any_ok = false;
        for &folder in folders {
            match self.list_folder(&token.access_token, token.api, folder, top) {
                Ok(mut list) => {
                    any_ok = true;
                    mails.append(&mut list);
                }
                Err(err) => errors.push(err),
            }
        }
        if !any_ok {
            return Err(errors.into_iter().next().unwrap_or_else(|| {
                ApiError::new(ErrorKind::Api, "no folders requested", false)
            }));
        }

        let mut seen: HashSet<String> = HashSet::new();
        mails.retain(|mail| seen.insert(mail.id.clone()));
        mails.sort_by(|a, b| b.received_at.cmp(&a.received_at));
        mails.truncate(top);

        Ok(FetchResult {
            mails,
            refresh_token: token.refresh_token,
            profile_id: token.profile_id.to_string(),
            notices: Vec::new(),
        })
    }

    fn list_folder(
        &self,
        access_token: &str,
        api: ApiKind,
        folder: MailFolder,
        top: usize,
    ) -> Result<Vec<Mail>, ApiError> {
        match api {
            ApiKind::OutlookRest => self.list_outlook(access_token, folder, top),
            ApiKind::Graph | ApiKind::Auto => self.list_graph(access_token, folder, top),
        }
    }

    fn list_graph(
        &self,
        access_token: &str,
        folder: MailFolder,
        top: usize,
    ) -> Result<Vec<Mail>, ApiError> {
        const SELECT: &str = "id,subject,from,toRecipients,receivedDateTime,bodyPreview,body,isRead,hasAttachments,webLink";
        let url = format!(
            "{}/me/mailFolders/{}/messages",
            self.graph_base,
            folder.graph_id()
        );
        let top_s = top.to_string();
        let mut query: Vec<(&str, &str)> = vec![
            ("$top", top_s.as_str()),
            ("$select", SELECT),
            ("$orderby", "receivedDateTime desc"),
        ];
        let mut response = self.graph_get(&url, &query, access_token)?;
        if response.0 == 400 {
            // Some mailboxes reject `$orderby` combined with `$top`; retry unsorted.
            query.retain(|(k, _)| *k != "$orderby");
            response = self.graph_get(&url, &query, access_token)?;
        }
        parse_message_response(response, folder)
    }

    fn graph_get(
        &self,
        url: &str,
        query: &[(&str, &str)],
        access_token: &str,
    ) -> Result<(u16, String), ApiError> {
        let response = self
            .http
            .get(url)
            .bearer_auth(access_token)
            .header("Accept", "application/json")
            .query(query)
            .send()
            .map_err(|err| ApiError::network(format!("mail request failed: {err}")))?;
        let status = response.status().as_u16();
        let body = response
            .text()
            .map_err(|err| ApiError::network(format!("mail response read failed: {err}")))?;
        Ok((status, body))
    }

    fn list_outlook(
        &self,
        access_token: &str,
        folder: MailFolder,
        top: usize,
    ) -> Result<Vec<Mail>, ApiError> {
        const SELECT: &str = "Id,Subject,From,ToRecipients,ReceivedDateTime,BodyPreview,Body,IsRead,HasAttachments,WebLink";
        let url = format!(
            "{}/api/v2.0/me/MailFolders('{}')/Messages",
            self.outlook_base,
            folder.outlook_id()
        );
        let top_s = top.to_string();
        let mut query: Vec<(&str, &str)> = vec![
            ("$top", top_s.as_str()),
            ("$select", SELECT),
            ("$orderby", "ReceivedDateTime desc"),
        ];
        let mut response = self.graph_get(&url, &query, access_token)?;
        if response.0 == 400 {
            query.retain(|(k, _)| *k != "$orderby");
            response = self.graph_get(&url, &query, access_token)?;
        }
        parse_message_response(response, folder)
    }
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

/// Classify an error response from the token endpoint.
fn classify_token_error(status: u16, parsed: &TokenResponse, raw_body: &str) -> ApiError {
    let error = parsed.error.clone().unwrap_or_default().to_ascii_lowercase();
    let description = parsed
        .error_description
        .clone()
        .filter(|d| !d.trim().is_empty())
        .unwrap_or_else(|| {
            if raw_body.trim().is_empty() {
                format!("HTTP {status}")
            } else {
                raw_body.trim().to_string()
            }
        });
    let desc_lower = description.to_ascii_lowercase();

    let mut detail = if error.is_empty() {
        format!("HTTP {status}: {description}")
    } else {
        format!("{error}: {description}")
    };
    if let Some(codes) = &parsed.error_codes {
        if !codes.is_empty() && !detail.contains("AADSTS") {
            let joined = codes
                .iter()
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join(",");
            detail.push_str(&format!(" [error_codes: {joined}]"));
        }
    }

    match error.as_str() {
        "invalid_grant" => {
            // Real-world observation: Microsoft answers "scope not consented / not
            // granted" with invalid_grant + AADSTS65001 or AADSTS70000 ("one or more
            // scopes requested are unauthorized or expired"). A narrower profile may work.
            let needs_other_scope = desc_lower.contains("consent")
                || desc_lower.contains("scope")
                || desc_lower.contains("aadsts65001")
                || desc_lower.contains("interaction_required")
                || desc_lower.contains("aadsts50076")
                || desc_lower.contains("aadsts50079")
                || desc_lower.contains("aadsts50074")
                || desc_lower.contains("aadsts50072");
            if needs_other_scope {
                // A narrower scope profile may still work.
                ApiError::new(ErrorKind::ConsentRequired, detail, false)
            } else {
                ApiError::new(ErrorKind::TokenExpired, detail, true)
            }
        }
        "interaction_required" | "consent_required" | "login_required" => {
            ApiError::new(ErrorKind::ConsentRequired, detail, false)
        }
        "invalid_client" | "unauthorized_client" => {
            ApiError::new(ErrorKind::ClientInvalid, detail, true)
        }
        "invalid_scope" | "invalid_request" | "unsupported_grant_type" => {
            ApiError::new(ErrorKind::Api, detail, false)
        }
        "temporarily_unavailable" | "server_error" => {
            ApiError::new(ErrorKind::Api, detail, false)
        }
        "" => {
            if status >= 500 {
                ApiError::new(ErrorKind::Api, detail, false)
            } else {
                ApiError::new(ErrorKind::Unknown, detail, false)
            }
        }
        _ => ApiError::new(ErrorKind::Unknown, detail, false),
    }
}

/// When every scope profile failed, report the most meaningful error.
fn pick_best_error(errors: Vec<ApiError>) -> ApiError {
    fn rank(kind: ErrorKind) -> u8 {
        match kind {
            ErrorKind::TokenExpired | ErrorKind::ShareInvalid => 0,
            ErrorKind::ClientInvalid => 1,
            ErrorKind::ConsentRequired => 2,
            ErrorKind::Api => 3,
            ErrorKind::Parse => 4,
            ErrorKind::Unknown => 5,
            ErrorKind::Network => 6,
        }
    }
    errors
        .into_iter()
        .min_by_key(|err| rank(err.kind))
        .unwrap_or_else(|| ApiError::new(ErrorKind::Unknown, "no scope profile attempted", false))
}

/// Derive the API kind from a JWT access token's audience.
pub fn api_from_token(access_token: &str) -> ApiKind {
    let Some(payload) = access_token.split('.').nth(1) else {
        return ApiKind::Graph;
    };
    let payload = payload.trim_end_matches('=');
    let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload) else {
        return ApiKind::Graph;
    };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return ApiKind::Graph;
    };
    let aud = json
        .get("aud")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if aud.contains("outlook.office.com") || aud.contains("outlook.office365.com") {
        ApiKind::OutlookRest
    } else {
        ApiKind::Graph
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawMessageList {
    value: Vec<RawMessage>,
    #[allow(dead_code)]
    error: Option<serde_json::Value>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawMessage {
    #[serde(alias = "Id")]
    id: String,
    #[serde(alias = "Subject")]
    subject: Option<String>,
    #[serde(alias = "From")]
    from: Option<RawRecipient>,
    #[serde(alias = "ToRecipients")]
    to_recipients: Vec<RawRecipient>,
    #[serde(alias = "ReceivedDateTime")]
    received_date_time: Option<String>,
    #[serde(alias = "BodyPreview")]
    body_preview: Option<String>,
    #[serde(alias = "Body")]
    body: Option<RawBody>,
    #[serde(alias = "IsRead")]
    is_read: Option<bool>,
    #[serde(alias = "HasAttachments")]
    has_attachments: Option<bool>,
    #[serde(alias = "WebLink")]
    web_link: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawBody {
    #[serde(alias = "ContentType")]
    content_type: Option<String>,
    #[serde(alias = "Content")]
    content: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawRecipient {
    #[serde(alias = "EmailAddress")]
    email_address: Option<RawEmailAddress>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawEmailAddress {
    #[serde(alias = "Name")]
    name: Option<String>,
    #[serde(alias = "Address")]
    address: Option<String>,
}

fn parse_message_response(
    (status, body): (u16, String),
    folder: MailFolder,
) -> Result<Vec<Mail>, ApiError> {
    if !(200..300).contains(&status) {
        return Err(classify_api_error(status, &body));
    }
    let list: RawMessageList = serde_json::from_str(&body)
        .map_err(|err| ApiError::new(ErrorKind::Parse, format!("invalid message list: {err}"), false))?;
    Ok(list
        .value
        .into_iter()
        .map(|raw| convert_message(raw, folder))
        .collect())
}

fn classify_api_error(status: u16, body: &str) -> ApiError {
    let parsed: serde_json::Value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
    let code = parsed
        .pointer("/error/code")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let message = parsed
        .pointer("/error/message")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let detail = if message.is_empty() {
        format!("HTTP {status}: {}", truncate_chars(body.trim(), 300))
    } else if code.is_empty() {
        format!("HTTP {status}: {message}")
    } else {
        format!("HTTP {status} {code}: {message}")
    };
    ApiError::new(ErrorKind::Api, detail, false)
}

/// Convert a raw API message into our `Mail` model.
fn convert_message(raw: RawMessage, folder: MailFolder) -> Mail {
    let subject = raw.subject.unwrap_or_default().trim().to_string();

    let (from_name, from_address) = match raw.from.and_then(|r| r.email_address) {
        Some(addr) => (
            addr.name.unwrap_or_default().trim().to_string(),
            addr.address.unwrap_or_default().trim().to_string(),
        ),
        None => (String::new(), String::new()),
    };

    let to = raw
        .to_recipients
        .into_iter()
        .filter_map(|r| r.email_address)
        .map(|addr| {
            let name = addr.name.unwrap_or_default().trim().to_string();
            let address = addr.address.unwrap_or_default().trim().to_string();
            match (name.is_empty(), address.is_empty()) {
                (true, true) => String::new(),
                (true, false) => address,
                (false, true) => name,
                (false, false) if name.eq_ignore_ascii_case(&address) => name,
                (false, false) => format!("{name} <{address}>"),
            }
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");

    let received_at = raw
        .received_date_time
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
        .map(|dt| dt.with_timezone(&Utc));

    let (body_text, _is_html) = match raw.body {
        Some(body) => {
            let content = body.content.unwrap_or_default();
            let is_html = body
                .content_type
                .as_deref()
                .map(|t| t.eq_ignore_ascii_case("html"))
                .unwrap_or(false);
            if is_html {
                (html_to_text(&content), true)
            } else {
                (normalize_plain_text(&content), false)
            }
        }
        None => (String::new(), false),
    };

    let server_preview = raw.body_preview.unwrap_or_default().trim().to_string();
    let preview = if server_preview.is_empty() {
        make_preview(&body_text, 180)
    } else {
        collapse_whitespace(&server_preview)
    };

    let verification_code = extract_verification_code(&subject, &body_text);

    Mail {
        id: raw.id,
        folder,
        subject,
        from_name,
        from_address,
        to,
        received_at,
        preview,
        body_text,
        is_read: raw.is_read.unwrap_or(false),
        has_attachments: raw.has_attachments.unwrap_or(false),
        web_link: raw.web_link.filter(|s| !s.trim().is_empty()),
        verification_code,
    }
}

fn normalize_plain_text(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let normalized = if normalized.chars().count() > 200_000 {
        let mut cut: String = normalized.chars().take(200_000).collect();
        cut.push('…');
        cut
    } else {
        normalized
    };
    let mut lines: Vec<String> = normalized
        .lines()
        .map(|line| line.trim_end().to_string())
        .collect();
    while lines.first().map(|l| l.is_empty()).unwrap_or(false) {
        lines.remove(0);
    }
    while lines.last().map(|l| l.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    // Collapse runs of 3+ newlines to a single blank line.
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut blank = 0usize;
    for line in lines {
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push(line);
    }
    out.join("\n")
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn make_preview(text: &str, max_chars: usize) -> String {
    let collapsed = collapse_whitespace(text);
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

    fn jwt_with_aud(aud: &str) -> String {
        let header = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256"}"#);
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(format!(r#"{{"aud":"{aud}","tid":"x"}}"#));
        format!("{header}.{payload}.signature")
    }

    #[test]
    fn api_kind_from_jwt_audience() {
        assert_eq!(
            api_from_token(&jwt_with_aud("https://graph.microsoft.com")),
            ApiKind::Graph
        );
        assert_eq!(
            api_from_token(&jwt_with_aud("https://outlook.office.com")),
            ApiKind::OutlookRest
        );
        assert_eq!(
            api_from_token(&jwt_with_aud("https://outlook.office365.com")),
            ApiKind::OutlookRest
        );
        assert_eq!(api_from_token("opaque-token"), ApiKind::Graph);
    }

    #[test]
    fn token_error_classification() {
        let parsed = TokenResponse {
            error: Some("invalid_grant".into()),
            error_description: Some(
                "AADSTS700082: The refresh token has expired due to inactivity.".into(),
            ),
            ..Default::default()
        };
        let err = classify_token_error(400, &parsed, "");
        assert_eq!(err.kind, ErrorKind::TokenExpired);
        assert!(err.stop);

        let parsed = TokenResponse {
            error: Some("invalid_grant".into()),
            error_description: Some(
                "AADSTS65001: The user or administrator has not consented to use the application.".into(),
            ),
            ..Default::default()
        };
        let err = classify_token_error(400, &parsed, "");
        assert_eq!(err.kind, ErrorKind::ConsentRequired);
        assert!(!err.stop);

        // Observed from the real Microsoft endpoint when requesting scopes the
        // refresh token was not granted: must not stop trying narrower profiles.
        let parsed = TokenResponse {
            error: Some("invalid_grant".into()),
            error_description: Some(
                "AADSTS70000: The request was denied because one or more scopes requested are unauthorized or expired. The user must first sign in and grant the client application access to the requested scope.".into(),
            ),
            ..Default::default()
        };
        let err = classify_token_error(400, &parsed, "");
        assert_eq!(err.kind, ErrorKind::ConsentRequired);
        assert!(!err.stop);

        let parsed = TokenResponse {
            error: Some("invalid_client".into()),
            error_description: Some("AADSTS700016: Application not found in the directory.".into()),
            ..Default::default()
        };
        let err = classify_token_error(400, &parsed, "");
        assert_eq!(err.kind, ErrorKind::ClientInvalid);
        assert!(err.stop);
    }

    #[test]
    fn converts_graph_html_message() {
        let raw: RawMessage = serde_json::from_str(
            r#"{
                "id": "AAMk1",
                "subject": "Your verification code",
                "from": {"emailAddress": {"name": "Example", "address": "no-reply@example.com"}},
                "toRecipients": [{"emailAddress": {"name": "Alice", "address": "alice@outlook.com"}}],
                "receivedDateTime": "2026-12-22T06:12:34Z",
                "bodyPreview": "Your code is 482913",
                "body": {"contentType": "html", "content": "<p>Your code is <b>482913</b></p><script>evil()</script>"},
                "isRead": false,
                "hasAttachments": true,
                "webLink": "https://outlook.office.com/owa/?ItemID=x"
            }"#,
        )
        .unwrap();
        let mail = convert_message(raw, MailFolder::Inbox);
        assert_eq!(mail.id, "AAMk1");
        assert_eq!(mail.from_display(), "Example <no-reply@example.com>");
        assert_eq!(mail.to, "Alice <alice@outlook.com>");
        assert_eq!(mail.body_text, "Your code is 482913");
        assert_eq!(mail.verification_code.as_deref(), Some("482913"));
        assert!(mail.has_attachments);
        assert!(mail.received_at.is_some());
        assert_eq!(mail.folder, MailFolder::Inbox);
    }

    #[test]
    fn converts_outlook_rest_pascal_case_message() {
        let raw: RawMessage = serde_json::from_str(
            r#"{
                "Id": "AAMk2",
                "Subject": "登录验证",
                "From": {"EmailAddress": {"Name": "服务", "Address": "noreply@example.cn"}},
                "ToRecipients": [{"EmailAddress": {"Name": "", "Address": "bob@hotmail.com"}}],
                "ReceivedDateTime": "2026-12-22T07:00:00Z",
                "BodyPreview": "",
                "Body": {"ContentType": "Text", "Content": "您的验证码为 771122，请勿泄露。"},
                "IsRead": true,
                "HasAttachments": false,
                "WebLink": ""
            }"#,
        )
        .unwrap();
        let mail = convert_message(raw, MailFolder::Junk);
        assert_eq!(mail.from_display(), "服务 <noreply@example.cn>");
        assert_eq!(mail.to, "bob@hotmail.com");
        assert_eq!(mail.verification_code.as_deref(), Some("771122"));
        assert_eq!(mail.preview, "您的验证码为 771122，请勿泄露。");
        assert!(mail.is_read);
        assert!(mail.web_link.is_none());
        assert_eq!(mail.folder, MailFolder::Junk);
    }

    #[test]
    fn preview_falls_back_to_body() {
        let raw: RawMessage = serde_json::from_str(
            r#"{"id":"1","body":{"contentType":"text","content":"line one\r\nline two\r\n"}}"#,
        )
        .unwrap();
        let mail = convert_message(raw, MailFolder::Inbox);
        assert_eq!(mail.body_text, "line one\nline two");
        assert_eq!(mail.preview, "line one line two");
    }
}
