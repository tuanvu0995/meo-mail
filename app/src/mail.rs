//! The main window's behaviour: what the core holds turned into rows, and the user's actions into core calls.

use crate::core_bridge::Bridge;
use crate::{accounts, compose};
use crate::ui::*;
use flectar_mail_core::events::CoreEvent;
use flectar_mail_core::models::*;
use flectar_mail_core::MessagePageRequest;
use slint::{Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

const PAGE: i64 = 50;

/// What a row of the folder list opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    AllInboxes,
    Starred,
    Folder { account: i64, folder: i64 },
}

#[derive(Default)]
struct State {
    places: Vec<Place>,
    place: Option<Place>,
    /// One row per mail, as the design draws the list.
    mails: Vec<MessageSummary>,
    next: Option<MessageCursor>,
    /// Unread mail in the inboxes, for the status bar when nothing else is said.
    unread: i64,
    loading: bool,
    /// The message shown, for Reply and Forward.
    shown: Option<MessageDetail>,
    /// The calendar file (iCalendar text) the message shown carries, for Add to Calendar.
    calendar: Option<Vec<u8>>,
    accounts: Vec<Account>,
    /// Letters that did not go out were looked for once at start.
    sends_checked: bool,
    /// Sends the core still tries again. The line stays until the send goes out, is refused for good or is gone
    /// (SAFETY-REVIEW-2, 1).
    waiting: Waiting,
    /// The attachments of the message shown that were fetched: their files in the core's cache, by id.
    files: std::collections::HashMap<i64, String>,
    /// Accounts whose "Wrong password" dialog is open, and the dialogs.
    asking_password: std::collections::HashSet<i64>,
    /// Accounts whose "Wrong password" dialog was cancelled: not asked again until Mail starts again or a send the
    /// user just made is refused.
    password_declined: std::collections::HashSet<i64>,
    /// Accounts whose password the server refused, until it takes one again.
    wrong_passwords: std::collections::BTreeSet<i64>,
    /// Accounts whose outgoing server refused the password for a waiting send. Kept apart: the incoming server
    /// may still take it, and its news would clear the line.
    smtp_refused: std::collections::BTreeSet<i64>,
    /// An account was shown before its first sync listed its folders: the next sync news reads them again.
    folders_missing: bool,
    password_windows: Vec<(i64, AddAccountWin)>,
    /// Raised by each progress or flash line, so an older 5 s timer does not clear a newer one.
    flash_turn: u64,
    /// A progress or flash line is in the status bar: the unread count waits.
    status_held: bool,
    /// The width the attachment chips have, in pixels.
    files_width: i32,
    /// What the button beside the attachment note does.
    attach_next: AttachNext,
    /// Raised with each message shown, so a late fetch or save of an earlier one says nothing.
    shown_turn: u64,
}

/// The button beside the attachment note.
#[derive(Default, Clone)]
enum AttachNext {
    #[default]
    Nothing,
    /// "Save": a file Mail does not open (a program, or no app opens its type).
    Save(Vec<i64>),
    /// "Try again": Downloads was not allowed, or a save failed.
    Retry(Vec<i64>),
}

/// The sends the core still tries again: for each (its action id) the line for the status bar.
///
/// What the app hears from the core comes late: an answer to a check asked before a send was queued, cancelled or
/// ended. Each check gets a number when it is asked, each line keeps the number of the newest check that found its
/// send, and a send that ended or went away keeps the number of the last check asked before: an older answer then
/// neither drops a line a newer check found nor brings back a send that is over.
#[derive(Default)]
struct Waiting {
    lines: std::collections::BTreeMap<i64, (String, u64)>,
    over: std::collections::BTreeMap<i64, u64>,
    asked: u64,
}

impl Waiting {
    /// A check of the core's sends is asked now: its number.
    fn ask(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// The check `seen` found the send `id` waiting, with the line `note`.
    fn set(&mut self, id: i64, note: String, seen: u64) {
        if self.over.get(&id).is_some_and(|&at| seen <= at) {
            return;
        }
        let line = self.lines.entry(id).or_insert((String::new(), seen));
        line.0 = note;
        line.1 = line.1.max(seen);
    }

    /// The send `id` went out, was refused for good or is gone. True when a line went.
    fn end(&mut self, id: i64) -> bool {
        self.over.insert(id, self.asked);
        self.lines.remove(&id).is_some()
    }

    /// The check `asked` listed `listed` as all sends not yet out: the lines of the others go, unless a newer
    /// check found them. True when a line went.
    fn keep_only(&mut self, listed: &[i64], asked: u64) -> bool {
        let gone: Vec<i64> = self
            .lines
            .iter()
            .filter(|(id, (_, seen))| !listed.contains(id) && *seen <= asked)
            .map(|(id, _)| *id)
            .collect();
        for id in &gone {
            self.lines.remove(id);
            let at = self.over.entry(*id).or_insert(asked);
            *at = (*at).max(asked);
        }
        !gone.is_empty()
    }

    /// The line for the status bar, when a send waits.
    fn line(&self) -> Option<String> {
        let (note, _) = self.lines.values().next_back()?;
        Some(match self.lines.len() {
            1 => note.clone(),
            n => format!("{n} letters not sent yet"),
        })
    }
}

pub struct Mail {
    pub window: MailWindow,
    pub bridge: Bridge,
    state: RefCell<State>,
}

fn s(t: impl AsRef<str>) -> SharedString {
    t.as_ref().into()
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

/// "09:12" today, "Yesterday", else "24 Dec" (or "24 Dec 2025" in another year).
pub fn when(ms: i64, now: chrono::DateTime<chrono::Local>) -> String {
    use chrono::{Datelike, TimeZone};
    let Some(t) = chrono::Local.timestamp_millis_opt(ms).single() else { return String::new() };
    let today = now.date_naive();
    let day = t.date_naive();
    if day == today {
        t.format("%H:%M").to_string()
    } else if today.pred_opt() == Some(day) {
        "Yesterday".into()
    } else if day.year() == today.year() {
        t.format("%-d %b").to_string()
    } else {
        t.format("%-d %b %Y").to_string()
    }
}

pub fn size(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b < 1024.0 {
        format!("{bytes}B")
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1}K", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1}M", b / (1024.0 * 1024.0))
    } else {
        format!("{:.1}G", b / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn initials(name: &str) -> String {
    let mut out: String = name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect();
    if out.is_empty() {
        out = name.chars().take(1).collect();
    }
    out.to_uppercase()
}

/// A colour for a person that stays the same: the tile index of their address.
pub fn tile_of(address: &str) -> i32 {
    (address.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 6) as i32
}

fn display(a: &Address) -> String {
    a.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| a.email.clone())
}

/// The body as paragraphs of plain text. HTML bodies are shown as their text until the HTML view is in.
pub fn paragraphs(detail: &MessageDetail) -> Vec<SharedString> {
    let text = match (&detail.text_body, &detail.html_body) {
        (Some(t), _) if !t.trim().is_empty() => t.clone(),
        (_, Some(h)) => flectar_mail_core::calendar::editor::html_plain_text(h),
        _ => detail.snippet.clone(),
    };
    let text = text.replace("\r\n", "\n");
    text.split("\n\n")
        .map(|p| p.trim_matches('\n'))
        .filter(|p| !p.trim().is_empty())
        .map(s)
        .collect()
}

fn role_icon(role: &str) -> (&'static str, i32) {
    match role {
        "inbox" => ("inbox", 5),
        "sent" => ("sent", 1),
        "drafts" => ("draft", 2),
        "archive" | "all" => ("archive", 4),
        "junk" | "spam" => ("junk", 0),
        "trash" => ("bin", 5),
        _ => ("inbox", 1),
    }
}

/// The design's name of a standard folder; other folders keep the server's name.
fn role_name(role: Option<&str>) -> Option<&'static str> {
    Some(match role? {
        "inbox" => "Inbox",
        "sent" => "Sent",
        "drafts" => "Drafts",
        "archive" | "all" => "Archive",
        "junk" | "spam" => "Junk",
        "trash" => "Trash",
        _ => return None,
    })
}

fn count(n: i64) -> SharedString {
    if n > 0 { s(n.to_string()) } else { s("") }
}

fn role_rank(role: Option<&str>) -> usize {
    match role {
        Some("inbox") => 0,
        Some("sent") => 1,
        Some("drafts") => 2,
        Some("archive") | Some("all") => 3,
        Some("junk") | Some("spam") => 4,
        Some("trash") => 5,
        _ => 6,
    }
}

impl Mail {
    pub fn new(window: MailWindow, bridge: Bridge) -> Rc<Self> {
        let mail = Rc::new(Mail { window, bridge, state: RefCell::default() });
        MAIL.with(|m| *m.borrow_mut() = Rc::downgrade(&mail));
        mail.connect();
        mail
    }

