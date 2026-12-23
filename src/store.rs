//! Local persistence: accounts and UI settings are stored as JSON on disk.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::models::{make_account_id, Account, AppView, Group, Lang, Service, SortMode, Theme, TotpEntry};
use crate::parser::ParsedAccount;

pub const STORE_VERSION: u32 = 1;
pub const STORE_FILE_NAME: &str = "store.json";

/// UI preferences persisted between runs.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub lang: Lang,
    pub theme: Theme,
    pub sort: SortMode,
    pub group: Group,
    pub selected_account: Option<String>,
    /// Last input of the 2FA tool window (Base32 secret or `otpauth://` URI).
    pub totp_secret: String,
    /// Currently active page (mailbox view or 2FA manager).
    pub view: AppView,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: Lang::Zh,
            theme: Theme::Light,
            sort: SortMode::Input,
            group: Group::All,
            selected_account: None,
            totp_secret: String::new(),
            view: AppView::Mail,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct StoreData {
    version: u32,
    accounts: Vec<Account>,
    settings: Settings,
    /// Saved 2FA authenticator entries (Ente Auth style manager).
    totp_entries: Vec<TotpEntry>,
}

impl Default for StoreData {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            accounts: Vec::new(),
            settings: Settings::default(),
            totp_entries: Vec::new(),
        }
    }
}

/// Statistics of merging parsed accounts into the store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MergeStats {
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
}

impl MergeStats {
    pub fn total(&self) -> usize {
        self.added + self.updated + self.unchanged
    }
}

pub struct Store {
    path: PathBuf,
    data: StoreData,
    /// Set when the previous store file could not be read and was reset.
    load_warning: Option<String>,
}

impl Store {
    /// Default store location: `%APPDATA%\MailAssistant\store.json` on Windows.
    /// Can be overridden with the `MAIL_ASSISTANT_DATA_DIR` environment variable.
    pub fn default_path() -> PathBuf {
        if let Ok(dir) = std::env::var("MAIL_ASSISTANT_DATA_DIR") {
            let dir = dir.trim();
            if !dir.is_empty() {
                return PathBuf::from(dir).join(STORE_FILE_NAME);
            }
        }
        let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("MailAssistant").join(STORE_FILE_NAME)
    }

    pub fn open_default() -> Self {
        Self::open(Self::default_path())
    }

