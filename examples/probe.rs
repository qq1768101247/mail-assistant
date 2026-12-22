//! Diagnostic probe: tests a real account against the Microsoft token endpoint.
//!
//! Usage (environment variables keep secrets out of shell history/args):
//!   TEST_EMAIL, TEST_PASSWORD, TEST_CLIENT_ID, TEST_REFRESH_TOKEN
//!
//! Only non-secret metadata is printed.

use mail_assistant::api::{MailClient, SCOPE_PROFILES};
use mail_assistant::models::{Account, MailFolder};

fn main() {
    let account = Account {
        id: "probe".into(),
        email: std::env::var("TEST_EMAIL").expect("TEST_EMAIL"),
        password: std::env::var("TEST_PASSWORD").unwrap_or_default(),
        client_id: std::env::var("TEST_CLIENT_ID").expect("TEST_CLIENT_ID"),
        refresh_token: std::env::var("TEST_REFRESH_TOKEN").expect("TEST_REFRESH_TOKEN"),
        ..Default::default()
    };

    let client = MailClient::new().expect("build client");

    println!("== per-profile token attempts ==");
    for profile in SCOPE_PROFILES {
        match client.try_refresh_with_profile(&account.client_id, &account.refresh_token, profile) {
            Ok(outcome) => println!(
                "[{}] OK api={:?} rotated={} token_len={}",
                profile.id,
                outcome.api,
                outcome.refresh_token.is_some(),
                outcome.access_token.len()
            ),
            Err(err) => println!(
                "[{}] ERR kind={:?} stop={} detail={}",
                profile.id,
                err.kind,
                err.stop,
                err.detail.chars().take(220).collect::<String>()
            ),
        }
    }

    println!("== fetch (inbox + junk, top 10) ==");
    match client.fetch(&account, &[MailFolder::Inbox, MailFolder::Junk], 10) {
        Ok(result) => {
            println!(
                "OK profile={} rotated={} mails={}",
                result.profile_id,
                result.refresh_token.is_some(),
                result.mails.len()
            );
            for mail in &result.mails {
                println!(
                    "- [{}] {:?} | from={} | to={} | code={:?} | subject={}",
                    match mail.folder {
                        MailFolder::Inbox => "INBOX",
                        MailFolder::Junk => "JUNK",
                    },
                    mail.received_at,
                    mail.from_display(),
                    mail.to,
                    mail.verification_code,
                    mail.subject
                );
                println!("  preview: {}", mail.preview.chars().take(160).collect::<String>());
                println!("  body: {}", mail.body_text.chars().take(400).collect::<String>().replace('\n', " / "));
            }
        }
        Err(err) => println!(
            "ERR kind={:?} detail={}",
            err.kind,
            err.detail.chars().take(400).collect::<String>()
        ),
    }
}
