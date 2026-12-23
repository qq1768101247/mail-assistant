//! Demo data for previewing the UI without real accounts.
//!
//! Enable with the `MAIL_ASSISTANT_DEMO` environment variable:
//! * `MAIL_ASSISTANT_DEMO=1`            — demo accounts + mails
//! * `MAIL_ASSISTANT_DEMO=editor`       — also open the account editor window
//! * `MAIL_ASSISTANT_DEMO=dark,en`      — start in dark mode / English
//!
//! Combine flags with commas. Demo accounts are only added to an empty store,
//! so point `MAIL_ASSISTANT_DATA_DIR` at a temporary folder when trying it out.

use chrono::{Duration, Utc};

use crate::code::extract_verification_code;
use crate::models::{make_account_id, make_totp_entry_id, Account, Lang, Mail, MailFolder, Service, TotpEntry};

/// 2FA test secret used by the demo data and the 2FA demo flag.
pub const DEMO_TOTP_SECRET: &str = "JBSWY3DPEHPK3PXP";

/// Example 2FA entries for previewing the Ente Auth style manager page.
/// All secrets are public RFC/example values, never real credentials.
pub fn demo_totp_entries(now: i64, lang: Lang) -> Vec<TotpEntry> {
    let examples = [
        (
            "GitHub",
            "alice@example.com",
            "otpauth://totp/GitHub:alice%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=GitHub&digits=6&period=30&algorithm=SHA1",
            "GitHub 登录两步验证 · 6 位 / 30 秒",
            "GitHub sign-in 2FA · 6 digits / 30s",
        ),
        (
            "Google",
            "alice@gmail.com",
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
            "Google 账号示例（RFC 6238 测试密钥）",
            "Google account example (RFC 6238 test secret)",
        ),
        (
            "Cloudflare",
            "ops@example.com",
            "otpauth://totp/Cloudflare:ops%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=Cloudflare&digits=6&period=30&algorithm=SHA256",
            "SHA256 · 6 位 / 30 秒",
            "SHA256 · 6 digits / 30s",
        ),
        (
            "示例服务",
            "demo",
            "JBSWY3DPEHPK3PXP",
            "Base32 密钥示例，点击验证码即可复制",
            "Example Base32 secret; click Copy for the code",
        ),
    ];
    examples
        .iter()
        .enumerate()
        .map(|(i, (name, account, secret, note_zh, note_en))| TotpEntry {
            id: make_totp_entry_id(now as u64 + i as u64),
            name: (*name).to_string(),
            account: (*account).to_string(),
            secret: (*secret).to_string(),
            note: match lang {
                Lang::Zh => (*note_zh).to_string(),
                Lang::En => (*note_en).to_string(),
            },
            created_at: now - (examples.len() - i) as i64 * 60,
            updated_at: now - (examples.len() - i) as i64 * 60,
        })
        .collect()
}

pub fn demo_accounts(now: i64) -> Vec<Account> {
    let seed = [
        (
            "demo.outlook@outlook.com",
            "Outlook-Pass-01",
            "11111111-2222-3333-4444-555555555555",
            "M.C514_DEMO.0.U.-Cdemo-refresh-token-outlook",
            "recovery.one@example.com",
            "Recovery#01",
        ),
        (
            "demo.hotmail@hotmail.com",
            "Hotmail-Pass-02",
            "66666666-7777-8888-9999-000000000000",
            "M.C534_DEMO.0.U.-Cdemo-refresh-token-hotmail",
            "recovery.two@example.com",
            "Recovery#02",
        ),
        (
            "demo@example.org",
            "Custom-Pass-03",
            "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
            "M.C999_DEMO.0.U.-Cdemo-refresh-token-custom",
            "",
            "",
        ),
    ];
    let mut accounts: Vec<Account> = seed
        .iter()
        .enumerate()
        .map(|(i, (email, password, client_id, refresh_token, recovery_email, recovery_password))| {
            Account {
                id: make_account_id(email, 1000 + i as u64),
                email: (*email).to_string(),
                password: (*password).to_string(),
                client_id: (*client_id).to_string(),
                refresh_token: (*refresh_token).to_string(),
                service: Service::Microsoft,
                icloud_url: String::new(),
                totp_secret: String::new(),
                recovery_email: (*recovery_email).to_string(),
                recovery_password: (*recovery_password).to_string(),
                created_at: now - 86_400 * 5,
                updated_at: now - 3_600,
                last_fetched_at: if i < 2 { Some(now - 600) } else { None },
                last_error: None,
                auth_profile: Some("graph-rw".to_string()),
            }
        })
        .collect();
    accounts.push(Account {
        id: make_account_id("demo.icloud@icloud.com", 1003),
        email: "demo.icloud@icloud.com".to_string(),
        service: Service::ICloud,
        icloud_url: "https://icloud.mida.vip/messages/demo.icloud%40icloud.com?token=0000000000000000000000000000000000000000000000000000000000000000".to_string(),
        created_at: now - 86_400 * 2,
        updated_at: now - 1_800,
        last_fetched_at: Some(now - 300),
        ..Default::default()
    });
    accounts
}

