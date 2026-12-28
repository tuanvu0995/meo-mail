//! The compose window: a new message, a reply or a forward. The draft is saved in the core as the user types
//! (after a pause), and Send queues it in the core's sending queue. A saved draft, or a letter that was not sent,
//! opens here again (`open_draft`).

use crate::core_bridge::Bridge;
use crate::ui::{ComposeWindow, Recipient, Suggestion};
use crate::ui::Attachment;
use flectar_mail_core::models::{Account, Address, DraftAttachmentIn, MessageDetail, QueueSendArgs, SaveDraftArgs};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    New,
    Reply,
    ReplyAll,
    Forward,
}

struct Draft {
    win: ComposeWindow,
    bridge: Bridge,
    accounts: Vec<Account>,
    kind: Kind,
    answers: Option<i64>,
    id: RefCell<Option<i64>>,
    /// Files sent with the letter: those of a forwarded message, or of a draft opened again.
    files: RefCell<Vec<DraftAttachmentIn>>,
    /// Bumped on every change; a save that finds it moved on is skipped.
    edits: RefCell<u64>,
    /// The window is closing and waits for its last save.
    closing: RefCell<bool>,
    /// The HTML of a draft opened again, and the text shown for it. Compose edits plain text only: the HTML is
    /// saved again as it was while the text is unchanged, and dropped (with a word) at the first edit.
    html: RefCell<Option<String>>,
    shown_text: String,
    /// The HTML was dropped at the first edit; every "saved" line says so.
    html_dropped: RefCell<bool>,
    timer: slint::Timer,
}

thread_local! {
    static OPEN: RefCell<Vec<Rc<Draft>>> = const { RefCell::new(Vec::new()) };
}

fn s(t: impl AsRef<str>) -> SharedString {
    t.as_ref().into()
}

/// `Re: ` or `Fwd: ` before a subject, once.
pub fn subject_for(kind: Kind, subject: &str) -> String {
    let lower = subject.to_ascii_lowercase();
    match kind {
        Kind::New => subject.to_string(),
        Kind::Reply | Kind::ReplyAll if lower.starts_with("re:") => subject.to_string(),
        Kind::Reply | Kind::ReplyAll => format!("Re: {subject}"),
        Kind::Forward if lower.starts_with("fwd:") || lower.starts_with("fw:") => subject.to_string(),
        Kind::Forward => format!("Fwd: {subject}"),
    }
}

/// Who a reply goes to: the Reply-To or the sender; for Reply all also everyone else, without my own addresses.
pub fn reply_to(kind: Kind, m: &MessageDetail, mine: &[String]) -> (Vec<Address>, Vec<Address>) {
    let is_mine = |a: &Address| mine.iter().any(|x| x.eq_ignore_ascii_case(&a.email));
    let mut to: Vec<Address> = if m.is_outgoing {
        m.to.clone()
    } else if m.reply_to.is_empty() {
        vec![m.from.clone()]
    } else {
        m.reply_to.clone()
    };
    let mut cc = Vec::new();
    if kind == Kind::ReplyAll {
        for a in m.to.iter().chain(m.cc.iter()) {
            if !is_mine(a) && !to.iter().any(|b| b.email.eq_ignore_ascii_case(&a.email)) {
                cc.push(a.clone());
            }
        }
    }
    to.retain(|a| !is_mine(a) || m.is_outgoing);
    (to, cc)
}

/// The quoted text under a reply or forward.
pub fn quote(kind: Kind, m: &MessageDetail, text: &str) -> String {
    let who = m.from.name.clone().unwrap_or_else(|| m.from.email.clone());
    let date = chrono::DateTime::from_timestamp_millis(m.date)
        .map(|d| d.with_timezone(&chrono::Local).format("%-d %b %Y, %H:%M").to_string())
        .unwrap_or_default();
    match kind {
        Kind::Forward => format!(
            "Forwarded message from {who} <{}>, {date}\nSubject: {}\n\n{}",
            m.from.email, m.subject, text.trim_end()
        ),
        _ => format!("{who} wrote on {date}:\n{}", text.trim_end()),
    }
}

