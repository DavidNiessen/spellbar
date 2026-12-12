//! Reading iCalendar (RFC 5545) with `calcard`, and expanding recurring events into the
//! occurrences of a time range.
//!
//! Expansion follows the rules of the event: `RRULE` and `RDATE`, minus `EXDATE`, with
//! moved or changed occurrences (`RECURRENCE-ID`) in place of the ones they replace. Times
//! are resolved in the event's time zone (IANA names, Windows names and the file's own
//! `VTIMEZONE` definitions), so an event at 09:00 stays at 09:00 local time across a change
//! of daylight saving time. Floating times and all-day events follow the system's zone.
//!
//! Rules are expanded from their first occurrence. A rule without an end is cut off just
//! after the range first, so a daily meeting that began years ago costs a few thousand
//! steps, not an endless walk.

use calcard::common::PartialDateTime;
use calcard::common::timezone::Tz;
use calcard::icalendar::dates::TimeOrDelta;
use calcard::icalendar::{
    ICalendar, ICalendarComponent, ICalendarComponentType, ICalendarEntry, ICalendarParameterName,
    ICalendarProperty, ICalendarStatus, ICalendarValue,
};
use calcard::{Entry, Parser};
use jiff::{Timestamp, ToSpan};

use super::{Event, EventStatus};

/// Most occurrences one file may expand to: a guard against rules that never end.
const LIMIT: usize = 200_000;

/// Properties calendar services use for a meeting's video call link.
const CONFERENCE_PROPERTIES: &[&str] = &[
    "X-GOOGLE-CONFERENCE",
    "X-MICROSOFT-SKYPETEAMSMEETINGURL",
    "X-MICROSOFT-ONLINEMEETINGEXTERNALLINK",
];

/// The calendars (`VCALENDAR` objects) of one iCalendar file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcsFile {
    calendars: Vec<ICalendar>,
}

impl IcsFile {
    /// Parses `text`; parts that are not iCalendar are skipped.
    pub fn parse(text: &str) -> Self {
        let mut parser = Parser::new(text);
        let mut calendars = Vec::new();
        loop {
            match parser.entry() {
                Entry::ICalendar(calendar) => calendars.push(calendar),
                Entry::Eof => break,
                _ => {}
            }
        }
        Self { calendars }
    }

    /// Wraps loose `VEVENT`s and the `VTIMEZONE`s they use into a calendar and parses it,
    /// for stores that hand out components one by one.
    pub fn from_components<'a>(components: impl IntoIterator<Item = &'a str>) -> Self {
        let mut text = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n");
        for component in components {
            text.push_str(component.trim_end());
            text.push_str("\r\n");
        }
        text.push_str("END:VCALENDAR\r\n");
        Self::parse(&text)
    }

    /// Whether the file has no calendar at all.
    pub fn is_empty(&self) -> bool {
        self.calendars.is_empty()
    }

    /// The calendar's name (`X-WR-CALNAME` or `NAME`), if the file gives one.
    pub fn name(&self) -> Option<String> {
        self.root_text(&["X-WR-CALNAME"], &ICalendarProperty::Name)
    }

    /// The calendar's color as `#rrggbb` (`X-APPLE-CALENDAR-COLOR` or `COLOR`), if the file
    /// gives one.
    pub fn color(&self) -> Option<String> {
        self.root_text(&["X-APPLE-CALENDAR-COLOR"], &ICalendarProperty::Color)
            .and_then(|color| crate::pim::normalize_color(&color))
    }

    fn root_text(&self, other: &[&str], standard: &ICalendarProperty) -> Option<String> {
        self.calendars.iter().find_map(|calendar| {
            let root = calendar.components.first()?;
            root.entries
                .iter()
                .find(|entry| {
                    &entry.name == standard
                        || matches!(&entry.name, ICalendarProperty::Other(name) if other.iter().any(|o| name.eq_ignore_ascii_case(o)))
                })
                .and_then(text)
        })
    }

    /// How many different events (by `UID`) the file holds.
    pub fn event_uids(&self) -> usize {
        let mut uids: Vec<&str> = self
            .calendars
            .iter()
            .flat_map(|calendar| &calendar.components)
            .filter(|component| component.component_type == ICalendarComponentType::VEvent)
            .filter_map(ICalendarComponent::uid)
            .collect();
        uids.sort_unstable();
        uids.dedup();
        uids.len()
    }

    /// The `TZID`s the events use, for stores that hand out definitions separately.
    pub fn time_zone_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .calendars
            .iter()
            .flat_map(|calendar| &calendar.components)
            .filter(|component| component.component_type == ICalendarComponentType::VEvent)
            .flat_map(|component| &component.entries)
            .filter_map(ICalendarEntry::tz_id)
            .map(str::to_owned)
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// The occurrences of the events that overlap `from..to`, with times without a zone in
    /// `zone` (an IANA name). Events come without a calendar ID, and with an ID of
    /// `uid@start` (Unix seconds).
    pub fn occurrences(&self, from: Timestamp, to: Timestamp, zone: &str) -> Vec<Event> {
        let tz: Tz = zone.parse().or_else(|()| "UTC".parse()).unwrap_or_default();
        let local = jiff::tz::TimeZone::get(zone).unwrap_or(jiff::tz::TimeZone::UTC);
        let mut events = Vec::new();
        for calendar in self.calendars.iter().flat_map(split) {
            let calendar = bounded(&calendar, to);
            let expanded = calendar.expand_dates(tz, LIMIT);
            for occurrence in expanded.events {
                let Ok(at) = usize::try_from(occurrence.comp_id) else {
                    continue;
                };
                let Some(component) = calendar.components.get(at) else {
                    continue;
                };
                if component.component_type != ICalendarComponentType::VEvent {
                    continue;
                }
                let Some(start) = Timestamp::from_second(occurrence.start.timestamp()).ok() else {
                    continue;
                };
                let end = match occurrence.end {
                    TimeOrDelta::Time(end) => end.timestamp(),
                    TimeOrDelta::Delta(delta) => (occurrence.start + delta).timestamp(),
                };
                let mut end = Timestamp::from_second(end).unwrap_or(start);
                let all_day = is_all_day(component);
                if all_day && end <= start {
                    end = start
                        .to_zoned_datetime(local.clone())
                        .checked_add(1.day())
                        .map_or(start, |next| next.timestamp());
                }
                let overlaps = if end > start {
                    start < to && end > from
                } else {
                    start >= from && start < to
                };
                if overlaps {
                    events.push(event(component, start, end.max(start), all_day));
                }
            }
        }
        events
    }
}