#[allow(clippy::too_many_arguments)]
fn make_mail(
    id: &str,
    folder: MailFolder,
    subject: &str,
    from_name: &str,
    from_address: &str,
    to: &str,
    received_at: chrono::DateTime<Utc>,
    preview: &str,
    body: &str,
    is_read: bool,
    has_attachments: bool,
) -> Mail {
    Mail {
        id: id.to_string(),
        folder,
        subject: subject.to_string(),
        from_name: from_name.to_string(),
        from_address: from_address.to_string(),
        to: to.to_string(),
        received_at: Some(received_at),
        preview: preview.to_string(),
        body_text: body.to_string(),
        is_read,
        has_attachments,
        web_link: None,
        verification_code: extract_verification_code(subject, body),
    }
}

pub fn demo_mails() -> Vec<Mail> {
    let now = Utc::now();
    let mut mails = vec![
        make_mail(
            "demo-1",
            MailFolder::Inbox,
            "G-482913 is your Google verification code",
            "Google",
            "no-reply@accounts.google.com",
            "demo.outlook@outlook.com",
            now - Duration::minutes(2),
            "G-482913 is your Google verification code. If you didn't request this code, you can safely ignore this email.",
            "Hi Demo,\n\nG-482913 is your Google verification code.\n\nIf you didn't request this code, you can safely ignore this email. Someone else might have typed your email address by mistake.\n\nThanks,\nThe Google Accounts team",
            false,
            false,
        ),
        make_mail(
            "demo-2",
            MailFolder::Inbox,
            "【示例科技】登录验证码",
            "示例科技",
            "no-reply@example-tech.cn",
            "demo.hotmail@hotmail.com",
            now - Duration::minutes(18),
            "您正在登录示例科技账号，本次操作的验证码为 731904，5 分钟内有效。",
            "尊敬的用户：\n\n您正在登录示例科技账号，本次操作的验证码为 731904，5 分钟内有效。请勿将验证码泄露给他人。\n\n如果这不是您本人的操作，请忽略此邮件。\n\n示例科技 安全团队",
            false,
            true,
        ),
        make_mail(
            "demo-3",
            MailFolder::Junk,
            "Microsoft account security code",
            "Microsoft account team",
            "account-security-noreply@accountprotection.microsoft.com",
            "demo.outlook@outlook.com",
            now - Duration::hours(3),
            "Please use the following security code for the Microsoft account de***@outlook.com. Security code: 558120",
            "Please use the following security code for the Microsoft account de***@outlook.com.\n\nSecurity code: 558120\n\nIf you didn't request this, you can ignore this email.\n\nThanks,\nThe Microsoft account team",
            true,
            false,
        ),
        make_mail(
            "demo-4",
            MailFolder::Inbox,
            "本周产品更新 · 第 42 期",
            "产品团队",
            "newsletter@example.org",
            "demo.outlook@outlook.com",
            now - Duration::days(1) - Duration::hours(2),
            "这是本周的产品更新摘要：新增深色模式、支持批量导入账号、邮件正文支持验证码高亮。",
            "你好，\n\n这是本周的产品更新摘要：\n\n• 新增深色模式\n• 支持批量导入账号\n• 邮件正文支持验证码高亮\n\n感谢你的支持！\n\n产品团队",
            true,
            false,
        ),
    ];
    mails.sort_by(|a, b| b.received_at.cmp(&a.received_at));
    mails
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_mails_extract_codes() {
        let mails = demo_mails();
        let codes: Vec<Option<&str>> = mails
            .iter()
            .map(|m| m.verification_code.as_deref())
            .collect();
        assert!(codes.contains(&Some("G-482913")));
        assert!(codes.contains(&Some("731904")));
        assert!(codes.contains(&Some("558120")));
        assert!(codes.contains(&None));
    }
}
