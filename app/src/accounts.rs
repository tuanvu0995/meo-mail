//! "Add account": finds the servers of an address (autoconfig), checks the password, then adds the account.
//! When no settings are found, or the user opens them, the dialog shows the server fields.

use crate::core_bridge::Bridge;
use crate::ui::{AccountRow, AccountsWin, AddAccountWin, RemoveAccountWin};
use flectar_mail_core::accounts::autoconfig;
use flectar_mail_core::models::{
    Account, AccountConfig, AccountSettings, AddPasswordAccountArgs, CheckInterval, ConnectionSecurity,
    MailConnectionSettings, MailProtocol, RemovalLosses, Settings, Signature, SignatureDefaults,
};
use flectar_mail_core::signatures;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::net::IpAddr;

/// What the server fields of the dialog say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Servers {
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub user: String,
}

/// The security a port is known for. Plain connections are taken only for a server on this machine or the
/// local network (test servers); anywhere else an unknown port uses STARTTLS.
pub fn security(host: &str, port: u16) -> ConnectionSecurity {
    match port {
        993 | 995 | 465 => ConnectionSecurity::Tls,
        143 | 110 | 587 | 25 => ConnectionSecurity::Starttls,
        _ if is_local(host) => ConnectionSecurity::None,
        _ => ConnectionSecurity::Starttls,
    }
}

fn is_local(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".local") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback(),
        Err(_) => false,
    }
}

/// A first guess for an address whose domain publishes no settings.
pub fn guess(email: &str) -> Servers {
    let domain = email.rsplit_once('@').map(|(_, d)| d).unwrap_or_default();
    Servers {
        imap_host: format!("imap.{domain}"),
        imap_port: 993,
        smtp_host: format!("smtp.{domain}"),
        smtp_port: 465,
        user: email.to_string(),
    }
}

pub fn args(email: &str, password: &str, s: &Servers) -> AddPasswordAccountArgs {
    AddPasswordAccountArgs {
        email: email.trim().to_string(),
        display_name: None,
        username: if s.user.trim().is_empty() { email.trim().to_string() } else { s.user.trim().to_string() },
        password: password.to_string(),
        mail_protocol: MailProtocol::Imap,
        jmap_url: String::new(),
        ews_url: String::new(),
        incoming_host: s.imap_host.trim().to_string(),
        incoming_port: s.imap_port,
        smtp_host: s.smtp_host.trim().to_string(),
        smtp_port: s.smtp_port,
        smtp_password: None,
        connection: MailConnectionSettings::new(
            security(&s.imap_host, s.imap_port),
            security(&s.smtp_host, s.smtp_port),
        ),
    }
}

/// Short words for the dialog from the core's error text.
pub fn short_error(error: &str) -> String {
    let e = error.to_ascii_lowercase();
    // The sandbox refused the network (EACCES): the user answered Deny, or Settings says Deny.
    if e.contains("permission denied") || e.contains("os error 13") {
        crate::mail::NETWORK_NOT_ALLOWED.into()
    } else if e.contains("auth") || e.contains("password") || e.contains("credential") || e.contains("login") {
        "Wrong password".into()
    } else if e.contains("certificate") {
        "Untrusted certificate".into()
    } else if e.contains("timed out") || e.contains("timeout") {
        "No answer from the server".into()
    } else {
        "Cannot reach the server".into()
    }
}

fn read(win: &AddAccountWin) -> Servers {
    Servers {
        imap_host: win.get_imap_host().to_string(),
        imap_port: win.get_imap_port().trim().parse().unwrap_or(0),
        smtp_host: win.get_smtp_host().to_string(),
        smtp_port: win.get_smtp_port().trim().parse().unwrap_or(0),
        user: win.get_user().to_string(),
    }
}

fn show(win: &AddAccountWin, s: &Servers) {
    win.set_imap_host(s.imap_host.as_str().into());
    win.set_imap_port(s.imap_port.to_string().into());
    win.set_smtp_host(s.smtp_host.as_str().into());
    win.set_smtp_port(s.smtp_port.to_string().into());
    win.set_user(s.user.as_str().into());
    win.set_servers(true);
}