/// `calendar` as calendars that each hold one recurring event (with its exceptions) and
/// one with every other event, all with the time zones: expansion shares one budget of
/// occurrences per calendar, which one long rule must not use up for the others.
fn split(calendar: &ICalendar) -> Vec<std::borrow::Cow<'_, ICalendar>> {
    let events = || {
        calendar
            .components
            .iter()
            .filter(|component| component.component_type.has_time_ranges())
    };
    let mut recurring: Vec<&str> = events()
        .filter(|component| component.is_recurrent())
        .filter_map(ICalendarComponent::uid)
        .collect();
    recurring.sort_unstable();
    recurring.dedup();
    if recurring.len() <= 1 {
        return vec![std::borrow::Cow::Borrowed(calendar)];
    }
    let base = || {
        let mut components: Vec<ICalendarComponent> = calendar
            .components
            .iter()
            .take(1)
            .chain(calendar.timezones())
            .cloned()
            .collect();
        // Time zones are known by their names alone; the links to children go stale.
        for component in &mut components {
            component.component_ids.clear();
        }
        components
    };
    let group =
        |keep: &dyn Fn(Option<&str>) -> bool| {
            let mut components = base();
            components.extend(events().filter(|component| keep(component.uid())).map(
                |component| {
                    let mut component = component.clone();
                    component.component_ids.clear();
                    component
                },
            ));
            std::borrow::Cow::Owned(ICalendar { components })
        };
    let mut calendars: Vec<_> = recurring
        .iter()
        .map(|uid| group(&|other| other == Some(*uid)))
        .collect();
    calendars.push(group(&|other| {
        other.is_none_or(|other| recurring.binary_search(&other).is_err())
    }));
    calendars
}

