//! Text without case and accents, for sorting and search: "dem trang" finds "Đêm trắng".
#![no_std]
extern crate alloc;

use alloc::string::String;

/// Letters with accents and the plain letter for each run. Upper case never gets here.
const PLAIN: [(&str, char); 21] = [
    ("àáâãäåāăąạảấầẩẫậắằẳẵặǎ", 'a'),
    ("çćĉċč", 'c'),
    ("ďđð", 'd'),
    ("èéêëēĕėęěẹẻẽếềểễệ", 'e'),
    ("ĝğġģ", 'g'),
    ("ĥħ", 'h'),
    ("ìíîïĩīĭįıịỉǐ", 'i'),
    ("ĵ", 'j'),
    ("ķ", 'k'),
    ("ĺļľŀł", 'l'),
    ("ñńņňŋ", 'n'),
    ("òóôõöøōŏőơọỏốồổỗộớờởỡợǒ", 'o'),
    ("ŕŗř", 'r'),
    ("śŝşšș", 's'),
    ("ţťŧț", 't'),
    ("ùúûüũūŭůűųưụủứừửữựǔ", 'u'),
    ("ŵ", 'w'),
    ("ýÿŷỳỵỷỹ", 'y'),
    ("źżž", 'z'),
    ("’‘", '\''),
    ("“”", '"'),
];

fn plain(c: char) -> char {
    if c.is_ascii() {
        return c;
    }
    PLAIN
        .iter()
        .find(|(letters, _)| letters.contains(c))
        .map_or(c, |&(_, p)| p)
}

/// Appends the folded form of `text` to `out`.
pub fn fold_into(text: &str, out: &mut String) {
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
        } else if !('\u{300}'..='\u{36f}').contains(&c) {
            // the range is the combining accents, for text that stores letter and accent apart
            for l in c.to_lowercase() {
                match l {
                    'ß' => out.push_str("ss"),
                    'æ' => out.push_str("ae"),
                    'œ' => out.push_str("oe"),
                    '\u{300}'..='\u{36f}' => {}
                    l => out.push(plain(l)),
                }
            }
        }
    }
}

/// The folded form of `text`.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    fold_into(text, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vietnamese_and_european_text() {
        assert_eq!(fold("Đêm TRẮNG"), "dem trang");
        assert_eq!(fold("Sigur Rós – Ágætis"), "sigur ros – agaetis");
        assert_eq!(fold("Straße İ"), "strasse i");
        // the same words with the accents stored apart
        assert_eq!(fold("Trịnh Co\u{302}ng So\u{31b}n"), "trinh cong son");
    }

    #[test]
    fn every_vietnamese_letter_has_a_plain_one() {
        for c in "ăâđêôơưàảãáạằẳẵắặầẩẫấậèẻẽéẹềểễếệìỉĩíịòỏõóọồổỗốộờởỡớợùủũúụừửữứựỳỷỹýỵ".chars()
        {
            assert!(plain(c).is_ascii(), "{c}");
        }
    }

    #[test]
    fn other_scripts_stay() {
        assert_eq!(fold("東京 Дом"), "東京 дом");
    }
}