/// Splits what was typed in a To or Cc field into an address, keeping a name if it was written `Name <addr>`.
pub fn parse_address(text: &str) -> Option<Address> {
    let t = text.trim().trim_end_matches([',', ';']).trim();
    if let (Some(a), Some(b)) = (t.find('<'), t.rfind('>')) {
        let email = t[a + 1..b].trim();
        let name = t[..a].trim().trim_matches('"').trim();
        return email.contains('@').then(|| Address {
            name: (!name.is_empty()).then(|| name.to_string()),
            email: email.to_string(),
        });
    }
    (t.contains('@') && !t.contains(' ')).then(|| Address { name: None, email: t.to_string() })
}

fn recipient(a: &Address) -> Recipient {
    Recipient { name: s(a.name.clone().unwrap_or_else(|| a.email.clone())), address: s(&a.email) }
}

fn addresses(m: &ModelRc<Recipient>) -> Vec<Address> {
    m.iter()
        .map(|r| Address {
            name: (r.name != r.address).then(|| r.name.to_string()),
            email: r.address.to_string(),
        })
        .collect()
}

fn people(v: Vec<Address>) -> ModelRc<Recipient> {
    ModelRc::new(VecModel::from(v.iter().map(recipient).collect::<Vec<_>>()))
}

thread_local! {
    /// Each account's plain-text signature (Accounts window), kept fresh by the main window.
    static SIGNATURES: RefCell<HashMap<i64, String>> = RefCell::new(HashMap::new());
}

/// The signatures Compose inserts into new letters, replies and forwards, by account.
pub fn set_signatures(signatures: HashMap<i64, String>) {
    SIGNATURES.with(|s| *s.borrow_mut() = signatures);
}

/// One account's signature changed in the Accounts window (empty: none).
pub fn set_signature(account: i64, text: String) {
    SIGNATURES.with(|s| {
        let mut s = s.borrow_mut();
        if text.is_empty() {
            s.remove(&account);
        } else {
            s.insert(account, text);
        }
    });
}

/// The body a new letter starts with for `account`: its signature under the standard "-- " line, or nothing.
fn signed_body(account: Option<&Account>) -> String {
    let sig = account.and_then(|a| SIGNATURES.with(|s| s.borrow().get(&a.id).cloned())).unwrap_or_default();
    flectar_mail_core::signatures::insert("", &sig)
}

/// Opens a compose window. `from` is the message answered or forwarded, with its plain text.
pub fn open(
    bridge: &Bridge,
    accounts: Vec<Account>,
    kind: Kind,
    from: Option<(MessageDetail, String)>,
    files: Vec<DraftAttachmentIn>,
) -> anyhow::Result<()> {
    if accounts.is_empty() {
        return Ok(());
    }
    let win = ComposeWindow::new()?;
    crate::theme::follow(&win);
    let mine: Vec<String> = accounts.iter().map(|a| a.email.clone()).collect();
    let mut account = 0;
    if let Some((m, text)) = &from {
        account = accounts.iter().position(|a| a.id == m.account_id).unwrap_or(0);
        win.set_subject(s(subject_for(kind, &m.subject)));
        win.set_quote(s(quote(kind, m, text)));
        if kind != Kind::Forward {
            let (to, cc) = reply_to(kind, m, &mine);
            win.set_to(people(to));
            win.set_cc(people(cc));
        } else {
            win.set_to(people(Vec::new()));
            win.set_cc(people(Vec::new()));
        }
        win.set_title_text(s(subject_for(kind, &m.subject)));
    } else {
        win.set_to(people(Vec::new()));
        win.set_cc(people(Vec::new()));
    }
    win.set_from_addresses(ModelRc::new(VecModel::from(mine.iter().map(s).collect::<Vec<_>>())));
    win.set_from_current(account as i32);
    // The signature is in the text, so the user sees it and can change it before sending.
    win.set_body(s(signed_body(accounts.get(account))));
    win.set_suggestions(ModelRc::new(VecModel::<Suggestion>::default()));
    win.set_status_left(s(""));
    let answers = from.as_ref().filter(|_| kind != Kind::New).map(|(m, _)| m.id);
    start(win, bridge, accounts, kind, answers, None, files, None)
}

