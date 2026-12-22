//! End-to-end tests of the OAuth refresh + mail fetching flow against a local
//! mock HTTP server. No real Microsoft account or network access is needed.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use base64::Engine as _;
use mail_assistant::api::{ApiKind, MailClient};
use mail_assistant::models::{Account, ErrorKind, MailFolder};

#[derive(Clone, Debug)]
struct RecordedRequest {
    #[allow(dead_code)]
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: String,
}

impl RecordedRequest {
    fn path_only(&self) -> &str {
        self.path.split('?').next().unwrap_or("")
    }

    fn query(&self) -> &str {
        self.path.split_once('?').map(|(_, q)| q).unwrap_or("")
    }

    fn form(&self) -> HashMap<String, String> {
        parse_form(&self.body)
    }
}

type Handler = Box<dyn Fn(&RecordedRequest) -> (u16, String) + Send + Sync>;

struct Route {
    method: &'static str,
    path_prefix: &'static str,
    handler: Handler,
}

struct MockServer {
    port: u16,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    routes: Arc<Mutex<Vec<Route>>>,
}

impl MockServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let port = listener.local_addr().unwrap().port();
        let requests: Arc<Mutex<Vec<RecordedRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let routes: Arc<Mutex<Vec<Route>>> = Arc::new(Mutex::new(Vec::new()));

        let reqs = Arc::clone(&requests);
        let rts = Arc::clone(&routes);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let reqs = Arc::clone(&reqs);
                let rts = Arc::clone(&rts);
                thread::spawn(move || handle_connection(stream, reqs, rts));
            }
        });

        Self {
            port,
            requests,
            routes,
        }
    }

    fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn route(
        &self,
        method: &'static str,
        path_prefix: &'static str,
        handler: impl Fn(&RecordedRequest) -> (u16, String) + Send + Sync + 'static,
    ) {
        self.routes.lock().unwrap().push(Route {
            method,
            path_prefix,
            handler: Box::new(handler),
        });
    }

    fn client(&self) -> MailClient {
        MailClient::with_endpoints(
            format!("{}/token", self.base()),
            format!("{}/v1.0", self.base()),
            self.base(),
        )
        .expect("build client")
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().unwrap().clone()
    }

    fn token_requests(&self) -> Vec<RecordedRequest> {
        self.requests()
            .into_iter()
            .filter(|r| r.path_only() == "/token")
            .collect()
    }
}

fn handle_connection(
    mut stream: TcpStream,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    routes: Arc<Mutex<Vec<Route>>>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            break pos + 4;
        }
        match stream.read(&mut tmp) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let content_length: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    while buf.len() < header_end + content_length {
        match stream.read(&mut tmp) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
    }
    let body_end = (header_end + content_length).min(buf.len());
    let body = String::from_utf8_lossy(&buf[header_end..body_end]).to_string();

    let request = RecordedRequest {
        method: method.clone(),
        path: path.clone(),
        headers,
        body,
    };
    requests.lock().unwrap().push(request.clone());

    let path_only = request.path_only();
    let response = {
        let routes = routes.lock().unwrap();
        routes
            .iter()
            .find(|route| route.method == method && path_only.starts_with(route.path_prefix))
            .map(|route| (route.handler)(&request))
    }
    .unwrap_or_else(|| {
        (
            404,
            r#"{"error":{"code":"NotFound","message":"no mock route"}}"#.to_string(),
        )
    });

    let (status, response_body) = response;
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Status",
    };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
        response_body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_form(body: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in body.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(key), percent_decode(value));
    }
    map
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn account(client_id: &str, refresh_token: &str) -> Account {
    Account {
        id: "acc-test".into(),
        email: "alice@outlook.com".into(),
        password: "pw".into(),
        client_id: client_id.into(),
        refresh_token: refresh_token.into(),
        ..Default::default()
    }
}

