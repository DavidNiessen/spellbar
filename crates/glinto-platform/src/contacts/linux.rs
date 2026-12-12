//! The address books of Evolution Data Server (GNOME, and the online accounts set up there).

use super::{Access, Contact, ContactStore, vcard};
use crate::pim::eds::{Eds, Kind};
use crate::{Error, Result};

/// Applications that show the data server's address books, best first.
const APPS: &[&str] = &["gnome-contacts", "evolution"];

#[derive(Debug)]
pub(super) struct SystemContacts;

impl ContactStore for SystemContacts {
    fn name(&self) -> String {
        "Evolution Data Server".into()
    }

    fn access(&self) -> Access {
        if Eds::connect().is_some() {
            Access::Granted
        } else {
            Access::Unavailable(
                "No address book service runs on this desktop (GNOME's Evolution Data Server)."
                    .into(),
            )
        }
    }

    fn contacts(&self) -> Result<Vec<Contact>> {
        let eds = Eds::connect().ok_or_else(|| Error::unsupported("Evolution Data Server"))?;
        let failed = |error: zbus::Error| Error::os("Evolution Data Server", error);
        let mut contacts = Vec::new();
        for source in eds.sources(Kind::Contacts).map_err(failed)? {
            let cards = match eds
                .open(Kind::Contacts, &source.uid)
                .and_then(|book| book.contacts())
            {
                Ok(cards) => cards,
                Err(error) => {
                    // One account offline must not hide the others.
                    log::info!("cannot read the address book {}: {error}", source.name);
                    continue;
                }
            };
            for card in cards {
                contacts.extend(vcard::parse(&card).into_iter().map(|mut contact| {
                    contact.id = format!("{}:{}", source.uid, contact.id);
                    contact
                }));
            }
        }
        Ok(contacts)
    }

    fn open(&self, _contact: &Contact) -> Result<()> {
        // Neither application opens a contact by the data server's identifier.
        crate::pim::launch_first(APPS, &[])
    }
}
