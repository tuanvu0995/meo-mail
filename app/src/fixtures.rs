//! The sample mail of the design boards, for the pictures of the design check and for tests. Never shown to a
//! user: Mail shows only what the core holds.

use crate::ui::*;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

fn s(t: &str) -> SharedString {
    t.into()
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

pub fn side() -> ModelRc<SideRow> {
    let folder = |name: &str, icon: &str, tile: i32, count: &str| SideRow {
        kind: 0,
        name: s(name),
        icon: s(icon),
        tile,
        count: s(count),
        key: s(name),
    };
    let head = |name: &str| SideRow { kind: 1, name: s(name), ..Default::default() };
    let sep = SideRow { kind: 2, ..Default::default() };
    let account = |v: &mut Vec<SideRow>, addr: &str, inbox: &str, drafts: &str| {
        v.push(head(addr));
        v.push(folder("Inbox", "inbox", 5, inbox));
        v.push(folder("Sent", "sent", 1, ""));
        v.push(folder("Drafts", "draft", 2, drafts));
        v.push(folder("Archive", "archive", 4, ""));
        v.push(folder("Junk", "junk", 0, ""));
        v.push(folder("Trash", "bin", 5, ""));
    };
    let mut v = vec![folder("All inboxes", "inbox", 0, "5"), folder("Starred", "star", 2, ""), sep.clone()];
    account(&mut v, "meo@example.com", "3", "");
    v.push(sep);
    account(&mut v, "work@example.org", "2", "");
    model(v)
}

pub fn messages() -> ModelRc<MessageRow> {
    let row = |sender: &str, when: &str, subject: &str, preview: &str, unread: bool, mark: &str| MessageRow {
        sender: s(sender),
        when: s(when),
        subject: s(subject),
        preview: s(preview),
        unread,
        mark: s(mark),
        key: s(subject),
    };
    model(vec![
        row("Mina Tran", "09:12", "Design review on Monday", "Invitation: Mon 28 Dec, 10:00, Room 2", true, "clip"),
        row("Lan Pham", "08:47", "Photos from the lake", "Here are the three I liked best.", true, "clip"),
        row("Build server", "07:30", "Nightly build passed", "214 tests, 0 failed.", true, ""),
        row("Minh Le", "Yesterday", "Re: USB boot on the PC", "It boots now. The log is attached.", false, "clip"),
        row("City Library", "Yesterday", "Your books are due soon", "Two books are due on 31 December.", false, ""),
        row("Hoa Nguyen", "24 Dec", "Lunch next week?", "Tuesday or Thursday both work for me.", false, "star"),
        row("Package mirror", "23 Dec", "Weekly summary", "18 updates were published.", false, ""),
        row("Mina Tran", "22 Dec", "Release checklist", "I added two items at the end.", false, ""),
    ])
}

fn attachment(name: &str, size: &str) -> Attachment {
    Attachment { name: s(name), size: s(size), key: s(name), ..Default::default() }
}

pub fn photos() -> Reader {
    Reader {
        shown: true,
        subject: s("Photos from the lake"),
        sender: s("Lan Pham"),
        address: s("lan@example.net"),
        to: s("meo@example.com"),
        when: s("08:47"),
        initials: s("LP"),
        tile: 1,
        paragraphs: model(vec![
            s("Hi Meo,"),
            s("Here are the three I liked best from Sunday. The light on the water was better in the evening, so I kept only those."),
            s("Lan"),
        ]),
        attachments: model(vec![
            attachment("lake-01.jpg", "2.1M"),
            attachment("lake-02.jpg", "1.8M"),
            attachment("lake-03.jpg", "2.4M"),
        ]),
        invitation: Invitation::default(),
    }
}

pub fn invite() -> Reader {
    Reader {
        shown: true,
        subject: s("Design review on Monday"),
        sender: s("Mina Tran"),
        address: s("mina@example.org"),
        to: s("work@example.org"),
        when: s("09:12"),
        initials: s("MT"),
        tile: 0,
        paragraphs: model(vec![
            s("Hello,"),
            s("Can we look at the new Mail screens on Monday? Bring notes on the message list and the compose window."),
            s("Mina"),
        ]),
        attachments: model(vec![attachment("invite.ics", "2.0K")]),
        invitation: Invitation {
            shown: true,
            title: s("Design review"),
            when: s("Mon 28 Dec, 10:00 to 11:00, Room 2"),
            answered: s(""),
        },
    }
}

pub fn fill_main(w: &MailWindow, board: &str) {
    w.set_side(side());
    w.set_side_current(0);
    w.set_messages(messages());
    if board == "invite" {
        w.set_message_current(0);
        w.set_reader(invite());
    } else if board == "scroll" {
        w.set_message_current(0);
        let mut r = invite();
        r.invitation.answered = s("tentative");
        w.set_reader(r);
    } else if board == "long" {
        w.set_message_current(1);
        w.set_reader(Reader {
            subject: s("Photos from the lake, the walk back through the pine wood and the long evening at the boat house"),
            to: s("meo@example.com, Minh Le <minh@example.net>, Mina Tran <mina@example.org>, Hoa Nguyen <hoa@example.com>, City Library <books@library.example>"),
            ..photos()
        });
    } else if board == "files" || board == "files-fail" {
        // Five files, one with a long name; the program note, or a failed save (design 28/12 01:19).
        w.set_message_current(1);
        w.set_reader(Reader {
            attachments: model(vec![
                attachment("notes.txt", "16B"),
                attachment("notes.txt", "16B"),
                attachment("A very long name for the travel plan of the whole team in the spring.pdf", "1.4K"),
                attachment("photogpj.sh", "24B"),
                attachment("tool.c3pkg", "24B"),
            ]),
            ..photos()
        });
        if board == "files" {
            w.set_attach_note(s("Mail does not open programs."));
            w.set_attach_action(s("Save"));
        } else {
            w.set_attach_note(s("Not saved: the disk is full."));
            w.set_attach_warn(true);
            w.set_attach_action(s("Try again"));
        }
    } else {
        w.set_message_current(1);
        w.set_reader(photos());
    }
    // As Mail does: the chips are placed for the width they get.
    let weak = w.as_weak();
    let full: Vec<Attachment> = w.get_reader().attachments.iter().collect();
    w.on_files_width(move |width| {
        let Some(w) = weak.upgrade() else { return };
        if width <= 0.0 {
            return;
        }
        let mut r = w.get_reader();
        let mut files = full.clone();
        let named: Vec<(String, String)> = files.iter().map(|f| (f.name.to_string(), f.size.to_string())).collect();
        let lay = crate::attachments::lay_chips(&named, width as i32);
        for (f, (x, y, cw, shown)) in files.iter_mut().zip(lay.chips) {
            (f.x, f.y, f.w, f.name) = (x as f32, y as f32, cw as f32, s(&shown));
        }
        w.set_chip_rows(lay.rows);
        w.set_save_shown(lay.save.is_some());
        if let Some((x, y)) = lay.save {
            w.set_save_x(x as f32);
            w.set_save_y(y as f32);
        }
        r.attachments = model(files);
        w.set_reader(r);
    });
    w.set_status_left(s(if board == "files" { "Saved as tool (2).c3pkg" } else { "5 unread" }));
    w.set_status_right(s("Synced 09:14"));
}

pub fn fill_compose(w: &ComposeWindow) {
    w.set_from_addresses(model(vec![s("meo@example.com")]));
    w.set_to(model(vec![Recipient { name: s("Lan Pham"), address: s("lan@example.net") }]));
    w.set_to_typing(s("min"));
    w.set_subject(s("Re: Photos from the lake"));
    w.set_body(s("Hi Lan,\n\nThese are lovely. I would take the second one.\n\nMeo"));
    w.set_quote(s("On 27 Dec 08:47, Lan Pham wrote:\nHere are the three I liked best from Sunday."));
    w.set_suggestions(model(vec![
        Suggestion { name: s("Minh Le"), address: s("minh@example.net") },
        Suggestion { name: s("Mina Tran"), address: s("mina@example.org") },
    ]));
    w.set_suggestion_current(0);
    w.set_attachments(model(vec![crate::ui::Attachment { name: s("route.pdf"), size: s("240K"), key: s("1"), ..Default::default() }]));
    w.set_status_left(s("Draft saved 09:21"));
}

pub fn fill_accounts(w: &AccountsWin) {
    let a = |address: &str, kind: &str, name: &str| AccountRow {
        address: s(address),
        kind: s(kind),
        name: s(name),
        signature: s("Sent from MeoOS"),
        check: 0,
        remote_images: 0,
        notifications: 0,
        key: s(address),
    };
    w.set_accounts(model(vec![a("meo@example.com", "IMAP", "Meo"), a("work@example.org", "JMAP", "Meo")]));
}