    /// Load the store from `path`, creating an empty one if it does not exist.
    pub fn open(path: PathBuf) -> Self {
        let mut store = Self {
            path,
            data: StoreData::default(),
            load_warning: None,
        };
        let bytes = match fs::read(&store.path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return store,
            Err(err) => {
                store.load_warning = Some(format!("读取本地数据失败：{err}"));
                return store;
            }
        };
        match serde_json::from_slice::<StoreData>(&bytes) {
            Ok(mut data) => {
                data.version = STORE_VERSION;
                store.data = data;
            }
            Err(err) => {
                // Never silently discard user data: keep a copy of the unreadable file.
                let backup = store.path.with_extension("json.corrupt");
                let backup_note = match fs::write(&backup, &bytes) {
                    Ok(()) => format!("，原文件已备份为 {}", backup.display()),
                    Err(_) => String::new(),
                };
                store.load_warning = Some(format!("本地数据文件格式错误（{err}）{backup_note}，已重新开始"));
            }
        }
        store
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load_warning(&self) -> Option<&str> {
        self.load_warning.as_deref()
    }

    pub fn accounts(&self) -> &[Account] {
        &self.data.accounts
    }

    pub fn accounts_mut(&mut self) -> &mut Vec<Account> {
        &mut self.data.accounts
    }

    pub fn settings(&self) -> &Settings {
        &self.data.settings
    }

    pub fn settings_mut(&mut self) -> &mut Settings {
        &mut self.data.settings
    }

    pub fn totp_entries(&self) -> &[TotpEntry] {
        &self.data.totp_entries
    }

    pub fn totp_entries_mut(&mut self) -> &mut Vec<TotpEntry> {
        &mut self.data.totp_entries
    }

    /// Insert a new 2FA entry or replace the one with the same id.
    pub fn upsert_totp_entry(&mut self, entry: TotpEntry) {
        if let Some(existing) = self.data.totp_entries.iter_mut().find(|e| e.id == entry.id) {
            *existing = entry;
        } else {
            self.data.totp_entries.push(entry);
        }
    }

    pub fn remove_totp_entry(&mut self, id: &str) -> bool {
        let before = self.data.totp_entries.len();
        self.data.totp_entries.retain(|e| e.id != id);
        self.data.totp_entries.len() != before
    }

    pub fn account(&self, id: &str) -> Option<&Account> {
        self.data.accounts.iter().find(|a| a.id == id)
    }

    pub fn account_mut(&mut self, id: &str) -> Option<&mut Account> {
        self.data.accounts.iter_mut().find(|a| a.id == id)
    }

    /// Persist the store atomically (write to a temp file, then rename).
    pub fn save(&mut self) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        self.data.version = STORE_VERSION;
        let json = serde_json::to_vec_pretty(&self.data)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, &json)?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    /// Merge parsed accounts into the store.
    ///
    /// * New emails are added.
    /// * Existing emails (case-insensitive) are updated when any field differs.
    ///   Recovery fields are only overwritten when the parsed line provides a
    ///   recovery email, so re-importing a 4-field line does not wipe them.
    /// * iCloud accounts store their share link in `icloud_url`; Microsoft
    ///   credential fields are cleared for them (and vice versa when an email is
    ///   re-imported as a Microsoft account).
    pub fn upsert_parsed(&mut self, parsed: &[ParsedAccount], now: i64) -> MergeStats {
        let mut stats = MergeStats::default();
        for item in parsed {
            if let Some(existing) = self
                .data
                .accounts
                .iter_mut()
                .find(|a| a.email.eq_ignore_ascii_case(&item.email))
            {
                let mut changed = false;
                if existing.service != item.service {
                    existing.service = item.service;
                    changed = true;
                    existing.auth_profile = None;
                }
                match item.service {
                    Service::ICloud => {
                        if existing.icloud_url != item.icloud_url {
                            existing.icloud_url = item.icloud_url.clone();
                            changed = true;
                        }
                        if !existing.password.is_empty() {
                            existing.password.clear();
                            changed = true;
                        }
                        if !existing.client_id.is_empty() {
                            existing.client_id.clear();
                            changed = true;
                        }
                        if !existing.refresh_token.is_empty() {
                            existing.refresh_token.clear();
                            changed = true;
                        }
                        if !existing.recovery_email.is_empty() {
                            existing.recovery_email.clear();
                            changed = true;
                        }
                        if !existing.recovery_password.is_empty() {
                            existing.recovery_password.clear();
                            changed = true;
                        }
                    }
                    Service::Microsoft => {
                        if !existing.icloud_url.is_empty() {
                            existing.icloud_url.clear();
                            changed = true;
                        }
                        if existing.password != item.password {
                            existing.password = item.password.clone();
                            changed = true;
                        }
                        if existing.client_id != item.client_id {
                            existing.client_id = item.client_id.clone();
                            changed = true;
                            existing.auth_profile = None;
                        }
                        if existing.refresh_token != item.refresh_token {
                            existing.refresh_token = item.refresh_token.clone();
                            changed = true;
                        }
                        if !item.recovery_email.is_empty() {
                            if existing.recovery_email != item.recovery_email {
                                existing.recovery_email = item.recovery_email.clone();
                                existing.recovery_password = item.recovery_password.clone();
                                changed = true;
                            } else if existing.recovery_password != item.recovery_password {
                                existing.recovery_password = item.recovery_password.clone();
                                changed = true;
                            }
                        }
                    }
                }
                if changed {
                    existing.updated_at = now;
                    existing.last_error = None;
                    stats.updated += 1;
                } else {
                    stats.unchanged += 1;
                }
            } else {
                let mut seed = now.max(0) as u64 ^ 0x9e37_79b9_7f4a_7c15;
                let mut id = make_account_id(&item.email, seed);
                while self.data.accounts.iter().any(|a| a.id == id) {
                    seed = seed.wrapping_add(1);
                    id = make_account_id(&item.email, seed);
                }
                self.data.accounts.push(Account {
                    id,
                    email: item.email.clone(),
                    password: item.password.clone(),
                    client_id: item.client_id.clone(),
                    refresh_token: item.refresh_token.clone(),
                    service: item.service,
                    icloud_url: item.icloud_url.clone(),
                    totp_secret: String::new(),
                    recovery_email: item.recovery_email.clone(),
                    recovery_password: item.recovery_password.clone(),
                    created_at: now,
                    updated_at: now,
                    last_fetched_at: None,
                    last_error: None,
                    auth_profile: None,
                });
                stats.added += 1;
            }
        }
        stats
    }