/// Opens the dialog. `added` runs on the UI thread after an account was added.
pub fn open(bridge: &Bridge, added: impl Fn() + 'static) -> anyhow::Result<AddAccountWin> {
    let win = AddAccountWin::new()?;
    crate::theme::follow(&win);
    let weak = win.as_weak();
    win.on_cancel(move || {
        if let Some(w) = weak.upgrade() {
            let _ = w.hide();
        }
    });
    let weak = win.as_weak();
    let bridge = bridge.clone();
    let added = std::rc::Rc::new(added);
    win.on_add(move || {
        let Some(w) = weak.upgrade() else { return };
        let email = w.get_email().trim().to_string();
        let password = w.get_password().to_string();
        if !email.contains('@') {
            w.set_error("Not an email address".into());
            return;
        }
        w.set_error("".into());
        w.set_busy(true);
        let manual = w.get_servers().then(|| read(&w));
        let weak = w.as_weak();
        let added = added.clone();
        bridge.run(
            move |core| async move {
                let servers = match manual {
                    Some(s) => Some(s),
                    None => autoconfig::discover(&email).await.and_then(|d| {
                        let (imap, smtp) = (d.imap?, d.smtp?);
                        Some(Servers {
                            imap_host: imap.host,
                            imap_port: imap.port,
                            smtp_host: smtp.host,
                            smtp_port: smtp.port,
                            user: imap.username.unwrap_or_else(|| email.clone()),
                        })
                    }),
                };
                let Some(servers) = servers else {
                    return Err((guess(&email), String::new()));
                };
                let a = args(&email, &password, &servers);
                let test = core.test_connection(&a).await;
                if !test.ok {
                    return Err((servers, short_error(&test.error.unwrap_or_default())));
                }
                core.add_account_password(a).await.map_err(|e| (servers, short_error(&e.to_string())))?;
                Ok(())
            },
            move |r: Result<(), (Servers, String)>| {
                let Some(w) = weak.upgrade() else { return };
                w.set_busy(false);
                match r {
                    Ok(()) => {
                        let _ = w.hide();
                        added();
                    }
                    Err((servers, error)) => {
                        // No settings found: show the guess and let the user check it.
                        if error.is_empty() || w.get_servers() {
                            show(&w, &servers);
                        }
                        w.set_error(error.into());
                    }
                }
            },
        );
    });
    #[cfg(feature = "meoos")]
    crate::platform::meoos::fit_to_layout(win.window());
    win.show()?;
    Ok(win)
}

/// What one account of the Accounts window stands on.
struct Shown {
    account: Account,
    config: Option<AccountConfig>,
    /// The id of the account's plain-text signature (the one for new mail and replies).
    signature: Option<String>,
}