    fn weak(self: &Rc<Self>) -> std::rc::Weak<Self> {
        Rc::downgrade(self)
    }

    /// Wraps `f` to run on the UI thread with Mail (if it still exists), for `Bridge::run`.
    fn later<T: Send + 'static>(
        self: &Rc<Self>,
        f: impl FnOnce(&Rc<Mail>, T) + Send + 'static,
    ) -> impl FnOnce(T) + Send + 'static {
        move |value: T| {
            if let Some(mail) = MAIL.with(|m| m.borrow().upgrade()) {
                f(&mail, value);
            }
        }
    }

    fn connect(self: &Rc<Self>) {
        let w = &self.window;
        let me = self.weak();
        w.on_open_side(move |i, _| {
            if let Some(m) = me.upgrade() {
                m.open_place(i as usize);
            }
        });
        let me = self.weak();
        w.on_open_message(move |i, _| {
            if let Some(m) = me.upgrade() {
                m.open_thread(i as usize);
            }
        });
        let me = self.weak();
        w.on_list_end(move || {
            if let Some(m) = me.upgrade() {
                m.load_more();
            }
        });
        let me = self.weak();
        w.on_archive(move || {
            if let Some(m) = me.upgrade() {
                m.act(ActionKind::Archive);
            }
        });
        let me = self.weak();
        w.on_junk(move || {
            if let Some(m) = me.upgrade() {
                m.act(ActionKind::Spam);
            }
        });
        let me = self.weak();
        w.on_trash(move || {
            if let Some(m) = me.upgrade() {
                m.act(ActionKind::Trash);
            }
        });
        let me = self.weak();
        w.on_search(move |text| {
            if let Some(m) = me.upgrade() {
                m.search(text.to_string());
            }
        });
        let opener = |kind: compose::Kind| {
            let me = self.weak();
            move || {
                if let Some(m) = me.upgrade() {
                    m.write(kind);
                }
            }
        };
        w.on_compose(opener(compose::Kind::New));
        w.on_reply(opener(compose::Kind::Reply));
        w.on_reply_all(opener(compose::Kind::ReplyAll));
        w.on_forward(opener(compose::Kind::Forward));
        let me = self.weak();
        w.on_mark_unread(move || {
            if let Some(m) = me.upgrade() {
                m.act(ActionKind::MarkUnread);
            }
        });
        let weak = w.as_weak();
        crate::menus::declare(w.window(), &crate::menus::main_window(handoff()), move |act| {
            use crate::menus::Act;
            let Some(w) = weak.upgrade() else { return };
            match act {
                Act::NewMessage => w.invoke_compose(),
                Act::AddAccount => w.invoke_add_account(),
                Act::Accounts => w.invoke_accounts(),
                Act::Reply => w.invoke_reply(),
                Act::ReplyAll => w.invoke_reply_all(),
                Act::Forward => w.invoke_forward(),
                Act::MarkUnread => w.invoke_mark_unread(),
                Act::Archive => w.invoke_archive(),
                Act::Junk => w.invoke_junk(),
                Act::Trash => w.invoke_trash(),
                Act::AddToCalendar => w.invoke_add_to_calendar(),
                other => {
                    crate::menus::common(w.window(), other);
                }
            }
        });
        let me = self.weak();
        w.on_accounts(move || {
            if let Some(m) = me.upgrade() {
                m.open_accounts();
            }
        });
        let me = self.weak();
        w.on_add_account(move || {
            if let Some(m) = me.upgrade() {
                m.add_account();
            }
        });
        let me = self.weak();
        w.on_add_to_calendar(move || {
            if let Some(m) = me.upgrade() {
                m.add_to_calendar();
            }
        });
        let me = self.weak();
        w.on_open_attachment(move |key| {
            if let Some(m) = me.upgrade() {
                m.open_attachment(&key);
            }
        });
        let me = self.weak();
        w.on_files_width(move |width| {
            if let Some(m) = me.upgrade() {
                m.files_width(width as i32);
            }
        });
        let me = self.weak();
        w.on_save_all(move || {
            if let Some(m) = me.upgrade() {
                m.save_all();
            }
        });
        let me = self.weak();
        w.on_attach_act(move || {
            if let Some(m) = me.upgrade() {
                m.attach_act();
            }
        });
        let me = self.weak();
        w.on_answer(move |answer| {
            if let Some(m) = me.upgrade() {
                m.answer(answer.to_string());
            }
        });
        self.bridge.forward_events(|e| {
            if let Some(mail) = MAIL.with(|m| m.borrow().upgrade()) {
                mail.on_event(e);
            }
        });
    }

    /// Loads the accounts and their folders, then the list.
    pub fn refresh(self: &Rc<Self>) {
        let done = self.later(|m: &Rc<Mail>, r: anyhow::Result<(Vec<Account>, Vec<FolderInfo>, Vec<MailboxBadgeCounts>, std::collections::HashMap<i64, String>)>| match r {
            Ok((accounts, folders, counts, signatures)) => {
                compose::set_signatures(signatures);
                let refused: Vec<i64> =
                    accounts.iter().filter(|a| a.sync_state == "needs_reauth").map(|a| a.id).collect();
                let first = !accounts.is_empty() && !m.state.borrow().sends_checked;
                m.state.borrow_mut().wrong_passwords = refused.iter().copied().collect();
                m.show_folders(accounts, folders, counts);
                m.idle_status();
                for id in refused {
                    m.ask_password(id);
                }
                // After a restart too: a letter that failed is opened again in Compose.
                if first {
                    m.state.borrow_mut().sends_checked = true;
                    m.check_sends(None, None);
                }
            }
            Err(e) => m.window.set_status_left(s(format!("{e}"))),
        });
        self.bridge.run(
            |core| async move {
                let accounts = core.list_accounts().await?;
                let folders = core.list_shown_folders(None).await?;
                let counts = core.mailbox_badge_counts(MailGrouping::Messages).await.unwrap_or_default();
                let settings = core.get_settings().await?;
                let signatures = accounts::signature_texts(&settings);
                Ok((accounts, folders, counts, signatures))
            },
            done,
        );
    }

    fn show_folders(
        self: &Rc<Self>,
        accounts: Vec<Account>,
        folders: Vec<FolderInfo>,
        counts: Vec<MailboxBadgeCounts>,
    ) {
        self.window.set_has_accounts(!accounts.is_empty());
        let inbox_of = |account: i64| counts.iter().filter(|c| c.account_id == account).map(|c| c.inbox).sum::<i64>();
        let all: i64 = accounts.iter().map(|a| inbox_of(a.id)).sum();
        let mut rows = vec![
            SideRow { kind: 0, name: s("All inboxes"), icon: s("inbox"), tile: 0, count: count(all), ..Default::default() },
            SideRow { kind: 0, name: s("Starred"), icon: s("star"), tile: 2, ..Default::default() },
        ];
        let mut places = vec![Place::AllInboxes, Place::Starred];
        let mut missing = false;
        for a in &accounts {
            rows.push(SideRow { kind: 2, ..Default::default() });
            places.push(Place::AllInboxes);
            rows.push(SideRow { kind: 1, name: s(&a.email), ..Default::default() });
            places.push(Place::AllInboxes);
            let mut mine: Vec<&FolderInfo> = folders.iter().filter(|f| f.account_id == a.id && f.selectable).collect();
            missing |= mine.is_empty();
            mine.sort_by_key(|f| (role_rank(f.role.as_deref()), f.display_name.to_lowercase()));
            for f in mine {
                let (icon, tile) = role_icon(f.role.as_deref().unwrap_or(""));
                rows.push(SideRow {
                    kind: 0,
                    name: s(role_name(f.role.as_deref()).unwrap_or(&f.display_name)),
                    icon: s(icon),
                    tile,
                    count: if f.role.as_deref() == Some("inbox") { count(inbox_of(a.id)) } else { s("") },
                    key: s(f.id.to_string()),
                });
                places.push(Place::Folder { account: a.id, folder: f.id });
            }
        }
        let current = {
            let st = self.state.borrow();
            st.place.as_ref().and_then(|p| places.iter().position(|q| q == p)).unwrap_or(0)
        };
        self.window.set_side(model(rows));
        self.window.set_side_current(current as i32);
        {
            let mut st = self.state.borrow_mut();
            st.places = places;
            st.accounts = accounts;
            st.folders_missing = missing;
            st.unread = all;
        }
        self.idle_status();
        self.open_place(current);
    }

    fn open_place(self: &Rc<Self>, index: usize) {
        let place = self.state.borrow().places.get(index).cloned().unwrap_or(Place::AllInboxes);
        {
            let mut st = self.state.borrow_mut();
            st.place = Some(place.clone());
            st.mails.clear();
            st.next = None;
            st.loading = false;
        }
        let title = match &place {
            Place::AllInboxes => "All inboxes".to_string(),
            Place::Starred => "Starred".to_string(),
            Place::Folder { .. } => self.window.get_side().row_data(index).map(|r| r.name.to_string()).unwrap_or_default(),
        };
        self.window.set_title_text(s(title));
        self.window.set_message_current(-1);
        self.window.set_reader(Reader::default());
        self.load_more();
    }

    fn load_more(self: &Rc<Self>) {
        let (place, cursor) = {
            let mut st = self.state.borrow_mut();
            let first = st.mails.is_empty();
            if st.loading || (!first && st.next.is_none()) {
                return;
            }
            st.loading = true;
            (st.place.clone().unwrap_or(Place::AllInboxes), st.next)
        };
        let done = self.later(move |m: &Rc<Mail>, r: anyhow::Result<MessagePage>| {
            m.state.borrow_mut().loading = false;
            match r {
                Ok(page) => m.add_page(page),
                Err(e) => m.window.set_status_left(s(format!("{e}"))),
            }
        });
        self.bridge.run(
            move |core| async move {
                let page = MessagePageRequest { cursor, limit: PAGE, order: ListOrder::NewestFirst };
                Ok(match place {
                    Place::AllInboxes => core.list_messages(View::Inbox, None, None, None, None, page).await?,
                    Place::Starred => core.list_messages(View::Starred, None, None, None, None, page).await?,
                    Place::Folder { account, folder } => {
                        core.list_messages(View::All, None, Some(account), None, Some(folder), page).await?
                    }
                })
            },
            done,
        );
    }

    /// Reloads the first page after a sync and keeps the marked mail marked (and shown), wherever it moved to.
    fn reload_list(self: &Rc<Self>) {
        let (place, marked) = {
            let mut st = self.state.borrow_mut();
            if st.loading {
                return;
            }
            st.loading = true;
            (st.place.clone().unwrap_or(Place::AllInboxes), self.selected_thread_in(&st))
        };
        let done = self.later(move |m: &Rc<Mail>, r: anyhow::Result<MessagePage>| {
            m.state.borrow_mut().loading = false;
            match r {
                Ok(page) => {
                    m.state.borrow_mut().mails.clear();
                    m.add_page(page);
                    let index = marked.and_then(|id| m.state.borrow().mails.iter().position(|x| x.id == id));
                    match index {
                        Some(i) => m.window.set_message_current(i as i32),
                        None if marked.is_some() => {
                            m.window.set_message_current(-1);
                            m.window.set_reader(Reader::default());
                        }
                        None => {}
                    }
                }
                Err(e) => m.window.set_status_left(s(format!("{e}"))),
            }
        });
        self.bridge.run(
            move |core| async move {
                let page = MessagePageRequest { cursor: None, limit: PAGE, order: ListOrder::NewestFirst };
                Ok(match place {
                    Place::AllInboxes => core.list_messages(View::Inbox, None, None, None, None, page).await?,
                    Place::Starred => core.list_messages(View::Starred, None, None, None, None, page).await?,
                    Place::Folder { account, folder } => {
                        core.list_messages(View::All, None, Some(account), None, Some(folder), page).await?
                    }
                })
            },
            done,
        );
    }

    fn selected_thread_in(&self, st: &State) -> Option<i64> {
        let i = self.window.get_message_current();
        if i < 0 { None } else { st.mails.get(i as usize).map(|m| m.id) }
    }

    fn add_page(self: &Rc<Self>, page: MessagePage) {
        let now = chrono::Local::now();
        let mut st = self.state.borrow_mut();
        st.next = page.next_cursor;
        st.mails.extend(page.messages);
        let rows: Vec<MessageRow> = st
            .mails
            .iter()
            .map(|m| MessageRow {
                sender: s(display(&m.from)),
                subject: s(if m.subject.is_empty() { "(no subject)" } else { &m.subject }),
                preview: s(m.snippet.replace(['\n', '\r'], " ")),
                when: s(when(m.date, now)),
                unread: !m.is_read,
                mark: s(if m.has_attachments { "clip" } else if m.is_starred { "star" } else { "" }),
                key: s(m.id.to_string()),
            })
            .collect();
        drop(st);
        self.window.set_messages(model(rows));
    }

    /// The status bar's left side when nothing else is said: the unread mail in the inboxes, as the design shows.
    /// A send that waits to go again is said first, so its line never gives way to the unread count.
    fn idle_status(&self) {
        let st = self.state.borrow();
        if st.status_held {
            return;
        }
        // A refused password says only that, for the first such account (design 28/12 01:57).
        let wrong = st.wrong_passwords.iter().chain(st.smtp_refused.iter()).find_map(|id| st.accounts.iter().find(|a| a.id == *id));
        let line = match (wrong, st.waiting.line()) {
            (Some(a), _) => format!("Wrong password for {}", a.email),
            _ if network_denied(None) => NETWORK_NOT_ALLOWED.to_string(),
            (None, Some(line)) => line,
            (None, None) if st.unread == 0 => String::new(),
            (None, None) => format!("{} unread", st.unread),
        };
        drop(st);
        self.window.set_status_left(s(line));
    }

    /// The check `seen` found the send `action_id` waiting for another try, for the reason `why`.
    fn send_waits(&self, action_id: i64, why: &str, seen: u64) {
        // The server's words go to the log; the status bar says only that the letter waits (design 28/12 01:57).
        eprintln!("meo-mail: send {action_id} waits: {why}");
        let note = "Not sent yet".to_string();
        self.state.borrow_mut().waiting.set(action_id, note, seen);
        self.idle_status();
    }

    /// The server refused (`on`) or took the account's password: the status bar says so.
    fn wrong_password(&self, account_id: i64, on: bool) {
        let changed = {
            let mut st = self.state.borrow_mut();
            if on { st.wrong_passwords.insert(account_id) } else { st.wrong_passwords.remove(&account_id) }
        };
        if changed {
            self.idle_status();
        }
    }

    /// The send `action_id` went out or was refused for good: its line goes.
    fn send_ended(&self, action_id: i64) {
        let mut st = self.state.borrow_mut();
        if st.waiting.end(action_id) {
            // No send waits any more: no outgoing server is refusing a password now.
            if st.waiting.lines.is_empty() {
                st.smtp_refused.clear();
            }
            drop(st);
            self.idle_status();
        }
    }

    /// Drops the lines of sends the core no longer has. The core cancels a send without a word when its draft is
    /// discarded, and forgets it with its account: the lines would stay until Mail starts again.
    fn forget_gone_sends(self: &Rc<Self>) {
        let asked = {
            let mut st = self.state.borrow_mut();
            if st.waiting.lines.is_empty() {
                return;
            }
            st.waiting.ask()
        };
        let done = self.later(move |m: &Rc<Mail>, r: anyhow::Result<Vec<i64>>| {
            let Ok(listed) = r else { return };
            let mut st = m.state.borrow_mut();
            if st.waiting.keep_only(&listed, asked) {
                if st.waiting.lines.is_empty() {
                    st.smtp_refused.clear();
                }
                drop(st);
                m.idle_status();
            }
        });
        self.bridge.run(
            move |core| async move { Ok(core.unsent_sends().await?.into_iter().map(|send| send.action_id).collect()) },
            done,
        );
    }

    /// Shows the mail of the marked row (one row per mail), and marks it read.
    fn open_thread(self: &Rc<Self>, index: usize) {
        let Some(mail) = self.state.borrow().mails.get(index).cloned() else { return };
        if mail.is_draft {
            self.open_draft(mail.id);
        }
        type Loaded = (MessageDetail, Option<(InvitationCard, Option<Vec<u8>>)>);
        let done = self.later(move |m: &Rc<Mail>, r: anyhow::Result<Loaded>| match r {
            Ok((detail, invitation)) => {
                if !mail.is_read {
                    m.mark_read_row(index);
                }
                m.show_thread(detail, invitation)
            }
            Err(e) => m.window.set_status_left(s(format!("{e}"))),
        });
        self.bridge.run(
            move |core| async move {
                let detail = core.get_body(mail.id).await?;
                if !mail.is_read {
                    let _ = core
                        .perform_action(PerformActionArgs {
                            kind: ActionKind::MarkRead,
                            target: ActionTarget::Messages(vec![mail.id]),
                            params: None,
                        })
                        .await;
                }
                let invitation = invitation_of(&core, &detail).await;
                Ok((detail, invitation))
            },
            done,
        );
    }

    /// The row's dot goes at once; the counts follow from the core.
    fn mark_read_row(self: &Rc<Self>, index: usize) {
        if let Some(mail) = self.state.borrow_mut().mails.get_mut(index) {
            mail.is_read = true;
        }
        let rows = self.window.get_messages();
        if let Some(mut row) = rows.row_data(index) {
            row.unread = false;
            rows.set_row_data(index, row);
        }
        self.recount();
    }

    /// Fetches the unread counts again for the folder list and the status bar.
    fn recount(self: &Rc<Self>) {
        let done = self.later(|m: &Rc<Mail>, r: anyhow::Result<Vec<MailboxBadgeCounts>>| {
            let Ok(counts) = r else { return };
            let (accounts, places) = {
                let st = m.state.borrow();
                (st.accounts.clone(), st.places.clone())
            };
            let inbox_of = |account: i64| counts.iter().filter(|c| c.account_id == account).map(|c| c.inbox).sum::<i64>();
            let all: i64 = accounts.iter().map(|a| inbox_of(a.id)).sum();
            let side = m.window.get_side();
            for (i, place) in places.iter().enumerate() {
                let Some(mut row) = side.row_data(i) else { continue };
                let n = match place {
                    Place::AllInboxes if i == 0 => Some(all),
                    Place::Folder { account, .. } if row.icon.as_str() == "inbox" && row.tile == 5 => {
                        Some(inbox_of(*account))
                    }
                    _ => None,
                };
                if let Some(n) = n {
                    row.count = count(n);
                    side.set_row_data(i, row);
                }
            }
            m.state.borrow_mut().unread = all;
            m.idle_status();
        });
        self.bridge.run(|core| async move { Ok(core.mailbox_badge_counts(MailGrouping::Messages).await?) }, done);
    }

    fn show_thread(self: &Rc<Self>, msg: MessageDetail, invitation: Option<(InvitationCard, Option<Vec<u8>>)>) {
        let now = chrono::Local::now();
        let to: Vec<String> = msg.to.iter().map(|a| a.email.clone()).collect();
        let name = display(&msg.from);
        let files: Vec<Attachment> = msg
            .attachments
            .iter()
            .filter(|a| !a.in_body)
            .map(|a| Attachment {
                name: s(crate::attachments::safe_name(a.filename.as_deref())),
                size: s(a.size.map(size).unwrap_or_default()),
                key: s(a.id.to_string()),
                ..Default::default()
            })
            .collect();
        let files = self.lay_files(files);
        self.window.set_reader(Reader {
            shown: true,
            subject: s(if msg.subject.is_empty() { "(no subject)" } else { &msg.subject }),
            sender: s(&name),
            address: s(&msg.from.email),
            to: s(to.join(", ")),
            when: s(when(msg.date, now)),
            initials: s(initials(&name)),
            tile: tile_of(&msg.from.email),
            paragraphs: model(paragraphs(&msg)),
            attachments: model(files),
            invitation: invitation.as_ref().map(|(card, _)| card_view(card)).unwrap_or_default(),
        });
        let mut state = self.state.borrow_mut();
        state.shown = Some(msg);
        state.calendar = invitation.and_then(|(_, ics)| ics);
        state.files.clear();
        state.shown_turn += 1;
        drop(state);
        self.attach_note("", false, AttachNext::Nothing);
    }

    /// Places the attachment chips for the reader's width (they wrap; Save all after the last one).
    fn lay_files(&self, mut files: Vec<Attachment>) -> Vec<Attachment> {
        let width = self.state.borrow().files_width;
        let named: Vec<(String, String)> = files.iter().map(|f| (f.name.to_string(), f.size.to_string())).collect();
        let lay = crate::attachments::lay_chips(&named, if width > 0 { width } else { 300 });
        for (f, (x, y, w, shown)) in files.iter_mut().zip(lay.chips) {
            f.x = x as f32;
            f.y = y as f32;
            f.w = w as f32;
            f.name = s(shown);
        }
        self.window.set_chip_rows(lay.rows);
        self.window.set_save_shown(lay.save.is_some());
        if let Some((x, y)) = lay.save {
            self.window.set_save_x(x as f32);
            self.window.set_save_y(y as f32);
        }
        files
    }

    /// The reader's width changed: the chips are placed again.
    fn files_width(&self, width: i32) {
        if width <= 0 || self.state.borrow().files_width == width {
            return;
        }
        self.state.borrow_mut().files_width = width;
        let mut reader = self.window.get_reader();
        if reader.attachments.row_count() == 0 {
            return;
        }
        let Some(msg) = self.state.borrow().shown.clone() else { return };
        let files: Vec<Attachment> = msg
            .attachments
            .iter()
            .filter(|a| !a.in_body)
            .map(|a| Attachment {
                name: s(crate::attachments::safe_name(a.filename.as_deref())),
                size: s(a.size.map(size).unwrap_or_default()),
                key: s(a.id.to_string()),
                ..Default::default()
            })
            .collect();
        reader.attachments = model(self.lay_files(files));
        self.window.set_reader(reader);
    }

    /// Work under way, in the status bar until it ends.
    fn progress(&self, text: &str) {
        let mut st = self.state.borrow_mut();
        st.flash_turn += 1;
        st.status_held = true;
        drop(st);
        self.window.set_status_left(s(text));
    }

    /// The work in the status bar ended without a line of its own.
    fn release_status(&self) {
        self.state.borrow_mut().status_held = false;
        self.idle_status();
    }

    /// A finished save, in the status bar for 5 s; then the usual line again.
    fn flash(self: &Rc<Self>, text: &str) {
        let turn = {
            let mut st = self.state.borrow_mut();
            st.flash_turn += 1;
            st.status_held = true;
            st.flash_turn
        };
        self.window.set_status_left(s(text));
        let me = self.weak();
        slint::Timer::single_shot(std::time::Duration::from_secs(5), move || {
            if let Some(m) = me.upgrade() {
                if m.state.borrow().flash_turn == turn {
                    m.release_status();
                }
            }
        });
    }

    /// The line above the attachments, and its button.
    fn attach_note(&self, text: &str, warn: bool, next: AttachNext) {
        let action = match next {
            AttachNext::Nothing => "",
            AttachNext::Save(_) => "Save",
            AttachNext::Retry(_) => "Try again",
        };
        self.window.set_attach_note(s(text));
        self.window.set_attach_warn(warn);
        self.window.set_attach_action(s(action));
        self.state.borrow_mut().attach_next = next;
    }

    fn attachment(&self, id: i64) -> Option<AttachmentMeta> {
        self.state.borrow().shown.as_ref()?.attachments.iter().find(|a| a.id == id).cloned()
    }

    /// A click on an attachment: fetched if needed, then handed to the app that opens its type. Programs and
    /// packages are never handed on, only offered for saving.
    fn open_attachment(self: &Rc<Self>, key: &str) {
        let Some(meta) = key.parse().ok().and_then(|id| self.attachment(id)) else { return };
        let name = crate::attachments::safe_name(meta.filename.as_deref());
        let cached = self.state.borrow().files.get(&meta.id).cloned();
        if let Some(path) = cached {
            self.open_now(&meta, &path, true);
            return;
        }
        self.attach_note("", false, AttachNext::Nothing);
        self.progress(&format!("Getting {name}…"));
        let turn = self.state.borrow().shown_turn;
        let id = meta.id;
        let done = self.later(move |m: &Rc<Mail>, r: anyhow::Result<String>| {
            if m.state.borrow().shown_turn != turn {
                m.release_status();
                return;
            }
            match r {
                Ok(path) => {
                    m.state.borrow_mut().files.insert(id, path.clone());
                    // The hand-off counts only right after a click; a slow fetch asks for a second one.
                    m.open_now(&meta, &path, false);
                }
                Err(e) => {
                    eprintln!("meo-mail: attachment {name}: {e:#}");
                    m.release_status();
                    m.attach_note("Not fetched: the server did not send it. Click the file to try again.", true, AttachNext::Nothing);
                }
            }
        });
        self.bridge.run(move |core| async move { Ok(core.get_attachment(id).await?) }, done);
    }

    fn open_now(self: &Rc<Self>, meta: &AttachmentMeta, path: &str, clicked: bool) {
        use crate::attachments::*;
        let name = safe_name(meta.filename.as_deref());
        let head = head_of(std::path::Path::new(path));
        if is_program(&name, meta.mime_type.as_deref(), &head) {
            self.release_status();
            self.attach_note("Mail does not open programs.", false, AttachNext::Save(vec![meta.id]));
            return;
        }
        let mime = meta.mime_type.as_deref().map(base_type).filter(|m| plain_type(m)).unwrap_or_else(|| "application/octet-stream".into());
        self.release_status();
        match hand_file(path, &mime) {
            Ok(()) => self.attach_note("", false, AttachNext::Nothing),
            Err(Handed::NotNow) if !clicked => self.attach_note(&format!("{name} is ready. Click it again to open it."), false, AttachNext::Nothing),
            Err(Handed::NoApp) => self.attach_note(
                "No app here opens this file.",
                false,
                AttachNext::Save(vec![meta.id]),
            ),
            Err(Handed::Other(why)) => self.attach_note(&format!("Not opened: {why}."), true, AttachNext::Save(vec![meta.id])),
            Err(Handed::NotNow) => self.attach_note(&format!("{name} could not be opened just now. Click it again."), false, AttachNext::Nothing),
        }
    }

    /// Save or Save all: every attachment of the message shown.
    fn save_all(self: &Rc<Self>) {
        let ids: Vec<i64> = match self.state.borrow().shown.as_ref() {
            Some(msg) => msg.attachments.iter().filter(|a| !a.in_body).map(|a| a.id).collect(),
            None => return,
        };
        self.save(ids);
    }

    /// The button beside the note.
    fn attach_act(self: &Rc<Self>) {
        let next = self.state.borrow().attach_next.clone();
        match next {
            AttachNext::Nothing => {}
            AttachNext::Save(ids) | AttachNext::Retry(ids) => self.save(ids),
        }
    }

    /// Saves the attachments `ids` of the message shown to Downloads, after the user's click: Downloads is asked
    /// for (the sandbox asks the user once), each file is fetched and copied under a free, cleaned name.
    fn save(self: &Rc<Self>, ids: Vec<i64>) {
        let files: Vec<(i64, String)> = ids
            .iter()
            .filter_map(|&id| self.attachment(id).map(|a| (id, crate::attachments::safe_name(a.filename.as_deref()))))
            .collect();
        if files.is_empty() {
            return;
        }
        self.attach_note("", false, AttachNext::Nothing);
        self.progress(if files.len() == 1 { "Saving…" } else { "Saving the files…" });
        let turn = self.state.borrow().shown_turn;
        let done = self.later(move |m: &Rc<Mail>, r: Saved| {
            // The status bar is not the message's: a save of an earlier message still says it finished.
            let (done, note) = r.say(ids);
            if m.state.borrow().shown_turn == turn {
                match note {
                    Some((text, next)) => m.attach_note(&text, true, next),
                    None => m.attach_note("", false, AttachNext::Nothing),
                }
            }
            if done.is_empty() {
                m.release_status();
            } else {
                m.flash(&done);
            }
        });
        self.bridge.run(
            move |core| async move {
                if !downloads_allowed() {
                    return Saved::Denied;
                }
                let Some(dir) = crate::attachments::downloads() else { return Saved::Denied };
                let mut saved = Vec::new();
                let mut failed = Vec::new();
                for (id, name) in files {
                    let path = match core.get_attachment(id).await {
                        Ok(p) => p,
                        Err(e) => {
                            failed.push((id, name, e.to_string()));
                            continue;
                        }
                    };
                    let (dir, path, want) = (dir.clone(), path.clone(), name.clone());
                    let r = tokio::task::spawn_blocking(move || crate::attachments::save_into(&dir, std::path::Path::new(&path), &want)).await;
                    match r {
                        Ok(Ok(as_name)) => saved.push((name, as_name)),
                        Ok(Err(e)) => failed.push((id, name, io_why(&e))),
                        Err(e) => failed.push((id, name, e.to_string())),
                    }
                }
                Saved::Done { saved, failed }
            },
            done,
        );
    }

    /// Add to Calendar: hands the message's calendar file to the Calendar app, which asks the user before adding.
    fn add_to_calendar(self: &Rc<Self>) {
        let Some(ics) = self.state.borrow().calendar.clone() else {
            self.window.set_status_left(s("This message has no calendar file"));
            return;
        };
        self.window.set_status_left(s(hand_to_calendar(&ics)));
    }

    /// Accept, Maybe or Decline on the invitation card: the core adds the event to Mail's calendar and tells the
    /// organizer by mail.
    fn answer(self: &Rc<Self>, response: String) {
        let Some(id) = self.state.borrow().shown.as_ref().map(|m| m.id) else { return };
        let done = self.later(move |m: &Rc<Mail>, r: anyhow::Result<Option<InvitationCard>>| match r {
            Ok(card) => {
                let mut reader = m.window.get_reader();
                if let Some(card) = card {
                    reader.invitation = card_view(&card);
                }
                m.window.set_reader(reader);
                m.window.set_status_left(s("Answer sent"));
            }
            Err(e) => m.window.set_status_left(s(format!("{e}"))),
        });
        self.bridge.run(
            move |core| async move {
                core.answer_invitation(id, &response, None).await?;
                Ok(core.invitation_card(id).await?)
            },
            done,
        );
    }

    fn selected_thread(&self) -> Option<i64> {
        let i = self.window.get_message_current();
        if i < 0 {
            return None;
        }
        self.state.borrow().mails.get(i as usize).map(|m| m.id)
    }

    fn act(self: &Rc<Self>, kind: ActionKind) {
        let Some(id) = self.selected_thread() else { return };
        let done = self.later(|m: &Rc<Mail>, r: anyhow::Result<ActionResult>| {
            if let Err(e) = r {
                m.window.set_status_left(s(format!("{e}")));
            }
            let place = m.window.get_side_current() as usize;
            m.open_place(place);
            m.recount();
        });
        self.bridge.run(
            move |core| async move {
                Ok(core
                    .perform_action(PerformActionArgs { kind, target: ActionTarget::Messages(vec![id]), params: None })
                    .await?)
            },
            done,
        );
    }

    fn search(self: &Rc<Self>, text: String) {
        if text.trim().is_empty() {
            let place = self.window.get_side_current() as usize;
            self.open_place(place);
            return;
        }
        let done = self.later(|m: &Rc<Mail>, r: anyhow::Result<MessageSearchPage>| match r {
            Ok(page) => {
                {
                    let mut st = m.state.borrow_mut();
                    st.mails.clear();
                    st.next = None;
                }
                m.window.set_message_current(-1);
                m.window.set_reader(Reader::default());
                m.add_page(MessagePage { messages: page.messages, next_cursor: None });
            }
            Err(e) => m.window.set_status_left(s(format!("{e}"))),
        });
        self.bridge.run(
            move |core| async move { Ok(core.search_messages_page(text, None, None, 100).await?) },
            done,
        );
    }

    fn on_event(self: &Rc<Self>, event: CoreEvent) {
        match event {
            // A new account's folders arrive with its first sync; no event names them.
            CoreEvent::MailNew { .. } | CoreEvent::MailUpdated { .. } | CoreEvent::AccountCaughtUp { .. }
                if self.state.borrow().folders_missing =>
            {
                self.state.borrow_mut().folders_missing = false;
                self.refresh();
            }
            CoreEvent::MailNew { .. } | CoreEvent::MailUpdated { .. } => {
                if network_denied(None) {
                    network_denied(Some(false));
                }
                let st = self.state.borrow();
                let reload = st.mails.len() <= PAGE as usize;
                drop(st);
                if reload {
                    self.reload_list();
                }
                self.recount();
                self.forget_gone_sends();
                self.window.set_status_right(s(format!("Synced {}", chrono::Local::now().format("%H:%M"))));
            }
            // Said when an account goes, with its sends.
            CoreEvent::SendPermissionsChanged => self.forget_gone_sends(),
            // The server refused the password: ask for the new one (once until it is saved or the dialog closed).
            // The server's words go to the log, never to the status bar (design 28/12 01:57).
            CoreEvent::AccountState { account_id, ref sync_state, .. } if sync_state == "needs_reauth" => {
                if let CoreEvent::AccountState { sync_error: Some(e), .. } = &event {
                    eprintln!("meo-mail: account {account_id}: {e}");
                }
                self.wrong_password(account_id, true);
                self.ask_password(account_id);
            }
            CoreEvent::AccountState { account_id, sync_error: Some(ref e), .. } => {
                eprintln!("meo-mail: account {account_id}: {e}");
                let why = accounts::short_error(e);
                if why == NETWORK_NOT_ALLOWED {
                    network_denied(Some(true));
                }
                self.wrong_password(account_id, false);
                self.idle_status();
                // A refused network is said on the left, with where to allow it; not twice.
                self.window.set_status_right(s(if network_denied(None) { String::new() } else { why }));
            }
            CoreEvent::AccountState { account_id, .. } => {
                network_denied(Some(false));
                self.wrong_password(account_id, false);
            }
            // "paused" and "retrying" carry the error: the core may not have written it yet when it says so.
            // Every kind of action says "paused" and "retrying"; check_sends keeps the sends.
            CoreEvent::ActionState { action_id, state, error } if matches!(state.as_str(), "paused" | "retrying") => {
                if state == "paused" && error.as_deref().is_some_and(|e| accounts::short_error(e) == "Wrong password") {
                    self.ask_password_for_send(action_id);
                }
                self.check_sends(Some(action_id), error);
            }
            CoreEvent::ActionState { action_id, state, .. } if matches!(state.as_str(), "failed" | "uncertain") => {
                self.send_ended(action_id);
                self.check_sends(Some(action_id), None);
            }
            CoreEvent::ActionState { action_id, state, .. } if state == "done" => self.send_ended(action_id),
            _ => {}
        }
    }

    /// Says which letters did not go out (`only`: one action of the core's queue, else all). One that failed is
    /// opened again in Compose with the reason; one the core tries again is named in the status bar.
    /// `told`: the error an event of the core gave for `only`, newer than the one the core may have written.
    fn check_sends(self: &Rc<Self>, only: Option<i64>, told: Option<String>) {
        type Found = Vec<(ScheduledSend, Option<SaveDraftArgs>)>;
        let seen = self.state.borrow_mut().waiting.ask();
        let done = self.later(move |m: &Rc<Mail>, r: anyhow::Result<Found>| {
            let Ok(found) = r else { return };
            let told = told.clone();
            for (send, draft) in found {
                let why = send.error.clone().unwrap_or_else(|| "no reason given".into());
                match (send.state.as_str(), draft) {
                    ("failed", Some(draft)) => {
                        let note = format!("Not sent: {why}");
                        m.window.set_status_left(s(&note));
                        let _ = compose::open_draft(&m.bridge, m.accounts(), draft, Some(note));
                    }
                    ("uncertain", Some(draft)) => {
                        let note = format!("Maybe not sent: {why}");
                        m.window.set_status_left(s(&note));
                        let _ = compose::open_draft(&m.bridge, m.accounts(), draft, Some(note));
                    }
                    // Still waiting: said only after a failed try. A send just queued has no error yet.
                    _ => {
                        if let Some(why) = told.as_deref().or(send.error.as_deref()) {
                            m.send_waits(send.action_id, why, seen);
                        }
                    }
                }
            }
        });
        self.bridge.run(
            move |core| async move {
                let mut found = Vec::new();
                for send in core.unsent_sends().await? {
                    if only.is_some_and(|id| id != send.action_id) {
                        continue;
                    }
                    let draft = if send.state == "pending" { None } else { core.get_draft(send.draft_id).await.ok() };
                    found.push((send, draft));
                }
                Ok(found)
            },
            done,
        );
    }

    /// A draft opens in Compose, to write on and send.
    /// A draft whose letter waits to be sent is the letter itself: its send is stopped first, so the letter is
    /// not sent while it is changed, nor saved again as a new draft after it went out. One being sent right now
    /// does not open.
    fn open_draft(self: &Rc<Self>, id: i64) {
        let done = self.later(|m: &Rc<Mail>, r: anyhow::Result<Opened>| match r {
            Ok(Opened::Draft(draft, note)) => {
                if note.is_some() {
                    m.forget_gone_sends();
                }
                if let Err(e) = compose::open_draft(&m.bridge, m.accounts(), draft, note) {
                    eprintln!("meo-mail: compose: {e:#}");
                }
            }
            Ok(Opened::Sending) => {
                m.window.set_status_left(s("This letter is being sent now. It opens in Sent once it has gone out."))
            }
            Err(e) => m.window.set_status_left(s(format!("The draft cannot be opened: {e}"))),
        });
        self.bridge.run(
            move |core| async move {
                let waiting = core.unsent_sends().await?.into_iter().find(|s| s.draft_id == id);
                let mut note = None;
                if let Some(send) = waiting {
                    match core.cancel_scheduled_send(id).await? {
                        CancelledSend::Cancelled if send.state == "failed" => note = Some(NOT_SENT.to_string()),
                        CancelledSend::Cancelled => note = Some(SEND_STOPPED.to_string()),
                        // Taken by the sender already (or by another device): it may go out at any moment.
                        CancelledSend::NotScheduled | CancelledSend::MayStillGoOut => {
                            if send.state != "failed" {
                                return Ok(Opened::Sending);
                            }
                        }
                    }
                }
                match core.get_draft(id).await {
                    Ok(draft) => Ok(Opened::Draft(draft, note)),
                    // The send was stopped already: say so, it does not go out by itself any more.
                    Err(e) if note.as_deref() == Some(SEND_STOPPED) => {
                        Err(anyhow::anyhow!("{e}. Sending is stopped; open it again to send it"))
                    }
                    Err(e) => Err(e.into()),
                }
            },
            done,
        );
    }

    /// Opens Compose: a new message, or an answer to or forward of the message shown.
    fn write(self: &Rc<Self>, kind: compose::Kind) {
        let from = match kind {
            compose::Kind::New => None,
            _ => match self.shown() {
                Some(m) => {
                    let text = paragraphs(&m).iter().map(|p| p.as_str()).collect::<Vec<_>>().join("\n\n");
                    Some((m, text))
                }
                None => return,
            },
        };
        // A forward takes the message's files along: fetched first, and nothing opens if one cannot be had.
        let files: Vec<AttachmentMeta> = match (&from, kind) {
            (Some((m, _)), compose::Kind::Forward) => m.attachments.iter().filter(|a| !a.in_body).cloned().collect(),
            _ => Vec::new(),
        };
        if files.is_empty() {
            if let Err(e) = compose::open(&self.bridge, self.accounts(), kind, from, Vec::new()) {
                eprintln!("meo-mail: compose: {e:#}");
            }
            return;
        }
        self.window.set_status_left(s("Getting the attachments..."));
        let done = self.later(move |m: &Rc<Mail>, r: anyhow::Result<Vec<DraftAttachmentIn>>| match r {
            Ok(files) => {
                m.idle_status();
                if let Err(e) = compose::open(&m.bridge, m.accounts(), kind, from, files) {
                    eprintln!("meo-mail: compose: {e:#}");
                }
            }
            Err(e) => m.window.set_status_left(s(format!("Cannot forward: {e}"))),
        });
        self.bridge.run(
            move |core| async move {
                let mut out = Vec::new();
                for a in files {
                    let name = a.filename.clone().unwrap_or_else(|| "attachment".into());
                    let path = core
                        .get_attachment(a.id)
                        .await
                        .map_err(|e| anyhow::anyhow!("the attachment {name} could not be fetched ({e})"))?;
                    out.push(DraftAttachmentIn { file_path: path, filename: name, mime_type: a.mime_type.clone() });
                }
                Ok(out)
            },
            done,
        );
    }

    /// File > Accounts.
    fn open_accounts(self: &Rc<Self>) {
        let me = self.weak();
        let opened = accounts::open_window(&self.bridge, move || {
            if let Some(m) = me.upgrade() {
                m.refresh();
                m.forget_gone_sends();
            }
        });
        if let Err(e) = opened {
            eprintln!("meo-mail: accounts: {e:#}");
        }
    }

    /// The server refused the account's password: the "Wrong password" dialog, once at a time per account.
    fn ask_password(self: &Rc<Self>, account_id: i64) {
        {
            let mut st = self.state.borrow_mut();
            if st.password_declined.contains(&account_id) || !st.asking_password.insert(account_id) {
                return;
            }
        }
        let me = self.weak();
        let shown = accounts::ask_password(&self.bridge, account_id, move || {
            if let Some(m) = me.upgrade() {
                m.password_asked(account_id);
                m.state.borrow_mut().smtp_refused.remove(&account_id);
                m.wrong_password(account_id, false);
                m.idle_status();
                m.window.set_status_right(s("Password saved"));
                m.check_sends(None, None);
            }
        });
        match shown {
            Ok(win) => {
                let me = self.weak();
                win.window().on_close_requested(move || {
                    if let Some(m) = me.upgrade() {
                        m.password_declined(account_id);
                    }
                    slint::CloseRequestResponse::HideWindow
                });
                let me = self.weak();
                let weak = win.as_weak();
                win.on_cancel(move || {
                    if let Some(w) = weak.upgrade() {
                        let _ = w.hide();
                    }
                    if let Some(m) = me.upgrade() {
                        m.password_declined(account_id);
                    }
                });
                self.state.borrow_mut().password_windows.push((account_id, win));
            }
            Err(e) => eprintln!("meo-mail: password: {e:#}"),
        }
    }

    /// The "Wrong password" dialog of the account closed: the next refusal asks again. Not from inside the
    /// dialog's own callback stack: the window is dropped a moment later.
    fn password_asked(self: &Rc<Self>, account_id: i64) {
        let me = self.weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(0), move || {
            if let Some(m) = me.upgrade() {
                let mut st = m.state.borrow_mut();
                st.asking_password.remove(&account_id);
                st.password_windows.retain(|(id, _)| *id != account_id);
            }
        });
    }

    /// Cancel or close on the "Wrong password" dialog: that account is not asked again for now.
    fn password_declined(self: &Rc<Self>, account_id: i64) {
        self.state.borrow_mut().password_declined.insert(account_id);
        self.password_asked(account_id);
    }

    /// A send paused because SMTP refused the password: ask for it on the send's account. A send not seen
    /// waiting before is one the user just made: it asks again even after Cancel.
    fn ask_password_for_send(self: &Rc<Self>, action_id: i64) {
        let fresh = !self.state.borrow().waiting.lines.contains_key(&action_id);
        let done = self.later(move |m: &Rc<Mail>, r: anyhow::Result<Option<i64>>| {
            if let Ok(Some(account)) = r {
                if fresh {
                    m.state.borrow_mut().password_declined.remove(&account);
                }
                m.state.borrow_mut().smtp_refused.insert(account);
                m.idle_status();
                m.ask_password(account);
            }
        });
        self.bridge.run(
            move |core| async move {
                let found = core.unsent_sends().await?;
                Ok(found.into_iter().find(|s| s.action_id == action_id).map(|s| s.account_id))
            },
            done,
        );
    }

    fn add_account(self: &Rc<Self>) {
        let me = self.weak();
        let opened = accounts::open(&self.bridge, move || {
            if let Some(m) = me.upgrade() {
                m.refresh();
                accounts::reload_window();
            }
        });
        if let Err(e) = opened {
            eprintln!("meo-mail: add account: {e:#}");
        }
    }

    /// The message shown, for Reply, Reply all and Forward.
    pub fn shown(&self) -> Option<MessageDetail> {
        self.state.borrow().shown.clone()
    }

    pub fn accounts(&self) -> Vec<Account> {
        self.state.borrow().accounts.clone()
    }
}

