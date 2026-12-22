//! Helper: import account lines from the `SEED_TEXT` environment variable into
//! the default store (same file the GUI uses), then save.
//!
//!   SEED_TEXT='email----password----client_id----refresh_token----recovery----recovery_pw' cargo run --example seed

use mail_assistant::models::now_secs;
use mail_assistant::parser::parse_import_text;
use mail_assistant::store::Store;

fn main() {
    let text = std::env::var("SEED_TEXT").expect("SEED_TEXT");
    let report = parse_import_text(&text);
    println!(
        "parsed={} invalid={} duplicates={}",
        report.accounts.len(),
        report.invalid.len(),
        report.duplicates
    );
    for inv in &report.invalid {
        println!("  invalid line {}: {:?}", inv.line, inv.reason);
    }
    let mut store = Store::open_default();
    let stats = store.upsert_parsed(&report.accounts, now_secs());
    store.save().expect("save store");
    println!("store={} stats={stats:?}", store.path().display());
}