/// The Accounts window: the accounts on the left, the settings of the chosen one on the right, Server settings
/// (read only) and Remove account. `changed` runs on the UI thread after an account was added or removed.
pub struct Accounts {
    win: AccountsWin,
    bridge: Bridge,
    shown: RefCell<Vec<Shown>>,
    changed: Rc<dyn Fn()>,
    /// Name and signature are saved a moment after the last key: the timer and the text.
    typing: RefCell<HashMap<(i64, &'static str), (slint::Timer, String)>>,
    /// Saves of name or signature not yet answered.
    saving: std::cell::Cell<usize>,
    /// Closing (the close button or Quit): the window goes when the typed text is saved.
    closing: std::cell::Cell<bool>,
    remove: RefCell<Option<RemoveAccountWin>>,
    servers: RefCell<Option<AddAccountWin>>,
}

thread_local! {
    static OPEN: RefCell<Option<Rc<Accounts>>> = const { RefCell::new(None) };
}

/// File > Accounts: shows the window, or brings back the one open.
pub fn open_window(bridge: &Bridge, changed: impl Fn() + 'static) -> anyhow::Result<()> {
    if let Some(open) = OPEN.with(|o| o.borrow().clone()) {
        open.closing.set(false);
        open.load();
        open.win.show()?;
        #[cfg(feature = "meoos")]
        crate::platform::meoos::raise(open.win.window());
        return Ok(());
    }
    let win = AccountsWin::new()?;
    crate::theme::follow(&win);
    let me = Rc::new(Accounts {
        win,
        bridge: bridge.clone(),
        shown: RefCell::new(Vec::new()),
        changed: Rc::new(changed),
        typing: RefCell::new(HashMap::new()),
        saving: std::cell::Cell::new(0),
        closing: std::cell::Cell::new(false),
        remove: RefCell::new(None),
        servers: RefCell::new(None),
    });
    let weak = Rc::downgrade(&me);
    me.win.on_add_account(move || {
        let Some(m) = weak.upgrade() else { return };
        let again = Rc::downgrade(&m);
        let _ = open(&m.bridge, move || {
            if let Some(m) = again.upgrade() {
                m.load();
                (m.changed)();
            }
        });
    });
    let weak = Rc::downgrade(&me);
    me.win.on_changed(move |key, setting, value| {
        if let (Some(m), Ok(id)) = (weak.upgrade(), key.parse()) {
            m.change(id, setting.as_str(), value.to_string());
        }
    });
    let weak = Rc::downgrade(&me);
    me.win.on_server_settings(move |key| {
        if let (Some(m), Ok(id)) = (weak.upgrade(), key.parse()) {
            m.server_settings(id);
        }
    });
    let weak = Rc::downgrade(&me);
    me.win.on_remove_account(move |key| {
        if let (Some(m), Ok(id)) = (weak.upgrade(), key.parse()) {
            m.ask_remove(id);
        }
    });
    // Text typed in the last moment is saved first: the window (and with Quit, Mail) stays until it is.
    let weak = Rc::downgrade(&me);
    me.win.window().on_close_requested(move || {
        if let Some(m) = weak.upgrade() {
            if m.save_typed() || m.saving.get() > 0 {
                m.closing.set(true);
                return slint::CloseRequestResponse::KeepWindowShown;
            }
        }
        OPEN.with(|o| o.borrow_mut().take());
        slint::CloseRequestResponse::HideWindow
    });
    me.load();
    me.win.show()?;
    OPEN.with(|o| *o.borrow_mut() = Some(me));
    Ok(())
}

/// The Accounts window, if open, reads the accounts again (one was added or removed elsewhere).
pub fn reload_window() {
    if let Some(open) = OPEN.with(|o| o.borrow().clone()) {
        open.load();
    }
}

/// Push, every 5 minutes, by hand: the segment of "Check for mail".
fn check_index(settings: &AccountSettings) -> i32 {
    match (settings.push, settings.check_interval) {
        (true, _) => 0,
        (false, CheckInterval::Manual) => 2,
        _ => 1,
    }
}

fn kind(protocol: &MailProtocol) -> &'static str {
    match protocol {
        MailProtocol::Imap => "IMAP",
        MailProtocol::Pop3 => "POP3",
        MailProtocol::Jmap => "JMAP",
        _ => "",
    }
}

impl Accounts {
    fn load(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.bridge.run(
            |core| async move {
                let accounts = core.list_accounts().await?;
                let configs = core.list_account_configs().await?;
                let settings = core.get_settings().await?;
                Ok::<_, anyhow::Error>((accounts, configs, settings))
            },
            move |r: anyhow::Result<(Vec<Account>, Vec<AccountConfig>, Settings)>| {
                let (Some(m), Ok((accounts, configs, settings))) = (weak.upgrade(), r) else { return };
                let mut shown = Vec::new();
                let mut rows = Vec::new();
                for a in accounts {
                    let config = configs.iter().find(|c| c.id == a.id).cloned();
                    let defaults = settings.signature_defaults.get(&a.id.to_string());
                    let signature = defaults
                        .and_then(|d| d.new_id.clone())
                        .and_then(|id| settings.signature_list.iter().find(|s| s.id == id && s.account_id == a.id));
                    rows.push(AccountRow {
                        address: a.email.as_str().into(),
                        kind: kind(&a.mail_protocol).into(),
                        name: a.name.clone().or(a.display_name.clone()).unwrap_or_default().into(),
                        signature: signature.map(signatures::plain_text).unwrap_or_default().trim().into(),
                        check: config.as_ref().map(|c| check_index(&c.settings)).unwrap_or(1),
                        remote_images: 0,
                        notifications: 0,
                        key: a.id.to_string().into(),
                    });
                    shown.push(Shown { account: a, config, signature: signature.map(|s| s.id.clone()) });
                }
                let current = (m.win.get_current().max(0) as usize).min(rows.len().saturating_sub(1));
                *m.shown.borrow_mut() = shown;
                m.win.set_accounts(ModelRc::new(VecModel::from(rows)));
                m.win.set_current(current as i32);
            },
        );
    }

