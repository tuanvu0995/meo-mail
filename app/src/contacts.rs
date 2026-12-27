//! The people of the Contacts app (MeoOS `~/.appdata/contacts/`, read with meoos/vcard): address suggestions in
//! Compose and names for addresses. Mail only reads the folder; adding a person goes through a hand-off.

use flectar_mail_core::models::Address;
use std::path::PathBuf;

fn folder() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(vcard::FOLDER))
}

fn book() -> Option<vcard::AddressBook> {
    // The sandbox keeps the folder closed until the user allows Contacts (asked once, then remembered).
    #[cfg(feature = "meoos")]
    if !crate::platform::meoos::ask_permission(21) {
        return None;
    }
    vcard::AddressBook::load(&folder()?).ok()
}

/// Up to `limit` addresses of people whose name, company or address matches `text`.
pub fn suggest(text: &str, limit: usize) -> Vec<Address> {
    let Some(book) = book() else { return Vec::new() };
    let mut out = Vec::new();
    for person in book.search(text.trim(), limit) {
        let name = person.name().trim().to_string();
        for email in person.emails() {
            if out.len() == limit {
                return out;
            }
            out.push(Address {
                name: (!name.is_empty()).then(|| name.clone()),
                email: email.to_string(),
            });
        }
    }
    out
}

/// A vCard for "Add sender to Contacts" (handed to Contacts, which asks before saving it). Kept for that menu item,
/// which stays dimmed until Contacts takes `text/vcard` through the hand-off.
#[allow(dead_code)]
pub fn card_for(address: &Address) -> String {
    let mut card = vcard::Card::default();
    let name = address.name.clone().unwrap_or_default();
    // FN is made from the names when it is empty.
    if let Some((first, last)) = name.rsplit_once(' ') {
        card.first = first.to_string();
        card.last = last.to_string();
    } else {
        card.first = name;
    }
    card.emails.push(vcard::Typed { value: address.email.clone(), ..Default::default() });
    vcard::write(&card)
}
