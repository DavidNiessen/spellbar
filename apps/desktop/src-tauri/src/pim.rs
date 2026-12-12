//! Contacts (CONTACT-1) and calendars (CAL-1) in the desktop app: the system's stores and
//! the folders of the settings, registered with root search while the settings want them.

use std::sync::Arc;

use spellbar_builtins::calendar::{self, CalendarHost, Calendars};
use spellbar_builtins::contacts::{self, Contacts, ContactsHost, ContactsProvider};
use spellbar_builtins::general;
use spellbar_core::SearchEngine;

/// Contacts and calendars, kept to apply changed settings and for the settings window.
pub struct PimRuntime {
    /// The contacts.
    pub contacts: Arc<Contacts>,
    /// The calendars.
    pub calendars: Arc<Calendars>,
}

/// Opens links with the system's handlers.
struct DesktopHost;

impl ContactsHost for DesktopHost {
    fn open_url(&self, url: &str) -> Result<(), String> {
        spellbar_platform::shell::open_url(url).map_err(|error| error.to_string())
    }
}

impl CalendarHost for DesktopHost {
    fn open_url(&self, url: &str) -> Result<(), String> {
        spellbar_platform::shell::open_url(url).map_err(|error| error.to_string())
    }
}

/// Starts reading contacts and calendars, and registers their commands as the settings say.
pub fn start(
    engine: &SearchEngine,
    contact_settings: &general::Contacts,
    calendar_settings: &general::CalendarSettings,
) -> PimRuntime {
    let home = std::env::home_dir();
    let host = Arc::new(DesktopHost);
    let contacts = Contacts::new(
        host.clone(),
        Some(spellbar_platform::contacts::system()),
        home.clone(),
    );
    let zone = jiff::tz::TimeZone::system();
    let calendars = Calendars::new(
        host,
        Some(spellbar_platform::calendar::system()),
        home,
        zone,
    );
    let runtime = PimRuntime {
        contacts,
        calendars,
    };
    runtime.apply(engine, contact_settings, calendar_settings);
    runtime.contacts.start();
    runtime.calendars.start();
    runtime
}

impl PimRuntime {
    /// Applies the contact and calendar settings: registers or removes the commands, and
    /// reads the folders they name.
    pub fn apply(
        &self,
        engine: &SearchEngine,
        contact_settings: &general::Contacts,
        calendar_settings: &general::CalendarSettings,
    ) {
        self.contacts
            .set_preferences(contact_settings.enabled, contact_settings.folders.clone());
        if contact_settings.enabled {
            engine.register(Arc::new(ContactsProvider::new(&self.contacts)));
            engine.register(Arc::new(contacts::commands(&self.contacts)));
        } else {
            engine.unregister(contacts::PROVIDER);
            engine.unregister(contacts::COMMANDS);
        }
        self.calendars.set_preferences(
            calendar_settings.enabled,
            calendar_settings.folders.clone(),
            calendar_settings.hidden.clone(),
        );
        if calendar_settings.enabled {
            engine.register(Arc::new(calendar::commands(&self.calendars)));
        } else {
            engine.unregister(calendar::PROVIDER);
        }
    }
}

/// The folders read for vCard files when the settings name none.
pub fn default_contact_folders() -> Vec<String> {
    contacts::default_folders(std::env::home_dir().as_deref())
        .iter()
        .map(|folder| folder.display().to_string())
        .collect()
}

/// The folders read for iCalendar files when the settings name none.
pub fn default_calendar_folders() -> Vec<String> {
    calendar::default_folders(std::env::home_dir().as_deref())
        .iter()
        .map(|folder| folder.display().to_string())
        .collect()
}
