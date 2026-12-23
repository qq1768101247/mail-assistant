//! The egui application: top bar, group panel, account panel, mail list, mail
//! detail, account editor and toast notifications.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local, TimeZone, Utc};
use egui::{
    Align, Align2, CentralPanel, Color32, Context, CornerRadius, CursorIcon, Frame, Label,
    Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense, Shadow, Stroke, StrokeKind,
    TextEdit, Ui, Vec2,
};

use crate::api::{ApiError, FetchResult, MailClient};
use crate::i18n::*;
use crate::models::*;
use crate::parser::{is_valid_email, parse_import_text, parse_share_link};
use crate::store::Store;
use crate::theme::{self, Palette, SIZE_BODY, SIZE_BRAND, SIZE_HEADING, SIZE_SMALL, SIZE_TINY, SIZE_TITLE};
use crate::totp::{self, TotpConfig};
use crate::widgets::{self, BtnKind};

#[derive(Clone, Copy, PartialEq, Eq)]
enum FolderTab {
    All,
    Inbox,
    Junk,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FetchMode {
    Latest,
    All,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MailFilter {
    All,
    Code,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Info,
    Success,
    Warn,
    Error,
}

struct Toast {
    text: String,
    kind: ToastKind,
    created: Instant,
}

enum FetchDone {
    Ok {
        account_id: String,
        result: FetchResult,
        folders: Vec<MailFolder>,
        top: usize,
    },
    Err {
        account_id: String,
        error: ApiError,
    },
}

/// UI actions collected while drawing and applied afterwards.
enum Effect {
    ToggleLang,
    ToggleTheme,
    SetGroup(Group),
    SetSort(SortMode),
    ImportNow,
    ImportFile,
    ResetImport,
    SelectAccount(String),
    OpenEditor(String),
    OpenTotp,
    SetView(AppView),
    ImportTotpFromAccounts,
    OpenTotpEntryEditor(String),
    DeleteTotpEntry(String),
    Fetch,
    SetFolderTab(FolderTab),
    FetchOptionsChanged,
    SelectMail(String),
    Copy {
        text: String,
        toast: String,
    },
}

struct Editor {
    account_id: String,
    service: Service,
    email: String,
    password: String,
    client_id: String,
    refresh_token: String,
    icloud_url: String,
    totp_secret: String,
    recovery_email: String,
    recovery_password: String,
    show_password: bool,
    show_token: bool,
    show_icloud_url: bool,
    show_totp_secret: bool,
    show_recovery_password: bool,
    confirm_delete: bool,
    error: Option<String>,
}

impl Editor {
    fn from_account(acc: &Account) -> Self {
        Self {
            account_id: acc.id.clone(),
            service: acc.service,
            email: acc.email.clone(),
            password: acc.password.clone(),
            client_id: acc.client_id.clone(),
            refresh_token: acc.refresh_token.clone(),
            icloud_url: acc.icloud_url.clone(),
            totp_secret: acc.totp_secret.clone(),
            recovery_email: acc.recovery_email.clone(),
            recovery_password: acc.recovery_password.clone(),
            show_password: false,
            show_token: false,
            show_icloud_url: false,
            show_totp_secret: false,
            show_recovery_password: false,
            confirm_delete: false,
            error: None,
        }
    }

    fn is_icloud(&self) -> bool {
        self.service == Service::ICloud
    }

    fn provider(&self) -> Provider {
        Provider::for_service(&self.email, self.service)
    }
}

enum EditorAction {
    None,
    Save,
    Delete,
    Close,
}

/// State of the standalone 2FA (TOTP) tool window.
struct TotpWindow {
    input: String,
    show_secret: bool,
    dirty: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TotpSort {
    Name,
    Created,
}

/// State of the add / edit dialog for saved 2FA entries.
struct TotpEntryEditor {
    id: Option<String>,
    name: String,
    account: String,
    secret: String,
    note: String,
    show_secret: bool,
    confirm_delete: bool,
    error: Option<String>,
}

impl TotpEntryEditor {
    fn new(entry: Option<&TotpEntry>) -> Self {
        match entry {
            Some(e) => Self {
                id: Some(e.id.clone()),
                name: e.name.clone(),
                account: e.account.clone(),
                secret: e.secret.clone(),
                note: e.note.clone(),
                show_secret: false,
                confirm_delete: false,
                error: None,
            },
            None => Self {
                id: None,
                name: String::new(),
                account: String::new(),
                secret: String::new(),
                note: String::new(),
                show_secret: false,
                confirm_delete: false,
                error: None,
            },
        }
    }
}

enum TotpEditorAction {
    None,
    Save(TotpEntry),
    Delete(String),
}

pub struct MailAssistantApp {
    store: Store,
    palette: Palette,
    applied_theme: Theme,

    view: AppView,
    import_text: String,
    import_notes: Vec<String>,

    account_search: String,
    group: Group,
    sort: SortMode,
    selected_account: Option<String>,

    folder_tab: FolderTab,
    fetch_mode: FetchMode,
    mail_limit: usize,
    mail_filter: MailFilter,
    mail_search: String,

    mails: Vec<Mail>,
    mail_fetched: bool,
    selected_mail: Option<String>,
    loading: bool,
    /// Set by `MAIL_ASSISTANT_AUTO_FETCH=1`: fetch the selected account on the first frame.
    auto_fetch: bool,

    tx: Sender<FetchDone>,
    rx: Receiver<FetchDone>,

    editor: Option<Editor>,
    totp_editor: Option<TotpEntryEditor>,
    totp_search: String,
    totp_sort: TotpSort,
    totp_window: Option<TotpWindow>,
    toasts: Vec<Toast>,
}

impl MailAssistantApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        theme::setup_fonts(ctx);

        let store = Store::open_default();
        // Optional demo flags (see `crate::demo`).
        let demo_flags: Vec<String> = std::env::var("MAIL_ASSISTANT_DEMO")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let mut store = store;
        if demo_flags.iter().any(|f| f == "dark") {
            store.settings_mut().theme = Theme::Dark;
        }
        if demo_flags.iter().any(|f| f == "en") {
            store.settings_mut().lang = Lang::En;
        }
        let settings = store.settings().clone();
        let palette = theme::apply(ctx, settings.theme);
        let (tx, rx) = channel();

        let mut app = Self {
            store,
            palette,
            applied_theme: settings.theme,
            view: settings.view,
            editor: None,
            totp_editor: None,
            totp_search: String::new(),
            totp_sort: TotpSort::Name,
            totp_window: None,
            toasts: Vec::new(),
            import_text: String::new(),
            import_notes: Vec::new(),
            account_search: String::new(),
            group: settings.group,
            sort: settings.sort,
            selected_account: settings.selected_account.clone(),
            folder_tab: FolderTab::Inbox,
            fetch_mode: FetchMode::Latest,
            mail_limit: 20,
            mail_filter: MailFilter::All,
            mail_search: String::new(),
            mails: Vec::new(),
            mail_fetched: false,
            selected_mail: None,
            loading: false,
            auto_fetch: matches!(
                std::env::var("MAIL_ASSISTANT_AUTO_FETCH").as_deref().map(str::trim),
                Ok("1") | Ok("true") | Ok("yes")
            ),
            tx,
            rx,
        };

        if let Some(warning) = app.store.load_warning().map(str::to_string) {
            app.toast(ToastKind::Error, warning);
        }

        // Restore a sensible selection.
        let selected_valid = app
            .selected_account
            .as_ref()
            .map(|id| app.visible_accounts().iter().any(|a| &a.id == id))
            .unwrap_or(false);
        if !selected_valid {
            app.selected_account = app.visible_accounts().first().map(|a| a.id.clone());
        }
        app.store.settings_mut().selected_account = app.selected_account.clone();
        app.store.settings_mut().lang = settings.lang;
        app.store.settings_mut().theme = settings.theme;
        app.store.settings_mut().group = app.group;
        app.store.settings_mut().sort = app.sort;

        if !demo_flags.is_empty() {
            if app.store.accounts().is_empty() {
                let parsed: Vec<crate::parser::ParsedAccount> = crate::demo::demo_accounts(now_secs())
                    .iter()
                    .map(crate::parser::ParsedAccount::from_account)
                    .collect();
                app.store.upsert_parsed(&parsed, now_secs());
            }
            app.group = Group::All;
            app.selected_account = app.store.accounts().first().map(|a| a.id.clone());
            app.mails = crate::demo::demo_mails();
            app.mail_fetched = true;
            app.selected_mail = app.mails.first().map(|m| m.id.clone());
            app.folder_tab = FolderTab::All;
            app.fetch_mode = FetchMode::All;
            // Demo 2FA secret on the first demo account (only for demo data).
            if let Some(acc) = app
                .store
                .accounts_mut()
                .iter_mut()
                .find(|a| a.email == "demo.outlook@outlook.com")
            {
                if acc.totp_secret.is_empty() {
                    acc.totp_secret = crate::demo::DEMO_TOTP_SECRET.to_string();
                }
            }
            if demo_flags.iter().any(|f| f == "2fa") {
                if app.store.totp_entries().is_empty() {
                    for entry in crate::demo::demo_totp_entries(now_secs(), app.lang()) {
                        app.store.upsert_totp_entry(entry);
                    }
                }
                app.view = AppView::Totp;
            }
            if demo_flags.iter().any(|f| f == "totp_editor") {
                let entry = app.store.totp_entries().first().cloned();
                app.totp_editor = Some(TotpEntryEditor::new(entry.as_ref()));
            }
            if demo_flags.iter().any(|f| f == "editor") {
                if let Some(acc) = app.store.accounts().first() {
                    app.editor = Some(Editor::from_account(acc));
                }
            }
            if demo_flags.iter().any(|f| f == "icloud") {
                if let Some(acc) = app.store.accounts().iter().find(|a| a.is_icloud()) {
                    app.selected_account = Some(acc.id.clone());
                    if demo_flags.iter().any(|f| f == "editor") {
                        app.editor = Some(Editor::from_account(acc));
                    }
                }
            }
        }
        // Optional test/demo hook: open the 2FA manager on startup.
        if matches!(
            std::env::var("MAIL_ASSISTANT_OPEN_2FA").as_deref().map(str::trim),
            Ok("1") | Ok("true") | Ok("yes")
        ) {
            app.view = AppView::Totp;
        }
        app
    }

    // ------------------------------------------------------------------ state

    fn lang(&self) -> Lang {
        self.store.settings().lang
    }

    fn theme(&self) -> Theme {
        self.store.settings().theme
    }

    fn toast(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.toasts.push(Toast {
            text: text.into(),
            kind,
            created: Instant::now(),
        });
        if self.toasts.len() > 5 {
            let overflow = self.toasts.len() - 5;
            self.toasts.drain(0..overflow);
        }
    }

    fn persist(&mut self) {
        if let Err(err) = self.store.save() {
            let lang = self.lang();
            let msg = format!("{}: {err}", tr(lang, "保存本地数据失败", "Failed to save local data"));
            self.toast(ToastKind::Error, msg);
        }
    }

    fn reset_mail_view(&mut self) {
        self.mails.clear();
        self.mail_fetched = false;
        self.selected_mail = None;
    }

    fn visible_accounts(&self) -> Vec<&Account> {
        let query = self.account_search.trim().to_ascii_lowercase();
        let mut list: Vec<&Account> = self
            .store
            .accounts()
            .iter()
            .filter(|acc| {
                self.group.matches(acc.provider())
                    && (query.is_empty() || acc.email.to_ascii_lowercase().contains(&query))
            })
            .collect();
        if self.sort == SortMode::Email {
            list.sort_by(|a, b| a.email.to_ascii_lowercase().cmp(&b.email.to_ascii_lowercase()));
        }
        list
    }

    fn ensure_selection(&mut self) {
        let visible: Vec<String> = self.visible_accounts().iter().map(|a| a.id.clone()).collect();
        let still_visible = self
            .selected_account
            .as_ref()
            .map(|id| visible.contains(id))
            .unwrap_or(false);
        if !still_visible {
            self.selected_account = visible.first().cloned();
            self.reset_mail_view();
        }
    }

    fn select_account(&mut self, id: Option<String>) {
        if self.selected_account == id {
            return;
        }
        self.selected_account = id;
        self.store.settings_mut().selected_account = self.selected_account.clone();
        self.reset_mail_view();
        self.persist();
    }

    fn filtered_mail_indices(&self) -> Vec<usize> {
        let query = self.mail_search.trim().to_lowercase();
        self.mails
            .iter()
            .enumerate()
            .filter(|(_, mail)| {
                if self.mail_filter == MailFilter::Code && mail.verification_code.is_none() {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                let quick = [
                    mail.subject.as_str(),
                    mail.from_name.as_str(),
                    mail.from_address.as_str(),
                    mail.to.as_str(),
                    mail.preview.as_str(),
                    mail.verification_code.as_deref().unwrap_or(""),
                ];
                if quick.iter().any(|v| v.to_lowercase().contains(&query)) {
                    return true;
                }
                mail.body_text.to_lowercase().contains(&query)
            })
            .map(|(index, _)| index)
            .collect()
    }

    fn delete_account(&mut self, id: &str) {
        let lang = self.lang();
        if !self.store.remove_account(id) {
            return;
        }
        if self.editor.as_ref().map(|e| e.account_id == id).unwrap_or(false) {
            self.editor = None;
        }
        if self.selected_account.as_deref() == Some(id) {
            self.selected_account = None;
            self.reset_mail_view();
        }
        if self.selected_account.is_none() {
            self.selected_account = self.visible_accounts().first().map(|a| a.id.clone());
        }
        self.store.settings_mut().selected_account = self.selected_account.clone();
        self.persist();
        self.toast(ToastKind::Success, tr(lang, "已删除账号", "Account deleted").to_string());
    }

    // --------------------------------------------------------------- importing

    fn run_import(&mut self, text: &str, from_textarea: bool) {
        let lang = self.lang();
        let report = parse_import_text(text);
        let mut notes: Vec<String> = report
            .invalid
            .iter()
            .take(8)
            .map(|inv| {
                format!(
                    "{} {}: {}",
                    tr(lang, "第", "Line"),
                    inv.line,
                    invalid_reason_label(lang, inv.reason)
                )
            })
            .collect();
        if report.invalid.len() > 8 {
            let more = report.invalid.len() - 8;
            notes.push(match lang {
                Lang::Zh => format!("… 另有 {more} 行无效"),
                Lang::En => format!("… and {more} more invalid lines"),
            });
        }

        if report.accounts.is_empty() {
            self.import_notes = notes;
            let msg = match report.invalid.first() {
                Some(first) => format!(
                    "{}（{} {}：{}）",
                    tr(lang, "没有识别到有效账号", "No valid accounts found"),
                    tr(lang, "第", "line"),
                    first.line,
                    invalid_reason_label(lang, first.reason)
                ),
                None => tr(lang, "没有识别到有效账号", "No valid accounts found").to_string(),
            };
            self.toast(ToastKind::Error, msg);
            return;
        }

        let now = now_secs();
        let stats = self.store.upsert_parsed(&report.accounts, now);
        self.import_notes = notes;

        // If the current group filter would hide everything that was just imported, switch to All.
        let first_imported = &report.accounts[0];
        if !self.group.matches(first_imported.provider()) {
            self.group = Group::All;
            self.store.settings_mut().group = Group::All;
        }

        // Make sure a visible account is selected.
        let visible: Vec<String> = self.visible_accounts().iter().map(|a| a.id.clone()).collect();
        let selection_ok = self
            .selected_account
            .as_ref()
            .map(|id| visible.contains(id))
            .unwrap_or(false);
        if !selection_ok {
            self.selected_account = visible.first().cloned();
            self.store.settings_mut().selected_account = self.selected_account.clone();
            self.reset_mail_view();
        }

        if from_textarea {
            self.import_text.clear();
        }
        self.persist();

        let msg = if lang == Lang::Zh {
            let mut s = format!(
                "已处理 {} 个账号：新增 {}，更新 {}，未变 {}",
                stats.total(),
                stats.added,
                stats.updated,
                stats.unchanged
            );
            if report.duplicates > 0 {
                s.push_str(&format!("，批内重复 {}", report.duplicates));
            }
            if !report.invalid.is_empty() {
                s.push_str(&format!("，{} 行无效", report.invalid.len()));
            }
            s
        } else {
            let mut s = format!(
                "Processed {} accounts: {} added, {} updated, {} unchanged",
                stats.total(),
                stats.added,
                stats.updated,
                stats.unchanged
            );
            if report.duplicates > 0 {
                s.push_str(&format!(", {} in-batch duplicates", report.duplicates));
            }
            if !report.invalid.is_empty() {
                s.push_str(&format!(", {} invalid lines", report.invalid.len()));
            }
            s
        };
        let kind = if report.invalid.is_empty() {
            ToastKind::Success
        } else {
            ToastKind::Info
        };
        self.toast(kind, msg);
    }

    fn import_from_file(&mut self) {
        let lang = self.lang();
        let picked = rfd::FileDialog::new()
            .set_title(tr(lang, "选择账号文本文件", "Choose an account text file"))
            .add_filter(tr(lang, "文本文件", "Text files"), &["txt", "csv", "log"])
            .pick_file();
        let Some(path) = picked else {
            return;
        };
        match std::fs::read(&path) {
            Ok(bytes) => {
                let content = String::from_utf8_lossy(&bytes);
                self.run_import(&content, false);
            }
            Err(err) => {
                let msg = format!("{}: {err}", tr(lang, "读取文件失败", "Failed to read file"));
                self.toast(ToastKind::Error, msg);
            }
        }
    }

    // ---------------------------------------------------------------- fetching

    fn selected_is_icloud(&self) -> bool {
        self.selected_account
            .as_ref()
            .and_then(|id| self.store.account(id))
            .map(|a| a.is_icloud())
            .unwrap_or(false)
    }

    /// 2FA secret configured on the selected account (empty when none).
    fn selected_totp_secret(&self) -> String {
        self.selected_account
            .as_ref()
            .and_then(|id| self.store.account(id))
            .map(|a| a.totp_secret.trim().to_string())
            .unwrap_or_default()
    }

    fn current_folders(&self) -> Vec<MailFolder> {
        if self.selected_is_icloud() {
            // iCloud share links expose a single inbox.
            return vec![MailFolder::Inbox];
        }
        match self.folder_tab {
            FolderTab::All => vec![MailFolder::Inbox, MailFolder::Junk],
            FolderTab::Inbox => vec![MailFolder::Inbox],
            FolderTab::Junk => vec![MailFolder::Junk],
        }
    }

    fn current_top(&self) -> usize {
        match self.fetch_mode {
            FetchMode::Latest => 1,
            FetchMode::All => self.mail_limit,
        }
    }

    fn start_fetch(&mut self, ctx: &Context) {
        if self.loading {
            return;
        }
        let lang = self.lang();
        let Some(account) = self
            .selected_account
            .as_ref()
            .and_then(|id| self.store.account(id))
            .cloned()
        else {
            self.toast(ToastKind::Error, tr(lang, "请选择邮箱", "Select a mailbox").to_string());
            return;
        };

        let folders: Vec<MailFolder> = self.current_folders();
        let top = self.current_top();

        self.loading = true;
        self.reset_mail_view();

        let folders_for_worker = folders.clone();
        let top_for_worker = top;
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        let account_id = account.id.clone();
        std::thread::spawn(move || {
            let message = match MailClient::new() {
                Ok(client) => match client.fetch(&account, &folders_for_worker, top_for_worker) {
                    Ok(result) => FetchDone::Ok {
                        account_id,
                        result,
                        folders: folders_for_worker,
                        top: top_for_worker,
                    },
                    Err(error) => FetchDone::Err { account_id, error },
                },
                Err(error) => FetchDone::Err { account_id, error },
            };
            let _ = tx.send(message);
            ctx2.request_repaint();
        });
    }

    fn poll_fetch(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            self.loading = false;
            let now = now_secs();
            let lang = self.lang();
            match message {
                FetchDone::Ok {
                    account_id,
                    result,
                    folders,
                    top,
                } => {
                    let FetchResult {
                        mails,
                        refresh_token,
                        profile_id,
                        notices,
                    } = result;
                    if let Some(acc) = self.store.account_mut(&account_id) {
                        acc.last_fetched_at = Some(now);
                        acc.last_error = None;
                        acc.auth_profile = Some(profile_id);
                        if let Some(new_token) = &refresh_token {
                            if new_token != &acc.refresh_token {
                                acc.refresh_token = new_token.clone();
                                acc.updated_at = now;
                            }
                        }
                    }
                    self.persist();

                    // Only show the result if the user is still looking at the same
                    // account / folder / fetch options that were requested.
                    let same_view = self.selected_account.as_deref() == Some(account_id.as_str())
                        && folders == self.current_folders()
                        && top == self.current_top();
                    if same_view {
                        let count = mails.len();
                        self.mails = mails;
                        self.mail_fetched = true;
                        self.selected_mail = self.mails.first().map(|m| m.id.clone());
                        if count == 0 {
                            self.toast(ToastKind::Info, tr(lang, "暂无邮件", "No mail").to_string());
                        } else {
                            let msg = match lang {
                                Lang::Zh => format!("已获取 {count} 封邮件"),
                                Lang::En => format!("Fetched {count} {}", if count == 1 { "mail" } else { "mails" }),
                            };
                            self.toast(ToastKind::Success, msg);
                        }
                        for notice in notices {
                            self.toast(ToastKind::Warn, notice);
                        }
                    }
                }
                FetchDone::Err { account_id, error } => {
                    if let Some(acc) = self.store.account_mut(&account_id) {
                        acc.last_error = Some(error.to_account_error());
                    }
                    self.persist();
                    if self.selected_account.as_deref() == Some(account_id.as_str()) {
                        self.reset_mail_view();
                    }
                    let headline = error_headline(lang, error.kind);
                    let msg = format!("{}: {headline}", tr(lang, "获取失败", "Fetch failed"));
                    self.toast(ToastKind::Error, msg);
                }
            }
        }
    }

    // ---------------------------------------------------------------- effects

    fn apply_effects(&mut self, ctx: &Context, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::ToggleLang => {
                    let next = self.lang().toggled();
                    self.store.settings_mut().lang = next;
                    self.persist();
                }
                Effect::ToggleTheme => {
                    let next = self.theme().toggled();
                    self.store.settings_mut().theme = next;
                    self.palette = theme::apply(ctx, next);
                    self.applied_theme = next;
                    self.persist();
                }
                Effect::SetGroup(group) => {
                    self.group = group;
                    self.store.settings_mut().group = group;
                    self.ensure_selection();
                    self.store.settings_mut().selected_account = self.selected_account.clone();
                    self.persist();
                }
                Effect::SetSort(sort) => {
                    self.sort = sort;
                    self.store.settings_mut().sort = sort;
                    self.persist();
                }
                Effect::ImportNow => {
                    let text = std::mem::take(&mut self.import_text);
                    self.run_import(&text, true);
                }
                Effect::ImportFile => self.import_from_file(),
                Effect::ResetImport => {
                    self.import_text.clear();
                    self.import_notes.clear();
                    let lang = self.lang();
                    self.toast(ToastKind::Info, tr(lang, "已重置", "Reset done").to_string());
                }
                Effect::SelectAccount(id) => self.select_account(Some(id)),
                Effect::OpenEditor(id) => {
                    if let Some(acc) = self.store.account(&id) {
                        self.editor = Some(Editor::from_account(acc));
                    }
                }
                Effect::OpenTotp => {
                    if self.totp_window.is_some() {
                        self.totp_window = None;
                    } else {
                        let from_account = self.selected_totp_secret();
                        let input = if from_account.is_empty() {
                            self.store.settings().totp_secret.clone()
                        } else {
                            from_account
                        };
                        self.totp_window = Some(TotpWindow {
                            input,
                            show_secret: false,
                            dirty: false,
                        });
                    }
                }
                Effect::Fetch => self.start_fetch(ctx),
                Effect::SetView(view) => {
                    self.view = view;
                    self.store.settings_mut().view = view;
                    self.persist();
                }
                Effect::ImportTotpFromAccounts => {
                    let lang = self.lang();
                    let now = now_secs();
                    let mut added = 0usize;
                    let existing: Vec<String> = self
                        .store
                        .totp_entries()
                        .iter()
                        .map(|e| e.secret.trim().to_ascii_lowercase())
                        .collect();
                    let mut candidates: Vec<(String, String, String)> = Vec::new();
                    for acc in self.store.accounts() {
                        let secret = acc.totp_secret.trim();
                        if !secret.is_empty() && totp::parse_totp(secret).is_ok() {
                            candidates.push((
                                acc.provider().label().to_string(),
                                acc.email.clone(),
                                secret.to_string(),
                            ));
                        }
                    }
                    let quick = self.store.settings().totp_secret.trim().to_string();
                    if !quick.is_empty() && totp::parse_totp(&quick).is_ok() {
                        candidates.push((
                            tr(lang, "临时密钥", "Quick secret").to_string(),
                            String::new(),
                            quick,
                        ));
                    }
                    for (name, account, secret) in candidates {
                        if existing.contains(&secret.to_ascii_lowercase()) {
                            continue;
                        }
                        let seed = secret.bytes().fold(now as u64, |h, b| {
                            h.wrapping_mul(31).wrapping_add(u64::from(b))
                        }) ^ (added as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                        self.store.upsert_totp_entry(TotpEntry {
                            id: make_totp_entry_id(seed),
                            name,
                            account,
                            secret,
                            note: tr(lang, "从邮箱账号导入", "Imported from mailbox account").to_string(),
                            created_at: now,
                            updated_at: now,
                        });
                        added += 1;
                    }
                    if added > 0 {
                        self.persist();
                    }
                    let msg = match lang {
                        Lang::Zh => format!("已导入 {added} 个 2FA 条目"),
                        Lang::En => format!("Imported {added} 2FA entries"),
                    };
                    self.toast(if added > 0 { ToastKind::Success } else { ToastKind::Info }, msg);
                }
                Effect::OpenTotpEntryEditor(id) => {
                    if let Some(entry) = self.store.totp_entries().iter().find(|e| e.id == id).cloned() {
                        self.totp_editor = Some(TotpEntryEditor::new(Some(&entry)));
                    }
                }
                Effect::DeleteTotpEntry(id) => {
                    if let Some(entry) = self.store.totp_entries().iter().find(|e| e.id == id).cloned() {
                        self.totp_editor = Some(TotpEntryEditor {
                            confirm_delete: true,
                            ..TotpEntryEditor::new(Some(&entry))
                        });
                    }
                }
                Effect::SetFolderTab(tab) => {
                    if self.folder_tab != tab {
                        self.folder_tab = tab;
                        self.reset_mail_view();
                    }
                }
                Effect::FetchOptionsChanged => self.reset_mail_view(),
                Effect::SelectMail(id) => {
                    if self.selected_mail.as_deref() != Some(id.as_str()) {
                        self.selected_mail = Some(id);
                    }
                }
                Effect::Copy { text, toast } => {
                    ctx.copy_text(text);
                    self.toast(ToastKind::Success, toast);
                }
            }
        }
    }