    fn change(self: &Rc<Self>, id: i64, setting: &str, value: String) {
        match setting {
            "check" => {
                let (push, interval) = match value.as_str() {
                    "0" => (true, None),
                    "2" => (false, Some(CheckInterval::Manual)),
                    _ => (false, Some(CheckInterval::Minutes(5))),
                };
                self.bridge.run(
                    move |core| async move {
                        if let Some(interval) = interval {
                            core.set_account_check_interval(id, interval).await?;
                        }
                        core.set_account_push(id, push).await?;
                        Ok::<_, anyhow::Error>(())
                    },
                    |r| {
                        if let Err(e) = r {
                            eprintln!("meo-mail: check for mail: {e:#}");
                        }
                    },
                );
            }
            "name" | "signature" => {
                let what: &'static str = if setting == "name" { "name" } else { "signature" };
                let weak = Rc::downgrade(self);
                let timer = slint::Timer::default();
                let typed = value.clone();
                timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(700), move || {
                    if let Some(m) = weak.upgrade() {
                        m.typing.borrow_mut().remove(&(id, what));
                        m.save_text(id, what, typed.clone());
                    }
                });
                self.typing.borrow_mut().insert((id, what), (timer, value));
            }
            _ => {}
        }
    }

    /// Saves the name or signature typed in the last moment now (the window closes, or Mail quits). True when
    /// there was some.
    fn save_typed(self: &Rc<Self>) -> bool {
        let pending: Vec<_> = self.typing.borrow_mut().drain().collect();
        let any = !pending.is_empty();
        for ((id, what), (timer, value)) in pending {
            timer.stop();
            self.save_text(id, what, value);
        }
        any
    }

    /// A save of name or signature was answered: a closing window goes once all are.
    fn text_saved(self: &Rc<Self>) {
        self.saving.set(self.saving.get().saturating_sub(1));
        if self.saving.get() == 0 && self.closing.get() {
            let _ = self.win.hide();
            OPEN.with(|o| o.borrow_mut().take());
        }
    }

    fn save_text(self: &Rc<Self>, id: i64, what: &'static str, value: String) {
        let value = value.trim().to_string();
        self.saving.set(self.saving.get() + 1);
        if what == "name" {
            let weak = Rc::downgrade(self);
            self.bridge.run(move |core| async move { Ok::<_, anyhow::Error>(core.set_account_name(id, &value).await?) }, move |r| {
                if let Err(e) = r {
                    eprintln!("meo-mail: account name: {e:#}");
                }
                if let Some(m) = weak.upgrade() {
                    m.text_saved();
                }
            });
            return;
        }
        // One plain-text signature per account, for new mail and replies; an empty field means none.
        let existing = self.shown.borrow().iter().find(|s| s.account.id == id).and_then(|s| s.signature.clone());
        let kept = value.clone();
        let weak = Rc::downgrade(self);
        self.bridge.run(
            move |core| async move {
                if value.is_empty() {
                    core.set_signature_defaults(id, SignatureDefaults::default()).await?;
                    if let Some(old) = existing {
                        core.delete_signature(id, old).await?;
                    }
                    return Ok::<_, anyhow::Error>(None);
                }
                let saved = core
                    .save_signature(Signature {
                        id: existing.unwrap_or_default(),
                        account_id: id,
                        name: "Signature".into(),
                        html: signatures::text_html(&value),
                    })
                    .await?;
                let defaults = SignatureDefaults { new_id: Some(saved.id.clone()), reply_id: Some(saved.id.clone()) };
                core.set_signature_defaults(id, defaults).await?;
                Ok(Some(saved.id))
            },
            move |r: anyhow::Result<Option<String>>| match r {
                Ok(sig) => {
                    crate::compose::set_signature(id, if sig.is_some() { kept } else { String::new() });
                    if let Some(m) = weak.upgrade() {
                        if let Some(s) = m.shown.borrow_mut().iter_mut().find(|s| s.account.id == id) {
                            s.signature = sig;
                        }
                        m.text_saved();
                    }
                }
                Err(e) => {
                    eprintln!("meo-mail: signature: {e:#}");
                    if let Some(m) = weak.upgrade() {
                        m.text_saved();
                    }
                }
            },
        );
    }

    /// The account's servers as Add account shows them, every field read only.
    fn server_settings(self: &Rc<Self>, id: i64) {
        let shown = self.shown.borrow();
        let Some(s) = shown.iter().find(|s| s.account.id == id) else { return };
        let Some(c) = &s.config else { return };
        let Ok(win) = AddAccountWin::new() else { return };
        crate::theme::follow(&win);
        win.set_title_text("Server settings".into());
        win.set_view_only(true);
        win.set_email(c.email.as_str().into());
        show(&win, &Servers {
            imap_host: c.incoming_host.clone(),
            imap_port: c.incoming_port,
            smtp_host: c.smtp_host.clone(),
            smtp_port: c.smtp_port,
            user: c.username.clone(),
        });
        let weak = win.as_weak();
        win.on_cancel(move || {
            if let Some(w) = weak.upgrade() {
                let _ = w.hide();
            }
        });
        #[cfg(feature = "meoos")]
        crate::platform::meoos::fit_to_layout(win.window());
        let _ = win.show();
        *self.servers.borrow_mut() = Some(win);
    }

    /// Remove account: says first what goes, and what exists only on this computer.
    fn ask_remove(self: &Rc<Self>, id: i64) {
        let Some(email) = self.shown.borrow().iter().find(|s| s.account.id == id).map(|s| s.account.email.clone())
        else {
            return;
        };
        let weak = Rc::downgrade(self);
        self.bridge.run(
            move |core| async move { Ok::<_, anyhow::Error>(core.removal_losses(id).await?) },
            move |r: anyhow::Result<RemovalLosses>| {
                let Some(m) = weak.upgrade() else { return };
                // Not knowing what would be lost counts as something being lost.
                let detail = match r {
                    Ok(l) => removal_detail(l.unsent, l.local_drafts),
                    Err(_) => "Unsent emails and drafts on this computer may be lost.".to_string(),
                };
                m.show_remove(id, &email, &detail);
            },
        );
    }

    fn show_remove(self: &Rc<Self>, id: i64, email: &str, detail: &str) {
        let Ok(win) = RemoveAccountWin::new() else { return };
        crate::theme::follow(&win);
        win.set_question(format!("Remove {email}?").into());
        win.set_detail(detail.into());
        let weak = win.as_weak();
        win.on_cancel(move || {
            if let Some(w) = weak.upgrade() {
                let _ = w.hide();
            }
        });
        let me = Rc::downgrade(self);
        let weak = win.as_weak();
        win.on_remove(move || {
            let (Some(m), Some(w)) = (me.upgrade(), weak.upgrade()) else { return };
            w.set_busy(true);
            let again = Rc::downgrade(&m);
            let weak = w.as_weak();
            m.bridge.run(
                move |core| async move { Ok::<_, anyhow::Error>(core.remove_account(id).await?) },
                move |r| {
                    if let Some(w) = weak.upgrade() {
                        w.set_busy(false);
                        match r {
                            Ok(()) => {
                                let _ = w.hide();
                            }
                            Err(e) => w.set_detail(format!("The account could not be removed: {e}").into()),
                        }
                    }
                    if let Some(m) = again.upgrade() {
                        m.load();
                        (m.changed)();
                    }
                },
            );
        });
        #[cfg(feature = "meoos")]
        crate::platform::meoos::fit_to_layout(win.window());
        let _ = win.show();
        *self.remove.borrow_mut() = Some(win);
    }
}

