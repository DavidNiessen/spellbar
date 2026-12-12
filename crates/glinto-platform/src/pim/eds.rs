//! Evolution Data Server, which keeps the address books and calendars of GNOME and of the
//! online accounts set up there, over the session bus.
//!
//! The source registry lists the sources as key files. A factory opens one source and names
//! the object (and the bus name of the process) that serves it; that object lives as long as
//! the connection that opened it, so one connection is used for a whole read. The services'
//! bus names carry a version (`Calendar8` in 2024); the highest one the bus knows is used.

use std::collections::HashMap;
use std::time::Duration;

use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::blocking::fdo::{DBusProxy, ObjectManagerProxy};
use zbus::zvariant::OwnedValue;

/// How long a call may take: a factory may start a backend that talks to a server first.
const TIMEOUT: Duration = Duration::from_secs(20);
const PREFIX: &str = "org.gnome.evolution.dataserver.";
const SOURCES_PATH: &str = "/org/gnome/evolution/dataserver/SourceManager";
const SOURCE_INTERFACE: &str = "org.gnome.evolution.dataserver.Source";

/// Which kind of source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Address books.
    Contacts,
    /// Calendars of events.
    Calendar,
}

impl Kind {
    /// The key file group a source of this kind has.
    fn group(self) -> &'static str {
        match self {
            Self::Contacts => "Address Book",
            Self::Calendar => "Calendar",
        }
    }

    /// The service's bus name without its version.
    fn service(self) -> &'static str {
        match self {
            Self::Contacts => "AddressBook",
            Self::Calendar => "Calendar",
        }
    }

    fn factory_path(self) -> &'static str {
        match self {
            Self::Contacts => "/org/gnome/evolution/dataserver/AddressBookFactory",
            Self::Calendar => "/org/gnome/evolution/dataserver/CalendarFactory",
        }
    }

    fn factory_interface(self) -> &'static str {
        match self {
            Self::Contacts => "org.gnome.evolution.dataserver.AddressBookFactory",
            Self::Calendar => "org.gnome.evolution.dataserver.CalendarFactory",
        }
    }

    fn factory_method(self) -> &'static str {
        match self {
            Self::Contacts => "OpenAddressBook",
            Self::Calendar => "OpenCalendar",
        }
    }

    fn interface(self) -> &'static str {
        match self {
            Self::Contacts => "org.gnome.evolution.dataserver.AddressBook",
            Self::Calendar => "org.gnome.evolution.dataserver.Calendar",
        }
    }
}

/// An address book or calendar the registry lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Source {
    /// The registry's identifier.
    pub uid: String,
    /// Its name.
    pub name: String,
    /// The name of the account it belongs to ("On This Computer", "Google").
    pub account: String,
    /// Its color, for calendars.
    pub color: Option<String>,
}

/// A connection to the session bus with the services' names found on it.
pub(crate) struct Eds {
    connection: Connection,
    names: Vec<String>,
}

impl std::fmt::Debug for Eds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Eds")
            .field("names", &self.names)
            .finish_non_exhaustive()
    }
}

/// An opened address book or calendar.
pub(crate) struct Opened<'a> {
    eds: &'a Eds,
    kind: Kind,
    bus_name: String,
    path: String,
}

impl Eds {
    /// Connects to the session bus; `None` when there is none or the data server is not
    /// installed.
    pub(crate) fn connect() -> Option<Self> {
        let connection = Builder::session()
            .and_then(|builder| builder.method_timeout(TIMEOUT).build())
            .inspect_err(|error| log::debug!("no session bus: {error}"))
            .ok()?;
        let bus = DBusProxy::new(&connection).ok()?;
        let mut names: Vec<String> = bus
            .list_names()
            .unwrap_or_default()
            .into_iter()
            .chain(bus.list_activatable_names().unwrap_or_default())
            .map(|name| name.to_string())
            .filter(|name| name.starts_with(PREFIX))
            .collect();
        names.sort();
        names.dedup();
        let eds = Self { connection, names };
        eds.service("Sources")?;
        Some(eds)
    }