    // ---------------------------------------------------------------- top bar

    fn ui_top_bar(&mut self, ui: &mut Ui, effects: &mut Vec<Effect>) {
        let p = self.palette;
        let lang = self.lang();
        Panel::top("top_bar")
            .exact_size(56.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(p.panel)
                    .inner_margin(Margin::symmetric(16, 0))
                    .stroke(Stroke::new(1.0, p.border)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    paint_brand(ui, &p, lang);
                    ui.add_space(14.0);
                    let (divider, _) = ui.allocate_exact_size(Vec2::new(1.0, 22.0), Sense::hover());
                    ui.painter().rect_filled(divider, CornerRadius::same(0), p.border);
                    ui.add_space(6.0);

                    let (text, color) = match self.view {
                        AppView::Totp => {
                            let count = self.store.totp_entries().len();
                            (
                                match lang {
                                    Lang::Zh => format!("2FA 管理 · {count} 个条目 · 实时验证码"),
                                    Lang::En => format!("2FA Vault · {count} entries · live codes"),
                                },
                                p.text_secondary,
                            )
                        }
                        AppView::Mail => {
                            let current = self
                                .selected_account
                                .as_ref()
                                .and_then(|id| self.store.account(id));
                            match current {
                                Some(acc) => (
                                    match lang {
                                        Lang::Zh => format!("当前邮箱：{}", acc.email),
                                        Lang::En => format!("Current mailbox: {}", acc.email),
                                    },
                                    p.text_secondary,
                                ),
                                None => (
                                    tr(lang, "当前邮箱：未选择", "Current mailbox: not selected").to_string(),
                                    p.text_muted,
                                ),
                            }
                        }
                    };
                    ui.add(Label::new(RichText::new(text).size(SIZE_BODY).color(color)).truncate());

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let theme_label = if p.dark {
                            tr(lang, "☀ 浅色", "☀ Light")
                        } else {
                            tr(lang, "☾ 深色", "☾ Dark")
                        };
                        if widgets::button(ui, &p, theme_label, BtnKind::Secondary).clicked() {
                            effects.push(Effect::ToggleTheme);
                        }
                        let lang_label = match lang {
                            Lang::Zh => "EN",
                            Lang::En => "中文",
                        };
                        if widgets::button(ui, &p, lang_label, BtnKind::Secondary).clicked() {
                            effects.push(Effect::ToggleLang);
                        }
                        let totp_kind = if self.view == AppView::Totp {
                            BtnKind::AccentSoft
                        } else {
                            BtnKind::Secondary
                        };
                        if widgets::button(ui, &p, tr(lang, "🔐 2FA 管理", "🔐 2FA Vault"), totp_kind).clicked()
                        {
                            effects.push(Effect::SetView(AppView::Totp));
                        }
                        let mail_kind = if self.view == AppView::Mail {
                            BtnKind::AccentSoft
                        } else {
                            BtnKind::Secondary
                        };
                        if widgets::button(ui, &p, tr(lang, "📧 邮箱", "📧 Mail"), mail_kind).clicked() {
                            effects.push(Effect::SetView(AppView::Mail));
                        }
                    });
                });
            });
    }

    // ------------------------------------------------------------ group panel

    fn ui_group_panel(&mut self, ui: &mut Ui, effects: &mut Vec<Effect>) {
        let p = self.palette;
        let lang = self.lang();
        let accounts = self.store.accounts();
        let counts: Vec<usize> = Group::ALL
            .iter()
            .map(|group| accounts.iter().filter(|a| group.matches(a.provider())).count())
            .collect();
        let version = APP_VERSION.to_string();
        let data_path = self.store.path().display().to_string();
        let current_group = self.group;

        Panel::left("group_panel")
            .exact_size(176.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(p.panel)
                    .inner_margin(Margin::symmetric(10, 14))
                    .stroke(Stroke::new(1.0, p.border)),
            )
            .show(ui, |ui| {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(tr(lang, "分组", "Groups"))
                            .size(SIZE_SMALL)
                            .color(p.text_muted),
                    );
                });
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                for (group, count) in Group::ALL.iter().zip(counts.iter()) {
                    let resp = paint_group_item(
                        ui,
                        &p,
                        group_dot(&p, *group),
                        group_label(lang, *group),
                        &count.to_string(),
                        current_group == *group,
                    );
                    if resp.clicked() && current_group != *group {
                        effects.push(Effect::SetGroup(*group));
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("v{version}"))
                                .size(SIZE_TINY)
                                .color(p.text_muted),
                        )
                        .on_hover_text(format!("{}: {data_path}", tr(lang, "本地数据文件", "Local data file")));
                    });
                });
            });
    }

    // ---------------------------------------------------------- account panel

    fn ui_account_panel(&mut self, ui: &mut Ui, effects: &mut Vec<Effect>) {
        let p = self.palette;
        let lang = self.lang();
        let total_accounts = self.store.accounts().len();
        let visible: Vec<Account> = self.visible_accounts().into_iter().cloned().collect();
        let visible_count = visible.len();
        let selected_account = self
            .selected_account
            .as_ref()
            .and_then(|id| self.store.account(id))
            .cloned();
        let selected_line = selected_account.as_ref().map(|a| a.to_import_line());
        let all_lines = visible
            .iter()
            .map(|a| a.to_import_line())
            .collect::<Vec<_>>()
            .join("\n");
        let current_group = self.group;
        let current_sort = self.sort;
        let selected_id = self.selected_account.clone();
        let accounts_exist = total_accounts > 0;

        Panel::left("account_panel")
            .exact_size(318.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(p.panel)
                    .inner_margin(Margin::symmetric(14, 14))
                    .stroke(Stroke::new(1.0, p.border)),
            )
            .show(ui, |ui| {
                // Header
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.0, group_dot(&p, current_group));
                    ui.add(Label::new(
                        RichText::new(group_label(lang, current_group))
                            .size(SIZE_TITLE)
                            .color(p.text),
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let text = match lang {
                            Lang::Zh => format!("{total_accounts} 个账号"),
                            Lang::En => format!("{total_accounts} accounts"),
                        };
                        ui.label(RichText::new(text).size(SIZE_SMALL).color(p.text_muted));
                    });
                });
                ui.add_space(2.0);

                // Import card
                Frame::new()
                    .fill(p.inset)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(tr(lang, "📋 邮箱内容", "📋 Mailbox data"))
                                .size(SIZE_SMALL)
                                .color(p.text_secondary),
                        );
                        let edit = TextEdit::multiline(&mut self.import_text)
                            .hint_text(
                                RichText::new(tr(
                                    lang,
                                    "邮箱----密码----client_id----refresh_token----辅助邮箱----辅助邮箱密码\n或 iCloud：邮箱----https://…/messages/邮箱?token=…\n每行一个账号",
                                    "email----password----client_id----refresh_token----recovery_email----recovery_password\nor iCloud: email----https://…/messages/<email>?token=…\nOne account per line",
                                ))
                                .size(11.5)
                                .color(p.text_muted),
                            )
                            .desired_rows(4)
                            .desired_width(f32::INFINITY)
                            .font(theme::font_mono(11.5))
                            .text_color(p.text)
                            .frame(
                                Frame::new()
                                    .fill(p.card)
                                    .stroke(Stroke::new(1.0, p.border))
                                    .corner_radius(CornerRadius::same(9))
                                    .inner_margin(Margin::same(8)),
                            );
                        let resp = ui.add(edit);
                        if resp.has_focus()
                            && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter))
                        {
                            effects.push(Effect::ImportNow);
                        }
                        ui.add_space(2.0);
                        let full = ui.available_width();
                        if widgets::button_sized(
                            ui,
                            &p,
                            tr(lang, "✨ 识别并导入", "✨ Parse & import"),
                            BtnKind::Primary,
                            Vec2::new(full, 32.0),
                        )
                        .clicked()
                        {
                            effects.push(Effect::ImportNow);
                        }
                        ui.horizontal(|ui| {
                            let half = ((full - 8.0) / 2.0).max(60.0);
                            if widgets::button_sized(
                                ui,
                                &p,
                                tr(lang, "📂 从文件导入", "📂 Import file"),
                                BtnKind::Secondary,
                                Vec2::new(half, 30.0),
                            )
                            .clicked()
                            {
                                effects.push(Effect::ImportFile);
                            }
                            if widgets::button_sized(
                                ui,
                                &p,
                                tr(lang, "↺ 重置", "↺ Reset"),
                                BtnKind::Secondary,
                                Vec2::new(half, 30.0),
                            )
                            .clicked()
                            {
                                effects.push(Effect::ResetImport);
                            }
                        });

                        if !self.import_notes.is_empty() {
                            Frame::new()
                                .fill(p.warn_soft)
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    for note in &self.import_notes {
                                        ui.add(
                                            Label::new(
                                                RichText::new(note).size(SIZE_TINY).color(p.warn_text),
                                            )
                                            .wrap(),
                                        );
                                    }
                                });
                        }
                    });
                ui.add_space(4.0);

                // Search
                let search = TextEdit::singleline(&mut self.account_search)
                    .hint_text(
                        RichText::new(tr(lang, "🔍 搜索邮箱地址", "🔍 Search mailbox"))
                            .size(13.0)
                            .color(p.text_muted),
                    )
                    .desired_width(f32::INFINITY)
                    .font(theme::font(13.5))
                    .text_color(p.text)
                    .frame(
                        Frame::new()
                            .fill(p.inset)
                            .stroke(Stroke::new(1.0, p.border))
                            .corner_radius(CornerRadius::same(9))
                            .inner_margin(Margin::symmetric(10, 6)),
                    );
                ui.add(search);

                // Sort + count
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr(lang, "排序", "Sort"))
                            .size(SIZE_SMALL)
                            .color(p.text_muted),
                    );
                    if widgets::tab_button(ui, &p, tr(lang, "默认", "Default"), current_sort == SortMode::Input)
                        .clicked()
                    {
                        effects.push(Effect::SetSort(SortMode::Input));
                    }
                    if widgets::tab_button(ui, &p, tr(lang, "邮箱名", "Email"), current_sort == SortMode::Email)
                        .clicked()
                    {
                        effects.push(Effect::SetSort(SortMode::Email));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr(lang, "数量", "Count"))
                            .size(SIZE_SMALL)
                            .color(p.text_muted),
                    );
                    let text = match lang {
                        Lang::Zh => format!("{visible_count} 个邮箱"),
                        Lang::En => format!("{visible_count} mailboxes"),
                    };
                    ui.label(RichText::new(text).size(SIZE_SMALL).color(p.text));
                });

                // Account list + footer
                let footer_h = 40.0;
                let list_h = (ui.available_height() - footer_h).max(120.0);
                ScrollArea::vertical()
                    .id_salt("account_list")
                    .max_height(list_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if visible.is_empty() {
                            ui.add_space(28.0);
                            let text = if accounts_exist {
                                tr(lang, "无匹配邮箱", "No matched mailbox")
                            } else {
                                tr(lang, "等待导入", "Waiting for import")
                            };
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new(text).size(13.0).color(p.text_muted));
                            });
                        } else {
                            for acc in &visible {
                                let active = selected_id.as_deref() == Some(acc.id.as_str());
                                let resp = paint_account_item(ui, &p, lang, acc, active);
                                if resp.clicked() {
                                    effects.push(Effect::SelectAccount(acc.id.clone()));
                                }
                                let id = acc.id.clone();
                                resp.context_menu(|ui| {
                                    if ui.button(tr(lang, "查看 / 编辑", "View / Edit")).clicked() {
                                        effects.push(Effect::OpenEditor(id.clone()));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui.button(tr(lang, "复制邮箱", "Copy email")).clicked() {
                                        effects.push(Effect::Copy {
                                            text: acc.email.clone(),
                                            toast: tr(lang, "已复制邮箱", "Mailbox copied").to_string(),
                                        });
                                        ui.close();
                                    }
                                    if ui
                                        .add_enabled(!acc.password.is_empty(), egui::Button::new(tr(lang, "复制密码", "Copy password")))
                                        .clicked()
                                    {
                                        effects.push(Effect::Copy {
                                            text: acc.password.clone(),
                                            toast: tr(lang, "已复制密码", "Password copied").to_string(),
                                        });
                                        ui.close();
                                    }
                                    if acc.is_icloud()
                                        && ui.button(tr(lang, "复制分享链接", "Copy share link")).clicked()
                                    {
                                        effects.push(Effect::Copy {
                                            text: acc.icloud_url.clone(),
                                            toast: tr(lang, "已复制分享链接", "Share link copied").to_string(),
                                        });
                                        ui.close();
                                    }
                                    if let Ok(config) = totp::parse_totp(&acc.totp_secret) {
                                        if ui.button(tr(lang, "复制 2FA 验证码", "Copy 2FA code")).clicked() {
                                            let code = totp::current_code(&config).code;
                                            effects.push(Effect::Copy {
                                                text: code,
                                                toast: tr(lang, "已复制 2FA 验证码", "2FA code copied").to_string(),
                                            });
                                            ui.close();
                                        }
                                    }
                                    if ui.button(tr(lang, "复制整行账号", "Copy full line")).clicked() {
                                        effects.push(Effect::Copy {
                                            text: acc.to_import_line(),
                                            toast: tr(lang, "已复制整行账号", "Account line copied").to_string(),
                                        });
                                        ui.close();
                                    }
                                    if !acc.recovery_email.is_empty()
                                        && ui.button(tr(lang, "复制辅助邮箱", "Copy recovery email")).clicked()
                                    {
                                        effects.push(Effect::Copy {
                                            text: acc.recovery_email.clone(),
                                            toast: tr(lang, "已复制辅助邮箱", "Recovery email copied").to_string(),
                                        });
                                        ui.close();
                                    }
                                    if !acc.recovery_password.is_empty()
                                        && ui.button(tr(lang, "复制辅助邮箱密码", "Copy recovery password")).clicked()
                                    {
                                        effects.push(Effect::Copy {
                                            text: acc.recovery_password.clone(),
                                            toast: tr(lang, "已复制辅助邮箱密码", "Recovery password copied").to_string(),
                                        });
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui.button(tr(lang, "查看详情 / 删除…", "Details / Delete…")).clicked() {
                                        effects.push(Effect::OpenEditor(id.clone()));
                                        ui.close();
                                    }
                                });
                            }
                        }
                    });

                // Footer actions
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let half = ((ui.available_width() - 8.0) / 2.0).max(80.0);
                    let copy_one = selected_line.is_some();
                    ui.add_enabled_ui(copy_one, |ui| {
                        if widgets::button_sized(
                            ui,
                            &p,
                            tr(lang, "复制当前账号", "Copy selected"),
                            BtnKind::Secondary,
                            Vec2::new(half, 30.0),
                        )
                        .clicked()
                        {
                            if let Some(line) = selected_line.clone() {
                                effects.push(Effect::Copy {
                                    text: line,
                                    toast: tr(lang, "已复制整行账号", "Account line copied").to_string(),
                                });
                            }
                        }
                    });
                    ui.add_enabled_ui(!all_lines.is_empty(), |ui| {
                        if widgets::button_sized(
                            ui,
                            &p,
                            tr(lang, "复制全部账号", "Copy all"),
                            BtnKind::Secondary,
                            Vec2::new(half, 30.0),
                        )
                        .clicked()
                        {
                            effects.push(Effect::Copy {
                                text: all_lines.clone(),
                                toast: tr(lang, "已复制全部账号", "All accounts copied").to_string(),
                            });
                        }
                    });
                });
            });
    }

    // ----------------------------------------------------------------- content

    fn ui_content(&mut self, ui: &mut Ui, effects: &mut Vec<Effect>) {
        let p = self.palette;
        CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::same(14)))
            .show(ui, |ui| {
                Panel::left("mail_list_panel")
                    .resizable(true)
                    .default_size(440.0)
                    .size_range(360.0..=640.0)
                    .show_separator_line(false)
                    .frame(
                        Frame::new()
                            .fill(p.card)
                            .stroke(Stroke::new(1.0, p.border))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::same(14))
                            .outer_margin(Margin {
                                right: 12,
                                ..Margin::ZERO
                            }),
                    )
                    .show(ui, |ui| {
                        self.ui_mail_list(ui, effects);
                    });
                CentralPanel::default()
                    .frame(
                        Frame::new()
                            .fill(p.card)
                            .stroke(Stroke::new(1.0, p.border))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::same(16)),
                    )
                    .show(ui, |ui| {
                        self.ui_mail_detail(ui, effects);
                    });
            });
    }

    fn ui_mail_list(&mut self, ui: &mut Ui, effects: &mut Vec<Effect>) {
        let p = self.palette;
        let lang = self.lang();
        let has_account = self.selected_account.is_some();
        let is_icloud = self.selected_is_icloud();

        // Header
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, "邮件", "Mail")).size(SIZE_HEADING).color(p.text));
            if !self.mails.is_empty() {
                ui.label(
                    RichText::new(format!("({})", self.mails.len()))
                        .size(SIZE_BODY)
                        .color(p.text_muted),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if self.loading {
                    tr(lang, "获取中…", "Fetching…")
                } else {
                    tr(lang, "🔄 获取邮件", "🔄 Fetch mail")
                };
                let enabled = has_account && !self.loading;
                let clicked = ui
                    .add_enabled_ui(enabled, |ui| widgets::button(ui, &p, label, BtnKind::Primary))
                    .inner
                    .clicked();
                if clicked {
                    effects.push(Effect::Fetch);
                }
            });
        });

        // 2FA card for the selected account (when a TOTP secret is configured).
        let selected_totp = self.selected_totp_secret();
        if !selected_totp.is_empty() {
            ui.add_space(2.0);
            match totp::parse_totp(&selected_totp) {
                Ok(config) => {
                    let current = totp::code_at_time(&config, totp::now_unix());
                    if paint_totp_card(ui, &p, lang, &current, &config) {
                        effects.push(Effect::Copy {
                            text: current.code.clone(),
                            toast: tr(lang, "已复制 2FA 验证码", "2FA code copied").to_string(),
                        });
                    }
                }
                Err(err) => {
                    Frame::new()
                        .fill(p.warn_soft)
                        .stroke(Stroke::new(1.0, widgets::with_alpha(p.warn, 90)))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                Label::new(
                                    RichText::new(format!(
                                        "⚠ {}: {}",
                                        tr(lang, "2FA 密钥无效", "Invalid 2FA secret"),
                                        totp_error_label(lang, err)
                                    ))
                                    .size(SIZE_SMALL)
                                    .color(p.warn_text),
                                )
                                .wrap(),
                            );
                        });
                }
            }
            ui.add_space(2.0);
        }

        // Toolbar
        Frame::new()
            .fill(p.inset)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    widgets::badge(ui, tr(lang, "邮件列表", "Mail list"), 11.0, p.accent_soft, p.accent);
                    let folder_text = if is_icloud {
                        tr(lang, "收件箱", "Inbox")
                    } else {
                        match self.folder_tab {
                            FolderTab::All => tr(lang, "全部邮件", "All mail"),
                            FolderTab::Inbox => tr(lang, "收件箱", "Inbox"),
                            FolderTab::Junk => tr(lang, "垃圾邮件", "Junk"),
                        }
                    };
                    let mode_text = match self.fetch_mode {
                        FetchMode::Latest => tr(lang, "最新一封", "Latest one").to_string(),
                        FetchMode::All => match lang {
                            Lang::Zh => format!("{} 封", self.mail_limit),
                            Lang::En => format!("{} mails", self.mail_limit),
                        },
                    };
                    ui.label(
                        RichText::new(format!("{folder_text} · {mode_text}"))
                            .size(SIZE_SMALL)
                            .color(p.text_muted),
                    );
                });

                if !is_icloud {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let tabs = [
                            (FolderTab::All, tr(lang, "📬 全部邮件", "📬 All mail")),
                            (FolderTab::Inbox, tr(lang, "📥 收件箱", "📥 Inbox")),
                            (FolderTab::Junk, tr(lang, "⚠ 垃圾邮件", "⚠ Junk")),
                        ];
                        for (tab, label) in tabs {
                            if widgets::tab_button(ui, &p, label, self.folder_tab == tab).clicked()
                                && self.folder_tab != tab
                            {
                                effects.push(Effect::SetFolderTab(tab));
                            }
                        }
                    });
                }

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if widgets::tab_button(
                        ui,
                        &p,
                        tr(lang, "最新一封", "Latest one"),
                        self.fetch_mode == FetchMode::Latest,
                    )
                    .clicked()
                        && self.fetch_mode != FetchMode::Latest
                    {
                        self.fetch_mode = FetchMode::Latest;
                        effects.push(Effect::FetchOptionsChanged);
                    }
                    if widgets::tab_button(
                        ui,
                        &p,
                        tr(lang, "全部邮件", "All mail"),
                        self.fetch_mode == FetchMode::All,
                    )
                    .clicked()
                        && self.fetch_mode != FetchMode::All
                    {
                        self.fetch_mode = FetchMode::All;
                        effects.push(Effect::FetchOptionsChanged);
                    }
                    ui.add_space(6.0);
                    for n in [20usize, 50, 100] {
                        let text = match lang {
                            Lang::Zh => format!("{n} 封"),
                            Lang::En => format!("{n} mails"),
                        };
                        if widgets::tab_button(ui, &p, &text, self.mail_limit == n).clicked()
                            && self.mail_limit != n
                        {
                            self.mail_limit = n;
                            effects.push(Effect::FetchOptionsChanged);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    let search = TextEdit::singleline(&mut self.mail_search)
                        .hint_text(
                            RichText::new(tr(lang, "🔍 搜索邮件", "🔍 Search mail"))
                                .size(13.0)
                                .color(p.text_muted),
                        )
                        .desired_width(f32::INFINITY)
                        .font(theme::font(13.0))
                        .text_color(p.text)
                        .frame(
                            Frame::new()
                                .fill(p.card)
                                .stroke(Stroke::new(1.0, p.border))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(8, 5)),
                        );
                    ui.add(search);
                });

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if widgets::tab_button(ui, &p, tr(lang, "全部", "All"), self.mail_filter == MailFilter::All)
                        .clicked()
                    {
                        self.mail_filter = MailFilter::All;
                    }
                    if widgets::tab_button(ui, &p, tr(lang, "验证码", "Code"), self.mail_filter == MailFilter::Code)
                        .clicked()
                    {
                        self.mail_filter = MailFilter::Code;
                    }
                });
            });

        // List
        let list_h = ui.available_height().max(80.0);
        let selected_mail = self.selected_mail.clone();
        let loading = self.loading;
        let mail_fetched = self.mail_fetched;
        let filtered = self.filtered_mail_indices();

        ScrollArea::vertical()
            .id_salt("mail_list")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                if loading {
                    ui.add_space(36.0);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(tr(lang, "正在获取邮件…", "Fetching mail…"))
                                .size(13.0)
                                .color(p.text_muted),
                        );
                    });
                    return;
                }
                if self.mails.is_empty() {
                    ui.add_space(36.0);
                    let text = if !has_account || mail_fetched {
                        tr(lang, "暂无邮件", "No mail")
                    } else {
                        tr(lang, "点击「获取邮件」拉取最新邮件", "Click “Fetch mail” to load messages")
                    };
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(text).size(13.0).color(p.text_muted));
                    });
                    return;
                }
                if filtered.is_empty() {
                    ui.add_space(36.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(tr(lang, "无匹配邮件", "No matched mail"))
                                .size(13.0)
                                .color(p.text_muted),
                        );
                    });
                    return;
                }
                for (rank, &index) in filtered.iter().enumerate() {
                    let mail = &self.mails[index];
                    let active = selected_mail.as_deref() == Some(mail.id.as_str());
                    let resp = paint_mail_item(ui, &p, lang, mail, active, rank == 0);
                    if resp.clicked() {
                        effects.push(Effect::SelectMail(mail.id.clone()));
                    }
                }
            });
    }

    fn ui_mail_detail(&mut self, ui: &mut Ui, effects: &mut Vec<Effect>) {
        let p = self.palette;
        let lang = self.lang();
        let selected = self
            .selected_mail
            .as_ref()
            .and_then(|id| self.mails.iter().find(|m| &m.id == id))
            .cloned();

        let Some(mail) = selected else {
            let h = ui.available_height();
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), h),
                Layout::top_down(Align::Center),
                |ui| {
                    ui.add_space(h * 0.28);
                    paint_empty_envelope(ui, &p);
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(tr(lang, "选择邮件", "Select a mail"))
                            .size(SIZE_TITLE)
                            .color(p.text_secondary),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(tr(
                            lang,
                            "在左侧列表点击一封邮件，查看正文并复制验证码",
                            "Pick a mail on the left to read it and copy its code",
                        ))
                        .size(SIZE_SMALL)
                        .color(p.text_muted),
                    );
                },
            );
            return;
        };

        // Action toolbar
        ui.horizontal(|ui| {
            if let Some(code) = &mail.verification_code {
                if widgets::button(ui, &p, tr(lang, "📋 复制验证码", "📋 Copy code"), BtnKind::Primary).clicked() {
                    effects.push(Effect::Copy {
                        text: code.clone(),
                        toast: tr(lang, "已复制验证码", "Code copied").to_string(),
                    });
                }
            }
            if widgets::button(ui, &p, tr(lang, "复制发件人", "Copy sender"), BtnKind::Secondary).clicked() {
                effects.push(Effect::Copy {
                    text: mail.from_address.clone(),
                    toast: tr(lang, "已复制发件人", "Sender copied").to_string(),
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if mail.folder == MailFolder::Junk {
                    widgets::badge(ui, tr(lang, "⚠ 垃圾邮件", "⚠ Junk"), 11.0, p.warn_soft, p.warn_text);
                } else {
                    widgets::badge(ui, tr(lang, "📥 收件箱", "📥 Inbox"), 11.0, p.info_soft, p.info_text);
                }
                if mail.has_attachments {
                    widgets::badge(ui, tr(lang, "📎 含附件", "📎 Attachment"), 11.0, p.inset, p.text_secondary);
                }
            });
        });
        ui.add_space(2.0);

        // Subject
        let subject = if mail.subject.trim().is_empty() {
            tr(lang, "无主题", "(no subject)").to_string()
        } else {
            mail.subject.clone()
        };
        ui.add(Label::new(RichText::new(subject).size(SIZE_HEADING).color(p.text)).wrap());
        ui.add_space(4.0);

        // Meta
        let from_text = if mail.from_display().is_empty() {
            tr(lang, "未知", "Unknown").to_string()
        } else {
            mail.from_display()
        };
        let to_text = if mail.to.trim().is_empty() {
            self.selected_account
                .as_ref()
                .and_then(|id| self.store.account(id))
                .map(|a| a.email.clone())
                .unwrap_or_else(|| tr(lang, "未知", "Unknown").to_string())
        } else {
            mail.to.clone()
        };
        let time_text = mail
            .received_at
            .map(|dt| dt.with_timezone(&Local).format("%Y/%m/%d %H:%M").to_string())
            .unwrap_or_else(|| "--".to_string());

        Frame::new()
            .fill(p.inset)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                meta_row(ui, &p, tr(lang, "发件人", "From"), &from_text);
                meta_row(ui, &p, tr(lang, "收件人", "To"), &to_text);
                meta_row(ui, &p, tr(lang, "时间", "Date"), &time_text);
            });
        ui.add_space(8.0);

        // Body
        ScrollArea::vertical()
            .id_salt(("mail_detail_scroll", mail.id.as_str()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(code) = &mail.verification_code {
                    Frame::new()
                        .fill(p.success_soft)
                        .stroke(Stroke::new(1.0, widgets::with_alpha(p.success, 90)))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(tr(lang, "验证码", "Verification code"))
                                            .size(SIZE_SMALL)
                                            .color(p.success_text),
                                    );
                                    ui.label(
                                        RichText::new(code)
                                            .size(28.0)
                                            .monospace()
                                            .color(p.success_text),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if widgets::button(ui, &p, tr(lang, "复制验证码", "Copy code"), BtnKind::Secondary)
                                        .clicked()
                                    {
                                        effects.push(Effect::Copy {
                                            text: code.clone(),
                                            toast: tr(lang, "已复制验证码", "Code copied").to_string(),
                                        });
                                    }
                                });
                            });
                        });
                    ui.add_space(10.0);
                }

                let body_text = if mail.body_text.trim().is_empty() {
                    tr(lang, "无正文", "No body").to_string()
                } else {
                    mail.body_text.clone()
                };
                let job = widgets::body_layout_job(
                    &body_text,
                    mail.verification_code.as_deref(),
                    p.text,
                    p.success_soft,
                    p.success_text,
                );
                widgets::selectable_text(ui, job);
                ui.add_space(16.0);
            });
    }

    // ------------------------------------------------------------ edit window

    fn ui_editor(&mut self, ctx: &Context) {
        let p = self.palette;
        let lang = self.lang();
        let editor_id = self.editor.as_ref().map(|e| e.account_id.clone());
        let Some(account_id) = editor_id else {
            return;
        };
        let Some(acc) = self.store.account(&account_id).cloned() else {
            self.editor = None;
            return;
        };
        let Some(editor) = self.editor.as_mut() else {
            return;
        };

        let mut effects: Vec<Effect> = Vec::new();
        let mut action = EditorAction::None;
        let mut open = true;

        egui::Window::new(RichText::new(&acc.email).size(SIZE_BODY).color(p.text))
            .id(egui::Id::new("account_editor"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(600.0)
            .frame(
                Frame::new()
                    .fill(p.card)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(18))
                    .shadow(Shadow {
                        offset: [0, 12],
                        blur: 32,
                        spread: 0,
                        color: p.shadow,
                    }),
            )
            .show(ctx, |ui| {
                ui.set_width(560.0);

                // Header line
                ui.horizontal(|ui| {
                    let provider = editor.provider();
                    let (avatar, _) = ui.allocate_exact_size(Vec2::new(36.0, 36.0), Sense::hover());
                    ui.painter().circle_filled(avatar.center(), 18.0, p.provider_color(provider));
                    ui.painter().text(
                        avatar.center(),
                        Align2::CENTER_CENTER,
                        provider.initial(),
                        theme::font(15.0),
                        Color32::WHITE,
                    );
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(tr(lang, "账号详情", "Account details"))
                                .size(SIZE_TITLE)
                                .color(p.text),
                        );
                        ui.label(
                            RichText::new(provider_label(lang, provider))
                                .size(SIZE_SMALL)
                                .color(p.text_muted),
                        );
                    });
                });
                ui.add_space(4.0);

                // Timestamps
                ui.horizontal_wrapped(|ui| {
                    info_chip(ui, &p, tr(lang, "创建时间", "Created"), &format_full_time(acc.created_at));
                    info_chip(ui, &p, tr(lang, "更新时间", "Updated"), &format_full_time(acc.updated_at));
                    let fetched = acc
                        .last_fetched_at
                        .map(format_full_time)
                        .unwrap_or_else(|| tr(lang, "从未", "Never").to_string());
                    info_chip(ui, &p, tr(lang, "上次取件", "Last fetch"), &fetched);
                });

                if let Some(err) = &acc.last_error {
                    Frame::new()
                        .fill(p.danger_soft)
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                Label::new(
                                    RichText::new(format!(
                                        "{}: {}",
                                        tr(lang, "上次错误", "Last error"),
                                        error_headline(lang, err.kind)
                                    ))
                                    .size(SIZE_SMALL)
                                    .color(p.danger_text),
                                )
                                .wrap(),
                            );
                            if !err.detail.is_empty() {
                                ui.add(
                                    Label::new(
                                        RichText::new(&err.detail).size(SIZE_TINY).color(p.danger_text),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                }
                ui.add_space(2.0);

                // Editable fields
                let email_out = editor_field(ui, &p, lang, tr(lang, "邮箱", "Email"), &mut editor.email, None, false, false);
                if email_out.copy {
                    effects.push(Effect::Copy {
                        text: editor.email.clone(),
                        toast: tr(lang, "已复制邮箱", "Mailbox copied").to_string(),
                    });
                }
                if editor.is_icloud() {
                    let url_out = editor_field(
                        ui,
                        &p,
                        lang,
                        tr(lang, "分享链接", "Share link"),
                        &mut editor.icloud_url,
                        Some(&mut editor.show_icloud_url),
                        true,
                        true,
                    );
                    if url_out.copy {
                        effects.push(Effect::Copy {
                            text: editor.icloud_url.clone(),
                            toast: tr(lang, "已复制分享链接", "Share link copied").to_string(),
                        });
                    }
                    ui.add(
                        Label::new(
                            RichText::new(tr(
                                lang,
                                "iCloud 隐藏邮箱通过分享链接（含 token）经 /api/messages 读取邮件，请妥善保管链接。",
                                "iCloud Hide My Email accounts read mail through the share link (it contains the token). Keep the link private.",
                            ))
                            .size(SIZE_TINY)
                            .color(p.text_muted),
                        )
                        .wrap(),
                    );
                } else {
                    let pw_out = editor_field(
                        ui,
                        &p,
                        lang,
                        tr(lang, "密码", "Password"),
                        &mut editor.password,
                        Some(&mut editor.show_password),
                        false,
                        false,
                    );
                    if pw_out.copy {
                        effects.push(Effect::Copy {
                            text: editor.password.clone(),
                            toast: tr(lang, "已复制密码", "Password copied").to_string(),
                        });
                    }
                    let cid_out = editor_field(
                        ui,
                        &p,
                        lang,
                        "client_id",
                        &mut editor.client_id,
                        None,
                        true,
                        false,
                    );
                    if cid_out.copy {
                        effects.push(Effect::Copy {
                            text: editor.client_id.clone(),
                            toast: tr(lang, "已复制 client_id", "client_id copied").to_string(),
                        });
                    }
                    let token_out = editor_field(
                        ui,
                        &p,
                        lang,
                        "refresh_token",
                        &mut editor.refresh_token,
                        Some(&mut editor.show_token),
                        true,
                        true,
                    );
                    if token_out.copy {
                        effects.push(Effect::Copy {
                            text: editor.refresh_token.clone(),
                            toast: tr(lang, "已复制 refresh_token", "Refresh token copied").to_string(),
                        });
                    }
                    let rec_out = editor_field(
                        ui,
                        &p,
                        lang,
                        tr(lang, "辅助邮箱", "Recovery email"),
                        &mut editor.recovery_email,
                        None,
                        false,
                        false,
                    );
                    if rec_out.copy {
                        effects.push(Effect::Copy {
                            text: editor.recovery_email.clone(),
                            toast: tr(lang, "已复制辅助邮箱", "Recovery email copied").to_string(),
                        });
                    }
                    let recpw_out = editor_field(
                        ui,
                        &p,
                        lang,
                        tr(lang, "辅助邮箱密码", "Recovery password"),
                        &mut editor.recovery_password,
                        Some(&mut editor.show_recovery_password),
                        false,
                        false,
                    );
                    if recpw_out.copy {
                        effects.push(Effect::Copy {
                            text: editor.recovery_password.clone(),
                            toast: tr(lang, "已复制辅助邮箱密码", "Recovery password copied").to_string(),
                        });
                    }
                }

                // 2FA secret (optional, shared by all account types).
                let totp_out = editor_field(
                    ui,
                    &p,
                    lang,
                    tr(lang, "2FA 密钥", "2FA secret"),
                    &mut editor.totp_secret,
                    Some(&mut editor.show_totp_secret),
                    true,
                    false,
                );
                if totp_out.copy {
                    effects.push(Effect::Copy {
                        text: editor.totp_secret.clone(),
                        toast: tr(lang, "已复制 2FA 密钥", "2FA secret copied").to_string(),
                    });
                }
                ui.add(
                    Label::new(
                        RichText::new(tr(
                            lang,
                            "可选：Base32 密钥（如 JBSWY3DPEHPK3PXP）或 otpauth://totp/… 链接；保存后主界面会实时显示动态验证码。",
                            "Optional: a Base32 secret (e.g. JBSWY3DPEHPK3PXP) or an otpauth://totp/… URI; live codes appear on the main screen once saved.",
                        ))
                        .size(SIZE_TINY)
                        .color(p.text_muted),
                    )
                    .wrap(),
                );

                if let Some(err) = &editor.error {
                    ui.label(RichText::new(err).size(SIZE_SMALL).color(p.danger));
                }

                ui.add_space(4.0);
                ui.separator();
                ui.add_space(2.0);

                // Buttons
                ui.horizontal(|ui| {
                    if widgets::button(ui, &p, tr(lang, "保存", "Save"), BtnKind::Primary).clicked() {
                        action = EditorAction::Save;
                    }
                    if widgets::button(ui, &p, tr(lang, "取消", "Cancel"), BtnKind::Secondary).clicked() {
                        action = EditorAction::Close;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if editor.confirm_delete {
                            if widgets::button(ui, &p, tr(lang, "确认删除", "Confirm delete"), BtnKind::Danger).clicked() {
                                action = EditorAction::Delete;
                            }
                            if widgets::button(ui, &p, tr(lang, "不删除", "Keep"), BtnKind::Secondary).clicked() {
                                editor.confirm_delete = false;
                            }
                        } else if widgets::button(
                            ui,
                            &p,
                            tr(lang, "删除账号", "Delete account"),
                            BtnKind::DangerSoft,
                        )
                        .clicked()
                        {
                            editor.confirm_delete = true;
                        }
                    });
                });
                if editor.confirm_delete {
                    ui.label(
                        RichText::new(tr(
                            lang,
                            "删除后无法恢复，请再次点击「确认删除」。",
                            "This cannot be undone. Click “Confirm delete” again to remove the account.",
                        ))
                        .size(SIZE_TINY)
                        .color(p.danger_text),
                    );
                }
            });

        self.apply_effects(ctx, effects);

        if !open || matches!(action, EditorAction::Close) {
            self.editor = None;
            return;
        }
        match action {
            EditorAction::Save => self.save_editor(),
            EditorAction::Delete => {
                let id = self.editor.as_ref().map(|e| e.account_id.clone());
                if let Some(id) = id {
                    self.delete_account(&id);
                }
            }
            EditorAction::None | EditorAction::Close => {}
        }
    }

    // ------------------------------------------------------------- 2FA window

    // --------------------------------------------------------- 2FA manager page

    fn ui_totp_manager(&mut self, ui: &mut Ui, effects: &mut Vec<Effect>) {
        let p = self.palette;
        let lang = self.lang();
        let entries = self.store.totp_entries().to_vec();
        let now = now_secs();

        CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::same(16)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr(lang, "🔐 2FA 管理", "🔐 2FA Vault"))
                            .size(SIZE_TITLE)
                            .color(p.text),
                    );
                    ui.add_space(8.0);
                    let subtitle = match lang {
                        Lang::Zh => format!("{} 个条目 · 实时动态验证码", entries.len()),
                        Lang::En => format!("{} entries · live codes", entries.len()),
                    };
                    ui.label(RichText::new(subtitle).size(SIZE_SMALL).color(p.text_muted));

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if widgets::button(ui, &p, tr(lang, "＋ 添加 2FA", "＋ Add 2FA"), BtnKind::Primary)
                            .clicked()
                        {
                            self.totp_editor = Some(TotpEntryEditor::new(None));
                        }
                        if widgets::button(ui, &p, tr(lang, "临时验证码", "Quick code"), BtnKind::Secondary)
                            .clicked()
                        {
                            effects.push(Effect::OpenTotp);
                        }
                        if widgets::button(ui, &p, tr(lang, "从邮箱导入", "From mailboxes"), BtnKind::Secondary)
                            .clicked()
                        {
                            effects.push(Effect::ImportTotpFromAccounts);
                        }
                        let sort_label = match self.totp_sort {
                            TotpSort::Name => tr(lang, "按名称", "Sort: name"),
                            TotpSort::Created => tr(lang, "按添加时间", "Sort: recent"),
                        };
                        if widgets::button_small(ui, &p, sort_label, BtnKind::Ghost).clicked() {
                            self.totp_sort = match self.totp_sort {
                                TotpSort::Name => TotpSort::Created,
                                TotpSort::Created => TotpSort::Name,
                            };
                        }
                        let search = TextEdit::singleline(&mut self.totp_search)
                            .hint_text(
                                RichText::new(tr(
                                    lang,
                                    "搜索名称 / 账号 / 备注…",
                                    "Search name / account / note…",
                                ))
                                .size(SIZE_SMALL)
                                .color(p.text_muted),
                            )
                            .desired_width(220.0)
                            .text_color(p.text)
                            .frame(
                                Frame::new()
                                    .fill(p.card)
                                    .stroke(Stroke::new(1.0, p.border))
                                    .corner_radius(CornerRadius::same(9))
                                    .inner_margin(Margin::symmetric(9, 5)),
                            );
                        ui.add(search);
                    });
                });
                ui.add_space(12.0);

                let query = self.totp_search.trim().to_ascii_lowercase();
                let mut visible: Vec<&TotpEntry> = entries
                    .iter()
                    .filter(|e| {
                        query.is_empty()
                            || e.name.to_ascii_lowercase().contains(&query)
                            || e.account.to_ascii_lowercase().contains(&query)
                            || e.note.to_ascii_lowercase().contains(&query)
                    })
                    .collect();
                match self.totp_sort {
                    TotpSort::Name => visible.sort_by(|a, b| {
                        a.name
                            .to_ascii_lowercase()
                            .cmp(&b.name.to_ascii_lowercase())
                    }),
                    TotpSort::Created => visible.sort_by(|a, b| b.created_at.cmp(&a.created_at)),
                }

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if visible.is_empty() {
                            let height = ui.available_height().max(280.0) - 20.0;
                            ui.allocate_ui_with_layout(
                                Vec2::new(ui.available_width(), height),
                                Layout::top_down(Align::Center),
                                |ui| {
                                    ui.add_space(40.0);
                                    paint_key_icon(ui, &p, 46.0);
                                    ui.add_space(10.0);
                                    let (title, hint) = if entries.is_empty() {
                                        (
                                            tr(lang, "还没有 2FA 条目", "No 2FA entries yet"),
                                            tr(
                                                lang,
                                                "添加 Base32 密钥或 otpauth:// 链接，实时生成验证码",
                                                "Add a Base32 secret or otpauth:// URI to see live codes",
                                            ),
                                        )
                                    } else {
                                        (
                                            tr(lang, "没有匹配的条目", "No matching entries"),
                                            tr(lang, "试试其他搜索关键词", "Try a different search term"),
                                        )
                                    };
                                    ui.label(RichText::new(title).size(SIZE_HEADING).color(p.text));
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(hint).size(SIZE_SMALL).color(p.text_muted),
                                    );
                                    if entries.is_empty() {
                                        ui.add_space(10.0);
                                        if widgets::button(
                                            ui,
                                            &p,
                                            tr(lang, "＋ 添加第一个 2FA", "＋ Add your first 2FA"),
                                            BtnKind::Primary,
                                        )
                                        .clicked()
                                        {
                                            self.totp_editor = Some(TotpEntryEditor::new(None));
                                        }
                                    }
                                },
                            );
                            return;
                        }
                        let width = ui.available_width();
                        let cols = ((width / 350.0).floor() as usize).clamp(1, 3);
                        ui.columns(cols, |columns| {
                            for (i, entry) in visible.iter().enumerate() {
                                let col = &mut columns[i % cols];
                                col.vertical(|col| {
                                    paint_totp_entry_card(col, &p, lang, entry, now, effects);
                                    col.add_space(12.0);
                                });
                            }
                        });
                    });
            });
    }

    /// Add / edit dialog for a saved 2FA entry.
    fn ui_totp_editor(&mut self, ctx: &Context) {
        let Some(mut ed) = self.totp_editor.take() else {
            return;
        };
        let p = self.palette;
        let lang = self.lang();
        let is_edit = ed.id.is_some();
        let mut open = true;
        let mut close_requested = false;
        let mut action = TotpEditorAction::None;
        let mut copy: Option<(String, String)> = None;
        let mut secret_changed = false;

        let title = if is_edit {
            tr(lang, "✎ 编辑 2FA 条目", "✎ Edit 2FA entry")
        } else {
            tr(lang, "＋ 添加 2FA 条目", "＋ Add 2FA entry")
        };
        egui::Window::new(RichText::new(title).size(SIZE_BODY).color(p.text))
            .id(egui::Id::new("totp_entry_editor"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(500.0)
            .frame(
                Frame::new()
                    .fill(p.card)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(18))
                    .shadow(Shadow {
                        offset: [0, 12],
                        blur: 32,
                        spread: 0,
                        color: p.shadow,
                    }),
            )
            .show(ctx, |ui| {
                ui.set_width(460.0);
                let field_frame = || {
                    Frame::new()
                        .fill(p.inset)
                        .stroke(Stroke::new(1.0, p.border))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::symmetric(9, 6))
                };

                ui.label(RichText::new(tr(lang, "名称 / 服务", "Name / issuer")).size(SIZE_SMALL).color(p.text_secondary));
                let name_edit = TextEdit::singleline(&mut ed.name)
                    .hint_text(tr(lang, "例如：GitHub、Google", "e.g. GitHub, Google"))
                    .desired_width(ui.available_width())
                    .text_color(p.text)
                    .frame(field_frame());
                if ui.add(name_edit).changed() {
                    ed.error = None;
                }
                ui.add_space(8.0);

                ui.label(RichText::new(tr(lang, "账号（可选）", "Account (optional)")).size(SIZE_SMALL).color(p.text_secondary));
                let account_edit = TextEdit::singleline(&mut ed.account)
                    .hint_text(tr(lang, "例如：alice@example.com", "e.g. alice@example.com"))
                    .desired_width(ui.available_width())
                    .text_color(p.text)
                    .frame(field_frame());
                if ui.add(account_edit).changed() {
                    ed.error = None;
                }
                ui.add_space(8.0);

                ui.label(RichText::new(tr(lang, "2FA 密钥 / otpauth 链接", "2FA secret / otpauth URI")).size(SIZE_SMALL).color(p.text_secondary));
                ui.horizontal(|ui| {
                    let edit_w = (ui.available_width() - 136.0).max(160.0);
                    let secret_edit = TextEdit::singleline(&mut ed.secret)
                        .hint_text(RichText::new("JBSWY3DPEHPK3PXP / otpauth://totp/…")
                            .size(13.0)
                            .color(p.text_muted))
                        .desired_width(edit_w)
                        .font(theme::font_mono(13.0))
                        .text_color(p.text)
                        .frame(field_frame())
                        .password(!ed.show_secret);
                    if ui.add(secret_edit).changed() {
                        secret_changed = true;
                        ed.error = None;
                    }
                    let toggle = if ed.show_secret {
                        tr(lang, "隐藏", "Hide")
                    } else {
                        tr(lang, "显示", "Show")
                    };
                    if widgets::button_small(ui, &p, toggle, BtnKind::Secondary).clicked() {
                        ed.show_secret = !ed.show_secret;
                    }
                    if widgets::button_small(ui, &p, tr(lang, "复制", "Copy"), BtnKind::Secondary).clicked() {
                        copy = Some((
                            ed.secret.trim().to_string(),
                            tr(lang, "已复制 2FA 密钥", "2FA secret copied").to_string(),
                        ));
                    }
                });
                if secret_changed {
                    if let Ok(config) = totp::parse_totp(&ed.secret) {
                        if ed.name.trim().is_empty() && !config.issuer.is_empty() {
                            ed.name = config.issuer.clone();
                        }
                        if ed.account.trim().is_empty() && !config.account.is_empty() {
                            ed.account = config.account.clone();
                        }
                    }
                }
                ui.add_space(6.0);

                match totp::parse_totp(&ed.secret) {
                    Ok(config) => {
                        let current = totp::code_at_time(&config, totp::now_unix());
                        if paint_totp_card(ui, &p, lang, &current, &config) {
                            copy = Some((
                                current.code.clone(),
                                tr(lang, "已复制 2FA 验证码", "2FA code copied").to_string(),
                            ));
                        }
                    }
                    Err(err) => {
                        let empty = ed.secret.trim().is_empty();
                        let (bg, fg) = if empty {
                            (p.inset, p.text_muted)
                        } else {
                            (p.warn_soft, p.warn_text)
                        };
                        Frame::new()
                            .fill(bg)
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    Label::new(
                                        RichText::new(totp_error_label(lang, err))
                                            .size(SIZE_SMALL)
                                            .color(fg),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                }
                ui.add_space(8.0);

                ui.label(RichText::new(tr(lang, "备注", "Note")).size(SIZE_SMALL).color(p.text_secondary));
                let note_edit = TextEdit::multiline(&mut ed.note)
                    .hint_text(tr(lang, "可选的备注说明…", "Optional note…"))
                    .desired_width(ui.available_width())
                    .desired_rows(2)
                    .text_color(p.text)
                    .frame(field_frame());
                ui.add(note_edit);

                if let Some(error) = &ed.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(error).size(SIZE_SMALL).color(p.danger_text));
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if widgets::button(ui, &p, tr(lang, "保存", "Save"), BtnKind::Primary).clicked() {
                        let name = ed.name.trim().to_string();
                        let secret = ed.secret.trim().to_string();
                        if name.is_empty() {
                            ed.error = Some(tr(lang, "请填写名称 / 服务", "Enter a name / issuer").to_string());
                        } else {
                            match totp::parse_totp(&secret) {
                                Ok(_) => {
                                    let now = now_secs();
                                    let created_at = self
                                        .store
                                        .totp_entries()
                                        .iter()
                                        .find(|e| Some(e.id.as_str()) == ed.id.as_deref())
                                        .map(|e| e.created_at)
                                        .unwrap_or(now);
                                    let seed = secret.bytes().fold(now as u64, |h, b| {
                                        h.wrapping_mul(31).wrapping_add(u64::from(b))
                                    }) ^ (created_at as u64);
                                    let id = ed
                                        .id
                                        .clone()
                                        .unwrap_or_else(|| make_totp_entry_id(seed));
                                    action = TotpEditorAction::Save(TotpEntry {
                                        id,
                                        name,
                                        account: ed.account.trim().to_string(),
                                        secret,
                                        note: ed.note.trim().to_string(),
                                        created_at,
                                        updated_at: now,
                                    });
                                }
                                Err(err) => {
                                    ed.error = Some(totp_error_label(lang, err).to_string());
                                }
                            }
                        }
                    }
                    if is_edit {
                        if ed.confirm_delete {
                            if widgets::button(ui, &p, tr(lang, "确认删除", "Confirm delete"), BtnKind::Danger)
                                .clicked()
                            {
                                if let Some(id) = ed.id.clone() {
                                    action = TotpEditorAction::Delete(id);
                                }
                            }
                        } else if widgets::button(ui, &p, tr(lang, "删除", "Delete"), BtnKind::DangerSoft)
                            .clicked()
                        {
                            ed.confirm_delete = true;
                        }
                    }
                    if widgets::button(ui, &p, tr(lang, "取消", "Cancel"), BtnKind::Secondary).clicked() {
                        close_requested = true;
                    }
                });
            });

        if let Some((text, toast)) = copy {
            ctx.copy_text(text);
            self.toast(ToastKind::Success, toast);
        }
        if close_requested {
            open = false;
        }
        match action {
            TotpEditorAction::Save(entry) => {
                self.store.upsert_totp_entry(entry);
                self.persist();
                self.toast(ToastKind::Success, tr(lang, "已保存 2FA 条目", "2FA entry saved"));
                open = false;
            }
            TotpEditorAction::Delete(id) => {
                self.store.remove_totp_entry(&id);
                self.persist();
                self.toast(ToastKind::Success, tr(lang, "已删除 2FA 条目", "2FA entry deleted"));
                open = false;
            }
            TotpEditorAction::None => {}
        }
        if open {
            self.totp_editor = Some(ed);
        }
    }

    fn ui_totp_window(&mut self, ctx: &Context) {
        let Some(mut window) = self.totp_window.take() else {
            return;
        };
        let p = self.palette;
        let lang = self.lang();
        let account = self
            .selected_account
            .as_ref()
            .and_then(|id| self.store.account(id))
            .cloned();
        let mut open = true;
        let mut copy: Option<(String, String)> = None;
        let mut input_changed = false;

        egui::Window::new(RichText::new(tr(lang, "🔐 2FA 验证码", "🔐 2FA code")).size(SIZE_BODY).color(p.text))
            .id(egui::Id::new("totp_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(540.0)
            .frame(
                Frame::new()
                    .fill(p.card)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(18))
                    .shadow(Shadow {
                        offset: [0, 12],
                        blur: 32,
                        spread: 0,
                        color: p.shadow,
                    }),
            )
            .show(ctx, |ui| {
                ui.set_width(500.0);
                ui.add(
                    Label::new(
                        RichText::new(tr(
                            lang,
                            "输入 Base32 密钥或 otpauth://totp/… 链接，实时生成动态验证码（TOTP）。",
                            "Enter a Base32 secret or an otpauth://totp/… URI to generate time-based codes (TOTP).",
                        ))
                        .size(SIZE_SMALL)
                        .color(p.text_muted),
                    )
                    .wrap(),
                );
                ui.add_space(2.0);

                // Secret input row
                ui.horizontal(|ui| {
                    let edit_w = (ui.available_width() - 128.0).max(160.0);
                    let edit = TextEdit::singleline(&mut window.input)
                        .hint_text(
                            RichText::new("JBSWY3DPEHPK3PXP / otpauth://totp/…")
                                .size(13.0)
                                .color(p.text_muted),
                        )
                        .desired_width(edit_w)
                        .font(theme::font_mono(13.0))
                        .text_color(p.text)
                        .frame(
                            Frame::new()
                                .fill(p.inset)
                                .stroke(Stroke::new(1.0, p.border))
                                .corner_radius(CornerRadius::same(9))
                                .inner_margin(Margin::symmetric(9, 6)),
                        )
                        .password(!window.show_secret);
                    if ui.add(edit).changed() {
                        input_changed = true;
                    }
                    let toggle_label = if window.show_secret {
                        tr(lang, "隐藏", "Hide")
                    } else {
                        tr(lang, "显示", "Show")
                    };
                    if widgets::button_small(ui, &p, toggle_label, BtnKind::Secondary).clicked() {
                        window.show_secret = !window.show_secret;
                    }
                    if widgets::button_small(ui, &p, tr(lang, "复制", "Copy"), BtnKind::Secondary).clicked() {
                        copy = Some((
                            window.input.trim().to_string(),
                            tr(lang, "已复制 2FA 密钥", "2FA secret copied").to_string(),
                        ));
                    }
                });

                if let Some(acc) = &account {
                    if !acc.totp_secret.trim().is_empty()
                        && widgets::button_small(
                            ui,
                            &p,
                            tr(lang, "填入当前账号的 2FA 密钥", "Use current account's 2FA secret"),
                            BtnKind::Ghost,
                        )
                        .clicked()
                    {
                        window.input = acc.totp_secret.trim().to_string();
                        input_changed = true;
                    }
                }

                ui.add_space(6.0);
                match totp::parse_totp(&window.input) {
                    Ok(config) => {
                        let current = totp::code_at_time(&config, totp::now_unix());
                        if paint_totp_card(ui, &p, lang, &current, &config) {
                            copy = Some((
                                current.code.clone(),
                                tr(lang, "已复制 2FA 验证码", "2FA code copied").to_string(),
                            ));
                        }
                        ui.add_space(4.0);
                        let mut meta: Vec<String> = Vec::new();
                        if !config.issuer.is_empty() {
                            meta.push(config.issuer.clone());
                        }
                        if !config.account.is_empty() {
                            meta.push(config.account.clone());
                        }
                        meta.push(format!("{}: {}", tr(lang, "算法", "Algorithm"), config.algorithm.label()));
                        meta.push(match lang {
                            Lang::Zh => format!("{} 位", config.digits),
                            Lang::En => format!("{} digits", config.digits),
                        });
                        meta.push(match lang {
                            Lang::Zh => format!("周期 {} 秒", config.period),
                            Lang::En => format!("period {}s", config.period),
                        });
                        ui.add(
                            Label::new(RichText::new(meta.join(" · ")).size(SIZE_TINY).color(p.text_muted))
                                .wrap(),
                        );
                    }
                    Err(err) => {
                        let empty = window.input.trim().is_empty();
                        let (bg, fg) = if empty {
                            (p.inset, p.text_muted)
                        } else {
                            (p.warn_soft, p.warn_text)
                        };
                        Frame::new()
                            .fill(bg)
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    Label::new(
                                        RichText::new(totp_error_label(lang, err)).size(SIZE_SMALL).color(fg),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                }
            });

        if input_changed {
            window.dirty = true;
        }
        if window.input != self.store.settings().totp_secret {
            self.store.settings_mut().totp_secret = window.input.clone();
            window.dirty = true;
        }
        if let Some((text, toast)) = copy {
            ctx.copy_text(text);
            self.toast(ToastKind::Success, toast);
        }
        if open {
            self.totp_window = Some(window);
        } else {
            if window.dirty {
                self.persist();
            }
            self.totp_window = None;
        }
    }

    fn save_editor(&mut self) {
        let lang = self.lang();
        let Some(ed) = self.editor.as_ref() else {
            return;
        };
        let is_icloud = ed.is_icloud();
        let email = ed.email.trim().to_string();
        let client_id = ed.client_id.trim().to_string();
        let refresh_token = ed.refresh_token.trim().to_string();
        let recovery_email = ed.recovery_email.trim().to_string();
        let icloud_url_input = ed.icloud_url.trim().to_string();
        let totp_secret = ed.totp_secret.trim().to_string();

        let mut error: Option<String> = None;
        let mut normalized_icloud_url: Option<String> = None;
        if !is_valid_email(&email) {
            error = Some(tr(lang, "邮箱地址格式不正确", "Invalid email address").to_string());
        } else if is_icloud {
            match parse_share_link(&icloud_url_input) {
                None => {
                    error = Some(
                        tr(
                            lang,
                            "分享链接无效：需形如 https://…/messages/邮箱?token=…",
                            "Invalid share link: expected https://…/messages/<email>?token=…",
                        )
                        .to_string(),
                    );
                }
                Some(link) => {
                    if !link.alias_email.eq_ignore_ascii_case(&email) {
                        error = Some(format!(
                            "{}{}",
                            tr(
                                lang,
                                "分享链接中的邮箱与「邮箱」不一致：",
                                "The email in the share link does not match the email field: "
                            ),
                            link.alias_email
                        ));
                    } else {
                        normalized_icloud_url = Some(link.url);
                    }
                }
            }
        } else if client_id.is_empty() {
            error = Some(tr(lang, "client_id 不能为空", "client_id cannot be empty").to_string());
        } else if refresh_token.is_empty() {
            error = Some(tr(lang, "refresh_token 不能为空", "refresh_token cannot be empty").to_string());
        }
        if error.is_none() && !totp_secret.is_empty() {
            if let Err(err) = totp::parse_totp(&totp_secret) {
                error = Some(format!(
                    "{}: {}",
                    tr(lang, "2FA 密钥无效", "Invalid 2FA secret"),
                    totp_error_label(lang, err)
                ));
            }
        }
        if error.is_none() {
            if let Some(other) = self
                .store
                .accounts()
                .iter()
                .find(|a| a.id != ed.account_id && a.email.eq_ignore_ascii_case(&email))
            {
                error = Some(format!(
                    "{} {}",
                    tr(lang, "该邮箱已存在：", "This email already exists:"),
                    other.email
                ));
            }
        }
        if let Some(message) = error {
            if let Some(ed) = self.editor.as_mut() {
                ed.error = Some(message);
            }
            return;
        }

        let Some(ed) = self.editor.take() else {
            return;
        };
        let now = now_secs();
        if let Some(acc) = self.store.account_mut(&ed.account_id) {
            acc.totp_secret = totp_secret;
            if is_icloud {
                let new_url = normalized_icloud_url.unwrap_or(icloud_url_input);
                let changed =
                    acc.email != email || acc.icloud_url != new_url || acc.service != Service::ICloud;
                acc.service = Service::ICloud;
                acc.email = email;
                acc.icloud_url = new_url;
                acc.password.clear();
                acc.client_id.clear();
                acc.refresh_token.clear();
                acc.recovery_email.clear();
                acc.recovery_password.clear();
                acc.auth_profile = None;
                if changed {
                    acc.last_error = None;
                }
                acc.updated_at = now;
            } else {
                let client_changed = acc.client_id != client_id;
                let token_changed = acc.refresh_token != refresh_token;
                acc.service = Service::Microsoft;
                acc.icloud_url.clear();
                acc.email = email;
                acc.password = ed.password.clone();
                acc.client_id = client_id;
                acc.refresh_token = refresh_token;
                acc.recovery_email = recovery_email;
                acc.recovery_password = ed.recovery_password.clone();
                acc.updated_at = now;
                if client_changed {
                    acc.auth_profile = None;
                    acc.last_error = None;
                }
                if token_changed {
                    acc.last_error = None;
                }
            }
        }
        // Re-validate the selection (e.g. if the group filter no longer matches).
        self.ensure_selection();
        self.store.settings_mut().selected_account = self.selected_account.clone();
        self.persist();
        self.toast(ToastKind::Success, tr(lang, "已保存", "Saved").to_string());
    }

    // ------------------------------------------------------------------ toasts

    fn ui_toasts(&mut self, ctx: &Context) {
        let ttl = Duration::from_secs(4);
        let now = Instant::now();
        self.toasts.retain(|t| now.duration_since(t.created) < ttl);
        if self.toasts.is_empty() {
            return;
        }
        let mut next_expiry = ttl;
        for t in &self.toasts {
            let elapsed = now.duration_since(t.created);
            next_expiry = next_expiry.min(ttl.saturating_sub(elapsed));
        }
        let p = self.palette;
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(Align2::RIGHT_BOTTOM, [-20.0, -20.0])
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                ui.with_layout(Layout::bottom_up(Align::RIGHT), |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    for t in self.toasts.iter().rev() {
                        let dot = match t.kind {
                            ToastKind::Success => p.success,
                            ToastKind::Error => p.danger,
                            ToastKind::Warn => p.warn,
                            ToastKind::Info => p.accent,
                        };
                        Frame::new()
                            .fill(p.card)
                            .stroke(Stroke::new(1.0, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .shadow(Shadow {
                                offset: [0, 6],
                                blur: 18,
                                spread: 0,
                                color: p.shadow,
                            })
                            .inner_margin(Margin::symmetric(12, 9))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), Sense::hover());
                                    ui.painter().circle_filled(r.center(), 4.0, dot);
                                    ui.add(Label::new(RichText::new(&t.text).size(13.0).color(p.text)).wrap());
                                });
                            });
                    }
                });
            });
        ctx.request_repaint_after(next_expiry);
    }
}

