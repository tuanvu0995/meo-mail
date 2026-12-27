//! Reading vCard 3.0 and 4.0. Everything read is untrusted: sizes and counts are limited, nothing panics, and a
//! property this crate does not understand is kept line for line.

use crate::card::{Card, Head, Label, Typed, MAX_CARDS, MAX_CARD_BYTES, MAX_ENTRIES};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Properties of one card.
const MAX_LINES: usize = 1000;

/// The cards of a file, and how many cards in it could not be read.
pub struct Parsed {
    pub cards: Vec<Card>,
    pub bad: usize,
}

/// Reads every card of a file. Bytes that are not UTF-8 are replaced.
pub fn parse(data: &[u8]) -> Parsed {
    let text = String::from_utf8_lossy(data);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut out = Parsed { cards: Vec::new(), bad: 0 };
    let mut card: Option<Builder> = None;
    let mut depth = 0usize;
    let mut each = |line: &str| {
        let trimmed = line.trim_end();
        if trimmed.eq_ignore_ascii_case("BEGIN:VCARD") {
            if depth == 0 {
                card = Some(Builder::default());
            } else if let Some(c) = card.as_mut() {
                c.broken = true;
            }
            depth = depth.saturating_add(1);
        } else if trimmed.eq_ignore_ascii_case("END:VCARD") {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                if let Some(c) = card.take() {
                    match c.finish() {
                        Some(c) if out.cards.len() < MAX_CARDS => out.cards.push(c),
                        _ => out.bad += 1,
                    }
                }
            }
        } else if let Some(c) = card.as_mut() {
            c.line(line);
        }
    };
    unfold(text, &mut each);
    if card.is_some() {
        out.bad += 1; // cut off before its end
    }
    out
}

/// Calls `each` with every logical line: a line that starts with a space or a tab continues the one before it.
fn unfold(text: &str, each: &mut impl FnMut(&str)) {
    let mut line = String::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        match raw.strip_prefix([' ', '\t']) {
            Some(rest) => {
                // one byte over the limit marks the card as too large; more is not kept
                if line.len() <= MAX_CARD_BYTES {
                    line.push_str(rest);
                }
            }
            None => {
                if !line.is_empty() {
                    each(&line);
                }
                line.clear();
                line.push_str(raw);
            }
        }
    }
    if !line.is_empty() {
        each(&line);
    }
}

/// `head:value`, split at the first colon outside quotes.
pub(crate) fn split_line(line: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    for (at, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => return Some((&line[..at], &line[at + 1..])),
            _ => {}
        }
    }
    None
}

/// The parts of `text` between the separators that are neither escaped nor quoted.
fn split_at(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut from, mut quoted, mut escaped) = (0, false, false);
    for (at, c) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            c if c == separator && !quoted => {
                parts.push(&text[from..at]);
                from = at + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&text[from..]);
    parts
}

/// The components of a structured value. Quotes mean nothing in a value.
fn components(value: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut from, mut escaped) = (0, false);
    for (at, c) in value.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == ';' {
            parts.push(&value[from..at]);
            from = at + 1;
        }
    }
    parts.push(&value[from..]);
    parts
}

/// A text value without its escapes. Control characters other than a new line are dropped.
pub(crate) fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        let c = match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => '\n',
                Some(other) => other,
                None => '\\',
            },
            c => c,
        };
        if c == '\n' || !c.is_control() {
            out.push(c);
        }
    }
    out
}

/// A value of one line.
fn single(value: &str) -> String {
    unescape(value).replace('\n', " ")
}

#[derive(Default)]
struct Builder {
    card: Card,
    version: bool,
    has_name: bool,
    has_full: bool,
    has_org: bool,
    has_address: bool,
    has_birthday: bool,
    has_note: bool,
    lines: usize,
    bytes: usize,
    broken: bool,
}

