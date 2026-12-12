//! The macOS address book through the Contacts framework.
//!
//! Reading needs the Contacts permission. macOS asks the user once, when Spellbar first
//! requests it, and only for an app whose `Info.plist` explains why
//! (`NSContactsUsageDescription`); without the explanation the request would end the
//! process, so development builds without a bundle report the store as unavailable.
//! Notes are not read: macOS reserves them for apps with a special entitlement.

use std::cell::RefCell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2_contacts::{
    CNAuthorizationStatus, CNContact, CNContactBirthdayKey, CNContactDepartmentNameKey,
    CNContactEmailAddressesKey, CNContactFamilyNameKey, CNContactFetchRequest, CNContactFormatter,
    CNContactFormatterStyle, CNContactGivenNameKey, CNContactJobTitleKey, CNContactNicknameKey,
    CNContactOrganizationNameKey, CNContactPhoneNumbersKey, CNContactPostalAddressesKey,
    CNContactStore, CNContactThumbnailImageDataKey, CNContactUrlAddressesKey, CNEntityType,
    CNKeyDescriptor, CNLabeledValue, CNPostalAddressFormatter, CNPostalAddressFormatterStyle,
};
use objc2_foundation::{NSArray, NSBundle, NSDateComponentUndefined, NSError, NSString, ns_string};

use super::{Access, Birthday, Contact, ContactStore, Labeled, Photo};
use crate::{Error, Result};

#[derive(Debug)]
pub(super) struct SystemContacts;

/// Whether the app explains why it reads contacts, which macOS requires before asking.
fn explained() -> bool {
    NSBundle::mainBundle()
        .objectForInfoDictionaryKey(ns_string!("NSContactsUsageDescription"))
        .is_some()
}

fn status() -> Access {
    // SAFETY: a class method without preconditions.
    let status =
        unsafe { CNContactStore::authorizationStatusForEntityType(CNEntityType::Contacts) };
    match status {
        CNAuthorizationStatus::Authorized | CNAuthorizationStatus::Limited => Access::Granted,
        CNAuthorizationStatus::NotDetermined if explained() => Access::NotDetermined,
        CNAuthorizationStatus::NotDetermined => Access::Unavailable(
            "Contacts can be read once Spellbar runs as an installed app.".into(),
        ),
        _ => Access::Denied,
    }
}

impl ContactStore for SystemContacts {
    fn name(&self) -> String {
        "Contacts".into()
    }

    fn access(&self) -> Access {
        status()
    }

    fn request_access(&self) -> Access {
        if status() != Access::NotDetermined {
            return status();
        }
        let handler = RcBlock::new(|granted: Bool, _error: *mut NSError| {
            log::info!(
                "access to contacts {}",
                if granted.as_bool() {
                    "allowed"
                } else {
                    "refused"
                }
            );
        });
        // SAFETY: the store is new and the handler lives as long as the request needs.
        unsafe {
            CNContactStore::new()
                .requestAccessForEntityType_completionHandler(CNEntityType::Contacts, &handler);
        }
        status()
    }

    fn contacts(&self) -> Result<Vec<Contact>> {
        if !status().is_granted() {
            return Err(Error::PermissionDenied(crate::Permission::Contacts));
        }
        read_all()
    }

    fn open(&self, contact: &Contact) -> Result<()> {
        // The Contacts app shows a person given by identifier.
        crate::shell::open_url(&format!("addressbook://{}", contact.id))
    }
}

fn keys() -> Retained<NSArray<ProtocolObject<dyn CNKeyDescriptor>>> {
    // SAFETY: the keys are constants of the framework.
    let names: [&NSString; 12] = unsafe {
        [
            CNContactGivenNameKey,
            CNContactFamilyNameKey,
            CNContactNicknameKey,
            CNContactOrganizationNameKey,
            CNContactDepartmentNameKey,
            CNContactJobTitleKey,
            CNContactEmailAddressesKey,
            CNContactPhoneNumbersKey,
            CNContactPostalAddressesKey,
            CNContactUrlAddressesKey,
            CNContactBirthdayKey,
            CNContactThumbnailImageDataKey,
        ]
    };
    let mut keys: Vec<Retained<ProtocolObject<dyn CNKeyDescriptor>>> = names
        .iter()
        .map(|name| ProtocolObject::from_retained(NSString::from_str(&name.to_string())))
        .collect();
    // SAFETY: a class method without preconditions.
    keys.push(unsafe {
        CNContactFormatter::descriptorForRequiredKeysForStyle(CNContactFormatterStyle::FullName)
    });
    NSArray::from_retained_slice(&keys)
}