impl eframe::App for MailAssistantApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_fetch();

        let theme = self.theme();
        if theme != self.applied_theme {
            self.palette = theme::apply(&ctx, theme);
            self.applied_theme = theme;
        }
        if self.auto_fetch {
            self.auto_fetch = false;
            self.start_fetch(&ctx);
        }

        let mut effects: Vec<Effect> = Vec::new();
        self.ui_top_bar(ui, &mut effects);
        match self.view {
            AppView::Mail => {
                self.ui_group_panel(ui, &mut effects);
                self.ui_account_panel(ui, &mut effects);
                self.ui_content(ui, &mut effects);
            }
            AppView::Totp => self.ui_totp_manager(ui, &mut effects),
        }
        self.apply_effects(&ctx, effects);
        self.ui_editor(&ctx);
        self.ui_totp_editor(&ctx);
        self.ui_totp_window(&ctx);
        self.ui_toasts(&ctx);
        if self.totp_window.is_some()
            || self.view == AppView::Totp
            || !self.selected_totp_secret().is_empty()
        {
            // Keep the 2FA countdown and code fresh.
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = self.store.save();
    }
}

// ---------------------------------------------------------------- paint helpers

fn group_dot(p: &Palette, group: Group) -> Color32 {
    match group {
        Group::All => p.accent,
        Group::Outlook => p.provider_color(Provider::Outlook),
        Group::Hotmail => p.provider_color(Provider::Hotmail),
        Group::LiveMsn => p.provider_color(Provider::Live),
        Group::ICloud => p.provider_color(Provider::ICloud),
        Group::Other => p.provider_color(Provider::Other),
    }
}

