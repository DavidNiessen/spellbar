//! The Windows address book through `Windows.ApplicationModel.Contacts`.
//!
//! Windows hands its contact store only to apps with package identity that declare the
//! `contacts` capability, and with the user's consent in Settings › Privacy › Contacts. An
//! unpackaged build is refused; the store then reports itself as unavailable and contacts
//! come from vCard files only (an export from the People app or Outlook).

use windows::ApplicationModel::Contacts::{
    Contact as WinContact, ContactAddressKind, ContactDateKind, ContactEmailKind, ContactManager,
    ContactPhoneKind, ContactStore as WinStore, ContactStoreAccessType,
};

use super::{Access, Birthday, Contact, ContactStore, Labeled};
use crate::{Error, Result};

#[derive(Debug)]
pub(super) struct SystemContacts;

const REFUSED: &str = "Windows only lets packaged apps read the People address book. Add a folder of vCard files instead.";

fn open() -> windows::core::Result<WinStore> {
    ContactManager::RequestStoreAsyncWithAccessType(ContactStoreAccessType::AllContactsReadOnly)?
        .join()
}

impl ContactStore for SystemContacts {
    fn name(&self) -> String {
        "People".into()
    }

    fn access(&self) -> Access {
        match open() {
            Ok(_) => Access::Granted,
            Err(error) => {
                log::debug!("the contact store is not available: {error}");
                Access::Unavailable(REFUSED.into())
            }
        }
    }

    fn contacts(&self) -> Result<Vec<Contact>> {
        let failed = |error: windows::core::Error| Error::os("ContactManager", error.message());
        let store = open().map_err(failed)?;
        let found = store
            .FindContactsAsync()
            .map_err(failed)?
            .join()
            .map_err(failed)?;
        Ok(found
            .into_iter()
            .filter_map(|contact| convert(&contact))
            .collect())
    }

    fn open(&self, _contact: &Contact) -> Result<()> {
        // The People app has no link to one contact.
        crate::shell::open_url("ms-people:")
    }
}

fn text(value: windows::core::Result<windows::core::HSTRING>) -> String {
    value
        .map(|text| text.to_string_lossy())
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn convert(contact: &WinContact) -> Option<Contact> {
    let jobs: Vec<_> = contact
        .JobInfo()
        .map(|jobs| jobs.into_iter().collect())
        .unwrap_or_default();
    let job = jobs.first();
    let mut converted = Contact {
        id: text(contact.Id()),
        name: text(contact.DisplayName()),
        given_name: text(contact.FirstName()),
        family_name: text(contact.LastName()),
        nickname: text(contact.Nickname()),
        organization: job
            .map(|job| joined(&[text(job.CompanyName()), text(job.Department())], ", "))
            .unwrap_or_default(),
        job_title: job.map(|job| text(job.Title())).unwrap_or_default(),
        emails: emails(contact),
        phones: phones(contact),
        addresses: addresses(contact),
        urls: contact
            .Websites()
            .map(|sites| {
                sites
                    .into_iter()
                    .filter_map(|site| site.Uri().ok())
                    .map(|uri| Labeled::new("", text(uri.AbsoluteUri())))
                    .filter(|site| !site.value.is_empty())
                    .collect()
            })
            .unwrap_or_default(),
        birthday: birthday(contact),
        note: text(contact.Notes()),
        photo: None,
        file: None,
    };
    converted.complete_name();
    (!converted.name.is_empty()).then_some(converted)
}

fn joined(parts: &[String], separator: &str) -> String {
    parts
        .iter()
        .filter(|part| !part.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(separator)
}

fn emails(contact: &WinContact) -> Vec<Labeled> {
    let Ok(emails) = contact.Emails() else {
        return Vec::new();
    };
    emails
        .into_iter()
        .map(|email| {
            let label = match email.Kind() {
                Ok(ContactEmailKind::Work) => "work",
                Ok(ContactEmailKind::Personal) => "home",
                _ => "",
            };
            Labeled::new(label, text(email.Address()))
        })
        .filter(|email| !email.value.is_empty())
        .collect()
}

fn phones(contact: &WinContact) -> Vec<Labeled> {
    let Ok(phones) = contact.Phones() else {
        return Vec::new();
    };
    phones
        .into_iter()
        .map(|phone| {
            let label = match phone.Kind() {
                Ok(ContactPhoneKind::Mobile) => "mobile",
                Ok(ContactPhoneKind::Home) => "home",
                Ok(ContactPhoneKind::Work | ContactPhoneKind::Company) => "work",
                Ok(ContactPhoneKind::Pager) => "pager",
                Ok(ContactPhoneKind::BusinessFax) => "work fax",
                Ok(ContactPhoneKind::HomeFax) => "home fax",
                _ => "",
            };
            Labeled::new(label, text(phone.Number()))
        })
        .filter(|phone| !phone.value.is_empty())
        .collect()
}

fn addresses(contact: &WinContact) -> Vec<Labeled> {
    let Ok(addresses) = contact.Addresses() else {
        return Vec::new();
    };
    addresses
        .into_iter()
        .map(|address| {
            let label = match address.Kind() {
                Ok(ContactAddressKind::Home) => "home",
                Ok(ContactAddressKind::Work) => "work",
                _ => "",
            };
            let town = joined(&[text(address.PostalCode()), text(address.Locality())], " ");
            let line = joined(
                &[
                    text(address.StreetAddress()),
                    town,
                    text(address.Region()),
                    text(address.Country()),
                ],
                ", ",
            );
            Labeled::new(label, line)
        })
        .filter(|address| !address.value.is_empty())
        .collect()
}

fn birthday(contact: &WinContact) -> Option<Birthday> {
    let date = contact.ImportantDates().ok()?.into_iter().find(|date| {
        date.Kind()
            .is_ok_and(|kind| kind == ContactDateKind::Birthday)
    })?;
    let month = date.Month().ok()?.Value().ok()?;
    let day = date.Day().ok()?.Value().ok()?;
    Some(Birthday {
        year: date
            .Year()
            .ok()
            .and_then(|year| year.Value().ok())
            .and_then(|year| i16::try_from(year).ok()),
        month: i8::try_from(month).ok()?,
        day: i8::try_from(day).ok()?,
    })
}
