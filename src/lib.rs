//! Mail Assistant — 邮件取件助手 (core library + egui application).
//!
//! Modules:
//! * [`models`]  — shared data types
//! * [`parser`]  — import line parsing
//! * [`store`]   — local JSON persistence
//! * [`htmltext`]— HTML → plain text conversion
//! * [`code`]    — verification code extraction
//! * [`api`]     — OAuth2 refresh-token flow and mail fetching
//! * [`icloud`]  — iCloud Hide My Email share-link API (`/api/messages`)
//! * [`totp`]    — 2FA verification codes (TOTP RFC 6238 / HOTP, Base32, otpauth URI)
//! * [`i18n`]    — 简体中文 / English strings
//! * [`theme`]   — light / dark palettes and fonts
//! * [`widgets`] — custom-painted egui widgets
//! * [`app`]     — the egui application

pub mod api;
pub mod app;
pub mod code;
pub mod demo;
pub mod htmltext;
pub mod i18n;
pub mod icloud;
pub mod models;
pub mod parser;
pub mod store;
pub mod theme;
pub mod totp;
pub mod widgets;
