//! What one person's card holds.

use crate::read::split_line;
use alloc::string::String;
use alloc::vec::Vec;

/// Bytes of one card, and so of one contact's file.
pub const MAX_CARD_BYTES: usize = 256 * 1024;
/// Cards taken from one file.
pub const MAX_CARDS: usize = 5000;
/// Emails, and phones, shown of one card; more are kept unread.
pub const MAX_ENTRIES: usize = 32;

/// The label of an email or a phone number.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Label {
    Work,
    Home,
    Mobile,
    #[default]
    Other,
}

impl Label {
    /// All labels, in the order the list of the edit view shows them.
    pub const ALL: [Label; 4] = [Label::Work, Label::Home, Label::Mobile, Label::Other];

    pub fn name(self) -> &'static str {
        match self {
            Label::Work => "work",
            Label::Home => "home",
            Label::Mobile => "mobile",
            Label::Other => "other",
        }
    }
}

/// The group and parameters of a property that was read, written back with it.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Head {
    pub group: String,
    pub params: Vec<String>,
}

/// An email address or a phone number.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Typed {
    pub label: Label,
    pub value: String,
    /// Its parameters without the types that `label` stands for; `types` holds the other types.
    pub head: Head,
    pub types: Vec<String>,
}

/// One person.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Card {
    pub first: String,
    pub last: String,
    /// Middle names, prefix and suffix of `N`, still escaped: shown nowhere, written back.
    pub middle: String,
    pub prefix: String,
    pub suffix: String,
    /// `FN` as read; empty once the names were changed, then it is made from them.
    pub full: String,
    pub company: String,
    /// The units after the company in `ORG`, still escaped, each with its `;`.
    pub units: String,
    pub emails: Vec<Typed>,
    pub phones: Vec<Typed>,
    /// The seven parts of `ADR`.
    pub address: [String; 7],
    /// `BDAY` as read or as typed.
    pub birthday: String,
    pub note: String,
    pub name_head: Head,
    pub full_head: Head,
    pub org_head: Head,
    pub address_head: Head,
    pub birthday_head: Head,
    pub note_head: Head,
    /// Lines of properties this module does not understand, unfolded and otherwise as they were.
    pub extras: Vec<String>,
}

impl Card {
    /// First and last name, or what else can stand for the person; empty only for an empty card.
    pub fn display_name(&self) -> String {
        let name = join(&[&self.first, &self.last], " ");
        if !name.is_empty() {
            return name;
        }
        let other = [Some(&self.full), Some(&self.company), self.emails.first().map(|e| &e.value)];
        let other = other.into_iter().flatten().chain(self.phones.first().map(|p| &p.value)).find(|s| !s.is_empty());
        other.cloned().unwrap_or_default()
    }

    /// The address as one line.
    pub fn address_line(&self) -> String {
        let parts: Vec<&str> = self.address.iter().map(String::as_str).collect();
        join(&parts, ", ")
    }

    /// The `UID`, if the card has one.
    pub fn uid(&self) -> Option<&str> {
        self.extras.iter().find_map(|line| {
            let (head, value) = split_line(line)?;
            let name = head.split(';').next()?;
            let name = name.rsplit('.').next()?;
            (name.eq_ignore_ascii_case("UID") && !value.is_empty()).then_some(value)
        })
    }
}

/// The non-empty parts with `between` between them.
pub(crate) fn join(parts: &[&str], between: &str) -> String {
    let mut out = String::new();
    for part in parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            out.push_str(between);
        }
        out.push_str(part);
    }
    out
}
