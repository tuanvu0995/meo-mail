//! Writing vCard 4.0.

use crate::card::{join, Card, Head, Label, Typed};
use crate::read::unescape;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Bytes of a written line before it is folded.
const FOLD_AT: usize = 75;

fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' | ',' | ';' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Appends one property, folded.
fn put(out: &mut String, head: &Head, name: &str, extra: &str, value: &str) {
    let mut line = String::new();
    if !head.group.is_empty() {
        line.push_str(&head.group);
        line.push('.');
    }
    line.push_str(name);
    line.push_str(extra);
    for param in &head.params {
        line.push(';');
        line.push_str(param);
    }
    line.push(':');
    line.push_str(value);
    fold(out, &line);
}

/// Appends `line` as lines of at most `FOLD_AT` bytes, never splitting a character.
fn fold(out: &mut String, line: &str) {
    let mut used = 0;
    for c in line.chars() {
        if used + c.len_utf8() > FOLD_AT {
            out.push_str("\r\n ");
            used = 1;
        }
        out.push(c);
        used += c.len_utf8();
    }
    out.push_str("\r\n");
}

fn put_typed(out: &mut String, name: &str, entry: &Typed) {
    let mut types: Vec<&str> = Vec::new();
    match entry.label {
        Label::Work => types.push("work"),
        Label::Home => types.push("home"),
        Label::Mobile => types.push("cell"),
        Label::Other => {}
    }
    types.extend(entry.types.iter().map(String::as_str));
    let extra = if types.is_empty() { String::new() } else if types.len() == 1 {
        format!(";TYPE={}", types[0])
    } else {
        format!(";TYPE=\"{}\"", types.join(","))
    };
    put(out, &entry.head, name, &extra, &escape(&entry.value));
}

/// The card as vCard 4.0.
pub fn write(card: &Card) -> String {
    let mut out = String::from("BEGIN:VCARD\r\nVERSION:4.0\r\n");
    let mut full = card.full.clone();
    if full.is_empty() {
        let (prefix, middle, suffix) = (unescape(&card.prefix), unescape(&card.middle), unescape(&card.suffix));
        full = join(&[&prefix, &card.first, &middle, &card.last, &suffix], " ");
    }
    if full.is_empty() {
        full = card.display_name();
    }
    put(&mut out, &card.full_head, "FN", "", &escape(&full));
    let name = format!("{};{};{};{};{}", escape(&card.last), escape(&card.first), card.middle, card.prefix, card.suffix);
    put(&mut out, &card.name_head, "N", "", &name);
    if !card.company.is_empty() || !card.units.is_empty() {
        put(&mut out, &card.org_head, "ORG", "", &format!("{}{}", escape(&card.company), card.units));
    }
    card.emails.iter().for_each(|e| put_typed(&mut out, "EMAIL", e));
    card.phones.iter().for_each(|p| put_typed(&mut out, "TEL", p));
    if card.address.iter().any(|p| !p.is_empty()) {
        let parts: Vec<String> = card.address.iter().map(|p| escape(p)).collect();
        put(&mut out, &card.address_head, "ADR", "", &parts.join(";"));
    }
    if !card.birthday.is_empty() {
        put(&mut out, &card.birthday_head, "BDAY", "", &escape(&card.birthday));
    }
    if !card.note.is_empty() {
        put(&mut out, &card.note_head, "NOTE", "", &escape(&card.note));
    }
    card.extras.iter().for_each(|line| fold(&mut out, line));
    out.push_str("END:VCARD\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::{Card, MAX_CARD_BYTES};
    use crate::read::parse;

    fn one(text: &str) -> Card {
        let mut parsed = parse(text.as_bytes());
        assert_eq!((parsed.cards.len(), parsed.bad), (1, 0));
        parsed.cards.remove(0)
    }

    #[test]
    fn reads_version_3_and_writes_version_4() {
        let card = one("BEGIN:VCARD\r\nVERSION:3.0\r\nN:Lovelace;Ada;;;\r\nFN:Ada Lovelace\r\n\
            EMAIL;TYPE=INTERNET,WORK:ada@example.org\r\nitem1.TEL;TYPE=CELL:+1 555 0100\r\n\
            item1.X-ABLABEL:mine\r\nORG:Engines\\, Ltd;Research\r\nEND:VCARD\r\n");
        assert_eq!(card.display_name(), "Ada Lovelace");
        assert_eq!(card.company, "Engines, Ltd");
        assert_eq!((card.emails[0].label, card.phones[0].label), (Label::Work, Label::Mobile));
        let text = write(&card);
        assert!(text.contains("VERSION:4.0\r\n"));
        assert!(text.contains("item1.TEL;TYPE=cell:+1 555 0100\r\n"));
        assert!(text.contains("item1.X-ABLABEL:mine\r\n"));
        assert!(text.contains("ORG:Engines\\, Ltd;Research\r\n"));
        assert_eq!(one(&text), card);
    }

    #[test]
    fn keeps_unknown_properties_and_folds_long_lines() {
        let long = "x".repeat(200);
        let card = one(&format!("BEGIN:VCARD\nVERSION:4.0\nFN:A\nX-THING;P=\"a:b;c\":{long}\nNOTE:one\\ntwo\nEND:VCARD\n"));
        assert_eq!(card.extras, [format!("X-THING;P=\"a:b;c\":{long}")]);
        assert_eq!(card.note, "one\ntwo");
        let text = write(&card);
        assert!(text.split("\r\n").all(|line| line.len() <= FOLD_AT));
        assert_eq!(one(&text).extras, card.extras);
    }

    #[test]
    fn folding_does_not_split_characters() {
        let mut card = Card { first: "Đ".repeat(100), ..Card::default() };
        card.full = String::new();
        assert_eq!(one(&write(&card)).first, card.first);
    }

    #[test]
    fn a_name_without_n_is_split() {
        let card = one("BEGIN:VCARD\nVERSION:4.0\nFN:Grace Brewster Hopper\nEND:VCARD\n");
        assert_eq!((card.first.as_str(), card.last.as_str()), ("Grace Brewster", "Hopper"));
    }

    #[test]
    fn bad_cards_are_counted_and_skipped() {
        for bad in [
            "BEGIN:VCARD\nVERSION:2.1\nFN:A\nEND:VCARD\n",
            "BEGIN:VCARD\nFN:A\nEND:VCARD\n",
            "BEGIN:VCARD\nVERSION:4.0\nEND:VCARD\n",
            "BEGIN:VCARD\nVERSION:4.0\nFN:A\n",
            "BEGIN:VCARD\nVERSION:4.0\nFN:A\nBEGIN:VCARD\nEND:VCARD\nEND:VCARD\n",
        ] {
            let parsed = parse(bad.as_bytes());
            assert_eq!((parsed.cards.len(), parsed.bad), (0, 1), "{bad}");
        }
        assert_eq!(parse(b"not a card \xff\xfe").cards.len(), 0);
        let huge = format!("BEGIN:VCARD\nVERSION:4.0\nFN:A\nNOTE:{}\nEND:VCARD\n", "x".repeat(MAX_CARD_BYTES));
        assert_eq!(parse(huge.as_bytes()).bad, 1);
    }

    #[test]
    fn a_value_cannot_add_a_line() {
        let card = Card { first: "A\r\nEND:VCARD".into(), ..Card::default() };
        assert_eq!(parse(write(&card).as_bytes()).cards.len(), 1);
    }
}