thread_local! {
    /// The main window's Mail, found again by closures that come back from the core's threads.
    static MAIL: RefCell<std::rc::Weak<Mail>> = RefCell::new(std::rc::Weak::new());
}

/// What opening a draft found.
enum Opened {
    /// The draft, and why it is no longer on its way when its send was stopped.
    Draft(SaveDraftArgs, Option<String>),
    /// Its letter is being sent right now.
    Sending,
}

const NOT_SENT: &str = "This letter was not sent. Send it again when ready.";
const SEND_STOPPED: &str = "This letter was waiting to be sent. Sending is stopped while you change it; send it again when ready.";

/// Compose discarded, saved or queued a draft: a send the core cancelled or replaced loses its line.
pub fn sends_changed() {
    if let Some(mail) = MAIL.with(|m| m.borrow().upgrade()) {
        mail.forget_gone_sends();
    }
}

/// Whether other apps can be reached (MeoOS hand-off), for the Message menu.
fn handoff() -> bool {
    #[cfg(feature = "meoos")]
    return crate::platform::meoos::handoff_available();
    #[cfg(not(feature = "meoos"))]
    false
}

/// The invitation card of `msg` and the calendar file it carries (a text/calendar part or an .ics file), when it
/// has one.
async fn invitation_of(
    core: &flectar_mail_core::Core,
    msg: &MessageDetail,
) -> Option<(InvitationCard, Option<Vec<u8>>)> {
    let card = core.invitation_card(msg.id).await.ok().flatten()?;
    let file = msg.attachments.iter().find(|a| {
        a.mime_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("text/calendar"))
            || a.filename.as_deref().is_some_and(|n| n.to_ascii_lowercase().ends_with(".ics"))
    });
    let mut ics = None;
    if let Some(file) = file {
        if let Ok(path) = core.get_attachment(file.id).await {
            ics = std::fs::read(path).ok().filter(|b| !b.is_empty() && b.len() <= 1 << 20);
        }
    }
    Some((card, ics))
}

