//! The main window's behaviour: what the core holds turned into rows, and the user's actions into core calls.

use crate::core_bridge::Bridge;
use crate::{accounts, compose};
use crate::ui::*;
use flectar_mail_core::events::CoreEvent;
use flectar_mail_core::models::*;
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
    threads: Vec<ThreadSummary>,
    next: Option<ThreadCursor>,
    loading: bool,
    /// The message shown, for Reply and Forward.
    shown: Option<MessageDetail>,
    /// The calendar file (iCalendar text) the message shown carries, for Add to Calendar.
    calendar: Option<Vec<u8>>,
    accounts: Vec<Account>,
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
                Act::Reply => w.invoke_reply(),
                Act::ReplyAll => w.invoke_reply_all(),
                Act::Forward => w.invoke_forward(),
                Act::MarkUnread => w.invoke_mark_unread(),
                Act::Archive => w.invoke_archive(),
                Act::Trash => w.invoke_trash(),
                Act::AddToCalendar => w.invoke_add_to_calendar(),
                other => {
                    crate::menus::common(w.window(), other);
                }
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
        let done = self.later(|m: &Rc<Mail>, r: anyhow::Result<(Vec<Account>, Vec<FolderInfo>)>| match r {
            Ok((accounts, folders)) => m.show_folders(accounts, folders),
            Err(e) => m.window.set_status_left(s(format!("{e}"))),
        });
        self.bridge.run(
            |core| async move {
                let accounts = core.list_accounts().await?;
                let folders = core.list_shown_folders(None).await?;
                Ok((accounts, folders))
            },
            done,
        );
    }

    fn show_folders(self: &Rc<Self>, accounts: Vec<Account>, folders: Vec<FolderInfo>) {
        self.window.set_has_accounts(!accounts.is_empty());
        let mut rows = vec![
            SideRow { kind: 0, name: s("All inboxes"), icon: s("inbox"), tile: 0, ..Default::default() },
            SideRow { kind: 0, name: s("Starred"), icon: s("star"), tile: 2, ..Default::default() },
        ];
        let mut places = vec![Place::AllInboxes, Place::Starred];
        for a in &accounts {
            rows.push(SideRow { kind: 2, ..Default::default() });
            places.push(Place::AllInboxes);
            rows.push(SideRow { kind: 1, name: s(&a.email), ..Default::default() });
            places.push(Place::AllInboxes);
            let mut mine: Vec<&FolderInfo> = folders.iter().filter(|f| f.account_id == a.id && f.selectable).collect();
            mine.sort_by_key(|f| (role_rank(f.role.as_deref()), f.display_name.to_lowercase()));
            for f in mine {
                let (icon, tile) = role_icon(f.role.as_deref().unwrap_or(""));
                rows.push(SideRow {
                    kind: 0,
                    name: s(&f.display_name),
                    icon: s(icon),
                    tile,
                    count: s(""),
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
        }
        self.open_place(current);
    }

    fn open_place(self: &Rc<Self>, index: usize) {
        let place = self.state.borrow().places.get(index).cloned().unwrap_or(Place::AllInboxes);
        {
            let mut st = self.state.borrow_mut();
            st.place = Some(place.clone());
            st.threads.clear();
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
            let first = st.threads.is_empty();
            if st.loading || (!first && st.next.is_none()) {
                return;
            }
            st.loading = true;
            (st.place.clone().unwrap_or(Place::AllInboxes), st.next)
        };
        let done = self.later(move |m: &Rc<Mail>, r: anyhow::Result<ThreadPage>| {
            m.state.borrow_mut().loading = false;
            match r {
                Ok(page) => m.add_page(page),
                Err(e) => m.window.set_status_left(s(format!("{e}"))),
            }
        });
        self.bridge.run(
            move |core| async move {
                let page = (cursor, PAGE);
                Ok(match place {
                    Place::AllInboxes => core.list_threads(View::Inbox, None, None, None, None, page).await?,
                    Place::Starred => core.list_threads(View::Starred, None, None, None, None, page).await?,
                    Place::Folder { account, folder } => {
                        core.list_threads(View::All, None, Some(account), None, Some(folder), page).await?
                    }
                })
            },
            done,
        );
    }

    fn add_page(self: &Rc<Self>, page: ThreadPage) {
        let now = chrono::Local::now();
        let mut st = self.state.borrow_mut();
        st.next = page.next_cursor;
        st.threads.extend(page.threads);
        let rows: Vec<MessageRow> = st
            .threads
            .iter()
            .map(|t| MessageRow {
                sender: s(t.participants.first().map(display).unwrap_or_default()),
                subject: s(if t.subject.is_empty() { "(no subject)" } else { &t.subject }),
                preview: s(t.snippet.replace(['\n', '\r'], " ")),
                when: s(when(t.last_message_at, now)),
                unread: t.unread_count > 0,
                mark: s(if t.has_attachments { "clip" } else if t.is_starred { "star" } else { "" }),
                key: s(t.id.to_string()),
            })
            .collect();
        let unread = st.threads.iter().filter(|t| t.unread_count > 0).count();
        drop(st);
        self.window.set_messages(model(rows));
        self.window.set_status_left(s(if unread == 0 { String::new() } else { format!("{unread} unread") }));
    }

    fn open_thread(self: &Rc<Self>, index: usize) {
        let Some(thread) = self.state.borrow().threads.get(index).cloned() else { return };
        type Loaded = (ThreadDetail, Option<(InvitationCard, Option<Vec<u8>>)>);
        let done = self.later(move |m: &Rc<Mail>, r: anyhow::Result<Loaded>| match r {
            Ok((detail, invitation)) => m.show_thread(detail, invitation),
            Err(e) => m.window.set_status_left(s(format!("{e}"))),
        });
        self.bridge.run(
            move |core| async move {
                let detail = core.get_thread(thread.id).await?;
                let mut detail = detail;
                if let Some(last) = detail.messages.last() {
                    let full = core.get_body(last.id).await?;
                    *detail.messages.last_mut().unwrap() = full;
                }
                if thread.unread_count > 0 {
                    let _ = core
                        .perform_action(PerformActionArgs {
                            kind: ActionKind::MarkRead,
                            target: ActionTarget::Threads(vec![thread.id]),
                            params: None,
                        })
                        .await;
                }
                let invitation = match detail.messages.last() {
                    Some(last) => invitation_of(&core, last).await,
                    None => None,
                };
                Ok((detail, invitation))
            },
            done,
        );
    }

    fn show_thread(self: &Rc<Self>, detail: ThreadDetail, invitation: Option<(InvitationCard, Option<Vec<u8>>)>) {
        let Some(msg) = detail.messages.last().cloned() else { return };
        let now = chrono::Local::now();
        let to: Vec<String> = msg.to.iter().map(|a| a.email.clone()).collect();
        let name = display(&msg.from);
        let files: Vec<Attachment> = msg
            .attachments
            .iter()
            .filter(|a| !a.in_body)
            .map(|a| Attachment {
                name: s(a.filename.clone().unwrap_or_else(|| "attachment".into())),
                size: s(a.size.map(size).unwrap_or_default()),
                key: s(a.id.to_string()),
            })
            .collect();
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
        self.state.borrow().threads.get(i as usize).map(|t| t.id)
    }

    fn act(self: &Rc<Self>, kind: ActionKind) {
        let Some(id) = self.selected_thread() else { return };
        let done = self.later(|m: &Rc<Mail>, r: anyhow::Result<ActionResult>| {
            if let Err(e) = r {
                m.window.set_status_left(s(format!("{e}")));
            }
            let place = m.window.get_side_current() as usize;
            m.open_place(place);
        });
        self.bridge.run(
            move |core| async move {
                Ok(core
                    .perform_action(PerformActionArgs { kind, target: ActionTarget::Threads(vec![id]), params: None })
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
        let done = self.later(|m: &Rc<Mail>, r: anyhow::Result<Vec<ThreadSummary>>| match r {
            Ok(threads) => {
                {
                    let mut st = m.state.borrow_mut();
                    st.threads.clear();
                    st.next = None;
                }
                m.window.set_message_current(-1);
                m.window.set_reader(Reader::default());
                m.add_page(ThreadPage { threads, next_cursor: None });
            }
            Err(e) => m.window.set_status_left(s(format!("{e}"))),
        });
        self.bridge.run(
            move |core| async move { Ok(core.search(text, None, 100).await?) },
            done,
        );
    }

    fn on_event(self: &Rc<Self>, event: CoreEvent) {
        match event {
            CoreEvent::MailNew { .. } | CoreEvent::MailUpdated { .. } => {
                let st = self.state.borrow();
                let reload = st.threads.len() <= PAGE as usize;
                drop(st);
                if reload {
                    let place = self.window.get_side_current() as usize;
                    let shown = self.window.get_message_current();
                    if shown < 0 {
                        self.open_place(place);
                    }
                }
                self.window.set_status_right(s(format!("Synced {}", chrono::Local::now().format("%H:%M"))));
            }
            CoreEvent::AccountState { sync_error: Some(e), .. } => self.window.set_status_right(s(e)),
            CoreEvent::AccountState { .. } => {}
            _ => {}
        }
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
        if let Err(e) = compose::open(&self.bridge, self.accounts(), kind, from) {
            eprintln!("meo-mail: compose: {e:#}");
        }
    }

    fn add_account(self: &Rc<Self>) {
        let me = self.weak();
        let opened = accounts::open(&self.bridge, move || {
            if let Some(m) = me.upgrade() {
                m.refresh();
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
        answered: s(card.my_answer.clone().unwrap_or_default()),
    }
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
