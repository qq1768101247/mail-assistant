//! Helper: print the current TOTP code for a Base32 secret or `otpauth://` URI.
//!
//!   cargo run --example totp -- JBSWY3DPEHPK3PXP

use mail_assistant::totp;

fn main() {
    let Some(input) = std::env::args().nth(1) else {
        eprintln!("usage: totp <base32-secret | otpauth://totp/...>");
        std::process::exit(2);
    };
    match totp::parse_totp(&input) {
        Ok(config) => {
            let now = totp::now_unix();
            let current = totp::code_at_time(&config, now);
            println!(
                "code={} formatted={} remaining={}s period={}s digits={} algorithm={} unix_time={}",
                current.code,
                totp::format_code(&current.code),
                current.remaining,
                config.period,
                config.digits,
                config.algorithm.label(),
                now
            );
            if !config.issuer.is_empty() || !config.account.is_empty() {
                println!("issuer={} account={}", config.issuer, config.account);
            }
        }
        Err(err) => {
            eprintln!("invalid 2FA input: {err:?}");
            std::process::exit(1);
        }
    }
}