/// Opens a saved draft in Compose again: one closed before, or a letter that was not sent (`note` says why).
pub fn open_draft(
    bridge: &Bridge,
    accounts: Vec<Account>,
    draft: SaveDraftArgs,
    note: Option<String>,
) -> anyhow::Result<()> {
    if accounts.is_empty() {
        return Ok(());
    }
    if let Some(id) = draft.draft_id {
        let open = OPEN.with(|o| o.borrow().iter().find(|d| *d.id.borrow() == Some(id)).cloned());
        if let Some(d) = open {
            if let Some(note) = note {
                d.win.set_status_left(s(note));
            }
            d.win.show()?;
            return Ok(());
        }
    }
    let win = ComposeWindow::new()?;
    crate::theme::follow(&win);
    let mine: Vec<String> = accounts.iter().map(|a| a.email.clone()).collect();
    let account = accounts.iter().position(|a| a.id == draft.account_id).unwrap_or(0);
    let kind = match draft.mode.as_str() {
        "reply" => Kind::Reply,
        "forward" => Kind::Forward,
        _ => Kind::New,
    };
    win.set_subject(s(&draft.subject));
    win.set_title_text(s(if draft.subject.is_empty() { "New message" } else { &draft.subject }));
    // The quote was saved inside the text; it stays there, as it was written. A draft written only in HTML (on
    // another device) shows its text.
    let html = draft.body_html.clone().filter(|h| !h.trim().is_empty());
    let text = match &html {
        Some(h) if draft.body_text.trim().is_empty() => flectar_mail_core::calendar::editor::html_plain_text(h),
        _ => draft.body_text.clone(),
    };
    win.set_body(s(text.trim_end()));
    win.set_quote(s(""));
    win.set_to(people(draft.to.clone()));
    win.set_cc(people(draft.cc.clone()));
    // Bcc has no line in the design; one is shown only for a draft that has Bcc, so it is never lost unseen. It
    // stays until the window closes (design thread, 27/12 22:19).
    win.set_show_bcc(!draft.bcc.is_empty());
    win.set_bcc(people(draft.bcc.clone()));
    win.set_from_addresses(ModelRc::new(VecModel::from(mine.iter().map(s).collect::<Vec<_>>())));
    win.set_from_current(account as i32);
    win.set_suggestions(ModelRc::new(VecModel::<Suggestion>::default()));
    win.set_status_left(s(note.unwrap_or_default()));
    start(win, bridge, accounts, kind, draft.in_reply_to_message_id, draft.draft_id, draft.attachments, html)
}

fn start(
    win: ComposeWindow,
    bridge: &Bridge,
    accounts: Vec<Account>,
    kind: Kind,
    answers: Option<i64>,
    id: Option<i64>,
    files: Vec<DraftAttachmentIn>,
    html: Option<String>,
) -> anyhow::Result<()> {
    let draft = Rc::new(Draft {
        win: win.clone_strong(),
        bridge: bridge.clone(),
        accounts,
        kind,
        answers,
        id: RefCell::new(id),
        files: RefCell::new(files),
        edits: RefCell::new(0),
        closing: RefCell::new(false),
        shown_text: win.get_body().to_string(),
        html: RefCell::new(html),
        html_dropped: RefCell::new(false),
        timer: slint::Timer::default(),
    });
    show_files(&draft);
    connect(&draft);
    OPEN.with(|o| o.borrow_mut().push(draft));
    win.show()?;
    Ok(())
}

/// The files of the letter as chips; a click on one takes it off.
fn show_files(d: &Draft) {
    let rows: Vec<Attachment> = d
        .files
        .borrow()
        .iter()
        .enumerate()
        .map(|(i, f)| Attachment {
            name: s(&f.filename),
            size: s(std::fs::metadata(&f.file_path).map(|m| crate::mail::size(m.len() as i64)).unwrap_or_default()),
            key: s(i.to_string()),
            ..Default::default()
        })
        .collect();
    d.win.set_attachments(ModelRc::new(VecModel::from(rows)));
}

fn close(d: &Rc<Draft>) {
    let _ = d.win.hide();
    OPEN.with(|o| o.borrow_mut().retain(|x| !Rc::ptr_eq(x, d)));
}