    /// The bus name of `service` with the highest version the bus knows.
    fn service(&self, service: &str) -> Option<String> {
        let prefix = format!("{PREFIX}{service}");
        self.names
            .iter()
            .filter_map(|name| {
                let version: u32 = name.strip_prefix(&prefix)?.parse().ok()?;
                Some((version, name))
            })
            .max()
            .map(|(_, name)| name.clone())
    }

    /// The enabled sources of `kind`.
    pub(crate) fn sources(&self, kind: Kind) -> zbus::Result<Vec<Source>> {
        let Some(registry) = self.service("Sources") else {
            return Ok(Vec::new());
        };
        let manager = ObjectManagerProxy::builder(&self.connection)
            .destination(registry)?
            .path(SOURCES_PATH)?
            .build()?;
        let objects = manager.get_managed_objects()?;
        let mut files = Vec::new();
        for interfaces in objects.values() {
            let Some(properties) = interfaces
                .iter()
                .find(|(name, _)| name.as_str() == SOURCE_INTERFACE)
                .map(|(_, properties)| properties)
            else {
                continue;
            };
            let (Some(uid), Some(data)) = (
                string(properties.get("UID")),
                string(properties.get("Data")),
            ) else {
                continue;
            };
            files.push((uid, KeyFile::parse(&data)));
        }
        Ok(sources_of(kind, &files))
    }

    /// Opens the source `uid`.
    pub(crate) fn open(&self, kind: Kind, uid: &str) -> zbus::Result<Opened<'_>> {
        let factory = self
            .service(kind.service())
            .ok_or_else(|| zbus::Error::Failure(format!("no {} service", kind.service())))?;
        let (path, bus_name): (String, String) = self
            .connection
            .call_method(
                Some(factory.as_str()),
                kind.factory_path(),
                Some(kind.factory_interface()),
                kind.factory_method(),
                &(uid,),
            )?
            .body()
            .deserialize()?;
        let opened = Opened {
            eds: self,
            kind,
            bus_name,
            path,
        };
        opened.call("Open", &())?;
        Ok(opened)
    }
}

impl Opened<'_> {
    fn call<A>(&self, method: &str, args: &A) -> zbus::Result<zbus::Message>
    where
        A: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.eds.connection.call_method(
            Some(self.bus_name.as_str()),
            self.path.as_str(),
            Some(self.kind.interface()),
            method,
            args,
        )
    }

    /// Every contact of an address book, as vCards.
    pub(crate) fn contacts(&self) -> zbus::Result<Vec<String>> {
        self.call("GetContactList", &("",))?.body().deserialize()
    }

    /// The events of a calendar that occur between `from` and `to` (as `YYYYMMDDTHHMMSSZ`),
    /// as `VEVENT`s: recurring events once, with their rule.
    pub(crate) fn events(&self, from: &str, to: &str) -> zbus::Result<Vec<String>> {
        let query = format!("(occur-in-time-range? (make-time \"{from}\") (make-time \"{to}\"))");
        self.call("GetObjectList", &(query.as_str(),))?
            .body()
            .deserialize()
    }

    /// The `VTIMEZONE` of `tzid`, as the calendar knows it.
    pub(crate) fn timezone(&self, tzid: &str) -> zbus::Result<String> {
        self.call("GetTimezone", &(tzid,))?.body().deserialize()
    }
}

fn string(value: Option<&OwnedValue>) -> Option<String> {
    value.and_then(|value| String::try_from(value.clone()).ok())
}

/// The enabled sources of `kind` among the registry's `(uid, key file)` pairs.
fn sources_of(kind: Kind, files: &[(String, KeyFile)]) -> Vec<Source> {
    let display_name = |uid: &str| {
        files
            .iter()
            .find(|(other, _)| other == uid)
            .and_then(|(_, file)| file.get("Data Source", "DisplayName"))
            .unwrap_or_default()
            .to_owned()
    };
    let mut sources: Vec<Source> = files
        .iter()
        .filter(|(_, file)| file.has_group(kind.group()))
        .filter(|(_, file)| file.get("Data Source", "Enabled") != Some("false"))
        .filter(|(_, file)| file.get(kind.group(), "Enabled") != Some("false"))
        .map(|(uid, file)| Source {
            uid: uid.clone(),
            name: file
                .get("Data Source", "DisplayName")
                .unwrap_or(uid)
                .to_owned(),
            account: file
                .get("Data Source", "Parent")
                .map(display_name)
                .unwrap_or_default(),
            color: file
                .get(kind.group(), "Color")
                .and_then(crate::pim::normalize_color),
        })
        .collect();
    sources.sort_by(|a, b| (&a.account, &a.name).cmp(&(&b.account, &b.name)));
    sources
}

