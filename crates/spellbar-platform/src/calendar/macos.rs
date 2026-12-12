//! The macOS calendars through EventKit.
//!
//! Reading needs full access to calendars. macOS asks the user once, when Spellbar first
//! requests it, and only for an app whose `Info.plist` explains why
//! (`NSCalendarsFullAccessUsageDescription` from macOS 14, `NSCalendarsUsageDescription`
//! before); without the explanation the request would end the process, so development
//! builds without a bundle report the store as unavailable. EventKit expands recurring
//! events itself.

use block2::RcBlock;
use jiff::Timestamp;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol};
use objc2::sel;
use objc2_event_kit::{
    EKAuthorizationStatus, EKCalendar, EKEntityType, EKEvent, EKEventStatus, EKEventStore,
    EKParticipant,
};
use objc2_foundation::{NSBundle, NSDate, NSError, NSString, ns_string};

use super::{Access, Calendar, CalendarStore, Event, EventStatus, Schedule};
use crate::{Error, Result};

#[derive(Debug)]
pub(super) struct SystemCalendar;

/// Whether the app explains why it reads calendars, which macOS requires before asking.
fn explained() -> bool {
    let bundle = NSBundle::mainBundle();
    bundle
        .objectForInfoDictionaryKey(ns_string!("NSCalendarsFullAccessUsageDescription"))
        .is_some()
        || bundle
            .objectForInfoDictionaryKey(ns_string!("NSCalendarsUsageDescription"))
            .is_some()
}

fn status() -> Access {
    // SAFETY: a class method without preconditions.
    let status = unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) };
    match status {
        EKAuthorizationStatus::FullAccess => Access::Granted,
        EKAuthorizationStatus::NotDetermined if explained() => Access::NotDetermined,
        EKAuthorizationStatus::NotDetermined => Access::Unavailable(
            "Calendars can be read once Spellbar runs as an installed app.".into(),
        ),
        // Write-only access cannot read events; only System Settings can change it now.
        _ => Access::Denied,
    }
}

impl CalendarStore for SystemCalendar {
    fn name(&self) -> String {
        "Calendar".into()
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
                "access to calendars {}",
                if granted.as_bool() {
                    "allowed"
                } else {
                    "refused"
                }
            );
        });
        // SAFETY: the store is new, the handler is a valid block that EventKit copies.
        unsafe {
            let store = EKEventStore::new();
            if store.respondsToSelector(sel!(requestFullAccessToEventsWithCompletion:)) {
                store.requestFullAccessToEventsWithCompletion(RcBlock::as_ptr(&handler));
            } else {
                #[allow(deprecated, reason = "the only request before macOS 14")]
                store.requestAccessToEntityType_completion(
                    EKEntityType::Event,
                    RcBlock::as_ptr(&handler),
                );
            }
        }
        status()
    }

    fn schedule(&self, from: Timestamp, to: Timestamp) -> Result<Schedule> {
        if !status().is_granted() {
            return Err(Error::PermissionDenied(crate::Permission::Calendars));
        }
        // SAFETY: EventKit's objects are used on this thread only, while they live.
        unsafe {
            let store = EKEventStore::new();
            let calendars = store.calendarsForEntityType(EKEntityType::Event);
            let mut schedule = Schedule {
                calendars: calendars
                    .iter()
                    .map(|calendar| convert_calendar(&calendar))
                    .collect(),
                events: Vec::new(),
            };
            let date = |at: Timestamp| {
                #[allow(clippy::cast_precision_loss, reason = "seconds of this era fit")]
                let seconds = at.as_second() as f64;
                NSDate::dateWithTimeIntervalSince1970(seconds)
            };
            let predicate = store.predicateForEventsWithStartDate_endDate_calendars(
                &date(from),
                &date(to),
                None,
            );
            for event in &store.eventsMatchingPredicate(&predicate) {
                if let Some(event) = convert_event(&event) {
                    schedule.events.push(event);
                }
            }
            Ok(schedule)
        }
    }

    fn open(&self, event: &Event) -> Result<()> {
        // Calendar shows an event given by its identifier.
        let id: String = event
            .uid
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ':' | '_' | '.'))
            .collect();
        crate::shell::open_url(&format!("ical://ekevent/{id}?method=show&options=more"))
    }
}

fn text(value: Option<Retained<NSString>>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

unsafe fn convert_calendar(calendar: &EKCalendar) -> Calendar {
    // SAFETY: the caller passes a calendar of a living store.
    unsafe {
        let color = crate::color::macos::to_srgb(&calendar.color())
            .map(|rgb| format!("#{:02x}{:02x}{:02x}", rgb.r, rgb.g, rgb.b));
        Calendar {
            id: calendar.calendarIdentifier().to_string(),
            title: calendar.title().to_string(),
            account: calendar
                .source()
                .map(|source| source.title().to_string())
                .unwrap_or_default(),
            color,
        }
    }
}

unsafe fn person(participant: &EKParticipant) -> String {
    // SAFETY: the caller passes a participant of a living event.
    unsafe {
        let name = text(participant.name());
        if !name.is_empty() {
            return name;
        }
        let address = participant
            .URL()
            .absoluteString()
            .map(|url| url.to_string())
            .unwrap_or_default();
        address
            .strip_prefix("mailto:")
            .unwrap_or(&address)
            .to_owned()
    }
}

unsafe fn convert_event(event: &EKEvent) -> Option<Event> {
    // SAFETY: the caller passes an event of a living store.
    unsafe {
        let seconds = |date: Retained<NSDate>| {
            #[allow(clippy::cast_possible_truncation, reason = "seconds of this era fit")]
            let seconds = date.timeIntervalSince1970().floor() as i64;
            Timestamp::from_second(seconds).ok()
        };
        let start = seconds(event.startDate())?;
        let end = seconds(event.endDate()).unwrap_or(start);
        let uid = text(event.eventIdentifier());
        Some(Event {
            id: format!("{uid}@{}", start.as_second()),
            uid,
            calendar_id: event
                .calendar()
                .map(|calendar| calendar.calendarIdentifier().to_string())
                .unwrap_or_default(),
            title: event.title().to_string(),
            start,
            end: end.max(start),
            all_day: event.isAllDay(),
            location: text(event.location()),
            notes: text(event.notes()),
            url: event
                .URL()
                .and_then(|url| url.absoluteString())
                .map(|url| url.to_string())
                .unwrap_or_default(),
            conference: Vec::new(),
            status: match event.status() {
                EKEventStatus::Canceled => EventStatus::Cancelled,
                EKEventStatus::Tentative => EventStatus::Tentative,
                _ => EventStatus::Confirmed,
            },
            organizer: event
                .organizer()
                .map(|organizer| person(&organizer))
                .unwrap_or_default(),
            attendees: event
                .attendees()
                .map(|attendees| attendees.iter().map(|attendee| person(&attendee)).collect())
                .unwrap_or_default(),
            file: None,
        })
    }
}
