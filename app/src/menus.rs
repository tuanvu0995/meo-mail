//! The menus of Mail's windows, which MeoOS shows in the top bar (design: the Message menu of the invitation
//! board; TASK.md: the system adds "Close window" and "Quit" to File, "Full screen" (F11) is in View, Help has
//! "Keyboard shortcuts" then "About Mail"). Shortcut texts are shown only; the keys of the items marked `key`
//! are caught by the platform, the others (Copy, Paste) go to the text field as typed.

/// What an item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "meoos"), allow(dead_code))]
pub enum Act {
    NewMessage,
    AddAccount,
    Accounts,
    /// Typed into the focused field: Undo, Cut, Copy and the like.
    Type(&'static str),
    FullScreen,
    Reply,
    ReplyAll,
    Forward,
    AddToCalendar,
    AddSenderToContacts,
    MarkUnread,
    Archive,
    Junk,
    Trash,
    Send,
    Attach,
    Discard,
    Shortcuts,
    About,
}

pub enum Line {
    Menu(&'static str),
    Item { label: &'static str, keys: &'static str, act: Act, key: bool, dimmed: bool },
    Sep,
}

fn item(label: &'static str, keys: &'static str, act: Act) -> Line {
    Line::Item { label, keys, act, key: !keys.is_empty() && !matches!(act, Act::Type(_)), dimmed: false }
}

fn edit() -> Vec<Line> {
    vec![
        Line::Menu("Edit"),
        item("Undo", "Ctrl+Z", Act::Type("Ctrl+Z")),
        item("Redo", "Ctrl+Shift+Z", Act::Type("Ctrl+Shift+Z")),
        Line::Sep,
        item("Cut", "Ctrl+X", Act::Type("Ctrl+X")),
        item("Copy", "Ctrl+C", Act::Type("Ctrl+C")),
        item("Paste", "Ctrl+V", Act::Type("Ctrl+V")),
        Line::Sep,
        item("Select all", "Ctrl+A", Act::Type("Ctrl+A")),
    ]
}

fn tail() -> Vec<Line> {
    vec![
        Line::Menu("View"),
        item("Full screen", "F11", Act::FullScreen),
        Line::Menu("Help"),
        item("Keyboard shortcuts", "", Act::Shortcuts),
        item("About Mail", "", Act::About),
    ]
}

/// The main window's menus. `handoff`: the Calendar and Contacts apps can be reached; until then their items
/// are shown dimmed rather than doing nothing.
pub fn main_window(handoff: bool) -> Vec<Line> {
    let mut lines = vec![
        Line::Menu("File"),
        item("New message", "Ctrl+N", Act::NewMessage),
        item("Add account", "", Act::AddAccount),
        item("Accounts", "", Act::Accounts),
    ];
    lines.extend(edit());
    lines.extend(tail().into_iter().take(2));
    lines.extend([
        Line::Menu("Message"),
        item("Reply", "Ctrl+R", Act::Reply),
        item("Reply all", "Ctrl+Shift+R", Act::ReplyAll),
        item("Forward", "Ctrl+Shift+F", Act::Forward),
        Line::Sep,
        Line::Item { label: "Add to Calendar", keys: "", act: Act::AddToCalendar, key: false, dimmed: !handoff },
        Line::Item { label: "Add sender to Contacts", keys: "", act: Act::AddSenderToContacts, key: false, dimmed: !handoff },
        Line::Sep,
        item("Mark as unread", "Ctrl+U", Act::MarkUnread),
        item("Archive", "Ctrl+E", Act::Archive),
        Line::Item { label: "Move to Junk", keys: "", act: Act::Junk, key: false, dimmed: false },
        Line::Item { label: "Move to Trash", keys: "Del", act: Act::Trash, key: false, dimmed: false },
    ]);
    lines.extend(tail().into_iter().skip(2));
    lines
}

pub fn compose_window() -> Vec<Line> {
    let mut lines = vec![
        Line::Menu("File"),
        item("Send", "Ctrl+Enter", Act::Send),
        item("Attach", "", Act::Attach),
        Line::Sep,
        item("Discard", "", Act::Discard),
    ];
    lines.extend(edit());
    lines.extend(tail());
    lines
}

/// The `win_set_menus` text of `lines`, the numbers of the items whose keys the platform catches, and what
/// each item line does (separators count as lines).
#[cfg_attr(not(feature = "meoos"), allow(dead_code))]
pub fn spec(lines: &[Line]) -> (String, Vec<usize>, Vec<Option<Act>>) {
    let mut text = String::from("@Mail\n");
    let mut keys = Vec::new();
    let mut acts = Vec::new();
    for line in lines {
        match line {
            Line::Menu(title) => text += &format!("{title}\n"),
            Line::Sep => {
                text += "\t-\n";
                acts.push(None);
            }
            Line::Item { label, keys: k, act, key, dimmed } => {
                let mark = if *dimmed { "!" } else { "" };
                text += &format!("\t{mark}{label}");
                if !k.is_empty() {
                    text += &format!("\t{k}");
                }
                text += "\n";
                if *key && !*dimmed {
                    keys.push(acts.len());
                }
                acts.push(if *dimmed { None } else { Some(*act) });
            }
        }
    }
    (text, keys, acts)
}

/// The rows of Help > Keyboard shortcuts.
pub fn shortcut_rows(lines: &[Line]) -> Vec<(&'static str, &'static str)> {
    lines
        .iter()
        .filter_map(|l| match l {
            Line::Item { label, keys, .. } if !keys.is_empty() => Some((*label, *keys)),
            _ => None,
        })
        .collect()
}

/// Declares `lines` as the menus of `window`; `on_act` runs what a chosen item does.
#[cfg(feature = "meoos")]
pub fn declare(window: &slint::Window, lines: &[Line], on_act: impl Fn(Act) + 'static) {
    let (text, keys, acts) = spec(lines);
    crate::platform::meoos::set_menus(window, &text, &keys, move |n| {
        if let Some(Some(act)) = acts.get(n) {
            on_act(*act);
        }
    });
}

/// Outside MeoOS the window system shows no menus of Mail's; the toolbar has the same commands.
#[cfg(not(feature = "meoos"))]
pub fn declare(_window: &slint::Window, _lines: &[Line], _on_act: impl Fn(Act) + 'static) {}

/// Does what an item that is the same in every window does; false for the others.
pub fn common(window: &slint::Window, act: Act) -> bool {
    match act {
        #[cfg(feature = "meoos")]
        Act::Type(keys) => crate::platform::meoos::type_shortcut(window, keys),
        #[cfg(feature = "meoos")]
        Act::FullScreen => crate::platform::meoos::toggle_full_screen(window),
        Act::Shortcuts => crate::about::shortcuts(),
        Act::About => crate::about::about(),
        _ => {
            let _ = window;
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_menus_fit_the_top_bar() {
        let (text, keys, acts) = spec(&main_window(false));
        assert!(text.len() < 4096);
        assert!(text.starts_with("@Mail\nFile\n\tNew message\tCtrl+N\n"));
        assert!(text.contains("Message\n\tReply\tCtrl+R\n\tReply all\tCtrl+Shift+R\n"));
        assert!(text.contains("\t!Add to Calendar\n"));
        // 64 item lines at most, 20 per menu.
        assert!(acts.len() <= 64);
        let reply = text.lines().filter(|l| l.starts_with('\t')).position(|l| l.starts_with("\tReply\t")).unwrap();
        assert_eq!(acts[reply], Some(Act::Reply));
        assert!(keys.contains(&reply));
        // Copy goes to the field as typed, not through the menu.
        let copy = text.lines().filter(|l| l.starts_with('\t')).position(|l| l.starts_with("\tCopy\t")).unwrap();
        assert!(!keys.contains(&copy));
    }
}
