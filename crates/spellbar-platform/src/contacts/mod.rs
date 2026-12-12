//! Contacts from the operating system's address book and from vCard files (CONTACT-1).
//!
//! Every source is a [`ContactStore`]: [`system`] is the address book of this system, and
//! [`VcardFolders`] reads `.vcf` files below folders, such as the ones a sync tool keeps.
//!
//! | System | Address book | Asking |
//! | --- | --- | --- |
//! | macOS | Contacts framework (`CNContactStore`) | The Contacts permission, asked on first use |
//! | Windows | `Windows.ApplicationModel.Contacts` | Needs package identity; unpackaged builds report the store as unavailable |
//! | Linux | Evolution Data Server over D-Bus (GNOME's address books, including online accounts) | Nothing |
//!
//! Contacts never leave the computer: stores are read when asked and nothing is written.

mod files;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub mod vcard;
#[cfg(windows)]
mod windows;

use std::path::PathBuf;
use std::sync::Arc;

pub use files::VcardFolders;

use crate::Result;
pub use crate::pim::Access;

/// A value with the label its source gives it, such as an email address marked "work".
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Labeled {
    /// "work", "home", "mobile"; empty when the source gives none.
    pub label: String,
    /// The value.
    pub value: String,
}

impl Labeled {
    /// A labeled value.
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
        }
    }
}

/// A birthday, perhaps without the year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Birthday {
    /// The year, when known.
    pub year: Option<i16>,
    /// 1 to 12.
    pub month: i8,
    /// 1 to 31.
    pub day: i8,
}

/// A contact's picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Photo {
    /// `image/jpeg`, `image/png`, `image/gif` or `image/webp`.
    pub mime: &'static str,
    /// The encoded image.
    pub data: Arc<[u8]>,
}

impl Photo {
    /// A picture from encoded bytes, when they are an image format the UI can show.
    pub fn sniff(data: impl Into<Arc<[u8]>>) -> Option<Self> {
        let data = data.into();
        let mime = if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
            "image/jpeg"
        } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if data.starts_with(b"GIF8") {
            "image/gif"
        } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
            "image/webp"
        } else {
            return None;
        };
        Some(Self { mime, data })
    }
}

/// A person or organization from an address book.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Contact {
    /// Identifies the contact within its store; the system's own identifier where there is
    /// one.
    pub id: String,
    /// The name to show: the formatted name, else given and family name, else the
    /// organization, else the first email address.
    pub name: String,
    /// Given name.
    pub given_name: String,
    /// Family name.
    pub family_name: String,
    /// Nickname.
    pub nickname: String,
    /// Organization, with the department after a comma.
    pub organization: String,
    /// Job title.
    pub job_title: String,
    /// Email addresses, preferred first.
    pub emails: Vec<Labeled>,
    /// Phone numbers, preferred first.
    pub phones: Vec<Labeled>,
    /// Postal addresses, one line each.
    pub addresses: Vec<Labeled>,
    /// Web pages and profiles.
    pub urls: Vec<Labeled>,
    /// Birthday.
    pub birthday: Option<Birthday>,
    /// Note.
    pub note: String,
    /// Picture.
    pub photo: Option<Photo>,
    /// The vCard file it came from, for contacts read from files.
    pub file: Option<PathBuf>,
}

impl Contact {
    /// Fills [`name`](Self::name) when the source gave none, as described there.
    pub fn complete_name(&mut self) {
        if !self.name.trim().is_empty() {
            self.name = self.name.trim().to_owned();
            return;
        }
        let joined = [self.given_name.trim(), self.family_name.trim()]
            .iter()
            .filter(|part| !part.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        self.name = if !joined.is_empty() {
            joined
        } else if !self.organization.is_empty() {
            self.organization.clone()
        } else if let Some(email) = self.emails.first() {
            email.value.clone()
        } else if let Some(phone) = self.phones.first() {
            phone.value.clone()
        } else {
            String::new()
        };
    }
}

/// A source of contacts.
pub trait ContactStore: Send + Sync + std::fmt::Debug {
    /// The source's name for the user: "Contacts", "Evolution", "vCard Files".
    fn name(&self) -> String;
    /// Whether Spellbar may read it.
    fn access(&self) -> Access;
    /// Asks the user for access where the system asks, and tells what it is now. The
    /// answer may come later, as the user decides; ask [`access`](Self::access) again.
    fn request_access(&self) -> Access {
        self.access()
    }
    /// Every contact. Blocking: call it off the UI thread.
    ///
    /// # Errors
    ///
    /// When the store cannot be read, or access is not granted.
    fn contacts(&self) -> Result<Vec<Contact>>;
    /// Shows `contact` in the application that manages this store.
    ///
    /// # Errors
    ///
    /// When there is no such application, or it cannot be started.
    fn open(&self, contact: &Contact) -> Result<()>;
}

/// This system's address book.
pub fn system() -> Arc<dyn ContactStore> {
    #[cfg(target_os = "macos")]
    return Arc::new(macos::SystemContacts);
    #[cfg(windows)]
    return Arc::new(windows::SystemContacts);
    #[cfg(target_os = "linux")]
    return Arc::new(linux::SystemContacts);
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    return Arc::new(Unsupported);
}

/// The address book of a system without one.
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
#[derive(Debug)]
struct Unsupported;

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
impl ContactStore for Unsupported {
    fn name(&self) -> String {
        "Address Book".into()
    }

    fn access(&self) -> Access {
        Access::Unavailable("This system has no address book Spellbar can read.".into())
    }

    fn contacts(&self) -> Result<Vec<Contact>> {
        Err(crate::Error::unsupported("the system address book"))
    }

    fn open(&self, _contact: &Contact) -> Result<()> {
        Err(crate::Error::unsupported("the system address book"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fall_back_in_order() {
        let mut contact = Contact {
            given_name: "Ada".into(),
            family_name: "Lovelace".into(),
            ..Contact::default()
        };
        contact.complete_name();
        assert_eq!(contact.name, "Ada Lovelace");

        let mut contact = Contact {
            organization: "Analytical Engines".into(),
            emails: vec![Labeled::new("", "info@example.org")],
            ..Contact::default()
        };
        contact.complete_name();
        assert_eq!(contact.name, "Analytical Engines");

        let mut contact = Contact {
            emails: vec![Labeled::new("", "info@example.org")],
            ..Contact::default()
        };
        contact.complete_name();
        assert_eq!(contact.name, "info@example.org");

        let mut contact = Contact {
            name: "  Grace  ".into(),
            ..Contact::default()
        };
        contact.complete_name();
        assert_eq!(contact.name, "Grace");
    }

    #[test]
    fn photos_are_recognised_by_their_bytes() {
        assert_eq!(
            Photo::sniff(vec![0xFF, 0xD8, 0xFF, 0xE0]).map(|photo| photo.mime),
            Some("image/jpeg")
        );
        assert_eq!(
            Photo::sniff(b"\x89PNG\r\n\x1a\n....".to_vec()).map(|photo| photo.mime),
            Some("image/png")
        );
        assert_eq!(Photo::sniff(b"<svg/>".to_vec()), None);
    }
}