/// `calendar` with every rule that would run past `to` ending soon after it instead.
fn bounded(calendar: &ICalendar, to: Timestamp) -> std::borrow::Cow<'_, ICalendar> {
    let cut = to.saturating_add(2.days()).unwrap_or(to);
    let cut = cut.to_zoned_datetime(jiff::tz::TimeZone::UTC);
    let needs_cut = |entry: &ICalendarEntry| match entry.values.first() {
        Some(ICalendarValue::RecurrenceRule(rule)) => {
            rule.count.is_none()
                && rule.until.as_ref().is_none_or(|until| {
                    let date = (
                        i32::from(until.year.unwrap_or(u16::MAX)),
                        until.month.unwrap_or(12),
                        until.day.unwrap_or(31),
                    );
                    date > (
                        i32::from(cut.year()),
                        u8::try_from(cut.month()).unwrap_or(12),
                        u8::try_from(cut.day()).unwrap_or(31),
                    )
                })
        }
        _ => false,
    };
    let any = calendar
        .components
        .iter()
        .filter(|component| component.component_type.has_time_ranges())
        .flat_map(|component| &component.entries)
        .any(|entry| entry.name == ICalendarProperty::Rrule && needs_cut(entry));
    if !any {
        return std::borrow::Cow::Borrowed(calendar);
    }
    let mut calendar = calendar.clone();
    for component in &mut calendar.components {
        if !component.component_type.has_time_ranges() {
            continue;
        }
        let date_only = is_all_day(component);
        for entry in &mut component.entries {
            if entry.name != ICalendarProperty::Rrule || !needs_cut(entry) {
                continue;
            }
            if let Some(ICalendarValue::RecurrenceRule(rule)) = entry.values.first_mut() {
                let date = |value: i8| Some(u8::try_from(value).unwrap_or(0));
                rule.until = Some(PartialDateTime {
                    year: u16::try_from(cut.year()).ok(),
                    month: date(cut.month()),
                    day: date(cut.day()),
                    hour: (!date_only).then_some(0),
                    minute: (!date_only).then_some(0),
                    second: (!date_only).then_some(0),
                    tz_hour: (!date_only).then_some(0),
                    tz_minute: (!date_only).then_some(0),
                    tz_minus: false,
                });
            }
        }
    }
    std::borrow::Cow::Owned(calendar)
}

/// Whether the component starts on a date without a time.
fn is_all_day(component: &ICalendarComponent) -> bool {
    component
        .property(&ICalendarProperty::Dtstart)
        .and_then(|entry| entry.values.first())
        .and_then(ICalendarValue::as_partial_date_time)
        .is_some_and(|start| !start.has_time())
}

fn text(entry: &ICalendarEntry) -> Option<String> {
    let text = entry
        .values
        .iter()
        .find_map(ICalendarValue::as_text)?
        .trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn property(component: &ICalendarComponent, property: &ICalendarProperty) -> String {
    component
        .property(property)
        .and_then(text)
        .unwrap_or_default()
}

/// A person as a name, else an address without `mailto:`.
fn person(entry: &ICalendarEntry) -> Option<String> {
    let name = entry
        .parameter(&ICalendarParameterName::Cn)
        .and_then(|value| value.as_text())
        .map(|name| name.trim().trim_matches('"').trim())
        .filter(|name| !name.is_empty());
    if let Some(name) = name {
        return Some(name.to_owned());
    }
    let address = text(entry)?;
    let address = address
        .strip_prefix("mailto:")
        .or_else(|| address.strip_prefix("MAILTO:"))
        .unwrap_or(&address);
    Some(address.to_owned())
}

fn event(component: &ICalendarComponent, start: Timestamp, end: Timestamp, all_day: bool) -> Event {
    let uid = property(component, &ICalendarProperty::Uid);
    let status = match component.status() {
        Some(ICalendarStatus::Cancelled) => EventStatus::Cancelled,
        Some(ICalendarStatus::Tentative) => EventStatus::Tentative,
        _ => EventStatus::Confirmed,
    };
    let mut conference: Vec<String> = component
        .entries
        .iter()
        .filter(|entry| {
            entry.name == ICalendarProperty::Conference
                || matches!(&entry.name, ICalendarProperty::Other(name)
                    if CONFERENCE_PROPERTIES.iter().any(|known| name.eq_ignore_ascii_case(known)))
        })
        .filter_map(text)
        .filter(|link| link.starts_with("https://") || link.starts_with("http://"))
        .collect();
    conference.dedup();
    Event {
        id: format!("{uid}@{}", start.as_second()),
        uid,
        calendar_id: String::new(),
        title: property(component, &ICalendarProperty::Summary),
        start,
        end,
        all_day,
        location: property(component, &ICalendarProperty::Location),
        notes: property(component, &ICalendarProperty::Description),
        url: property(component, &ICalendarProperty::Url),
        conference,
        status,
        organizer: component
            .property(&ICalendarProperty::Organizer)
            .and_then(person)
            .unwrap_or_default(),
        attendees: component
            .properties(&ICalendarProperty::Attendee)
            .filter_map(person)
            .collect(),
        file: None,
    }
}

#[cfg(test)]
mod tests;
