//! Helper: fetch mail for every iCloud account in the default store and print
//! a short, non-secret summary (no tokens or share links are printed).
//!
//!   cargo run --example icloud_check

use mail_assistant::api::MailClient;
use mail_assistant::models::MailFolder;
use mail_assistant::store::Store;

fn main() {
    let store = Store::open_default();
    println!("store={} accounts={}", store.path().display(), store.accounts().len());
    let client = match MailClient::new() {
        Ok(client) => client,
        Err(err) => {
            println!("client init failed: {:?} {}", err.kind, err.detail);
            return;
        }
    };
    for acc in store.accounts().iter().filter(|a| a.is_icloud()) {
        println!("\n=== {} ({:?}) ===", acc.email, acc.provider());
        match client.fetch(acc, &[MailFolder::Inbox], 5) {
            Ok(result) => {
                println!(
                    "OK profile={} mails={} notices={:?}",
                    result.profile_id,
                    result.mails.len(),
                    result.notices
                );
                for mail in &result.mails {
                    let folder = match mail.folder {
                        MailFolder::Inbox => "INBOX",
                        MailFolder::Junk => "JUNK",
                    };
                    println!(
                        "- [{}] {:?} | from={} | to={} | code={:?} | subject={}",
                        folder,
                        mail.received_at.map(|dt| dt.to_rfc3339()),
                        mail.from_display(),
                        mail.to,
                        mail.verification_code,
                        mail.subject
                    );
                    println!(
                        "  body({} chars): {}",
                        mail.body_text.chars().count(),
                        mail.preview.chars().take(120).collect::<String>()
                    );
                }
            }
            Err(err) => println!("ERR kind={:?} stop={} detail={}", err.kind, err.stop, err.detail),
        }
    }
}
