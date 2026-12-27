//! The contacts folder, read only: one card a file, within limits.

use crate::card::{Card, MAX_CARD_BYTES};
use crate::read::parse;
use crate::search::{order, sort_key, Query};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

/// The contacts folder, below the user's home folder.
pub const FOLDER: &str = ".appdata/contacts";
/// Contacts read from a folder.
pub const MAX_CONTACTS: usize = 20_000;
/// Bytes of all files read from a folder.
pub const MAX_FOLDER_BYTES: usize = 64 * 1024 * 1024;

/// Is a file of this name one of a contact? The name says nothing else.
pub fn is_contact_file(name: &[u8]) -> bool {
    name.ends_with(b".vcf")
}

/// Takes the content of a folder's files one by one and says which of them are contacts.
#[derive(Default)]
pub struct FolderReader {
    contacts: usize,
    bytes: usize,
}

impl FolderReader {
    /// The card of one file. `None`: not exactly one good card, too large, or the folder's limits are used up.
    /// A file with more cards is refused: saving one of them would lose the others.
    pub fn card(&mut self, data: &[u8]) -> Option<Card> {
        if self.contacts >= MAX_CONTACTS || data.len() > MAX_CARD_BYTES || data.len() > MAX_FOLDER_BYTES - self.bytes {
            return None;
        }
        self.bytes += data.len();
        let mut parsed = parse(data);
        if parsed.cards.len() != 1 || parsed.bad != 0 {
            return None;
        }
        self.contacts += 1;
        parsed.cards.pop()
    }
}

/// One contact of an [`AddressBook`].
pub struct Person {
    name: String,
    key: String,
    card: Card,
}

impl Person {
    fn new(card: Card) -> Person {
        let name = card.display_name();
        let key = sort_key(&name);
        Person { name, key, card }
    }

    /// First and last name; else the full name, the company, an email address or a phone number.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Empty when the card has none.
    pub fn company(&self) -> &str {
        &self.card.company
    }

    /// The email addresses, in the order of the card.
    pub fn emails(&self) -> impl Iterator<Item = &str> {
        self.card.emails.iter().map(|e| e.value.as_str()).filter(|e| !e.is_empty())
    }

    /// Everything the card holds.
    pub fn card(&self) -> &Card {
        &self.card
    }
}

/// The people of a contacts folder, in the order the Contacts app lists them.
#[derive(Default)]
pub struct AddressBook {
    people: Vec<Person>,
    skipped: usize,
}

impl AddressBook {
    /// From the contents of the files, which should be given in the order of their names; `None` stands for a
    /// file that could not be read.
    pub fn from_files<D: AsRef<[u8]>>(files: impl IntoIterator<Item = Option<D>>) -> AddressBook {
        let mut reader = FolderReader::default();
        let mut book = AddressBook::default();
        for data in files {
            match data.and_then(|d| reader.card(d.as_ref())) {
                Some(card) => book.people.push(Person::new(card)),
                None => book.skipped += 1,
            }
        }
        // stable: equal names stay in the order of their files
        book.people.sort_by(|a, b| order(&a.key, &b.key));
        book
    }

    pub fn people(&self) -> &[Person] {
        &self.people
    }

    /// Files that are not contacts: unreadable, damaged or over a limit.
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    /// At most `limit` people with every word of `text` in their name or one of their email addresses, without
    /// regard to case and accents, in list order. Nothing for a text without words.
    pub fn search(&self, text: &str, limit: usize) -> Vec<&Person> {
        let query = Query::new(text);
        if query.is_empty() {
            return Vec::new();
        }
        let found = |p: &&Person| query.matches_any(core::iter::once(p.name()).chain(p.emails()));
        self.people.iter().filter(found).take(limit).collect()
    }

    /// The name of each address, in the order asked: the whole address has to be equal, ASCII case aside. Of
    /// two people with one address the first in the list is named.
    pub fn lookup<S: AsRef<str>>(&self, addresses: &[S]) -> Vec<Option<&str>> {
        let lower: Vec<String> = addresses.iter().map(|a| a.as_ref().to_ascii_lowercase()).collect();
        let mut names: BTreeMap<&str, Option<&str>> = lower.iter().map(|a| (a.as_str(), None)).collect();
        for person in &self.people {
            for email in person.emails() {
                if let Some(name) = names.get_mut(email.to_ascii_lowercase().as_str()) {
                    name.get_or_insert(person.name());
                }
            }
        }
        lower.iter().map(|a| names.get(a.as_str()).copied().flatten()).collect()
    }
}

#[cfg(any(feature = "std", test))]
mod folder {
    use super::{is_contact_file, AddressBook, MAX_CARD_BYTES};
    use std::fs;
    use std::io::{self, Read};
    use std::path::{Path, PathBuf};
    use std::vec::Vec;

