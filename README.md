# Mail Assistant · 邮件取件助手

**English** | [简体中文](README.zh-CN.md)

![Rust](https://img.shields.io/badge/Rust-1.92%2B-orange?logo=rust)
![egui](https://img.shields.io/badge/egui-0.35-blue)
![License](https://img.shields.io/badge/license-MIT-green)

A local desktop mailbox manager and mail fetcher written in **Rust + egui** (eframe / egui 0.35).
Its UI and workflow are inspired by [email.nloop.cc](https://email.nloop.cc/), with local account
persistence and three built-in account types:

- **Microsoft mailboxes** (Outlook / Hotmail / Live / MSN / custom domains) via OAuth2 refresh-token
  flow against Microsoft Graph or Outlook REST.
- **iCloud Hide My Email** aliases via share links using the public `/api/messages` API
  (documented at [icloud.mida.vip/docs](https://icloud.mida.vip/docs)).
- **2FA / TOTP authenticator** (RFC 6238) for per-account secrets and ad-hoc secrets / `otpauth://` URIs.

![Light theme](docs/screenshot-light.png)

## Table of contents

- [Features](#features)
- [Screenshots](#screenshots)
- [Getting started](#getting-started)
- [Usage](#usage)
- [Mail APIs](#mail-apis)
- [2FA verification codes (TOTP)](#2fa-verification-codes-totp)
- [Environment variables](#environment-variables)
- [Project structure](#project-structure)
- [Testing](#testing)
- [Data & security](#data--security)
- [FAQ / Troubleshooting](#faq--troubleshooting)
- [Limitations](#limitations)
- [License](#license)

## Features

### Account import & persistence

- **Microsoft format** — six fields per line, separated by `----`:

  ```text
  email----password----client_id----refresh_token----recovery_email----recovery_password
  ```

  Four-field (`email----password----client_id----refresh_token`) and five-field lines are also
  accepted. Refresh tokens that themselves contain `----` are handled by locating the recovery
  email (the first email-shaped field after the token).
- **iCloud format** — any of the following, one per line:

  ```text
  email----https://icloud.mida.vip/messages/<email>?token=<token>
  email----<token>
  https://icloud.mida.vip/messages/<email>?token=<token>
  ```

  Decorative header / separator lines in pasted card content (`=== 卡密内容 ===`, `-----`,
  `【…】`) are skipped automatically.
- Paste into the **Mailbox data** box and click **Parse & import** (or press `Ctrl+Enter`), or use
  **Import file** (`.txt` / `.csv` / `.log`).
- **Smart merge** — new emails are added; existing emails (case-insensitive) are updated only when
  fields change; identical lines count as unchanged. Re-importing the same email as the other
  service switches the account type. Invalid lines are reported with a reason (missing separator,
  invalid email, empty `client_id`, empty `refresh_token`, invalid share link).
- **Persistence** — accounts and UI settings are saved immediately to a local JSON file using an
  atomic write (temp file + rename):
  - Windows: `%APPDATA%\MailAssistant\store.json`
  - Override the folder with `MAIL_ASSISTANT_DATA_DIR`.
- When Microsoft rotates the `refresh_token` during a fetch, the new token is written back and
  saved automatically.
- A corrupted data file is backed up as `store.json.corrupt` (with a toast warning) instead of
  being silently discarded.
- Re-importing an account never overwrites its 2FA secret.

### Account management

- Group sidebar: All mailboxes / Outlook / Hotmail / Live / MSN / iCloud / Other, with live counts.
- Search mailboxes; sort by import order (Default) or email address.
- Account context menu: View / Edit, Copy email, Copy password, Copy share link (iCloud),
  Copy 2FA code (when a 2FA secret is configured), Copy full line, Copy recovery email,
  Copy recovery password.
- Footer buttons **Copy selected** / **Copy all** export accounts in the same `----` format
  (iCloud accounts export as `email----share_url`), ready to be imported again.
- **Account details window** — view and edit every field:
  - Microsoft: email, password, client_id, refresh_token, recovery email, recovery password.
  - iCloud: email, share link.
  - All accounts: optional 2FA secret.
  - Passwords, tokens, share links and 2FA secrets are masked by default with Show / Hide and
    Copy buttons. The window also shows created / updated / last fetch timestamps and the last
    error with its raw detail. Deleting an account requires a second confirmation.

### Mail fetching

- Folder tabs: All mail (Inbox + Junk merged and de-duplicated), Inbox, Junk. iCloud accounts only
  have a single inbox, so the folder tabs are hidden for them automatically.
- Fetch modes: **Latest one** or **All mail**, with limits of 20 / 50 / 100 messages.
- Fetching runs on a background thread so the UI stays responsive.
- Mail list search, plus an **All / Code** filter that shows only mails with a detected
  verification code.
- Mail cards show sender, time, subject, preview, folder badge, verification-code badge and a
  **Latest** marker.
- Mail detail: subject, sender, recipient, date; a **verification code card** with one-click copy
  (the code is also highlighted in the body); selectable body text.
- HTML bodies are converted to plain text safely — no scripts are executed and no remote content
  is loaded, avoiding tracking pixels — while keeping paragraphs, lists, tables and link text.
- Service notices (for example an expired iCloud share) are shown as toast notifications after a
  fetch.

### Verification code extraction

- Recognizes common Chinese and English templates, e.g. `验证码：123456`, `您的验证码为…`,
  `123456 是您的验证码`, `G-482913 is your Google verification code`, `Security code: 123456`,
  `Use the code 123456`, `Login code: 4821`, `Steam Guard code: ABC12`, and GitHub 8-digit launch
  codes (`entering the code below: 92674488`).
- Handles zero-width characters, HTML entities and full-width digits; rejects zip codes, promo
  codes, phone numbers, years and long order numbers.
- For iCloud mail, the API-provided `verificationCode` is preferred; when it is empty the local
  extractor runs on the subject and body.

### Interface

- **Two main pages** switched from the top bar: **📧 Mail** (mailbox management) and
  **🔐 2FA Vault** (Ente Auth style authenticator manager, see below). The active page is remembered
  across restarts.
- Simplified Chinese / English toggle; light / dark theme.
- Automatically loads a system CJK font (Microsoft YaHei on Windows, PingFang on macOS, Noto /
  WenQuanYi on Linux); emoji are rendered with egui's bundled emoji fonts.
- Toast notifications in the bottom-right corner; a procedurally drawn window / taskbar icon.
- Account list shows provider avatar + badge and fetch status (last fetch time or last failure).

## Screenshots

| Light theme — mail list, 2FA card and mail detail | Dark theme — account details with 2FA secret |
| --- | --- |
| ![Light theme](docs/screenshot-light.png) | ![Dark theme](docs/screenshot-dark.png) |
| **2FA Vault — light theme** | **2FA Vault — dark theme (English)** |
| ![2FA Vault light](docs/screenshot-2fa.png) | ![2FA Vault dark](docs/screenshot-2fa-dark.png) |

## Getting started

### Prerequisites

- **Rust 1.92 or newer** (developed and tested with Rust 1.94 on Windows 11 MSVC).
- Windows: MSVC build tools (`Visual Studio Build Tools` with the C++ workload).
- macOS: Xcode Command Line Tools.
- Linux: a C toolchain plus the usual desktop / TLS development packages for `eframe` (X11 or
  Wayland) and `native-tls` (OpenSSL), e.g. `pkg-config`, `libssl-dev`, `libxkbcommon-dev` and the
  X11 / Wayland client libraries.

### Build and run

```powershell
# Run from source (debug build)
cargo run

# Release build: target\release\mail-assistant.exe
cargo build --release
```

Run the release binary directly afterwards:

```powershell
.\target\release\mail-assistant.exe
```

### First steps

1. Paste your account lines into **Mailbox data** and click **Parse & import**.
2. Select an account in the list and click **Fetch mail**.
3. Click a mail in the middle list to read it and copy its verification code.
4. Click **🔐 2FA** in the top bar to generate TOTP codes for any Base32 secret or `otpauth://` URI.

### Command-line helpers

The repository contains small examples that reuse the same library and data file:

```powershell
# Import lines from an environment variable into the default store
$env:SEED_TEXT = "email----password----client_id----refresh_token----recovery----recovery_pw"
cargo run --example seed

# Diagnose a Microsoft account: try every scope profile and fetch 10 mails (no secrets printed)
$env:TEST_EMAIL = "..."; $env:TEST_CLIENT_ID = "..."; $env:TEST_REFRESH_TOKEN = "..."
cargo run --example probe

# Fetch every iCloud account in the store and print a non-secret summary
cargo run --example icloud_check

# Print the current TOTP code for a Base32 secret or otpauth URI
cargo run --example totp -- JBSWY3DPEHPK3PXP
```

## Usage

### Mailbox data box

```text
# Microsoft (6 fields; 4 or 5 fields also accepted)
alice@outlook.com----P@ssw0rd!----11111111-2222-3333-4444-555555555555----M.C514_BAY.0.U.-Ctoken----backup@example.com----BackupPass#1

# iCloud Hide My Email (share link, token only, or bare link)
sample-alias@icloud.com----https://icloud.mida.vip/messages/sample-alias%40icloud.com?token=<64-hex-token>
another-alias@icloud.com----<64-hex-token>
```

- Lines starting with `#` are comments; blank lines and card headers such as `=== 卡密内容 ===` are
  ignored.
- iCloud `email----token` lines use `https://icloud.mida.vip` as the default host.
- Invalid lines are listed under the input box with line numbers and reasons.

### Mail list toolbar

- **Folder tabs** (Microsoft only): All mail / Inbox / Junk.
- **Fetch mode**: Latest one (top 1) or All mail; limit 20 / 50 / 100.
- **Search**: matches subject, sender, recipient, preview, code and body.
- **Filter**: All / Code.
- **2FA card** (when the selected account has a valid 2FA secret): live code, remaining seconds,
  countdown progress bar and a Copy code button. The countdown turns red during the last 5
  seconds.

## Mail APIs

### Microsoft OAuth2 (Outlook / Hotmail / Live / MSN / custom domains)

- Uses `client_id` + `refresh_token` against the Microsoft identity platform token endpoint
  (`https://login.microsoftonline.com/common/oauth2/v2.0/token`) to obtain an access token, then
  calls the mail API.
- Tries multiple **scope profiles** in order until one succeeds, and remembers the profile that
  worked for each account:

  | Profile | API | Scopes |
  | --- | --- | --- |
  | `graph-rw` | Microsoft Graph | `Mail.ReadWrite` + `Mail.Send` + `offline_access` |
  | `graph-ro` | Microsoft Graph | `Mail.Read` + `offline_access` |
  | `graph-default` | Microsoft Graph | `.default` |
  | `outlook-rw` | Outlook REST v2 | `Mail.ReadWrite` + `Mail.Send` |
  | `outlook-ro` | Outlook REST v2 | `Mail.Read` |
  | `outlook-default` | Outlook REST v2 | `.default` |
  | `no-scope` | Decided from the JWT `aud` claim | Omit `scope`, reuse the token's original grants |

- Errors are classified as: refresh token expired / revoked, interactive consent or MFA required
  (tries the next, narrower profile), invalid `client_id`, network / proxy error, mail API error
  or unexpected payload. Accounts with a failed fetch are marked **⚠ Last fetch failed** and the
  details are visible in the account window.
- Endpoints:
  - Graph: `GET {graph}/me/mailFolders/{inbox|junkemail}/messages?$top=…&$select=…&$orderby=receivedDateTime desc`
    (retried without `$orderby` if the mailbox rejects it with HTTP 400).
  - Outlook REST: `GET {outlook}/api/v2.0/me/MailFolders('Inbox'|'JunkEmail')/Messages`.
- The HTTP client uses the OS certificate store and system proxy, and also honours the
  `HTTPS_PROXY` / `HTTP_PROXY` environment variables.

### iCloud Hide My Email (`icloud.mida.vip`)

API documentation: <https://icloud.mida.vip/docs> (public shared inbox `GET /api/messages`).

- Each iCloud alias is accessed through a share link
  `https://<host>/messages/<alias_email>?token=<token>`. The app extracts the origin, alias and
  token from the link and calls:

  ```text
  GET {origin}/api/messages?alias_email=<email>&token=<token>&range=all
  ```

- The API has no pagination, so the app requests `range=all`, sorts messages locally by
  `receivedAt` (newest first) and keeps the newest 1 / 20 / 50 / 100 messages.
- Field mapping: `fromName` / `fromAddress` → sender, `toAddress` → recipient, `receivedAt`
  (falling back to `createdAt`) → date. The body uses `textContent`; when it is empty,
  `htmlContent` is converted to plain text. Invisible format characters used as preheader padding
  (e.g. GitHub marketing mail) are stripped.
- Verification codes: the API's `verificationCode` is used when present; otherwise the local
  extractor runs on the subject and body.
- Response `notices` (e.g. "share expired, historical mail only" or "mail receiving is limited")
  are shown as toasts after fetching. HTTP 401 / `UNAUTHORIZED` is reported as
  **iCloud share link is invalid or expired**. Expired shares still return HTTP 200 with
  historical mail plus a notice.
- All iCloud messages are shown in the Inbox folder.

## 2FA verification codes (TOTP)

- Implements **TOTP (RFC 6238)** and **HOTP (RFC 4226)** with HMAC-SHA1 / SHA256 / SHA512,
  4–10 digits and a configurable period (defaults: 6 digits, 30 seconds, SHA1).
- Accepted secrets:
  - Raw Base32 (case-insensitive; spaces, `-` and `=` padding are ignored), e.g. `JBSWY3DPEHPK3PXP`.
  - `otpauth://totp/Issuer:account?secret=…&issuer=…&digits=6&period=30&algorithm=SHA1`
    (`hotp://` is rejected with a clear message).
- **2FA Vault manager page (Ente Auth style)** — click **🔐 2FA Vault** in the top bar:
  - Add, edit and delete an unlimited number of 2FA entries. Each entry has a **name / issuer**,
    optional **account** label, **secret** (Base32 or `otpauth://` URI) and free-form **note**.
    When an `otpauth://` URI is entered, the issuer / account / algorithm / digits / period are
    parsed automatically and the name & account fields are pre-filled when empty.
  - All saved entries display their **live codes simultaneously** in a responsive card grid, with a
    circular countdown ring around the avatar, a progress bar, remaining seconds (red in the last
    5 seconds), algorithm / digits / period metadata, notes and one-click **Copy** (plain digits).
    Cards with invalid secrets show the validation error instead of a code.
  - Search by name / account / note, sort by name or creation time, and **From mailboxes** to import
    secrets already attached to mailbox accounts or the quick-code tool.
  - Entries are persisted in `store.json` (`totp_entries`), so they survive restarts. Old store files
    without this field load normally.
- **Per account** — fill in **2FA secret** in the account details window and save. The mail list
  then shows a live 2FA card for that account (code, remaining seconds, progress bar, one-click
  copy; red during the last 5 seconds). The account context menu also offers **Copy 2FA code**.
- **Quick code tool** — click **临时验证码 / Quick code** inside the 2FA Vault page. Type any Base32
  secret or `otpauth://` URI to see the live code, countdown, algorithm / digits / period / issuer /
  account details, with Show / Hide and Copy buttons. The last input is remembered in local settings.
- Codes refresh automatically every period (the UI repaints the countdown every 250 ms); copying
  copies the plain digits only.
- Example (example secret `JBSWY3DPEHPK3PXP`, SHA1 / 6 digits / 30 s):

  | Unix time | Code | Remaining |
  | --- | --- | --- |
  | 59 | `996554` | 1 s |
  | 1111111109 | `071271` | 1 s |
  | 1111111111 | `358462` | 29 s |
  | 1234567890 | `742275` | 30 s |
  | 1700000000 | `324550` | 10 s |

  These values are covered by unit tests together with the official RFC 6238 SHA1 / SHA256 /
  SHA512 test vectors.

## Environment variables

| Variable | Description |
| --- | --- |
| `MAIL_ASSISTANT_DATA_DIR` | Data directory for `store.json` (default `%APPDATA%\MailAssistant` on Windows) |
| `MAIL_ASSISTANT_DEMO` | Demo mode: comma-separated flags such as `1`, `editor`, `icloud`, `2fa`, `totp_editor`, `dark`, `en`. `2fa` seeds example 2FA entries and opens the 2FA Vault; `totp_editor` opens the add/edit dialog. Demo accounts are only seeded into an empty store — point `MAIL_ASSISTANT_DATA_DIR` at a temporary folder |
| `MAIL_ASSISTANT_AUTO_FETCH` | Set to `1` to fetch the selected account automatically on startup (demo / testing) |
| `MAIL_ASSISTANT_OPEN_2FA` | Set to `1` to open the 2FA Vault page on startup (demo / testing) |
| `MAIL_ASSISTANT_TOKEN_URL` | Override the Microsoft token endpoint (default `https://login.microsoftonline.com/common/oauth2/v2.0/token`) |
| `MAIL_ASSISTANT_GRAPH_BASE` | Override the Graph base URL (default `https://graph.microsoft.com/v1.0`) |
| `MAIL_ASSISTANT_OUTLOOK_BASE` | Override the Outlook REST base URL (default `https://outlook.office.com`) |

## Project structure

```text
src/
  main.rs      Entry point, window configuration and procedural app icon
  lib.rs       Library entry point
  models.rs    Data models: Account, Mail, groups, Service, Provider, ErrorKind, settings enums
  parser.rs    `----` account line parser and iCloud share-link parser
  store.rs     JSON persistence, merge / upsert logic, corrupt-file backup
  htmltext.rs  Safe HTML → plain text conversion and HTML entity decoding
  code.rs      Verification code extraction from subject and body
  api.rs       Microsoft OAuth2 refresh-token flow (scope fallback) + Graph / Outlook REST
  icloud.rs    iCloud Hide My Email fetching (GET /api/messages)
  totp.rs      2FA code generation (TOTP / HOTP, Base32, otpauth URI, HMAC-SHA1/256/512)
  demo.rs      Demo data for MAIL_ASSISTANT_DEMO
  i18n.rs      Simplified Chinese / English strings and time formatting
  theme.rs     Light / dark palettes, CJK font loading, egui style
  widgets.rs   Custom-painted buttons, badges, text truncation, code highlighting
  app.rs       egui application: layout, interactions, editor, 2FA window, toasts
examples/
  probe.rs        Diagnostic tool: test each scope profile and fetch with a real Microsoft account
  seed.rs         Import account lines from the SEED_TEXT environment variable into the store
  icloud_check.rs Fetch all iCloud accounts in the store and print a non-secret summary
  totp.rs         Print the current TOTP code for a secret / otpauth URI
tests/
  mock_api.rs     End-to-end API tests against a local mock HTTP server
docs/
  screenshot-light.png, screenshot-dark.png, screenshot-2fa.png, screenshot-2fa-dark.png
```

## Testing

```powershell
cargo test
cargo clippy --all-targets
```

- Unit tests inside `src/`: import parsing (including iCloud share links and card header
  skipping), persistence (including old-data compatibility and 2FA secret retention), HTML → text,
  verification code extraction, OAuth error classification, message conversion, iCloud response
  parsing and error classification, TOTP (Base32 decoding, RFC 6238 SHA1 / SHA256 / SHA512
  vectors, `otpauth://` parsing, `JBSWY3DPEHPK3PXP` known vectors).
- `tests/mock_api.rs`: end-to-end tests with a local mock HTTP server covering token refresh,
  scope fallback, `refresh_token` rotation, Graph / Outlook REST fetching, sorting / limits, error
  classification and iCloud `/api/messages` fetching (sorting, limits, notices, 401 / 400 / parse
  errors). No real account or network access is needed.
- Current status: **77 unit tests + 18 integration tests pass**, `cargo clippy --all-targets`
  reports no warnings.

## Data & security

- `store.json` stores passwords, `refresh_token`s, iCloud share links (which contain their read
  token), 2FA secrets and recovery-mailbox information **in plain text**, locally only. Do not
  share the file, upload it to cloud storage, or commit it to a repository.
- **Copy full line**, **Copy all** and the copy buttons in the account window write sensitive
  fields (including iCloud share links and 2FA secrets) to the clipboard — remember to clear the
  clipboard afterwards.
- Error details may contain Microsoft or iCloud request / trace IDs, but never passwords, tokens
  or share links.
- Use this tool only for mailboxes you own or are authorised to manage, and follow the terms of
  service of your mail providers.

## FAQ / Troubleshooting

- **"Refresh token is expired or revoked"** — the token has expired or been revoked; re-import the
  account with a fresh `refresh_token`.
- **"The app requires interactive consent or MFA"** — the application behind this `client_id`
  needs an interactive sign-in or additional consent and cannot be used with a refresh token
  alone.
- **"iCloud share link is invalid or expired"** — the share link was revoked, expired, or the
  token does not match the alias (HTTP 401). Paste a new share link in the account details window.
  If the share has expired but the API still returns 200, historical mail remains readable and a
  "share expired" toast is shown.
- **"Network error"** — check your connection; if Microsoft or iCloud services need a proxy,
  configure the system proxy or the `HTTPS_PROXY` environment variable.
- **"Invalid 2FA secret"** — make sure the value is valid Base32 (e.g. `JBSWY3DPEHPK3PXP`, only
  `A–Z`, `2–7`) or a complete `otpauth://totp/…?secret=…` URI with `digits` in 4–10, `period` in
  1–3600 seconds and `algorithm` set to SHA1 / SHA256 / SHA512.
- **An account shows "⚠ Last fetch failed"** — right-click → View / Edit to see the classified
  error and its raw detail.
- **`cargo build --release` fails on Windows with `LNK1104: cannot open file …`** — usually caused
  by a project path longer than 260 characters. Move the project to a short path such as
  `C:\mail-assistant`, or use a temporary short target directory:
  `cargo build --release --target-dir C:\ma-target`.
- **Where is my data? Can I back it up?** — everything lives in `store.json` under
  `%APPDATA%\MailAssistant` (or `MAIL_ASSISTANT_DATA_DIR`). Copy that single file to back up or
  migrate; delete an account in the app (or remove the file) to wipe it.

## Limitations

- Microsoft accounts require a `client_id` + `refresh_token` pair that supports the refresh-token
  flow; accounts requiring interactive consent or MFA cannot be fetched headlessly.
- The iCloud API has no pagination and never returns attachment files — the app requests all
  messages and keeps the newest N locally, and attachments are only indicated by a badge.
- The 2FA module supports TOTP only; HOTP (counter-based) URIs are rejected.
- Mail fetching is manual (click **Fetch mail**); there is no background polling scheduler.
- Local storage is plaintext JSON; no master-password encryption is provided.

## License

[MIT](LICENSE) © 2026 qq1768101247

Author & maintainer: [@qq1768101247](https://github.com/qq1768101247)

Third-party crates keep their own licenses. The iCloud integration uses the public share-link API
documented at [icloud.mida.vip/docs](https://icloud.mida.vip/docs); the UI is inspired by
[email.nloop.cc](https://email.nloop.cc/).
