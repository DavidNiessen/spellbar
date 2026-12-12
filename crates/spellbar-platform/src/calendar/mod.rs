//! Calendars and their events from the operating system and from iCalendar files (CAL-1).
//!
//! Every source is a [`CalendarStore`]: [`system`] is this system's calendar database, and
//! [`IcsFolders`] reads `.ics` files below folders, such as the calendars a sync tool keeps
//! (vdirsyncer) or exported ones. Stores answer with the occurrences in a time range:
//! recurring events come expanded, with their exceptions applied.
//!
//! | System | Calendars | Asking |
//! | --- | --- | --- |
//! | macOS | EventKit (`EKEventStore`) | The Calendars permission (full access), asked on first use |
//! | Windows | `Windows.ApplicationModel.Appointments` | Needs package identity; unpackaged builds report the store as unavailable |
//! | Linux | Evolution Data Server over D-Bus (GNOME's calendars, including online accounts) | Nothing |
//!
//! Nothing is written, and nothing leaves the computer.

mod files;
pub mod ics;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::path::PathBuf;
use std::sync::Arc;

pub use files::IcsFolders;
use jiff::Timestamp;

use crate::Result;
pub use crate::pim::Access;

/// A calendar: a collection of events with a name and a color.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Calendar {
    /// Identifies the calendar, stable across reads: the system's identifier, or the folder
    /// or file it is read from.
    pub id: String,
    /// Its name.
    pub title: String,
    /// The account or place it belongs to ("iCloud", "On This Computer", a folder).
    pub account: String,
    /// Its color as `#rrggbb`, when the source gives one.
    pub color: Option<String>,
}

/// Whether an event takes place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EventStatus {
    /// It does.
    #[default]
    Confirmed,
    /// Perhaps.
    Tentative,
    /// It was cancelled but is still in the calendar.
    Cancelled,
}

/// One occurrence of an event.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Event {
    /// Identifies this occurrence among the store's.
    pub id: String,
    /// The event's own identifier, shared by all its occurrences.
    pub uid: String,
    /// The calendar's [`Calendar::id`].
    pub calendar_id: String,
    /// Its title.
    pub title: String,
    /// When it starts; local midnight for all-day events.
    pub start: Timestamp,
    /// When it ends (exclusive); local midnight after the last day for all-day events.
    pub end: Timestamp,
    /// Takes whole days, without a time.
    pub all_day: bool,
    /// Where: an address, a room or a link.
    pub location: String,
    /// The description.
    pub notes: String,
    /// The web page the event names.
    pub url: String,
    /// Video call links the source states as such (iCalendar `CONFERENCE` and the
    /// properties calendar services add).
    pub conference: Vec<String>,
    /// Whether it takes place.
    pub status: EventStatus,
    /// Who organizes it: name, else address.
    pub organizer: String,
    /// Who is invited: names, else addresses.
    pub attendees: Vec<String>,
    /// The iCalendar file it came from, for events read from files.
    pub file: Option<PathBuf>,
}

/// What a store holds in a time range.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Schedule {
    /// Every calendar, also those without events in the range.
    pub calendars: Vec<Calendar>,
    /// The occurrences that overlap the range, in no particular order.
    pub events: Vec<Event>,
}

/// A source of calendars.
pub trait CalendarStore: Send + Sync + std::fmt::Debug {
    /// The source's name for the user: "Calendar", "Evolution", "iCalendar Files".
    fn name(&self) -> String;
    /// Whether Spellbar may read it.
    fn access(&self) -> Access;
    /// Asks the user for access where the system asks, and tells what it is now. The
    /// answer may come later, as the user decides; ask [`access`](Self::access) again.
    fn request_access(&self) -> Access {
        self.access()
    }
    /// The calendars, and the occurrences of their events that overlap `from..to`.
    /// Blocking: call it off the UI thread.
    ///
    /// # Errors
    ///
    /// When the store cannot be read, or access is not granted.
    fn schedule(&self, from: Timestamp, to: Timestamp) -> Result<Schedule>;
    /// Shows `event` in the application that manages this store.
    ///
    /// # Errors
    ///
    /// When there is no such application, or it cannot be started.
    fn open(&self, event: &Event) -> Result<()>;
}

/// This system's calendars.
pub fn system() -> Arc<dyn CalendarStore> {
    #[cfg(target_os = "macos")]
    return Arc::new(macos::SystemCalendar);
    #[cfg(windows)]
    return Arc::new(windows::SystemCalendar);
    #[cfg(target_os = "linux")]
    return Arc::new(linux::SystemCalendar);
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    return Arc::new(Unsupported);
}

/// The calendar of a system without one.
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
#[derive(Debug)]
struct Unsupported;

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
impl CalendarStore for Unsupported {
    fn name(&self) -> String {
        "Calendar".into()
    }

    fn access(&self) -> Access {
        Access::Unavailable("This system has no calendar Spellbar can read.".into())
    }

    fn schedule(&self, _from: Timestamp, _to: Timestamp) -> Result<Schedule> {
        Err(crate::Error::unsupported("the system calendar"))
    }

    fn open(&self, _event: &Event) -> Result<()> {
        Err(crate::Error::unsupported("the system calendar"))
    }
}

/// The IANA name of the system's time zone, which floating times and all-day events follow;
/// UTC when the system does not say.
pub fn local_zone() -> String {
    jiff::tz::TimeZone::system()
        .iana_name()
        .unwrap_or("UTC")
        .to_owned()
}