    /// Entries of a folder that are looked at.
    const MAX_DIR_ENTRIES: usize = 100_000;

    fn read(path: &Path) -> Option<Vec<u8>> {
        let file = fs::File::open(path).ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        let mut data = Vec::new();
        // one byte more than a card may have, so that a longer file is seen as too long
        file.take(MAX_CARD_BYTES as u64 + 1).read_to_end(&mut data).ok()?;
        Some(data)
    }

    impl AddressBook {
        /// Reads every `*.vcf` file of `folder` (normally [`FOLDER`](crate::FOLDER) below the home folder).
        /// Links and folders are passed over. A folder that does not exist yet is an empty book; a file that
        /// cannot be read is counted in [`skipped`](AddressBook::skipped).
        pub fn load(folder: impl AsRef<Path>) -> io::Result<AddressBook> {
            let entries = match fs::read_dir(folder) {
                Ok(entries) => entries,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(AddressBook::default()),
                Err(e) => return Err(e),
            };
            let mut paths: Vec<PathBuf> = entries
                .take(MAX_DIR_ENTRIES)
                .filter_map(Result::ok)
                .filter(|e| is_contact_file(e.file_name().as_encoded_bytes()))
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| e.path())
                .collect();
            paths.sort();
            Ok(AddressBook::from_files(paths.iter().map(|p| read(p))))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{format, fs, string::ToString, vec};

    fn card(name: &str, email: &str) -> Option<String> {
        Some(format!("BEGIN:VCARD\nVERSION:4.0\nFN:{name}\nORG:Engines\nEMAIL:{email}\nEND:VCARD\n"))
    }

    fn names<'a>(people: &[&'a Person]) -> Vec<&'a str> {
        people.iter().map(|p| p.name()).collect()
    }

    #[test]
    fn search_is_over_names_and_addresses() {
        let book = AddressBook::from_files([card("Zed Young", "z@b.c"), card("Đặng An", "an@example.org")]);
        assert_eq!(names(&book.search("dang", 9)), ["Đặng An"]);
        assert_eq!(names(&book.search("an example", 9)), ["Đặng An"]);
        assert_eq!(names(&book.search("b.c", 9)), ["Zed Young"]);
        assert_eq!(names(&book.search("n", 1)), ["Đặng An"]);
        assert!(book.search("engines", 9).is_empty());
        assert!(book.search("  ", 9).is_empty());
    }

    #[test]
    fn lookup_wants_the_whole_address() {
        let book = AddressBook::from_files([card("Bo", "x@y.z"), card("Al", "X@Y.Z"), card("Cy", "c@y.z")]);
        assert_eq!(book.lookup(&["x@Y.z", "y.z", "c@y.z", "x@y.z"]), [Some("Al"), None, Some("Cy"), Some("Al")]);
        assert!(book.lookup::<&str>(&[]).is_empty());
    }

    #[test]
    fn a_file_is_one_card_within_limits() {
        let two = card("A", "a@b.c").map(|c| c.repeat(2));
        let big = Some("x".repeat(MAX_CARD_BYTES + 1));
        let book = AddressBook::from_files(vec![two, big, None, Some("junk".to_string()), card("A", "a@b.c")]);
        assert_eq!((book.people().len(), book.skipped()), (1, 4));
        let mut full = FolderReader { contacts: MAX_CONTACTS, bytes: 0 };
        assert!(full.card(card("A", "a@b.c").unwrap().as_bytes()).is_none());
        let mut full = FolderReader { contacts: 0, bytes: MAX_FOLDER_BYTES };
        assert!(full.card(card("A", "a@b.c").unwrap().as_bytes()).is_none());
    }

    #[test]
    fn loads_the_vcf_files_of_a_folder() {
        let dir = std::env::temp_dir().join(format!("vcard-test-{}", std::process::id()));
        assert_eq!(AddressBook::load(&dir).unwrap().people().len(), 0);
        fs::create_dir_all(dir.join("folder.vcf")).unwrap();
        fs::write(dir.join("any name.vcf"), card("Ada", "ada@b.c").unwrap()).unwrap();
        fs::write(dir.join("other.tmp"), card("Tmp", "t@b.c").unwrap()).unwrap();
        fs::write(dir.join("bad.vcf"), b"\xff\xfe").unwrap();
        std::os::unix::fs::symlink(dir.join("any name.vcf"), dir.join("link.vcf")).unwrap();
        let book = AddressBook::load(&dir);
        fs::remove_dir_all(&dir).unwrap();
        let book = book.unwrap();
        assert_eq!((book.people().len(), book.skipped()), (1, 1));
        assert_eq!(book.people()[0].company(), "Engines");
    }
}