fn paint_brand(ui: &mut Ui, p: &Palette, lang: Lang) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(34.0, 34.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(10), p.accent);
    let env = Rect::from_center_size(rect.center(), Vec2::new(18.0, 13.0));
    let stroke = Stroke::new(1.6, p.on_accent);
    ui.painter()
        .rect_stroke(env, CornerRadius::same(2), stroke, StrokeKind::Inside);
    let mid = egui::pos2(env.center().x, env.top() + 6.5);
    ui.painter()
        .line_segment([env.left_top() + Vec2::new(0.8, 0.8), mid], stroke);
    ui.painter()
        .line_segment([env.right_top() + Vec2::new(-0.8, 0.8), mid], stroke);
    ui.add_space(2.0);
    ui.label(
        RichText::new(tr(lang, APP_NAME_ZH, APP_NAME_EN))
            .size(SIZE_BRAND)
            .color(p.text),
    );
}

fn paint_empty_envelope(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(76.0, 76.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 38.0, p.inset);
    let env = Rect::from_center_size(rect.center(), Vec2::new(34.0, 23.0));
    let stroke = Stroke::new(1.8, p.text_muted);
    ui.painter()
        .rect_stroke(env, CornerRadius::same(4), stroke, StrokeKind::Inside);
    let mid = egui::pos2(env.center().x, env.top() + 12.5);
    ui.painter()
        .line_segment([env.left_top() + Vec2::new(1.2, 1.2), mid], stroke);
    ui.painter()
        .line_segment([env.right_top() + Vec2::new(-1.2, 1.2), mid], stroke);
}