/// The card as the design writes it: "Mon 28 Dec, 10:00 to 11:00, Room 2".
pub fn card_view(card: &InvitationCard) -> Invitation {
    use chrono::TimeZone;
    let at = |ms: i64| chrono::Local.timestamp_millis_opt(ms).single();
    let mut when = String::new();
    if let Some(start) = at(card.starts_at) {
        if card.all_day {
            when = start.format("%a %-d %b").to_string();
        } else {
            when = start.format("%a %-d %b, %H:%M").to_string();
            if let Some(end) = card.ends_at.and_then(at) {
                if end.date_naive() == start.date_naive() {
                    when.push_str(&end.format(" to %H:%M").to_string());
                } else {
                    when.push_str(&end.format(" to %a %-d %b, %H:%M").to_string());
                }
            }
        }
    }
    if let Some(place) = card.location.as_deref().filter(|l| !l.trim().is_empty()) {
        when.push_str(", ");
        when.push_str(place.trim());
    }
    if card.cancelled {
        when = format!("Cancelled: {when}");
    }
    Invitation {
        shown: true,
        title: s(card.title.clone().unwrap_or_else(|| "(no title)".into())),
        when: s(when),
        // The core gives the iCalendar PARTSTAT ("ACCEPTED", "TENTATIVE", "DECLINED"); the card compares lower case.
        answered: s(card.my_answer.as_deref().unwrap_or_default().to_ascii_lowercase()),
    }
}