impl Builder {
    fn line(&mut self, line: &str) {
        self.lines += 1;
        self.bytes += line.len();
        if self.lines > MAX_LINES || self.bytes > MAX_CARD_BYTES {
            self.broken = true;
        }
        if self.broken {
            return;
        }
        let Some((head, value)) = split_line(line) else { return };
        let mut parts = split_at(head, ';').into_iter();
        let Some(name) = parts.next() else { return };
        let (group, name) = name.rsplit_once('.').unwrap_or(("", name));
        let head = Head { group: group.to_string(), params: parts.map(String::from).collect() };
        let name = name.to_ascii_uppercase();
        let card = &mut self.card;
        match name.as_str() {
            "VERSION" => self.version = matches!(value.trim(), "3.0" | "4.0"),
            "N" if !self.has_name => {
                self.has_name = true;
                let parts = components(value);
                let at = |i: usize| parts.get(i).copied().unwrap_or("");
                card.last = single(at(0));
                card.first = single(at(1));
                card.middle = at(2).to_string();
                card.prefix = at(3).to_string();
                card.suffix = at(4).to_string();
                card.name_head = plain(head);
            }
            "FN" if !self.has_full => {
                self.has_full = true;
                card.full = single(value);
                card.full_head = plain(head);
            }
            "ORG" if !self.has_org => {
                self.has_org = true;
                let parts = components(value);
                card.company = single(parts.first().copied().unwrap_or(""));
                card.units = parts.iter().skip(1).map(|p| format!(";{p}")).collect();
                card.org_head = plain(head);
            }
            "EMAIL" if card.emails.len() < MAX_ENTRIES => card.emails.push(typed(head, single(value))),
            "TEL" if card.phones.len() < MAX_ENTRIES => {
                let value = single(value);
                let number = value.strip_prefix("tel:").map(String::from).unwrap_or(value);
                let mut phone = typed(head, number);
                phone.head.params.retain(|p| !p.eq_ignore_ascii_case("VALUE=uri"));
                card.phones.push(phone);
            }
            "ADR" if !self.has_address => {
                self.has_address = true;
                for (part, value) in card.address.iter_mut().zip(components(value)) {
                    *part = single(value);
                }
                card.address_head = plain(head);
            }
            "BDAY" if !self.has_birthday => {
                self.has_birthday = true;
                card.birthday = single(value);
                card.birthday_head = plain(head);
            }
            "NOTE" if !self.has_note => {
                self.has_note = true;
                card.note = unescape(value);
                card.note_head = plain(head);
            }
            // a second BEGIN or END with something after it is not a property to keep
            "BEGIN" | "END" => {}
            _ => card.extras.push(line.chars().filter(|&c| c == '\t' || !c.is_control()).collect()),
        }
    }

    fn finish(mut self) -> Option<Card> {
        if self.broken || !self.version {
            return None;
        }
        let card = &mut self.card;
        // without N the last word of the full name is the last name
        if card.first.is_empty() && card.last.is_empty() && !card.full.is_empty() {
            match card.full.trim().rsplit_once(' ') {
                Some((first, last)) => (card.first, card.last) = (first.to_string(), last.to_string()),
                None => card.first = card.full.trim().to_string(),
            }
        }
        (!card.display_name().is_empty()).then_some(self.card)
    }
}

/// The parameters that still mean something once the value is decoded.
fn plain(mut head: Head) -> Head {
    head.params.retain(|p| {
        let name = p.split('=').next().unwrap_or("");
        !name.eq_ignore_ascii_case("CHARSET") && !name.eq_ignore_ascii_case("ENCODING")
    });
    head
}

/// An email or a phone: its label is taken out of the types.
fn typed(head: Head, value: String) -> Typed {
    let mut head = plain(head);
    let mut types = Vec::new();
    let mut label = Label::Other;
    head.params.retain(|param| {
        let list = match param.split_once('=') {
            Some((name, list)) if name.eq_ignore_ascii_case("TYPE") => list,
            Some(_) => return true,
            None => param, // the bare form of older cards
        };
        for t in list.trim_matches('"').split(',').filter(|t| !t.is_empty()) {
            let found = match t.to_ascii_lowercase().as_str() {
                "work" => Label::Work,
                "home" => Label::Home,
                "cell" | "mobile" => Label::Mobile,
                _ => {
                    types.push(t.to_string());
                    continue;
                }
            };
            // a mobile number of work is shown as mobile; the other type stays
            if label == Label::Other || found == Label::Mobile {
                if label != Label::Other {
                    types.push(label.name().to_string());
                }
                label = found;
            } else if label != found {
                types.push(t.to_string());
            }
        }
        false
    });
    Typed { label, value, head, types }
}