fn paint_group_item(
    ui: &mut Ui,
    p: &Palette,
    dot: Color32,
    name: &str,
    count: &str,
    active: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if active {
            p.accent_soft
        } else if resp.hovered() {
            p.inset
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
        }
        ui.painter()
            .circle_filled(egui::pos2(rect.left() + 16.0, rect.center().y), 4.0, dot);
        ui.painter().text(
            egui::pos2(rect.left() + 30.0, rect.center().y),
            Align2::LEFT_CENTER,
            name,
            theme::font(SIZE_BODY),
            if active { p.accent } else { p.text },
        );
        ui.painter().text(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            count,
            theme::font(SIZE_SMALL),
            if active { p.accent } else { p.text_muted },
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn paint_account_item(
    ui: &mut Ui,
    p: &Palette,
    lang: Lang,
    acc: &Account,
    active: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 62.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(10);
        let bg = if active {
            p.accent_soft
        } else if resp.hovered() {
            p.inset
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, radius, bg);
        }
        if active {
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, widgets::with_alpha(p.accent, 110)),
                StrokeKind::Inside,
            );
        }

        let provider = acc.provider();
        let avatar_center = egui::pos2(rect.left() + 26.0, rect.center().y);
        ui.painter()
            .circle_filled(avatar_center, 16.0, p.provider_color(provider));
        ui.painter().text(
            avatar_center,
            Align2::CENTER_CENTER,
            provider.initial(),
            theme::font(14.0),
            Color32::WHITE,
        );

        let left = rect.left() + 50.0;
        let max_w = (rect.right() - 10.0 - left).max(60.0);
        let email = widgets::truncate_text(ui, &acc.email, theme::font(14.0), max_w);
        ui.painter().text(
            egui::pos2(left, rect.top() + 10.0),
            Align2::LEFT_TOP,
            email,
            theme::font(14.0),
            p.text,
        );

        // Second row: provider badge + fetch status
        let badge_pos = egui::pos2(left, rect.top() + 33.0);
        let badge_size = widgets::paint_badge_at(
            ui.painter(),
            badge_pos,
            provider_label(lang, provider),
            11.0,
            widgets::with_alpha(p.provider_color(provider), if p.dark { 46 } else { 28 }),
            p.provider_color(provider),
        );
        let (status_text, status_color) = if acc.last_error.is_some() {
            (tr(lang, "⚠ 上次取件失败", "⚠ Last fetch failed").to_string(), p.danger)
        } else if let Some(ts) = acc.last_fetched_at {
            (
                format!("{} {}", tr(lang, "上次取件", "Last fetch"), format_short_time(lang, ts)),
                p.text_muted,
            )
        } else {
            (tr(lang, "未取件", "Never fetched").to_string(), p.text_muted)
        };
        let status_x = badge_pos.x + badge_size.x + 6.0;
        let status_w = (rect.right() - 10.0 - status_x).max(0.0);
        if status_w > 24.0 {
            let status = widgets::truncate_text(ui, &status_text, theme::font(11.0), status_w);
            ui.painter().text(
                egui::pos2(status_x, badge_pos.y + badge_size.y / 2.0),
                Align2::LEFT_CENTER,
                status,
                theme::font(11.0),
                status_color,
            );
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn paint_mail_item(
    ui: &mut Ui,
    p: &Palette,
    lang: Lang,
    mail: &Mail,
    active: bool,
    is_first: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 98.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(11);
        let bg = if active {
            p.accent_soft
        } else if resp.hovered() {
            p.card_hover
        } else {
            p.card
        };
        ui.painter().rect_filled(rect, radius, bg);
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(
                1.0,
                if active {
                    widgets::with_alpha(p.accent, 130)
                } else {
                    p.border
                },
            ),
            StrokeKind::Inside,
        );
        if active {
            let bar = Rect::from_min_size(
                egui::pos2(rect.left() + 4.0, rect.top() + 16.0),
                Vec2::new(3.0, 66.0),
            );
            ui.painter().rect_filled(bar, CornerRadius::same(2), p.accent);
        }

        let left = rect.left() + 16.0;
        let right = rect.right() - 12.0;

        // Row 1: sender + time
        let time_text = mail
            .received_at
            .map(|dt| format_mail_time(lang, dt))
            .unwrap_or_default();
        let time_galley = ui
            .painter()
            .layout_no_wrap(time_text, theme::font(11.0), p.text_muted);
        let time_w = time_galley.size().x;
        let time_pos = egui::pos2(right - time_w, rect.top() + 11.0);
        ui.painter().galley(time_pos, time_galley, p.text_muted);

        let from_raw = mail.from_display();
        let sender_raw = if from_raw.is_empty() {
            tr(lang, "未知发件人", "Unknown sender").to_string()
        } else {
            from_raw
        };
        let sender = widgets::truncate_text(
            ui,
            &sender_raw,
            theme::font(14.0),
            (right - left - time_w - 10.0).max(60.0),
        );
        ui.painter().text(
            egui::pos2(left, rect.top() + 10.0),
            Align2::LEFT_TOP,
            sender,
            theme::font(14.0),
            p.text,
        );

        // Row 2: subject
        let subject_raw = if mail.subject.trim().is_empty() {
            tr(lang, "无主题", "(no subject)").to_string()
        } else {
            mail.subject.clone()
        };
        let subject = widgets::truncate_text(ui, &subject_raw, theme::font(13.5), right - left);
        ui.painter().text(
            egui::pos2(left, rect.top() + 32.0),
            Align2::LEFT_TOP,
            subject,
            theme::font(13.5),
            p.text_secondary,
        );

        // Row 3: preview
        let preview_raw = if mail.preview.trim().is_empty() {
            mail.body_text.replace('\n', " ")
        } else {
            mail.preview.clone()
        };
        let preview = widgets::truncate_text(ui, &preview_raw, theme::font(12.0), right - left);
        ui.painter().text(
            egui::pos2(left, rect.top() + 53.0),
            Align2::LEFT_TOP,
            preview,
            theme::font(12.0),
            p.text_muted,
        );

        // Row 4: badges
        let mut x = left;
        let y = rect.top() + 74.0;
        let (folder_bg, folder_fg) = if mail.folder == MailFolder::Junk {
            (p.warn_soft, p.warn_text)
        } else {
            (p.info_soft, p.info_text)
        };
        let folder_text = if mail.folder == MailFolder::Junk {
            tr(lang, "⚠ 垃圾邮件", "⚠ Junk")
        } else {
            tr(lang, "收件箱", "Inbox")
        };
        x += widgets::paint_badge_at(ui.painter(), egui::pos2(x, y), folder_text, 11.0, folder_bg, folder_fg).x + 6.0;
        if let Some(code) = &mail.verification_code {
            let text = match lang {
                Lang::Zh => format!("验证码 {code}"),
                Lang::En => format!("Code {code}"),
            };
            x += widgets::paint_badge_at(
                ui.painter(),
                egui::pos2(x, y),
                &text,
                11.0,
                p.success_soft,
                p.success_text,
            )
            .x + 6.0;
        }
        if is_first {
            widgets::paint_badge_at(
                ui.painter(),
                egui::pos2(x, y),
                tr(lang, "最新", "Latest"),
                11.0,
                p.warn_soft,
                p.warn_text,
            );
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn entry_avatar_color(name: &str) -> Color32 {
    const COLORS: [Color32; 8] = [
        Color32::from_rgb(37, 99, 235),
        Color32::from_rgb(16, 185, 129),
        Color32::from_rgb(217, 119, 6),
        Color32::from_rgb(139, 92, 246),
        Color32::from_rgb(219, 39, 119),
        Color32::from_rgb(8, 145, 178),
        Color32::from_rgb(234, 88, 12),
        Color32::from_rgb(100, 116, 139),
    ];
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in name.trim().to_ascii_lowercase().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    COLORS[(hash as usize) % COLORS.len()]
}

fn paint_key_icon(ui: &mut Ui, p: &Palette, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(size, size), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(12), p.accent_soft);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "🔐",
        theme::font(size * 0.5),
        p.accent,
    );
}