/// How a save to Downloads went.
enum Saved {
    Denied,
    /// (name, name saved as) and (id, name, why not).
    Done { saved: Vec<(String, String)>, failed: Vec<(i64, String, String)> },
}

impl Saved {
    /// What the status bar says for 5 s, and the note with its button when an answer is needed (Try again for
    /// what failed). Design 28/12 01:19.
    fn say(self, ids: Vec<i64>) -> (String, Option<(String, AttachNext)>) {
        match self {
            Saved::Denied => (String::new(), Some(("Mail is not allowed to use Downloads.".into(), AttachNext::Retry(ids)))),
            Saved::Done { saved, failed } => {
                let ok = match saved.as_slice() {
                    [] => String::new(),
                    [(name, as_name)] if name != as_name => format!("Saved as {as_name}"),
                    [_] => "Saved in Downloads".into(),
                    many => format!("Saved {} files in Downloads", many.len()),
                };
                let note = failed.first().map(|(_, name, why)| {
                    let bad = if failed.len() == 1 {
                        format!("Not saved: {why}.")
                    } else {
                        format!("{} files not saved ({name}: {why}).", failed.len())
                    };
                    // Only what failed is tried again; the others are not saved twice.
                    (bad, AttachNext::Retry(failed.iter().map(|(id, _, _)| *id).collect()))
                });
                (ok, note)
            }
        }
    }
}