fn args(d: &Draft) -> SaveDraftArgs {
    let w = &d.win;
    let account = &d.accounts[(w.get_from_current().max(0) as usize).min(d.accounts.len() - 1)];
    let mut body = w.get_body().to_string();
    let quote = w.get_quote();
    if !quote.is_empty() {
        let quoted: Vec<String> = quote.lines().map(|l| format!("> {l}")).collect();
        body = format!("{}\n\n{}\n", body.trim_end(), quoted.join("\n"));
    }
    SaveDraftArgs {
        draft_id: *d.id.borrow(),
        account_id: account.id,
        from: None,
        to: addresses(&w.get_to()),
        cc: addresses(&w.get_cc()),
        bcc: addresses(&w.get_bcc()),
        subject: w.get_subject().to_string(),
        body_text: body,
        body_html: d.html.borrow().clone(),
        mode: match d.kind {
            Kind::New => "new",
            Kind::Reply | Kind::ReplyAll => "reply",
            Kind::Forward => "forward",
        }
        .into(),
        in_reply_to_message_id: if d.kind == Kind::Forward { None } else { d.answers },
        in_reply_to_header: None,
        attachments: d.files.borrow().clone(),
        request_read_receipt: false,
        importance: Default::default(),
    }
}

/// Saves the draft now; `then` runs on the UI thread with the draft's id.
fn save(d: &Rc<Draft>, then: impl FnOnce(&Rc<Draft>, i64) + 'static) {
    let a = args(d);
    let edit = *d.edits.borrow();
    let weak = Rc::downgrade(d);
    d.bridge.run(
        move |core| async move { Ok::<i64, anyhow::Error>(core.save_draft(a).await?) },
        move |r: anyhow::Result<i64>| {
            let Some(d) = weak.upgrade() else { return };
            match r {
                Ok(id) => {
                    *d.id.borrow_mut() = Some(id);
                    if *d.edits.borrow() == edit {
                        let at = chrono::Local::now().format("%H:%M");
                        let how = if *d.html_dropped.borrow() { " as text (its HTML is not kept)" } else { "" };
                        d.win.set_status_left(s(format!("Draft saved {at}{how}")));
                    }
                    then(&d, id);
                }
                Err(e) => {
                    d.win.set_sending(false);
                    *d.closing.borrow_mut() = false;
                    d.win.set_status_left(s(format!("Not saved: {e}")));
                }
            }
        },
    );
}

const HTML_DROPPED: &str = "This draft was written in HTML. Compose edits text only, so it is saved as text now";

fn changed(d: &Rc<Draft>) {
    *d.edits.borrow_mut() += 1;
    if d.html.borrow().is_some() && d.win.get_body() != d.shown_text.as_str() {
        *d.html.borrow_mut() = None;
        *d.html_dropped.borrow_mut() = true;
        d.win.set_status_left(s(HTML_DROPPED));
    }
    let weak = Rc::downgrade(d);
    d.timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_secs(2), move || {
        if let Some(d) = weak.upgrade() {
            save(&d, |_, _| {});
        }
    });
}

fn line(w: &ComposeWindow, which: i32) -> ModelRc<Recipient> {
    match which {
        0 => w.get_to(),
        1 => w.get_cc(),
        _ => w.get_bcc(),
    }
}

fn set_line(w: &ComposeWindow, which: i32, m: Vec<Recipient>) {
    let m = ModelRc::new(VecModel::from(m));
    match which {
        0 => w.set_to(m),
        1 => w.set_cc(m),
        _ => w.set_bcc(m),
    }
}

fn add_person(d: &Rc<Draft>, which: i32, a: Address) {
    let w = &d.win;
    let mut v: Vec<Recipient> = line(w, which).iter().collect();
    if !v.iter().any(|r| r.address.eq_ignore_ascii_case(&a.email)) {
        v.push(recipient(&a));
    }
    set_line(w, which, v);
    if which == 0 { w.set_to_typing(s("")) } else { w.set_cc_typing(s("")) }
    w.set_suggestions(ModelRc::new(VecModel::<Suggestion>::default()));
    changed(d);
}