/// Draw a circular arc with short line segments (angles in radians, 0 = right, clockwise).
fn paint_arc(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    start: f32,
    end: f32,
    stroke: Stroke,
) {
    const STEPS: usize = 40;
    let mut prev = egui::pos2(
        center.x + radius * start.cos(),
        center.y + radius * start.sin(),
    );
    for i in 1..=STEPS {
        let angle = start + (end - start) * (i as f32 / STEPS as f32);
        let next = egui::pos2(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        );
        painter.line_segment([prev, next], stroke);
        prev = next;
    }
}

/// Ente Auth style card: avatar with countdown ring, live code, copy, progress bar and note.
fn paint_totp_entry_card(
    ui: &mut Ui,
    p: &Palette,
    lang: Lang,
    entry: &TotpEntry,
    now: i64,
    effects: &mut Vec<Effect>,
) {
    let mut edit_clicked = false;
    let mut delete_clicked = false;
    let mut copy_code: Option<String> = None;
    let parsed = totp::parse_totp(&entry.secret);
    let current_code = parsed
        .as_ref()
        .ok()
        .map(|config| totp::code_at_time(config, now.max(0) as u64));

    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(14, 12))
        .shadow(Shadow {
            offset: [0, 3],
            blur: 10,
            spread: 0,
            color: p.shadow,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (avatar_rect, _) =
                    ui.allocate_exact_size(Vec2::new(36.0, 36.0), Sense::hover());
                let center = avatar_rect.center();
                let bg = entry_avatar_color(&entry.name);
                ui.painter().circle_filled(center, 15.0, bg);
                let initial = entry
                    .name
                    .chars()
                    .next()
                    .unwrap_or('?')
                    .to_ascii_uppercase();
                ui.painter().text(
                    center,
                    Align2::CENTER_CENTER,
                    initial.to_string(),
                    theme::font(14.0),
                    Color32::WHITE,
                );
                if let Some(code) = &current_code {
                    let remaining_fraction = (1.0 - code.elapsed_fraction).clamp(0.0, 1.0);
                    let arc_color = if code.remaining <= 5 { p.danger } else { bg };
                    ui.painter()
                        .circle_stroke(center, 20.0, Stroke::new(2.5, p.border));
                    let start = -std::f32::consts::FRAC_PI_2;
                    paint_arc(
                        ui.painter(),
                        center,
                        20.0,
                        start,
                        start + std::f32::consts::TAU * remaining_fraction,
                        Stroke::new(2.5, arc_color),
                    );
                }
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.add(
                        Label::new(
                            RichText::new(&entry.name)
                                .size(SIZE_BODY)
                                .strong()
                                .color(p.text),
                        )
                        .truncate(),
                    );
                    if !entry.account.is_empty() {
                        ui.add(
                            Label::new(
                                RichText::new(&entry.account)
                                    .size(SIZE_TINY)
                                    .color(p.text_muted),
                            )
                            .truncate(),
                        );
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if widgets::button_small(ui, p, tr(lang, "编辑", "Edit"), BtnKind::Ghost).clicked() {
                        edit_clicked = true;
                    }
                    if widgets::button_small(ui, p, tr(lang, "删除", "Delete"), BtnKind::Ghost).clicked() {
                        delete_clicked = true;
                    }
                });
            });
            ui.add_space(8.0);
            match (current_code, parsed) {
                (Some(current), Ok(config)) => {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(totp::format_code(&current.code))
                                .size(26.0)
                                .monospace()
                                .color(p.accent),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::button_small(ui, p, tr(lang, "复制", "Copy"), BtnKind::AccentSoft)
                                .clicked()
                            {
                                copy_code = Some(current.code.clone());
                            }
                            let countdown = match lang {
                                Lang::Zh => format!("剩余 {} 秒", current.remaining),
                                Lang::En => format!("{}s left", current.remaining),
                            };
                            ui.label(
                                RichText::new(countdown).size(SIZE_TINY).color(
                                    if current.remaining <= 5 {
                                        p.danger
                                    } else {
                                        p.text_muted
                                    },
                                ),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
                    let radius = CornerRadius::same(2);
                    ui.painter().rect_filled(rect, radius, p.border);
                    let w = rect.width() * (1.0 - current.elapsed_fraction).clamp(0.0, 1.0);
                    if w > 0.5 {
                        let fill = Rect::from_min_size(rect.min, Vec2::new(w, rect.height()));
                        ui.painter().rect_filled(
                            fill,
                            radius,
                            if current.remaining <= 5 { p.danger } else { p.accent },
                        );
                    }
                    ui.add_space(6.0);
                    let meta = match lang {
                        Lang::Zh => format!(
                            "{} · {} 位 · {} 秒",
                            config.algorithm.label(),
                            config.digits,
                            config.period
                        ),
                        Lang::En => format!(
                            "{} · {} digits · {}s",
                            config.algorithm.label(),
                            config.digits,
                            config.period
                        ),
                    };
                    ui.label(RichText::new(meta).size(SIZE_TINY).color(p.text_muted));
                }
                (_, Err(err)) => {
                    Frame::new()
                        .fill(p.warn_soft)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                Label::new(
                                    RichText::new(totp_error_label(lang, err))
                                        .size(SIZE_TINY)
                                        .color(p.warn_text),
                                )
                                .wrap(),
                            );
                        });
                }
                (None, Ok(_)) => {}
            }
            if !entry.note.trim().is_empty() {
                ui.add_space(4.0);
                ui.add(
                    Label::new(RichText::new(&entry.note).size(SIZE_TINY).color(p.text_secondary))
                        .wrap(),
                );
            }
        });
    if edit_clicked {
        effects.push(Effect::OpenTotpEntryEditor(entry.id.clone()));
    }
    if delete_clicked {
        effects.push(Effect::DeleteTotpEntry(entry.id.clone()));
    }
    if let Some(code) = copy_code {
        effects.push(Effect::Copy {
            text: code,
            toast: tr(lang, "已复制 2FA 验证码", "2FA code copied").to_string(),
        });
    }
}