fn io_why(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::StorageFull => "the disk is full".into(),
        std::io::ErrorKind::PermissionDenied => "Mail may not write there".into(),
        std::io::ErrorKind::QuotaExceeded => "no room left".into(),
        _ => e.to_string(),
    }
}

/// A content type fit to name in a hand-off: "type/subtype" of plain characters, short.
fn plain_type(mime: &str) -> bool {
    let mut parts = mime.split('/');
    let good = |p: Option<&str>| {
        p.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b)))
    };
    mime.len() <= 100 && good(parts.next()) && good(parts.next()) && parts.next().is_none()
}

#[cfg_attr(not(feature = "meoos"), allow(dead_code))]
enum Handed {
    /// No app opens this type.
    NoApp,
    /// The hand-off came too long after the click.
    NotNow,
    Other(String),
}

/// Hands the file at `path` (read only) to the app that opens `mime`.
#[cfg(feature = "meoos")]
fn hand_file(path: &str, mime: &str) -> Result<(), Handed> {
    use crate::platform::meoos::{Verb, handoff_send_file};
    let file = std::fs::File::open(path).map_err(|e| Handed::Other(e.to_string()))?;
    match handoff_send_file(Verb::Open, mime, &file) {
        Ok(()) => Ok(()),
        Err(e) if e == -libc::ENOENT => Err(Handed::NoApp),
        Err(e) if e == -libc::EPERM => Err(Handed::NotNow),
        Err(e) if e == -libc::ENOSYS => Err(Handed::Other("this MeoOS cannot hand files to other apps yet".into())),
        Err(e) if e == -libc::EBUSY => Err(Handed::Other("the app is busy; try again".into())),
        Err(e) => Err(Handed::Other(format!("error {}", -e))),
    }
}