fn connect(d: &Rc<Draft>) {
    let w = &d.win;
    let weak = Rc::downgrade(d);
    w.on_changed(move || {
        if let Some(d) = weak.upgrade() {
            changed(&d);
        }
    });
    let weak = Rc::downgrade(d);
    w.on_typed(move |which, text| {
        let Some(d) = weak.upgrade() else { return };
        let text = text.to_string();
        if text.ends_with([',', ';', ' ']) {
            if let Some(a) = parse_address(&text) {
                add_person(&d, which, a);
                return;
            }
        }
        d.win.set_suggest_line(which);
        if text.trim().len() < 2 {
            d.win.set_suggestions(ModelRc::new(VecModel::<Suggestion>::default()));
            return;
        }
        let mut found = crate::contacts::suggest(&text, 6);
        let weak = Rc::downgrade(&d);
        let query = text.clone();
        d.bridge.run(
            move |core| async move { Ok::<_, anyhow::Error>(core.suggest_contacts(query, 6).await?) },
            move |r: anyhow::Result<Vec<flectar_mail_core::models::ContactSuggestion>>| {
                let Some(d) = weak.upgrade() else { return };
                let now = if which == 0 { d.win.get_to_typing() } else { d.win.get_cc_typing() };
                if now.as_str() != text {
                    return;
                }
                for c in r.unwrap_or_default() {
                    if found.len() < 6 && !found.iter().any(|f: &Address| f.email.eq_ignore_ascii_case(&c.email)) {
                        found.push(Address { name: c.name, email: c.email });
                    }
                }
                let rows: Vec<Suggestion> = found
                    .iter()
                    .map(|a| Suggestion {
                        name: s(a.name.clone().unwrap_or_else(|| a.email.clone())),
                        address: s(&a.email),
                    })
                    .collect();
                d.win.set_suggestion_current(if rows.is_empty() { -1 } else { 0 });
                d.win.set_suggestions(ModelRc::new(VecModel::from(rows)));
            },
        );
    });
    let weak = Rc::downgrade(d);
    w.on_commit(move |which, text| {
        let Some(d) = weak.upgrade() else { return };
        let sugg = d.win.get_suggestions();
        let cur = d.win.get_suggestion_current();
        if let (true, Some(row)) = (cur >= 0, sugg.row_data(cur.max(0) as usize)) {
            let name = (row.name != row.address).then(|| row.name.to_string());
            add_person(&d, which, Address { name, email: row.address.to_string() });
        } else if let Some(a) = parse_address(&text) {
            add_person(&d, which, a);
        }
    });
    let weak = Rc::downgrade(d);
    w.on_pick_suggestion(move |i| {
        let Some(d) = weak.upgrade() else { return };
        if let Some(row) = d.win.get_suggestions().row_data(i.max(0) as usize) {
            let name = (row.name != row.address).then(|| row.name.to_string());
            let which = d.win.get_suggest_line();
            add_person(&d, which, Address { name, email: row.address.to_string() });
        }
    });
    let weak = Rc::downgrade(d);
    w.on_remove(move |which, i| {
        let Some(d) = weak.upgrade() else { return };
        let mut v: Vec<Recipient> = line(&d.win, which).iter().collect();
        if (i as usize) < v.len() {
            v.remove(i as usize);
        }
        set_line(&d.win, which, v);
        changed(&d);
    });
    let weak = Rc::downgrade(d);
    w.on_pick_from(move || {
        let Some(d) = weak.upgrade() else { return };
        let n = d.accounts.len() as i32;
        let before = d.win.get_from_current();
        let after = (before + 1) % n.max(1);
        d.win.set_from_current(after);
        // A body that is still only the old account's signature gets the new one's.
        if d.win.get_body().as_str() == signed_body(d.accounts.get(before as usize)) {
            d.win.set_body(s(signed_body(d.accounts.get(after as usize))));
        }
        changed(&d);
    });
    let weak = Rc::downgrade(d);
    w.on_attach(move || {
        // MeoOS has no file chooser for installed apps yet (docs/architecture.md).
        if let Some(d) = weak.upgrade() {
            d.win.set_status_left(s("No file chooser on MeoOS yet"));
        }
    });
    let weak = Rc::downgrade(d);
    w.on_discard(move || {
        let Some(d) = weak.upgrade() else { return };
        d.timer.stop();
        if let Some(id) = *d.id.borrow() {
            d.bridge.run(
                move |core| async move { Ok::<_, anyhow::Error>(core.delete_draft(id).await?) },
                |_| crate::mail::sends_changed(),
            );
        }
        close(&d);
    });
    let weak = Rc::downgrade(d);
    w.on_send(move || {
        let Some(d) = weak.upgrade() else { return };
        // A name still being typed in To or Cc is taken as an address; text that is not one stops the send, so
        // the letter never goes without a recipient the user meant.
        for which in [0, 1] {
            let typing = if which == 0 { d.win.get_to_typing() } else { d.win.get_cc_typing() };
            if typing.trim().is_empty() {
                continue;
            }
            match parse_address(&typing) {
                Some(a) => add_person(&d, which, a),
                None => {
                    let field = if which == 0 { "To" } else { "Cc" };
                    d.win.set_status_left(s(format!("Not sent: \"{}\" in {field} is not an address", typing.trim())));
                    return;
                }
            }
        }
        if d.win.get_to().row_count() == 0 && d.win.get_cc().row_count() == 0 && d.win.get_bcc().row_count() == 0 {
            d.win.set_status_left(s("No recipient"));
            return;
        }
        d.timer.stop();
        d.win.set_sending(true);
        save(&d, |d, id| {
            let weak = Rc::downgrade(d);
            d.bridge.run(
                move |core| async move {
                    Ok::<_, anyhow::Error>(
                        core.queue_send(QueueSendArgs { draft_id: id, send_at: None, remind_at: None }).await?,
                    )
                },
                move |r: anyhow::Result<flectar_mail_core::models::QueueSendResult>| {
                    let Some(d) = weak.upgrade() else { return };
                    match r {
                        Ok(_) => {
                            crate::mail::sends_changed();
                            close(&d);
                        }
                        Err(e) => {
                            d.win.set_sending(false);
                            d.win.set_status_left(s(format!("Not sent: {e}")));
                        }
                    }
                },
            );
        });
    });
    let weak = Rc::downgrade(d);
    w.window().on_close_requested(move || {
        let Some(d) = weak.upgrade() else { return slint::CloseRequestResponse::HideWindow };
        // Changed since it was opened, and not on its way out: the window stays until the draft is saved, so
        // closing it, Quit, logging out or switching off loses no text. A save that fails keeps it open.
        // While a send is being queued the window stays: it closes when the letter is safely queued, or shows why
        // it was not.
        if d.win.get_sending() {
            d.win.set_status_left(s("Sending... the window closes when the letter is queued"));
            return slint::CloseRequestResponse::KeepWindowShown;
        }
        if *d.edits.borrow() > 0 && !*d.closing.borrow() {
            d.timer.stop();
            *d.closing.borrow_mut() = true;
            d.win.set_status_left(s("Saving the draft..."));
            save(&d, |d, _| close(d));
            return slint::CloseRequestResponse::KeepWindowShown;
        }
        if *d.closing.borrow() {
            return slint::CloseRequestResponse::KeepWindowShown;
        }
        OPEN.with(|o| o.borrow_mut().retain(|x| !Rc::ptr_eq(x, &d)));
        slint::CloseRequestResponse::HideWindow
    });
    let weak = Rc::downgrade(d);
    w.on_remove_attachment(move |key| {
        let Some(d) = weak.upgrade() else { return };
        let Ok(i) = key.parse::<usize>() else { return };
        if i < d.files.borrow().len() {
            d.files.borrow_mut().remove(i);
            show_files(&d);
            changed(&d);
        }
    });
    let weak = w.as_weak();
    crate::menus::declare(w.window(), &crate::menus::compose_window(), move |act| {
        let Some(w) = weak.upgrade() else { return };
        match act {
            crate::menus::Act::Send => w.invoke_send(),
            crate::menus::Act::Attach => w.invoke_attach(),
            crate::menus::Act::Discard => w.invoke_discard(),
            other => {
                crate::menus::common(w.window(), other);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subjects_get_one_prefix() {
        assert_eq!(subject_for(Kind::Reply, "Photos"), "Re: Photos");
        assert_eq!(subject_for(Kind::ReplyAll, "RE: Photos"), "RE: Photos");
        assert_eq!(subject_for(Kind::Forward, "Photos"), "Fwd: Photos");
    }

    #[test]
    fn typed_addresses() {
        let a = parse_address("Lan Pham <lan@example.net>,").unwrap();
        assert_eq!(a.name.as_deref(), Some("Lan Pham"));
        assert_eq!(a.email, "lan@example.net");
        assert_eq!(parse_address("minh@example.net").unwrap().name, None);
        assert!(parse_address("Minh").is_none());
    }
}
