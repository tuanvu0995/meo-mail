//! The contacts of MeoOS, for the Contacts app and for any program that may read its folder: reading and writing
//! vCard files, the order and search of names, and the name of an email address. No system calls of its own, so
//! it builds for MeoOS apps (`no_std`) and, with the feature `std`, loads a folder in an ordinary Rust program.
//! docs/vcard.md has the folder, the files, the fields and the limits.
#![no_std]

extern crate alloc;
#[cfg(any(feature = "std", test))]
extern crate std;

mod book;
mod card;
mod read;
mod search;
mod write;

pub use book::{is_contact_file, AddressBook, FolderReader, Person, FOLDER, MAX_CONTACTS, MAX_FOLDER_BYTES};
pub use card::{Card, Head, Label, Typed, MAX_CARDS, MAX_CARD_BYTES, MAX_ENTRIES};
pub use read::{parse, Parsed};
pub use search::{letter, order, phone_key, sort_key, Query};
pub use write::write;