#[cfg(not(feature = "meoos"))]
fn hand_file(_path: &str, _mime: &str) -> Result<(), Handed> {
    Err(Handed::NoApp)
}

/// Set when the network permission is refused (Deny in the question or in Settings); cleared when an account
/// reaches its server again.
pub static NETWORK_DENIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub const NETWORK_NOT_ALLOWED: &str = "Mail may not use the network: allow it in Settings > Privacy";

fn network_denied(on: Option<bool>) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    if let Some(on) = on {
        NETWORK_DENIED.store(on, Relaxed);
    }
    NETWORK_DENIED.load(Relaxed)
}

/// Whether Mail may write in Downloads (asked once by the sandbox, then remembered).
fn downloads_allowed() -> bool {
    #[cfg(feature = "meoos")]
    return crate::platform::meoos::ask_permission(12);
    #[cfg(not(feature = "meoos"))]
    true
}

/// Hands an iCalendar file to Calendar (MeoOS hand-off, verb ADD) and says how it went, for the status bar.
#[cfg(feature = "meoos")]
fn hand_to_calendar(ics: &[u8]) -> String {
    use crate::platform::meoos::{Verb, handoff_send};
    match handoff_send(Verb::Add, "text/calendar", ics) {
        Ok(()) => String::new(),
        Err(e) if e == -libc::ENOENT => "No app here adds calendar events".into(),
        Err(e) if e == -libc::ENOSYS => "This MeoOS cannot hand files to Calendar yet".into(),
        Err(e) if e == -libc::EBUSY => "Calendar is busy; try again".into(),
        Err(e) => format!("Could not hand the event to Calendar (error {})", -e),
    }
}