/// Compact 2FA card: label, live code, countdown and a progress bar.
/// Returns true when the "copy code" button was clicked.
fn paint_totp_card(
    ui: &mut Ui,
    p: &Palette,
    lang: Lang,
    current: &totp::TotpCode,
    config: &TotpConfig,
) -> bool {
    let mut copied = false;
    Frame::new()
        .fill(p.inset)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new(tr(lang, "🔐 2FA 验证码", "🔐 2FA code"))
                        .size(SIZE_SMALL)
                        .color(p.text_secondary),
                );
                let meta = match lang {
                    Lang::Zh => format!("{} · {} 位 · {} 秒", config.algorithm.label(), config.digits, config.period),
                    Lang::En => format!("{} · {} digits · {}s", config.algorithm.label(), config.digits, config.period),
                };
                ui.label(RichText::new(meta).size(SIZE_TINY).color(p.text_muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::button_small(ui, p, tr(lang, "复制验证码", "Copy code"), BtnKind::AccentSoft).clicked() {
                        copied = true;
                    }
                    let urgent = current.remaining <= 5;
                    let color = if urgent { p.danger } else { p.text_secondary };
                    let countdown = match lang {
                        Lang::Zh => format!("剩余 {} 秒", current.remaining),
                        Lang::En => format!("{}s left", current.remaining),
                    };
                    ui.label(RichText::new(countdown).size(SIZE_SMALL).color(color));
                });
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(totp::format_code(&current.code))
                        .size(28.0)
                        .monospace()
                        .color(p.accent),
                );
            });
            ui.add_space(2.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0), Sense::hover());
            let radius = CornerRadius::same(3);
            ui.painter().rect_filled(rect, radius, p.border);
            let remaining_fraction = (1.0 - current.elapsed_fraction).clamp(0.0, 1.0);
            let w = rect.width() * remaining_fraction;
            if w > 0.5 {
                let fill = Rect::from_min_size(rect.min, Vec2::new(w, rect.height()));
                let color = if current.remaining <= 5 { p.danger } else { p.accent };
                ui.painter().rect_filled(fill, radius, color);
            }
        });
    copied
}