/// Each account's plain-text signature for new mail, from the core's settings.
pub fn signature_texts(settings: &Settings) -> HashMap<i64, String> {
    let mut out = HashMap::new();
    for (account, d) in &settings.signature_defaults {
        let (Ok(id), Some(sig)) = (account.parse::<i64>(), d.new_id.as_ref()) else { continue };
        if let Some(s) = settings.signature_list.iter().find(|s| &s.id == sig && s.account_id == id) {
            out.insert(id, signatures::plain_text(s).trim().to_string());
        }
    }
    out
}

/// The consequence line of the Remove dialog (ANSWERS-2 item 6).
pub fn removal_detail(unsent: i64, drafts: i64) -> String {
    let plural = |n: i64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    match (unsent, drafts) {
        (0, 0) => "Its mail and password are deleted from this computer. Mail on the server stays.".into(),
        (u, 0) => format!("{} on this computer will be lost.", plural(u, "unsent email", "unsent emails")),
        (0, d) => format!("{} on this computer will be lost.", plural(d, "draft", "drafts")),
        (u, d) => format!(
            "{} and {} on this computer will be lost.",
            plural(u, "unsent email", "unsent emails"),
            plural(d, "draft", "drafts")
        ),
    }
}

/// "Wrong password" for an account whose server refused its password: the address fixed, a new password tested
/// first, then stored, and the account's paused work woken. `saved` runs after it was stored.
pub fn ask_password(bridge: &Bridge, account_id: i64, saved: impl Fn() + 'static) -> anyhow::Result<AddAccountWin> {
    let win = AddAccountWin::new()?;
    crate::theme::follow(&win);
    win.set_title_text("Password".into());
    win.set_email_fixed(true);
    win.set_action("Save".into());
    win.set_error("Wrong password".into());
    let weak = win.as_weak();
    win.on_cancel(move || {
        if let Some(w) = weak.upgrade() {
            let _ = w.hide();
        }
    });
    let weak = win.as_weak();
    let b = bridge.clone();
    let saved = Rc::new(saved);
    win.on_add(move || {
        let Some(w) = weak.upgrade() else { return };
        let password = w.get_password().to_string();
        if password.is_empty() {
            return;
        }
        w.set_busy(true);
        let weak = w.as_weak();
        let saved = saved.clone();
        b.run(
            move |core| async move {
                let configs = core.list_account_configs().await.map_err(|e| short_error(&e.to_string()))?;
                let c = configs.into_iter().find(|c| c.id == account_id).ok_or_else(|| "The account is gone".to_string())?;
                let test = AddPasswordAccountArgs {
                    email: c.email.clone(),
                    display_name: None,
                    username: c.username.clone(),
                    password: password.clone(),
                    mail_protocol: c.mail_protocol,
                    jmap_url: c.jmap_url.clone(),
                    ews_url: c.ews_url.clone(),
                    incoming_host: c.incoming_host.clone(),
                    incoming_port: c.incoming_port,
                    smtp_host: c.smtp_host.clone(),
                    smtp_port: c.smtp_port,
                    smtp_password: None,
                    connection: c.settings.connection.clone(),
                };
                let result = core.test_connection(&test).await;
                if !result.ok {
                    return Err(short_error(&result.error.unwrap_or_default()));
                }
                core.set_account_password(account_id, password).await.map_err(|e| short_error(&e.to_string()))
            },
            move |r: Result<(), String>| {
                let Some(w) = weak.upgrade() else { return };
                w.set_busy(false);
                match r {
                    Ok(()) => {
                        let _ = w.hide();
                        saved();
                    }
                    Err(e) => w.set_error(e.into()),
                }
            },
        );
    });
    bridge.run(
        move |core| async move { Ok::<_, anyhow::Error>(core.list_accounts().await?) },
        {
            let weak = win.as_weak();
            move |r: anyhow::Result<Vec<Account>>| {
                if let (Some(w), Ok(list)) = (weak.upgrade(), r) {
                    if let Some(a) = list.iter().find(|a| a.id == account_id) {
                        w.set_email(a.email.as_str().into());
                    }
                }
            }
        },
    );
    #[cfg(feature = "meoos")]
    crate::platform::meoos::fit_to_layout(win.window());
    win.show()?;
    Ok(win)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_says_what_is_lost() {
        assert_eq!(removal_detail(0, 0), "Its mail and password are deleted from this computer. Mail on the server stays.");
        assert_eq!(removal_detail(2, 1), "2 unsent emails and 1 draft on this computer will be lost.");
        assert_eq!(removal_detail(1, 0), "1 unsent email on this computer will be lost.");
        assert_eq!(removal_detail(0, 3), "3 drafts on this computer will be lost.");
    }

    #[test]
    fn ports_choose_security() {
        assert_eq!(security("imap.example.com", 993), ConnectionSecurity::Tls);
        assert_eq!(security("smtp.example.com", 587), ConnectionSecurity::Starttls);
        assert_eq!(security("mail.example.com", 3143), ConnectionSecurity::Starttls);
        assert_eq!(security("127.0.0.1", 3143), ConnectionSecurity::None);
        assert_eq!(security("10.0.0.2", 3025), ConnectionSecurity::None);
    }

    #[test]
    fn guess_uses_the_domain() {
        let g = guess("meo@example.com");
        assert_eq!(g.imap_host, "imap.example.com");
        assert_eq!(g.smtp_port, 465);
        assert_eq!(g.user, "meo@example.com");
    }

    #[test]
    fn errors_are_short() {
        assert_eq!(short_error("IMAP: AUTHENTICATIONFAILED Invalid credentials"), "Wrong password");
        assert_eq!(short_error("connection refused"), "Cannot reach the server");
        let denied = "imap error: connect 10.0.2.2:3143: Permission denied (os error 13)";
        assert_eq!(short_error(denied), crate::mail::NETWORK_NOT_ALLOWED);
    }
}