fn graph_message(id: &str, subject: &str, html: &str, received: &str) -> String {
    format!(
        r#"{{
            "id": "{id}",
            "subject": "{subject}",
            "from": {{"emailAddress": {{"name": "Sender {id}", "address": "sender{id}@example.com"}}}},
            "toRecipients": [{{"emailAddress": {{"name": "", "address": "alice@outlook.com"}}}}],
            "receivedDateTime": "{received}",
            "bodyPreview": "preview {id}",
            "body": {{"contentType": "html", "content": "{html}"}},
            "isRead": false,
            "hasAttachments": false,
            "webLink": "https://outlook.office.com/owa/?ItemID={id}"
        }}"#
    )
}

fn token_ok(access_token: &str, refresh_token: Option<&str>) -> String {
    let refresh = refresh_token
        .map(|t| format!(r#","refresh_token":"{t}""#))
        .unwrap_or_default();
    format!(
        r#"{{"token_type":"Bearer","expires_in":3600,"scope":"x","access_token":"{access_token}"{refresh}}}"#
    )
}

fn oauth_error(error: &str, description: &str) -> String {
    format!(r#"{{"error":"{error}","error_description":"{description}"}}"#)
}

fn jwt(aud: &str) -> String {
    let header = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#);
    let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(format!(r#"{{"aud":"{aud}","iss":"https://login.microsoftonline.com/consumers/v2.0"}}"#));
    format!("{header}.{payload}.sig")
}

#[test]
fn graph_fetch_happy_path_with_token_rotation() {
    let server = MockServer::start();
    server.route("POST", "/token", |req| {
        let form = req.form();
        assert_eq!(form.get("grant_type").map(String::as_str), Some("refresh_token"));
        assert_eq!(form.get("client_id").map(String::as_str), Some("cid-1"));
        assert_eq!(form.get("refresh_token").map(String::as_str), Some("rt-old"));
        let scope = form.get("scope").cloned().unwrap_or_default();
        assert!(scope.contains("https://graph.microsoft.com/Mail.ReadWrite"), "scope: {scope}");
        (200, token_ok("at-graph-1", Some("rt-new")))
    });
    server.route("GET", "/v1.0/me/mailFolders/inbox/messages", |req| {
        assert_eq!(
            req.headers.get("authorization").map(String::as_str),
            Some("Bearer at-graph-1")
        );
        assert!(req.query().contains("top=20"), "query: {}", req.query());
        assert!(req.query().contains("orderby=receivedDateTime"), "query: {}", req.query());
        let body = format!(
            r#"{{"value":[{},{}]}}"#,
            graph_message("m-old", "Old newsletter", "<p>No code here</p>", "2026-12-21T08:00:00Z"),
            graph_message(
                "m-new",
                "Security code",
                "<p>Your verification code is <b>482913</b></p>",
                "2026-12-22T09:30:00Z"
            )
        );
        (200, body)
    });
    server.route("GET", "/v1.0/me/mailFolders/junkemail/messages", |_req| {
        let body = format!(
            r#"{{"value":[{}]}}"#,
            graph_message("m-junk", "Verify", "<p>验证码：771122，请勿泄露。</p>", "2026-12-22T10:00:00Z")
        );
        (200, body)
    });

    let client = server.client();
    let acct = account("cid-1", "rt-old");
    let result = client
        .fetch(&acct, &[MailFolder::Inbox, MailFolder::Junk], 20)
        .expect("fetch should succeed");

    assert_eq!(result.refresh_token.as_deref(), Some("rt-new"));
    assert_eq!(result.profile_id, "graph-rw");
    assert_eq!(result.mails.len(), 3);
    // Sorted newest first: junk 10:00, inbox 09:30, inbox 08:00 (previous day).
    assert_eq!(result.mails[0].id, "m-junk");
    assert_eq!(result.mails[0].folder, MailFolder::Junk);
    assert_eq!(result.mails[0].verification_code.as_deref(), Some("771122"));
    assert_eq!(result.mails[1].id, "m-new");
    assert_eq!(result.mails[1].folder, MailFolder::Inbox);
    assert_eq!(result.mails[1].body_text, "Your verification code is 482913");
    assert_eq!(result.mails[1].verification_code.as_deref(), Some("482913"));
    assert_eq!(result.mails[1].from_display(), "Sender m-new <senderm-new@example.com>");
    assert_eq!(result.mails[2].id, "m-old");
    assert_eq!(result.mails[2].verification_code, None);

    let token_requests = server.token_requests();
    assert_eq!(token_requests.len(), 1, "should stop after the first working profile");
}

#[test]
fn limit_truncates_merged_folders_and_latest_mode_fetches_one() {
    let server = MockServer::start();
    server.route("POST", "/token", |_| (200, token_ok("at", None)));
    server.route("GET", "/v1.0/me/mailFolders/inbox/messages", |req| {
        assert!(req.query().contains("top=1"), "query: {}", req.query());
        (
            200,
            format!(
                r#"{{"value":[{}]}}"#,
                graph_message("inbox-1", "A", "<p>1</p>", "2026-12-22T08:00:00Z")
            ),
        )
    });
    server.route("GET", "/v1.0/me/mailFolders/junkemail/messages", |_req| {
        (
            200,
            format!(
                r#"{{"value":[{}]}}"#,
                graph_message("junk-1", "B", "<p>2</p>", "2026-12-22T09:00:00Z")
            ),
        )
    });

    let client = server.client();
    let acct = account("cid", "rt");
    let result = client
        .fetch(&acct, &[MailFolder::Inbox, MailFolder::Junk], 1)
        .expect("fetch should succeed");
    assert_eq!(result.mails.len(), 1);
    assert_eq!(result.mails[0].id, "junk-1");
    assert!(result.refresh_token.is_none());
}

#[test]
fn scope_fallback_to_outlook_rest_and_profile_memory() {
    let server = MockServer::start();
    server.route("POST", "/token", |req| {
        let form = req.form();
        let scope = form.get("scope").cloned().unwrap_or_default();
        if scope.contains("graph.microsoft.com/Mail.ReadWrite") {
            return (
                400,
                oauth_error(
                    "invalid_grant",
                    "AADSTS65001: The user or administrator has not consented to use the application.",
                ),
            );
        }
        if scope.contains("graph.microsoft.com/Mail.Read") {
            return (400, oauth_error("invalid_scope", "AADSTS70011: invalid scope"));
        }
        if scope.contains("graph.microsoft.com/.default") {
            return (400, oauth_error("invalid_scope", "AADSTS70011: invalid scope"));
        }
        if scope.contains("outlook.office.com/Mail.ReadWrite") {
            return (200, token_ok("at-outlook", Some("rt-rotated")));
        }
        (400, oauth_error("invalid_scope", "unexpected scope"))
    });
    server.route("GET", "/api/v2.0/me/MailFolders('Inbox')/Messages", |req| {
        assert_eq!(
            req.headers.get("authorization").map(String::as_str),
            Some("Bearer at-outlook")
        );
        assert!(req.query().contains("top=10"), "query: {}", req.query());
        let body = r#"{"value":[{
            "Id":"rest-1",
            "Subject":"登录验证",
            "From":{"EmailAddress":{"Name":"服务","Address":"noreply@example.cn"}},
            "ToRecipients":[{"EmailAddress":{"Name":"","Address":"alice@outlook.com"}}],
            "ReceivedDateTime":"2026-12-22T07:00:00Z",
            "BodyPreview":"",
            "Body":{"ContentType":"Text","Content":"您的验证码为 771122，请勿泄露。"},
            "IsRead":true,"HasAttachments":false,"WebLink":""
        }]}"#;
        (200, body.to_string())
    });

    let client = server.client();
    let acct = account("cid", "rt");
    let result = client
        .fetch(&acct, &[MailFolder::Inbox], 10)
        .expect("fallback fetch should succeed");
    assert_eq!(result.profile_id, "outlook-rw");
    assert_eq!(result.refresh_token.as_deref(), Some("rt-rotated"));
    assert_eq!(result.mails.len(), 1);
    assert_eq!(result.mails[0].id, "rest-1");
    assert_eq!(result.mails[0].verification_code.as_deref(), Some("771122"));

    let token_requests = server.token_requests();
    let scopes: Vec<String> = token_requests
        .iter()
        .map(|r| r.form().get("scope").cloned().unwrap_or_default())
        .collect();
    assert_eq!(scopes.len(), 4, "expected 4 token attempts, got {scopes:?}");
    assert!(scopes[0].contains("graph.microsoft.com/Mail.ReadWrite"));
    assert!(scopes[3].contains("outlook.office.com/Mail.ReadWrite"));

    // A second fetch with the remembered profile should succeed on the first try.
    let mut remembered = account("cid", "rt-rotated");
    remembered.auth_profile = Some("outlook-rw".into());
    let before = server.token_requests().len();
    let again = client
        .fetch(&remembered, &[MailFolder::Inbox], 10)
        .expect("second fetch");
    assert_eq!(again.profile_id, "outlook-rw");
    let new_requests = &server.token_requests()[before..];
    assert_eq!(new_requests.len(), 1);
    assert!(new_requests[0]
        .form()
        .get("scope")
        .unwrap()
        .contains("outlook.office.com/Mail.ReadWrite"));
}

#[test]
fn no_scope_profile_uses_jwt_audience_to_pick_outlook_rest() {
    let server = MockServer::start();
    let outlook_jwt = jwt("https://outlook.office.com");
    let outlook_jwt_clone = outlook_jwt.clone();
    server.route("POST", "/token", move |req| {
        let form = req.form();
        match form.get("scope") {
            None => (
                200,
                token_ok(&outlook_jwt_clone, None),
            ),
            Some(scope) if scope.is_empty() => (200, token_ok(&outlook_jwt_clone, None)),
            Some(_) => (400, oauth_error("invalid_scope", "AADSTS70011: invalid scope")),
        }
    });
    server.route("GET", "/api/v2.0/me/MailFolders('JunkEmail')/Messages", |_req| {
        (
            200,
            r#"{"value":[{"Id":"j1","Subject":"Code","From":{"EmailAddress":{"Name":"X","Address":"x@y.com"}},"ToRecipients":[],"ReceivedDateTime":"2026-12-22T07:00:00Z","Body":{"ContentType":"Text","Content":"Login code: 123456"},"IsRead":false,"HasAttachments":false,"WebLink":""}]}"#
                .to_string(),
        )
    });

    let client = server.client();
    let acct = account("cid", "rt");
    let result = client
        .fetch(&acct, &[MailFolder::Junk], 5)
        .expect("no-scope fallback should succeed");
    assert_eq!(result.profile_id, "no-scope");
    assert_eq!(result.mails.len(), 1);
    assert_eq!(result.mails[0].verification_code.as_deref(), Some("123456"));

    let token_requests = server.token_requests();
    assert_eq!(token_requests.len(), 7, "six scoped profiles plus the no-scope fallback");
    assert!(!token_requests[6].form().contains_key("scope"));
    // JWT audience was inspected, so the Outlook REST endpoint was used.
    assert!(server
        .requests()
        .iter()
        .any(|r| r.path_only().starts_with("/api/v2.0/me/MailFolders('JunkEmail')/Messages")));
}

#[test]
fn scope_unauthorized_error_falls_back_to_narrower_scope() {
    // Mirrors what the real Microsoft endpoint returns when the refresh token was
    // granted fewer scopes than requested (AADSTS70000, invalid_grant).
    let server = MockServer::start();
    server.route("POST", "/token", |req| {
        let form = req.form();
        let scope = form.get("scope").cloned().unwrap_or_default();
        if scope.contains("Mail.ReadWrite") {
            return (
                400,
                oauth_error(
                    "invalid_grant",
                    "AADSTS70000: The request was denied because one or more scopes requested are unauthorized or expired. The user must first sign in and grant the client application access to the requested scope.",
                ),
            );
        }
        (200, token_ok("at-read-only", Some("rt-new")))
    });
    server.route("GET", "/v1.0/me/mailFolders/inbox/messages", |_req| {
        (
            200,
            format!(
                r#"{{"value":[{}]}}"#,
                graph_message("ro-1", "Hello", "<p>Your verification code is 112233</p>", "2026-12-22T08:00:00Z")
            ),
        )
    });

    let client = server.client();
    let result = client
        .fetch(&account("cid", "rt"), &[MailFolder::Inbox], 5)
        .expect("read-only fallback should succeed");
    assert_eq!(result.profile_id, "graph-ro");
    assert_eq!(result.mails.len(), 1);
    assert_eq!(result.mails[0].verification_code.as_deref(), Some("112233"));
    let scopes: Vec<String> = server
        .token_requests()
        .iter()
        .map(|r| r.form().get("scope").cloned().unwrap_or_default())
        .collect();
    assert_eq!(scopes.len(), 2, "scopes tried: {scopes:?}");
    assert!(scopes[0].contains("Mail.ReadWrite"));
    assert!(scopes[1].contains("graph.microsoft.com/Mail.Read"));
}

#[test]
fn expired_refresh_token_stops_after_first_attempt() {
    let server = MockServer::start();
    server.route("POST", "/token", |_| {
        (
            400,
            oauth_error(
                "invalid_grant",
                "AADSTS700082: The refresh token has expired due to inactivity.",
            ),
        )
    });
    let client = server.client();
    let err = client
        .fetch(&account("cid", "rt-dead"), &[MailFolder::Inbox], 20)
        .expect_err("should fail");
    assert_eq!(err.kind, ErrorKind::TokenExpired);
    assert!(err.detail.contains("AADSTS700082"), "detail: {}", err.detail);
    assert_eq!(server.token_requests().len(), 1);
}

#[test]
fn invalid_client_stops_after_first_attempt() {
    let server = MockServer::start();
    server.route("POST", "/token", |_| {
        (
            401,
            oauth_error(
                "invalid_client",
                "AADSTS700016: Application with identifier 'bad' was not found in the directory.",
            ),
        )
    });
    let client = server.client();
    let err = client
        .fetch(&account("bad", "rt"), &[MailFolder::Inbox], 20)
        .expect_err("should fail");
    assert_eq!(err.kind, ErrorKind::ClientInvalid);
    assert_eq!(server.token_requests().len(), 1);
}

#[test]
fn graph_orderby_rejection_falls_back_to_unsorted_query() {
    let server = MockServer::start();
    server.route("POST", "/token", |_| (200, token_ok("at", None)));
    server.route("GET", "/v1.0/me/mailFolders/inbox/messages", |req| {
        if req.query().contains("orderby") {
            return (
                400,
                r#"{"error":{"code":"InefficientFilter","message":"The restriction or sort order is too complex."}}"#.to_string(),
            );
        }
        (
            200,
            format!(
                r#"{{"value":[{},{}]}}"#,
                graph_message("older", "Older", "<p>1</p>", "2026-12-20T08:00:00Z"),
                graph_message("newer", "Newer", "<p>2</p>", "2026-12-22T08:00:00Z")
            ),
        )
    });

    let client = server.client();
    let result = client
        .fetch(&account("cid", "rt"), &[MailFolder::Inbox], 20)
        .expect("fallback without orderby should succeed");
    assert_eq!(result.mails.len(), 2);
    assert_eq!(result.mails[0].id, "newer");
    assert_eq!(result.mails[1].id, "older");
    let mail_requests: Vec<_> = server
        .requests()
        .into_iter()
        .filter(|r| r.path_only().contains("/messages"))
        .collect();
    assert_eq!(mail_requests.len(), 2);
    assert!(mail_requests[0].query().contains("orderby"));
    assert!(!mail_requests[1].query().contains("orderby"));
}

#[test]
fn mail_api_errors_are_reported() {
    let server = MockServer::start();
    server.route("POST", "/token", |_| (200, token_ok("at", None)));
    server.route("GET", "/v1.0/me/mailFolders/inbox/messages", |_| {
        (
            403,
            r#"{"error":{"code":"ErrorAccessDenied","message":"Access is denied. Check credentials and try again."}}"#.to_string(),
        )
    });
    let client = server.client();
    let err = client
        .fetch(&account("cid", "rt"), &[MailFolder::Inbox], 20)
        .expect_err("should fail");
    assert_eq!(err.kind, ErrorKind::Api);
    assert!(err.detail.contains("403"), "detail: {}", err.detail);
    assert!(err.detail.contains("ErrorAccessDenied"), "detail: {}", err.detail);
}

#[test]
fn empty_client_id_and_refresh_token_are_rejected_without_network() {
    let server = MockServer::start();
    let client = server.client();
    let err = client
        .fetch(&account("", "rt"), &[MailFolder::Inbox], 20)
        .expect_err("empty client id");
    assert_eq!(err.kind, ErrorKind::ClientInvalid);
    let err = client
        .fetch(&account("cid", ""), &[MailFolder::Inbox], 20)
        .expect_err("empty refresh token");
    assert_eq!(err.kind, ErrorKind::TokenExpired);
    assert!(server.requests().is_empty());
}

#[test]
fn network_failure_is_reported_as_network_error() {
    // Bind and immediately drop a listener to obtain a port nobody is listening on.
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let client = MailClient::with_endpoints(
        format!("http://127.0.0.1:{port}/token"),
        format!("http://127.0.0.1:{port}/v1.0"),
        format!("http://127.0.0.1:{port}"),
    )
    .unwrap();
    let err = client
        .fetch(&account("cid", "rt"), &[MailFolder::Inbox], 20)
        .expect_err("connection should fail");
    assert_eq!(err.kind, ErrorKind::Network);
    assert!(err.stop);
}

#[test]
fn api_kind_is_public_for_callers() {
    // Guard against accidental removal of the public ApiKind variants used by docs/tests.
    let kinds = [ApiKind::Graph, ApiKind::OutlookRest, ApiKind::Auto];
    assert_eq!(kinds.len(), 3);
}

// ---------------------------------------------------------------------------
// iCloud Hide My Email (share link → GET {origin}/api/messages)
// ---------------------------------------------------------------------------

const ICLOUD_TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn icloud_account(base: &str, email: &str, token: &str) -> Account {
    let encoded = email.replace('@', "%40");
    Account {
        id: "acc-icloud".into(),
        email: email.into(),
        service: mail_assistant::models::Service::ICloud,
        icloud_url: format!("{base}/messages/{encoded}?token={token}"),
        ..Default::default()
    }
}

fn icloud_email(id: u64, subject: &str, text: Option<&str>, html: Option<&str>, received: &str, code: Option<&str>) -> String {
    let text_json = text.map(|t| serde_json::to_string(t).unwrap()).unwrap_or_else(|| "null".into());
    let html_json = html.map(|h| serde_json::to_string(h).unwrap()).unwrap_or_else(|| "null".into());
    let code_json = code.map(|c| serde_json::to_string(c).unwrap()).unwrap_or_else(|| "null".into());
    format!(
        r#"{{
            "id": {id}, "aliasEmailId": 1, "forwardMailbox": "fwd@example.com",
            "fromName": "GitHub", "fromAddress": "no-reply@example.com",
            "toName": "Hide My Email", "toAddress": "alice@icloud.com",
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

fn icloud_envelope(share_status: &str, notices: &str, emails: &[String]) -> String {
    format!(
        r#"{{"ok":true,"data":{{"aliasEmail":"alice@icloud.com","expiresAt":"2027-01-20T08:57:38.417Z","shareStatus":"{share_status}","notices":[{notices}],"emails":[{}],"checkedAt":"2026-12-22T07:00:00.000Z"}},"meta":{{"requestId":"req_1","timestamp":"2026-12-22T07:00:00.000Z"}}}}"#,
        emails.join(",")
    )
}

fn query_params(query: &str) -> HashMap<String, String> {
    parse_form(query)
}

#[test]
fn icloud_fetch_happy_path() {
    let server = MockServer::start();
    server.route("GET", "/api/messages", |req| {
        let params = query_params(req.query());
        assert_eq!(params.get("alias_email").map(String::as_str), Some("alice@icloud.com"));
        assert_eq!(params.get("token").map(String::as_str), Some(ICLOUD_TOKEN));
        assert_eq!(params.get("range").map(String::as_str), Some("all"));
        assert_eq!(req.method, "GET");
        let body = icloud_envelope(
            "active",
            r#"{"level":"warning","message":"邮件接收功能受限，等待恢复或联系管理员检查"}"#,
            &[
                icloud_email(101, "Old newsletter", Some("No code in this one."), None, "2026-12-21T08:00:00.000Z", None),
                icloud_email(
                    102,
                    "🚀 Your GitHub launch code",
                    Some("\u{034F}\u{200C} \u{034F}\u{200C} \n\nHere's your GitHub launch code!\n\nContinue signing up for GitHub by entering the code below:\n\n92674488\n\nYou can enter it by visiting the link below:\n\nhttps://github.com/account_verifications?verification=88333392-79a1-4c12-8348-64bfebd2df8c&via_launch_code_email=true\n"),
                    Some("<p>ignored html</p>"),
                    "2026-12-22T05:06:18.000Z",
                    None,
                ),
                icloud_email(
                    103,
                    "Your login code",
                    None,
                    Some("<p>Your verification code is <b>482913</b></p><script>evil()</script>"),
                    "2026-12-22T06:00:00.000Z",
                    None,
                ),
            ],
        );
        (200, body)
    });

    let client = server.client();
    let acct = icloud_account(&server.base(), "alice@icloud.com", ICLOUD_TOKEN);
    let result = client
        .fetch(&acct, &[MailFolder::Inbox, MailFolder::Junk], 20)
        .expect("iCloud fetch should succeed");

    assert_eq!(result.profile_id, "icloud");
    assert!(result.refresh_token.is_none());
    assert_eq!(result.notices, vec!["邮件接收功能受限，等待恢复或联系管理员检查".to_string()]);
    assert_eq!(result.mails.len(), 3);

    // Newest first: 103 (06:00), 102 (05:06), 101 (previous day).
    let newest = &result.mails[0];
    assert_eq!(newest.id, "icloud-103");
    assert_eq!(newest.folder, MailFolder::Inbox);
    assert_eq!(newest.body_text, "Your verification code is 482913");
    assert_eq!(newest.verification_code.as_deref(), Some("482913"));
    assert_eq!(newest.from_display(), "GitHub <no-reply@example.com>");
    assert_eq!(newest.to, "alice@icloud.com");
    assert!(newest.received_at.is_some());

    let github = &result.mails[1];
    assert_eq!(github.id, "icloud-102");
    assert_eq!(github.verification_code.as_deref(), Some("92674488"));
    assert!(github.body_text.starts_with("Here's your GitHub launch code!"));
    assert!(!github.body_text.contains('\u{200C}'));
    assert!(github.preview.starts_with("Here's your GitHub launch code!"));

    assert_eq!(result.mails[2].id, "icloud-101");
    assert_eq!(result.mails[2].verification_code, None);

    // Only the iCloud endpoint was called (no Microsoft token request).
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].path_only(), "/api/messages");
    assert!(server.token_requests().is_empty());
}

#[test]
fn icloud_latest_and_limit_truncate_results() {
    let server = MockServer::start();
    server.route("GET", "/api/messages", |_req| {
        let body = icloud_envelope(
            "active",
            "",
            &[
                icloud_email(1, "A", Some("first"), None, "2026-12-20T08:00:00Z", None),
                icloud_email(2, "B", Some("second"), None, "2026-12-22T08:00:00Z", None),
                icloud_email(3, "C", Some("third"), None, "2026-12-21T08:00:00Z", None),
            ],
        );
        (200, body)
    });
    let client = server.client();
    let acct = icloud_account(&server.base(), "alice@icloud.com", ICLOUD_TOKEN);

    let latest = client.fetch(&acct, &[MailFolder::Inbox], 1).unwrap();
    assert_eq!(latest.mails.len(), 1);
    assert_eq!(latest.mails[0].id, "icloud-2");

    let two = client.fetch(&acct, &[MailFolder::Inbox], 2).unwrap();
    let ids: Vec<&str> = two.mails.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["icloud-2", "icloud-3"]);
}

#[test]
fn icloud_expired_share_returns_history_with_notice() {
    let server = MockServer::start();
    server.route("GET", "/api/messages", |_req| {
        let body = icloud_envelope(
            "expired",
            r#"{"level":"info","message":"分享已过期，仅支持查看历史邮件，不再接收新邮件"}"#,
            &[icloud_email(1, "Old mail", Some("验证码：665544"), None, "2026-12-20T08:00:00Z", None)],
        );
        (200, body)
    });
    let client = server.client();
    let acct = icloud_account(&server.base(), "alice@icloud.com", ICLOUD_TOKEN);
    let result = client.fetch(&acct, &[MailFolder::Inbox], 20).unwrap();
    assert_eq!(result.mails.len(), 1);
    assert_eq!(result.mails[0].verification_code.as_deref(), Some("665544"));
    assert_eq!(result.notices.len(), 1);
    assert!(result.notices[0].contains("过期"));
}

#[test]
fn icloud_unauthorized_is_share_invalid() {
    let server = MockServer::start();
    server.route("GET", "/api/messages", |_req| {
        (
            401,
            r#"{"ok":false,"error":{"code":"UNAUTHORIZED","message":"分享链接无效或已失效"},"meta":{"requestId":"req_x"}}"#.to_string(),
        )
    });
    let client = server.client();
    let acct = icloud_account(&server.base(), "alice@icloud.com", ICLOUD_TOKEN);
    let err = client.fetch(&acct, &[MailFolder::Inbox], 20).expect_err("should fail");
    assert_eq!(err.kind, ErrorKind::ShareInvalid);
    assert!(err.stop);
    assert!(err.detail.contains("401"));
    assert!(err.detail.contains("分享链接无效或已失效"));
}

#[test]
fn icloud_api_and_parse_errors_are_classified() {
    let server = MockServer::start();
    server.route("GET", "/api/messages", |_req| {
        (
            400,
            r#"{"ok":false,"error":{"code":"VALIDATION_ERROR","message":"range 必须是 latest / 3d / all"}}"#.to_string(),
        )
    });
    let client = server.client();
    let acct = icloud_account(&server.base(), "alice@icloud.com", ICLOUD_TOKEN);
    let err = client.fetch(&acct, &[MailFolder::Inbox], 20).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Api);
    assert!(err.detail.contains("VALIDATION_ERROR"));

    let server = MockServer::start();
    server.route("GET", "/api/messages", |_req| (200, "not json".to_string()));
    let client = server.client();
    let acct = icloud_account(&server.base(), "alice@icloud.com", ICLOUD_TOKEN);
    let err = client.fetch(&acct, &[MailFolder::Inbox], 20).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Parse);
}

#[test]
fn icloud_network_failure_is_reported_as_network_error() {
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let client = MailClient::with_endpoints(
        format!("http://127.0.0.1:{port}/token"),
        format!("http://127.0.0.1:{port}/v1.0"),
        format!("http://127.0.0.1:{port}"),
    )
    .unwrap();
    let acct = icloud_account(&format!("http://127.0.0.1:{port}"), "alice@icloud.com", ICLOUD_TOKEN);
    let err = client.fetch(&acct, &[MailFolder::Inbox], 20).expect_err("connection should fail");
    assert_eq!(err.kind, ErrorKind::Network);
    assert!(err.stop);
}