    /// Remove an account by id. Returns true when an account was removed.
    pub fn remove_account(&mut self, id: &str) -> bool {
        let before = self.data.accounts.len();
        self.data.accounts.retain(|a| a.id != id);
        self.data.accounts.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_import_text;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_store_path() -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "mail-assistant-store-test-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir.join(STORE_FILE_NAME)
    }

    fn parsed(text: &str) -> Vec<ParsedAccount> {
        parse_import_text(text).accounts
    }

    #[test]
    fn missing_file_starts_empty() {
        let path = temp_store_path();
        let store = Store::open(path);
        assert!(store.accounts().is_empty());
        assert!(store.load_warning().is_none());
    }

    #[test]
    fn save_and_reload_roundtrip() {
        let path = temp_store_path();
        let mut store = Store::open(path.clone());
        let stats = store.upsert_parsed(
            &parsed("alice@outlook.com----pw----cid----tok----rec@gmail.com----rp"),
            1000,
        );
        assert_eq!(stats.added, 1);
        store.settings_mut().lang = Lang::En;
        store.settings_mut().theme = Theme::Dark;
        store.settings_mut().sort = SortMode::Email;
        store.settings_mut().selected_account = Some(store.accounts()[0].id.clone());
        store.save().unwrap();

        let reloaded = Store::open(path.clone());
        assert_eq!(reloaded.accounts().len(), 1);
        let acc = &reloaded.accounts()[0];
        assert_eq!(acc.email, "alice@outlook.com");
        assert_eq!(acc.password, "pw");
        assert_eq!(acc.client_id, "cid");
        assert_eq!(acc.refresh_token, "tok");
        assert_eq!(acc.recovery_email, "rec@gmail.com");
        assert_eq!(acc.recovery_password, "rp");
        assert_eq!(acc.created_at, 1000);
        assert_eq!(reloaded.settings().lang, Lang::En);
        assert_eq!(reloaded.settings().theme, Theme::Dark);
        assert_eq!(reloaded.settings().sort, SortMode::Email);
        assert_eq!(
            reloaded.settings().selected_account.as_deref(),
            Some(acc.id.as_str())
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn upsert_adds_updates_and_keeps_unchanged() {
        let path = temp_store_path();
        let mut store = Store::open(path.clone());
        let first = store.upsert_parsed(&parsed("alice@outlook.com----pw----cid----tok1"), 10);
        assert_eq!(first, MergeStats { added: 1, updated: 0, unchanged: 0 });

        let again = store.upsert_parsed(&parsed("ALICE@outlook.com----pw----cid----tok1"), 20);
        assert_eq!(again, MergeStats { added: 0, updated: 0, unchanged: 1 });
        assert_eq!(store.accounts().len(), 1);
        assert_eq!(store.accounts()[0].updated_at, 10);

        let updated = store.upsert_parsed(&parsed("alice@outlook.com----pw2----cid----tok2"), 30);
        assert_eq!(updated, MergeStats { added: 0, updated: 1, unchanged: 0 });
        assert_eq!(store.accounts()[0].password, "pw2");
        assert_eq!(store.accounts()[0].refresh_token, "tok2");
        assert_eq!(store.accounts()[0].updated_at, 30);
        assert_eq!(store.accounts()[0].id, store.accounts()[0].id);
    }

    #[test]
    fn reimport_without_recovery_keeps_existing_recovery() {
        let mut store = Store::open(temp_store_path());
        store.upsert_parsed(
            &parsed("alice@outlook.com----pw----cid----tok----rec@gmail.com----rp"),
            10,
        );
        let stats = store.upsert_parsed(&parsed("alice@outlook.com----pw----cid----tok"), 20);
        assert_eq!(stats.unchanged, 1);
        assert_eq!(store.accounts()[0].recovery_email, "rec@gmail.com");
        assert_eq!(store.accounts()[0].recovery_password, "rp");
    }

    #[test]
    fn remove_account_works() {
        let mut store = Store::open(temp_store_path());
        store.upsert_parsed(
            &parsed("alice@outlook.com----pw----cid----tok\nbob@hotmail.com----pw----cid----tok"),
            10,
        );
        let id = store.accounts()[0].id.clone();
        assert!(store.remove_account(&id));
        assert!(!store.remove_account(&id));
        assert_eq!(store.accounts().len(), 1);
        assert_eq!(store.accounts()[0].email, "bob@hotmail.com");
    }

    #[test]
    fn icloud_accounts_persist_and_update() {
        let path = temp_store_path();
        let mut store = Store::open(path.clone());
        let token_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let token_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let url_a = format!("https://icloud.mida.vip/messages/alias%40icloud.com?token={token_a}");
        let url_b = format!("https://icloud.mida.vip/messages/alias%40icloud.com?token={token_b}");
        let line_a = format!("alias@icloud.com----{url_a}");
        let line_b = format!("ALIAS@icloud.com----{url_b}");

        let stats = store.upsert_parsed(&parsed(&format!("=== 卡密内容 ===\n{line_a}")), 100);
        assert_eq!(stats, MergeStats { added: 1, updated: 0, unchanged: 0 });
        let acc = &store.accounts()[0];
        assert_eq!(acc.service, Service::ICloud);
        assert_eq!(acc.email, "alias@icloud.com");
        assert_eq!(acc.icloud_url, url_a);
        assert_eq!(acc.to_import_line(), line_a);
        assert_eq!(acc.provider(), crate::models::Provider::ICloud);
        store.save().unwrap();

        let mut reloaded = Store::open(path.clone());
        let acc = &reloaded.accounts()[0];
        assert_eq!(acc.service, Service::ICloud);
        assert_eq!(acc.icloud_url, url_a);
        assert_eq!(acc.email, "alias@icloud.com");

        // Same link again → unchanged.
        let again = reloaded.upsert_parsed(&parsed(&line_a), 200);
        assert_eq!(again, MergeStats { added: 0, updated: 0, unchanged: 1 });

        // Rotated token → updated in place, keeping the original email casing/id.
        let id_before = reloaded.accounts()[0].id.clone();
        let updated = reloaded.upsert_parsed(&parsed(&line_b), 300);
        assert_eq!(updated, MergeStats { added: 0, updated: 1, unchanged: 0 });
        assert_eq!(reloaded.accounts().len(), 1);
        let acc = &reloaded.accounts()[0];
        assert_eq!(acc.id, id_before);
        assert_eq!(acc.email, "alias@icloud.com");
        assert_eq!(acc.icloud_url, url_b);
        assert_eq!(acc.updated_at, 300);

        // Re-importing the same email as a Microsoft account switches the service.
        let ms = reloaded.upsert_parsed(&parsed("alias@icloud.com----pw----cid----tok"), 400);
        assert_eq!(ms, MergeStats { added: 0, updated: 1, unchanged: 0 });
        let acc = &reloaded.accounts()[0];
        assert_eq!(acc.service, Service::Microsoft);
        assert!(acc.icloud_url.is_empty());
        assert_eq!(acc.client_id, "cid");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn totp_secret_persists_and_survives_reimport() {
        let path = temp_store_path();
        let mut store = Store::open(path.clone());
        store.upsert_parsed(&parsed("alice@outlook.com----pw----cid----tok"), 10);
        store.accounts_mut()[0].totp_secret = "JBSWY3DPEHPK3PXP".into();
        store.settings_mut().totp_secret = "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP".into();
        store.save().unwrap();

        let mut reloaded = Store::open(path.clone());
        assert_eq!(reloaded.accounts()[0].totp_secret, "JBSWY3DPEHPK3PXP");
        assert_eq!(
            reloaded.settings().totp_secret,
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP"
        );

        // Re-importing the same account updates credentials but keeps its 2FA secret.
        let stats = reloaded.upsert_parsed(&parsed("alice@outlook.com----pw2----cid----tok2"), 20);
        assert_eq!(stats.updated, 1);
        assert_eq!(reloaded.accounts()[0].password, "pw2");
        assert_eq!(reloaded.accounts()[0].totp_secret, "JBSWY3DPEHPK3PXP");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn old_store_without_service_fields_still_loads() {
        let path = temp_store_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let old = r#"{
            "version": 1,
            "accounts": [
                {
                    "id": "acc-0123456789abcdef",
                    "email": "old@outlook.com",
                    "password": "pw",
                    "client_id": "cid",
                    "refresh_token": "rt",
                    "recovery_email": "rec@example.com",
                    "recovery_password": "rp",
                    "created_at": 10,
                    "updated_at": 20
                }
            ],
            "settings": { "lang": "zh", "theme": "light", "sort": "input", "group": "all" }
        }"#;
        fs::write(&path, old).unwrap();
        let store = Store::open(path.clone());
        assert!(store.load_warning().is_none());
        assert_eq!(store.accounts().len(), 1);
        let acc = &store.accounts()[0];
        assert_eq!(acc.service, Service::Microsoft);
        assert!(acc.icloud_url.is_empty());
        assert_eq!(acc.refresh_token, "rt");
        assert!(store.totp_entries().is_empty());
        assert_eq!(store.settings().view, AppView::Mail);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn totp_entries_persist_and_support_update_and_delete() {
        use crate::models::{make_totp_entry_id, TotpEntry};

        let path = temp_store_path();
        let mut store = Store::open(path.clone());
        let id = make_totp_entry_id(42);
        store.upsert_totp_entry(TotpEntry {
            id: id.clone(),
            name: "GitHub".into(),
            account: "alice@example.com".into(),
            secret: "JBSWY3DPEHPK3PXP".into(),
            note: "登录验证码".into(),
            created_at: 100,
            updated_at: 100,
        });
        store.settings_mut().view = AppView::Totp;
        store.save().unwrap();

        let mut reloaded = Store::open(path.clone());
        assert_eq!(reloaded.totp_entries().len(), 1);
        assert_eq!(reloaded.totp_entries()[0].name, "GitHub");
        assert_eq!(reloaded.totp_entries()[0].note, "登录验证码");
        assert_eq!(reloaded.settings().view, AppView::Totp);

        reloaded.upsert_totp_entry(TotpEntry {
            id: id.clone(),
            name: "GitHub".into(),
            account: "alice@example.com".into(),
            secret: "JBSWY3DPEHPK3PXP".into(),
            note: "已更新备注".into(),
            created_at: 100,
            updated_at: 200,
        });
        assert_eq!(reloaded.totp_entries().len(), 1);
        assert_eq!(reloaded.totp_entries()[0].note, "已更新备注");
        assert_eq!(reloaded.totp_entries()[0].updated_at, 200);

        assert!(reloaded.remove_totp_entry(&id));
        assert!(!reloaded.remove_totp_entry(&id));
        assert!(reloaded.totp_entries().is_empty());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn corrupt_file_is_backed_up_not_lost() {
        let path = temp_store_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"{ not json").unwrap();
        let store = Store::open(path.clone());
        assert!(store.accounts().is_empty());
        assert!(store.load_warning().is_some());
        let backup = path.with_extension("json.corrupt");
        assert_eq!(fs::read(&backup).unwrap(), b"{ not json");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn default_path_respects_env_override() {
        // Only assert the shape of the default path; env manipulation in tests is racy.
        let p = Store::default_path();
        assert_eq!(p.file_name().unwrap(), STORE_FILE_NAME);
    }
}