fn meta_row(ui: &mut Ui, p: &Palette, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.allocate_ui_with_layout(
            Vec2::new(52.0, 20.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(RichText::new(label).size(SIZE_SMALL).color(p.text_muted));
            },
        );
        ui.add(Label::new(RichText::new(value).size(13.0).color(p.text)).wrap());
    });
}

fn info_chip(ui: &mut Ui, p: &Palette, label: &str, value: &str) {
    Frame::new()
        .fill(p.inset)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(9, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(label).size(SIZE_TINY).color(p.text_muted));
                ui.label(RichText::new(value).size(SIZE_TINY).color(p.text_secondary));
            });
        });
}

struct FieldOutcome {
    copy: bool,
}

#[allow(clippy::too_many_arguments)]
fn editor_field(
    ui: &mut Ui,
    p: &Palette,
    lang: Lang,
    label: &str,
    value: &mut String,
    visible: Option<&mut bool>,
    mono: bool,
    multiline: bool,
) -> FieldOutcome {
    let mut copy_clicked = false;
    let label_w = 96.0;
    let spacing = 8.0;
    let maskable = visible.is_some();
    let (masked, toggle_label) = match &visible {
        Some(v) => (
            !**v,
            if **v {
                tr(lang, "隐藏", "Hide")
            } else {
                tr(lang, "显示", "Show")
            },
        ),
        None => (false, ""),
    };
    let copy_text = tr(lang, "复制", "Copy");
    let painter = ui.painter();
    let copy_w = painter
        .layout_no_wrap(copy_text.to_owned(), theme::font(SIZE_SMALL), p.text)
        .size()
        .x
        + 20.0;
    let toggle_w = if maskable {
        painter
            .layout_no_wrap(toggle_label.to_owned(), theme::font(SIZE_SMALL), p.text)
            .size()
            .x
            + 20.0
    } else {
        0.0
    };
    let total_w = ui.available_width();
    let gaps = if maskable { 3.0 } else { 2.0 };
    let input_w = (total_w - label_w - 18.0 - copy_w - toggle_w - gaps * spacing).max(120.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = spacing;
        ui.allocate_ui_with_layout(
            Vec2::new(label_w, 30.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(RichText::new(label).size(SIZE_SMALL).color(p.text_secondary));
            },
        );
        let frame = Frame::new()
            .fill(p.inset)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(8, 6));
        let edit = if multiline {
            TextEdit::multiline(value).desired_rows(2)
        } else {
            TextEdit::singleline(value)
        }
        .desired_width(input_w)
        .text_color(p.text)
        .frame(frame)
        .password(masked);
        let edit = if mono {
            edit.font(theme::font_mono(12.0))
        } else {
            edit.font(theme::font(13.5))
        };
        ui.add(edit);
        if widgets::button_small(ui, p, copy_text, BtnKind::Secondary).clicked() {
            copy_clicked = true;
        }
        if let Some(v) = visible {
            if widgets::button_small(ui, p, toggle_label, BtnKind::Ghost).clicked() {
                *v = !*v;
            }
        }
    });
    FieldOutcome { copy: copy_clicked }
}

fn format_mail_time(lang: Lang, dt: DateTime<Utc>) -> String {
    let local = dt.with_timezone(&Local);
    let now = Local::now();
    if local.date_naive() == now.date_naive() {
        return format!("{} {}", tr(lang, "今天", "Today"), local.format("%H:%M"));
    }
    if local.year() == now.year() {
        if lang == Lang::Zh {
            format!("{}月{}日 {}", local.month(), local.day(), local.format("%H:%M"))
        } else {
            local.format("%b %-d %H:%M").to_string()
        }
    } else if lang == Lang::Zh {
        format!("{}年{}月{}日", local.year(), local.month(), local.day())
    } else {
        local.format("%b %-d, %Y").to_string()
    }
}

/// Keeps `chrono::TimeZone` in scope for helper conversions.
#[allow(dead_code)]
fn _timestamp_to_local(ts: i64) -> Option<DateTime<Local>> {
    Local.timestamp_opt(ts, 0).single()
}