fn read_all() -> Result<Vec<Contact>> {
    let store = unsafe { CNContactStore::new() };
    // SAFETY: the keys are valid descriptors.
    let request = unsafe {
        CNContactFetchRequest::initWithKeysToFetch(CNContactFetchRequest::alloc(), &keys())
    };
    let contacts = RefCell::new(Vec::new());
    let block = RcBlock::new(|contact: NonNull<CNContact>, _stop: NonNull<Bool>| {
        // SAFETY: the store passes a valid contact that lives for the call.
        let contact = unsafe { contact.as_ref() };
        if let Some(contact) = convert(contact) {
            contacts.borrow_mut().push(contact);
        }
    });
    let mut error = None;
    // SAFETY: the request and the block live for the call, which runs the block on this
    // thread before it returns.
    let done = unsafe {
        store.enumerateContactsWithFetchRequest_error_usingBlock(&request, Some(&mut error), &block)
    };
    drop(block);
    if !done {
        let message = error.map_or_else(|| "unknown error".to_owned(), |error| error.to_string());
        return Err(Error::os("CNContactStore", message));
    }
    Ok(contacts.into_inner())
}

/// A label such as `_$!<Mobile>!$_` in the user's language.
fn label(label: Option<Retained<NSString>>) -> String {
    label.map_or_else(String::new, |label| {
        // SAFETY: a class method without preconditions.
        unsafe { CNLabeledValue::<NSString>::localizedStringForLabel(&label) }
            .to_string()
            .to_lowercase()
    })
}

fn convert(contact: &CNContact) -> Option<Contact> {
    // SAFETY: every property read here was fetched (see `keys`).
    unsafe {
        let organization = [
            contact.organizationName().to_string(),
            contact.departmentName().to_string(),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
        let mut converted = Contact {
            id: contact.identifier().to_string(),
            name: CNContactFormatter::stringFromContact_style(
                contact,
                CNContactFormatterStyle::FullName,
            )
            .map(|name| name.to_string())
            .unwrap_or_default(),
            given_name: contact.givenName().to_string(),
            family_name: contact.familyName().to_string(),
            nickname: contact.nickname().to_string(),
            organization,
            job_title: contact.jobTitle().to_string(),
            emails: contact
                .emailAddresses()
                .iter()
                .map(|value| Labeled::new(label(value.label()), value.value().to_string()))
                .collect(),
            phones: contact
                .phoneNumbers()
                .iter()
                .map(|value| {
                    Labeled::new(
                        label(value.label()),
                        value.value().stringValue().to_string(),
                    )
                })
                .collect(),
            addresses: contact
                .postalAddresses()
                .iter()
                .map(|value| {
                    let text = CNPostalAddressFormatter::stringFromPostalAddress_style(
                        &value.value(),
                        CNPostalAddressFormatterStyle::MailingAddress,
                    )
                    .to_string();
                    let line = text
                        .lines()
                        .map(str::trim)
                        .filter(|line| !line.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                    Labeled::new(label(value.label()), line)
                })
                .collect(),
            urls: contact
                .urlAddresses()
                .iter()
                .map(|value| Labeled::new(label(value.label()), value.value().to_string()))
                .collect(),
            birthday: contact.birthday().and_then(|date| {
                let part = |value: isize| (value != NSDateComponentUndefined).then_some(value);
                Some(Birthday {
                    year: part(date.year()).and_then(|year| i16::try_from(year).ok()),
                    month: i8::try_from(part(date.month())?).ok()?,
                    day: i8::try_from(part(date.day())?).ok()?,
                })
            }),
            note: String::new(),
            photo: contact
                .thumbnailImageData()
                .and_then(|data| Photo::sniff(data.to_vec())),
            file: None,
        };
        converted.complete_name();
        (!converted.name.is_empty()).then_some(converted)
    }
}
