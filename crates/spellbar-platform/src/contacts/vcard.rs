//! Reading vCard 2.1, 3.0 and 4.0 (RFC 6350) with `calcard`.
//!
//! Labels come from the `TYPE` parameters (`work`, `home`, `mobile`) or from the
//! `X-ABLabel` of the property's group, which address books from Apple write for custom
//! labels. Preferred values (`PREF` or `TYPE=pref`) come first.

use calcard::vcard::{VCard, VCardEntry, VCardParameterName, VCardParameterValue, VCardProperty};
use calcard::vcard::{VCardKind, VCardType, VCardValue};
use calcard::{Entry, Parser};

use super::{Birthday, Contact, Labeled, Photo};

/// The contacts in `text`, which may hold many vCards. Cards that cannot be read are left
/// out; contact groups (`KIND:group`) too.
pub fn parse(text: &str) -> Vec<Contact> {
    let mut parser = Parser::new(text);
    let mut contacts = Vec::new();
    loop {
        match parser.entry() {
            Entry::VCard(card) => {
                if let Some(contact) = contact(&card) {
                    contacts.push(contact);
                }
            }
            Entry::Eof => break,
            // Calendars in a contacts file, and lines that are not vCard, are skipped.
            _ => {}
        }
    }
    contacts
}

fn contact(card: &VCard) -> Option<Contact> {
    let is_group = card.property(&VCardProperty::Kind).is_some_and(|kind| {
        kind.values
            .first()
            .and_then(VCardValue::as_text)
            .is_some_and(|text| text.eq_ignore_ascii_case("group"))
            || matches!(
                kind.values.first(),
                Some(VCardValue::Kind(VCardKind::Group))
            )
    });
    if is_group {
        return None;
    }
    let mut contact = Contact {
        id: card.uid().unwrap_or_default().to_owned(),
        ..Contact::default()
    };
    let mut emails = Vec::new();
    let mut phones = Vec::new();
    for entry in &card.entries {
        match &entry.name {
            VCardProperty::Fn => contact.name = text(entry),
            VCardProperty::N => {
                contact.family_name = component(entry, 0);
                contact.given_name = component(entry, 1);
            }
            VCardProperty::Nickname => contact.nickname = joined(entry, ", "),
            VCardProperty::Org => contact.organization = joined(entry, ", "),
            VCardProperty::Title => contact.job_title = text(entry),
            VCardProperty::Email => {
                let value = text(entry);
                if !value.is_empty() {
                    emails.push((preference(entry), Labeled::new(label(card, entry), value)));
                }
            }
            VCardProperty::Tel => {
                let value = text(entry);
                let value = value
                    .strip_prefix("tel:")
                    .unwrap_or(&value)
                    .trim()
                    .to_owned();
                if !value.is_empty() {
                    phones.push((preference(entry), Labeled::new(label(card, entry), value)));
                }
            }
            VCardProperty::Adr => {
                let address = address(entry);
                if !address.is_empty() {
                    contact
                        .addresses
                        .push(Labeled::new(label(card, entry), address));
                }
            }
            VCardProperty::Url => {
                let value = text(entry);
                if !value.is_empty() {
                    contact.urls.push(Labeled::new(label(card, entry), value));
                }
            }
            VCardProperty::Bday => contact.birthday = birthday(entry),
            VCardProperty::Note => contact.note = text(entry),
            VCardProperty::Photo if contact.photo.is_none() => {
                contact.photo = entry.values.first().and_then(photo);
            }
            _ => {}
        }
    }
    // Stable: values with the same preference keep the card's order.
    emails.sort_by_key(|(pref, _)| *pref);
    phones.sort_by_key(|(pref, _)| *pref);
    contact.emails = emails.into_iter().map(|(_, value)| value).collect();
    contact.phones = phones.into_iter().map(|(_, value)| value).collect();
    contact.complete_name();
    (!contact.name.is_empty()).then_some(contact)
}