/// The groups and keys of a `GLib` key file; localized keys (`Name[de]`) are left out.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct KeyFile {
    groups: HashMap<String, HashMap<String, String>>,
}

impl KeyFile {
    pub(crate) fn parse(text: &str) -> Self {
        let mut file = Self::default();
        let mut group = None;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
            {
                file.groups.entry(name.to_owned()).or_default();
                group = Some(name.to_owned());
                continue;
            }
            let (Some(group), Some((key, value))) = (&group, line.split_once('=')) else {
                continue;
            };
            let key = key.trim();
            if key.contains('[') {
                continue;
            }
            file.groups
                .entry(group.clone())
                .or_default()
                .insert(key.to_owned(), value.trim().to_owned());
        }
        file
    }

    pub(crate) fn has_group(&self, group: &str) -> bool {
        self.groups.contains_key(group)
    }

    pub(crate) fn get(&self, group: &str, key: &str) -> Option<&str> {
        self.groups.get(group)?.get(key).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCAL: &str = "[Data Source]\nDisplayName[de]=Auf diesem Rechner\nDisplayName=On This Computer\nEnabled=true\nParent=\n";
    const PERSONAL: &str = "\n[Data Source]\nDisplayName=Personal\nEnabled=true\nParent=local-stub\n\n[Calendar]\nBackendName=local\nColor=#62a0ea\nSelected=true\n";
    const BIRTHDAYS: &str = "[Data Source]\nDisplayName=Birthdays & Anniversaries\nEnabled=true\nParent=local-stub\n\n[Calendar]\nBackendName=contacts\nColor=#ffbe6f\n";
    const OFF: &str = "[Data Source]\nDisplayName=Old\nEnabled=false\nParent=local-stub\n\n[Calendar]\nBackendName=caldav\n";
    const BOOK: &str = "[Data Source]\nDisplayName=Personal\nEnabled=true\nParent=local-stub\n\n[Address Book]\nBackendName=local\n";

    fn files() -> Vec<(String, KeyFile)> {
        [
            ("local-stub", LOCAL),
            ("system-calendar", PERSONAL),
            ("birthdays", BIRTHDAYS),
            ("old", OFF),
            ("system-address-book", BOOK),
        ]
        .into_iter()
        .map(|(uid, text)| (uid.to_owned(), KeyFile::parse(text)))
        .collect()
    }

    #[test]
    fn key_files_skip_localized_keys_and_comments() {
        let file = KeyFile::parse(&format!("# comment\n{LOCAL}"));
        assert_eq!(
            file.get("Data Source", "DisplayName"),
            Some("On This Computer")
        );
        assert_eq!(file.get("Data Source", "Parent"), Some(""));
        assert!(!file.has_group("Calendar"));
    }

    #[test]
    fn lists_the_enabled_sources_of_a_kind_with_their_account() {
        let calendars = sources_of(Kind::Calendar, &files());
        assert_eq!(
            calendars,
            vec![
                Source {
                    uid: "birthdays".into(),
                    name: "Birthdays & Anniversaries".into(),
                    account: "On This Computer".into(),
                    color: Some("#ffbe6f".into()),
                },
                Source {
                    uid: "system-calendar".into(),
                    name: "Personal".into(),
                    account: "On This Computer".into(),
                    color: Some("#62a0ea".into()),
                },
            ]
        );
        let books = sources_of(Kind::Contacts, &files());
        assert_eq!(books.len(), 1);
        assert_eq!(books[0].uid, "system-address-book");
        assert_eq!(books[0].color, None);
    }
}
