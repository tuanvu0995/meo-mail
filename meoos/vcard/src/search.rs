//! The order of names and the matching of typed words: without case and accents, the same everywhere.

use crate::card::Card;
use alloc::string::String;
use alloc::vec::Vec;

/// What a name is sorted by: without case and accents.
pub fn sort_key(name: &str) -> String {
    textfold::fold(name)
}

/// The heading a name stands under: its first letter without accents, `#` for anything else.
pub fn letter(key: &str) -> char {
    match key.chars().next() {
        Some(c) if c.is_alphabetic() => c.to_uppercase().next().unwrap_or(c),
        _ => '#',
    }
}

/// The order of two names: `#` comes after the letters.
pub fn order(a: &str, b: &str) -> core::cmp::Ordering {
    (letter(a) == '#', a).cmp(&(letter(b) == '#', b))
}

/// A text folded for comparing, with the place in the original of every byte.
struct Folded {
    text: String,
    at: Vec<(usize, usize)>,
}

impl Folded {
    /// `phone`: spaces and punctuation between digits are left out.
    fn new(original: &str, phone: bool) -> Folded {
        let mut out = Folded { text: String::new(), at: Vec::new() };
        let mut bytes = [0u8; 4];
        for (from, c) in original.char_indices() {
            if phone && matches!(c, ' ' | '-' | '(' | ')' | '.') {
                continue;
            }
            textfold::fold_into(c.encode_utf8(&mut bytes), &mut out.text);
            let end = from + c.len_utf8();
            out.at.resize(out.text.len(), (from, end));
        }
        out
    }
}

/// What was typed in the search field.
pub struct Query {
    words: Vec<String>,
}

impl Query {
    pub fn new(typed: &str) -> Query {
        Query { words: textfold::fold(typed).split_whitespace().map(String::from).collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The parts of `text` that a word matches, in order and not overlapping, as byte ranges of `text`.
    pub fn ranges(&self, text: &str, phone: bool) -> Vec<(usize, usize)> {
        let folded = Folded::new(text, phone);
        let mut found: Vec<(usize, usize)> = Vec::new();
        for word in &self.words {
            for (at, _) in folded.text.match_indices(word.as_str()) {
                if let (Some(first), Some(last)) = (folded.at.get(at), folded.at.get(at + word.len() - 1)) {
                    found.push((first.0, last.1));
                }
            }
        }
        found.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (from, to) in found {
            match merged.last_mut() {
                Some(last) if from <= last.1 => last.1 = last.1.max(to),
                _ => merged.push((from, to)),
            }
        }
        merged
    }

    /// Is every word in one of `texts`?
    pub(crate) fn matches_any<'a>(&self, texts: impl Iterator<Item = &'a str>) -> bool {
        let texts: Vec<Folded> = texts.map(|t| Folded::new(t, false)).collect();
        self.words.iter().all(|w| texts.iter().any(|t| t.text.contains(w.as_str())))
    }

    /// Is every word in the name, the company, an email or a phone number?
    pub fn matches(&self, card: &Card) -> bool {
        let mut texts = Vec::from([Folded::new(&card.display_name(), false), Folded::new(&card.company, false)]);
        texts.extend(card.emails.iter().map(|e| Folded::new(&e.value, false)));
        let phones: Vec<Folded> = card.phones.iter().map(|p| Folded::new(&p.value, true)).collect();
        self.words.iter().all(|w| texts.iter().chain(&phones).any(|t| t.text.contains(w.as_str())))
    }
}

/// A phone number as it is compared: without spaces and punctuation.
pub fn phone_key(number: &str) -> String {
    Folded::new(number, true).text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::Typed;

    #[test]
    fn letters_and_order() {
        assert_eq!(letter(&sort_key("Đặng")), 'D');
        assert_eq!(letter(&sort_key("émile")), 'E');
        assert_eq!(letter(&sort_key("+1 555")), '#');
        assert_eq!(order("zed", "123"), core::cmp::Ordering::Less);
    }

    #[test]
    fn highlights_are_ranges_of_the_original() {
        let q = Query::new("dang");
        assert_eq!(q.ranges("Đặng An", false), [(0, "Đặng".len())]);
        assert_eq!(Query::new("5501").ranges("+1 555-01 00", true), [(4, 9)]);
        // words that overlap make one mark
        assert_eq!(Query::new("an nn").ranges("Anna", false), [(0, 3)]);
    }

    #[test]
    fn every_word_must_be_somewhere() {
        let emails = Vec::from([Typed { value: "ada@example.org".into(), ..Typed::default() }]);
        let c = Card { first: "Ada".into(), emails, ..Card::default() };
        assert!(Query::new("ada exam").matches(&c));
        assert!(!Query::new("ada nobody").matches(&c));
    }
}