#[cfg(not(feature = "meoos"))]
fn hand_to_calendar(_ics: &[u8]) -> String {
    "Calendar is only on MeoOS".into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn waiting_lines_follow_the_newest_check() {
        let mut w = Waiting::default();
        let first = w.ask();
        w.set(7, "Not sent yet: a".into(), first);
        assert_eq!(w.line().as_deref(), Some("Not sent yet: a"));
        // Discarded: a check asked afterwards no longer lists it.
        let after = w.ask();
        assert!(w.keep_only(&[], after));
        assert_eq!(w.line(), None);
        // A late answer of the first check does not bring it back.
        w.set(7, "Not sent yet: a".into(), first);
        assert_eq!(w.line(), None);

        // A check asked before send 8 was queued answers after a newer check found it: the line stays.
        let old = w.ask();
        let new = w.ask();
        w.set(8, "Not sent yet: b".into(), new);
        assert!(!w.keep_only(&[], old));
        assert_eq!(w.line().as_deref(), Some("Not sent yet: b"));

        // Sent again under the same action (queue_send reuses it): one line, not two.
        let again = w.ask();
        w.set(8, "Not sent yet: c".into(), again);
        assert_eq!(w.line().as_deref(), Some("Not sent yet: c"));
        w.set(9, "Not sent yet: d".into(), again);
        assert_eq!(w.line().as_deref(), Some("2 letters not sent yet"));

        // Ended: an older answer does not bring it back; a newer check (the letter queued again) does.
        assert!(w.end(8));
        w.set(8, "Not sent yet: c".into(), again);
        assert_eq!(w.lines.len(), 1);
        let later = w.ask();
        w.set(8, "Not sent yet: e".into(), later);
        assert_eq!(w.lines.len(), 2);
    }

    #[test]
    fn dates_read_as_the_design_writes_them() {
        let now = chrono::Local.with_ymd_and_hms(2026, 12, 27, 9, 26, 0).unwrap();
        let at = |d, h, m| chrono::Local.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap().timestamp_millis();
        assert_eq!(when(at(27, 9, 12), now), "09:12");
        assert_eq!(when(at(26, 18, 0), now), "Yesterday");
        assert_eq!(when(at(24, 8, 0), now), "24 Dec");
        let old = chrono::Local.with_ymd_and_hms(2025, 3, 1, 8, 0, 0).unwrap().timestamp_millis();
        assert_eq!(when(old, now), "1 Mar 2025");
    }

    #[test]
    fn sizes_and_initials() {
        assert_eq!(size(2048), "2.0K");
        assert_eq!(size(2_202_009), "2.1M");
        assert_eq!(initials("Lan Pham"), "LP");
        assert_eq!(initials("build"), "B");
    }
}