fn text(entry: &VCardEntry) -> String {
    entry
        .values
        .iter()
        .find_map(VCardValue::as_text)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn component(entry: &VCardEntry, at: usize) -> String {
    match entry.values.get(at) {
        Some(VCardValue::Text(text)) => text.trim().to_owned(),
        Some(VCardValue::Component(parts)) => parts.join(" ").trim().to_owned(),
        _ => String::new(),
    }
}

fn joined(entry: &VCardEntry, separator: &str) -> String {
    entry
        .values
        .iter()
        .filter_map(VCardValue::as_text)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(separator)
}

/// Street, then postal code and town, then region and country, on one line.
fn address(entry: &VCardEntry) -> String {
    let part = |at| component(entry, at);
    let town = [part(5), part(3)]
        .into_iter()
        .filter(|piece| !piece.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    [part(0), part(1), part(2), town, part(4), part(6)]
        .into_iter()
        .filter(|piece| !piece.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Lower comes first: `PREF=1` before `PREF=2`, `TYPE=pref` like `PREF=1`, none last.
fn preference(entry: &VCardEntry) -> u32 {
    let mut preference = u32::MAX;
    for param in &entry.params {
        match (&param.name, &param.value) {
            (VCardParameterName::Pref, VCardParameterValue::Integer(rank)) => {
                preference = preference.min(*rank);
            }
            (VCardParameterName::Pref, VCardParameterValue::Text(rank)) => {
                if let Ok(rank) = rank.trim().parse() {
                    preference = preference.min(rank);
                }
            }
            (VCardParameterName::Type, VCardParameterValue::Text(kind))
                if kind.eq_ignore_ascii_case("pref") =>
            {
                preference = preference.min(1);
            }
            _ => {}
        }
    }
    preference
}

/// The label of a property: its group's `X-ABLabel`, else its first telling `TYPE`.
fn label(card: &VCard, entry: &VCardEntry) -> String {
    if let Some(group) = &entry.group {
        let custom = card.entries.iter().find(|other| {
            other.group.as_deref() == Some(group.as_str())
                && matches!(&other.name, VCardProperty::Other(name) if name.eq_ignore_ascii_case("X-ABLabel"))
        });
        if let Some(custom) = custom {
            let text = text(custom);
            // Built-in labels are written as `_$!<Mobile>!$_`.
            let text = text
                .strip_prefix("_$!<")
                .and_then(|rest| rest.strip_suffix(">!$_"))
                .unwrap_or(&text);
            if !text.is_empty() {
                return text.to_lowercase();
            }
        }
    }
    let mut labels = Vec::new();
    for param in &entry.params {
        if param.name != VCardParameterName::Type {
            continue;
        }
        let word = match &param.value {
            VCardParameterValue::Type(kind) => type_label(kind),
            VCardParameterValue::Text(text) => match text.to_ascii_lowercase().as_str() {
                "mobile" | "iphone" => Some("mobile"),
                "main" => Some("main"),
                "other" => Some("other"),
                "school" => Some("school"),
                _ => None,
            },
            _ => None,
        };
        if let Some(word) = word
            && !labels.contains(&word)
        {
            labels.push(word);
        }
    }
    // "home fax" reads better than "fax home"; a lone "voice" says nothing.
    labels.sort_by_key(|word| matches!(*word, "fax" | "pager" | "mobile"));
    labels.retain(|word| *word != "voice");
    labels.join(" ")
}

fn type_label(kind: &VCardType) -> Option<&'static str> {
    Some(match kind {
        VCardType::Work => "work",
        VCardType::Home => "home",
        VCardType::Cell => "mobile",
        VCardType::Fax => "fax",
        VCardType::Pager => "pager",
        VCardType::Voice => "voice",
        VCardType::MainNumber => "main",
        VCardType::Video => "video",
        VCardType::Text => "text",
        _ => return None,
    })
}

fn birthday(entry: &VCardEntry) -> Option<Birthday> {
    let date = entry.values.first()?.as_partial_date_time()?;
    let month = i8::try_from(date.month?).ok()?;
    let day = i8::try_from(date.day?).ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(Birthday {
        // Address books write 1604 or 0000 for a birthday without a year.
        year: date
            .year
            .and_then(|year| i16::try_from(year).ok())
            .filter(|year| *year > 1604),
        month,
        day,
    })
}

fn photo(value: &VCardValue) -> Option<Photo> {
    match value {
        VCardValue::Binary(data) => Photo::sniff(data.data.clone()),
        // A link to a picture elsewhere is not fetched: Spellbar makes no requests for it.
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADA: &str = "BEGIN:VCARD\r
VERSION:3.0\r
FN:Ada Lovelace\r
N:Lovelace;Ada;King;Countess;\r
NICKNAME:Ada,Enchantress\r
ORG:Analytical Engines;Research\r
TITLE:Mathematician\r
EMAIL;TYPE=INTERNET:ada@home.example\r
EMAIL;TYPE=INTERNET,WORK,pref:ada@example.org\r
item1.TEL:+44 20 7946 0003\r
item1.X-ABLabel:_$!<Mobile>!$_\r
item2.TEL:+44 20 7946 0004\r
item2.X-ABLabel:Lab\r
TEL;TYPE=\"voice,home\":020 7946 0002\r
TEL;TYPE=HOME,FAX:020 7946 0005\r
ADR;TYPE=HOME:;;12 St James's Square;London;;SW1Y 4JH;United Kingdom\r
URL:https://example.org/ada\r
BDAY:1815-12-10\r
NOTE:First programmer.\\nSecond line\r
PHOTO;ENCODING=b;TYPE=JPEG:/9j/4AAQSkZJRgABAQ==\r
UID:ada-1\r
END:VCARD\r
";

    #[test]
    fn reads_a_full_vcard_3() {
        let contacts = parse(ADA);
        assert_eq!(contacts.len(), 1);
        let ada = &contacts[0];
        assert_eq!(ada.id, "ada-1");
        assert_eq!(ada.name, "Ada Lovelace");
        assert_eq!(ada.given_name, "Ada");
        assert_eq!(ada.family_name, "Lovelace");
        assert_eq!(ada.nickname, "Ada, Enchantress");
        assert_eq!(ada.organization, "Analytical Engines, Research");
        assert_eq!(ada.job_title, "Mathematician");
        assert_eq!(
            ada.emails,
            vec![
                Labeled::new("work", "ada@example.org"),
                Labeled::new("", "ada@home.example"),
            ]
        );
        assert_eq!(
            ada.phones,
            vec![
                Labeled::new("mobile", "+44 20 7946 0003"),
                Labeled::new("lab", "+44 20 7946 0004"),
                Labeled::new("home", "020 7946 0002"),
                Labeled::new("home fax", "020 7946 0005"),
            ]
        );
        assert_eq!(
            ada.addresses,
            vec![Labeled::new(
                "home",
                "12 St James's Square, SW1Y 4JH London, United Kingdom"
            )]
        );
        assert_eq!(ada.urls, vec![Labeled::new("", "https://example.org/ada")]);
        assert_eq!(
            ada.birthday,
            Some(Birthday {
                year: Some(1815),
                month: 12,
                day: 10
            })
        );
        assert_eq!(ada.note, "First programmer.\nSecond line");
        assert_eq!(
            ada.photo.as_ref().map(|photo| photo.mime),
            Some("image/jpeg")
        );
    }

    #[test]
    fn reads_vcard_4_with_uris_and_skips_groups() {
        let text = "BEGIN:VCARD
VERSION:4.0
FN:Grace Hopper
BDAY:--1209
PHOTO:data:image/png;base64,iVBORw0KGgo=
TEL;VALUE=uri;TYPE=\"voice,cell\";PREF=2:tel:+1-555-555-0100
TEL;VALUE=uri;TYPE=work;PREF=1:tel:+1-555-555-0199
END:VCARD
BEGIN:VCARD
VERSION:4.0
KIND:group
FN:Team
MEMBER:urn:uuid:1
END:VCARD
BEGIN:VCARD
VERSION:4.0
ORG:Acme Corp
EMAIL:hello@acme.example
END:VCARD
BEGIN:VCARD
VERSION:4.0
NOTE:nothing to call it by
END:VCARD
";
        let contacts = parse(text);
        let names: Vec<_> = contacts
            .iter()
            .map(|contact| contact.name.as_str())
            .collect();
        assert_eq!(names, vec!["Grace Hopper", "Acme Corp"]);
        let grace = &contacts[0];
        assert_eq!(
            grace.phones,
            vec![
                Labeled::new("work", "+1-555-555-0199"),
                Labeled::new("mobile", "+1-555-555-0100"),
            ]
        );
        assert_eq!(
            grace.birthday,
            Some(Birthday {
                year: None,
                month: 12,
                day: 9
            })
        );
        assert_eq!(
            grace.photo.as_ref().map(|photo| photo.mime),
            Some("image/png")
        );
    }

    #[test]
    fn reads_vcard_2_1_with_folded_lines() {
        let text = "BEGIN:VCARD\r\nVERSION:2.1\r\nN:Turing;Alan\r\nTEL;CELL:+44 161 496 0000\r\nEMAIL;INTERNET:alan@exa\r\n mple.org\r\nEND:VCARD\r\n";
        let contacts = parse(text);
        assert_eq!(contacts.len(), 1);
        assert_eq!(contacts[0].name, "Alan Turing");
        assert_eq!(contacts[0].emails[0].value, "alan@example.org");
        assert_eq!(contacts[0].phones[0].value, "+44 161 496 0000");
    }

    #[test]
    fn birthdays_without_a_year_written_as_a_placeholder_year() {
        let text = "BEGIN:VCARD\nVERSION:3.0\nFN:Someone\nBDAY:1604-03-15\nEND:VCARD\n";
        assert_eq!(
            parse(text)[0].birthday,
            Some(Birthday {
                year: None,
                month: 3,
                day: 15
            })
        );
    }

    #[test]
    fn garbage_gives_nothing() {
        assert!(parse("").is_empty());
        assert!(parse("hello\nworld").is_empty());
        assert!(parse("BEGIN:VCARD\nFN:Unterminated").len() <= 1);
    }
}
