//! The calendars of Evolution Data Server (GNOME, and the online accounts set up there).
//!
//! The server answers a time range query with the events that occur in it, recurring ones
//! once with their rule and exceptions; they are expanded here like events from files, with
//! the time zone definitions the server keeps for them.

use jiff::Timestamp;

use super::ics::IcsFile;
use super::{Access, Calendar, CalendarStore, Event, Schedule};
use crate::pim::eds::{Eds, Kind};
use crate::{Error, Result};

#[derive(Debug)]
pub(super) struct SystemCalendar;

/// `YYYYMMDDTHHMMSSZ`, as the server's queries write times.
fn query_time(at: Timestamp) -> String {
    at.strftime("%Y%m%dT%H%M%SZ").to_string()
}

impl CalendarStore for SystemCalendar {
    fn name(&self) -> String {
        "Evolution Data Server".into()
    }

    fn access(&self) -> Access {
        if Eds::connect().is_some() {
            Access::Granted
        } else {
            Access::Unavailable(
                "No calendar service runs on this desktop (GNOME's Evolution Data Server).".into(),
            )
        }
    }

    fn schedule(&self, from: Timestamp, to: Timestamp) -> Result<Schedule> {
        let eds = Eds::connect().ok_or_else(|| Error::unsupported("Evolution Data Server"))?;
        let failed = |error: zbus::Error| Error::os("Evolution Data Server", error);
        let zone = super::local_zone();
        let mut schedule = Schedule::default();
        for source in eds.sources(Kind::Calendar).map_err(failed)? {
            schedule.calendars.push(Calendar {
                id: source.uid.clone(),
                title: source.name.clone(),
                account: source.account.clone(),
                color: source.color.clone(),
            });
            let read = eds.open(Kind::Calendar, &source.uid).and_then(|calendar| {
                let components = calendar.events(&query_time(from), &query_time(to))?;
                let events = IcsFile::from_components(components.iter().map(String::as_str));
                // Zones the server knows by name only it defines; the rest are IANA names.
                let zones: Vec<String> = events
                    .time_zone_ids()
                    .iter()
                    .filter_map(|tzid| calendar.timezone(tzid).ok())
                    .collect();
                Ok(if zones.is_empty() {
                    events
                } else {
                    IcsFile::from_components(
                        zones.iter().chain(components.iter()).map(String::as_str),
                    )
                })
            });
            match read {
                Ok(file) => {
                    let found = file
                        .occurrences(from, to, &zone)
                        .into_iter()
                        .map(|mut event| {
                            event.calendar_id.clone_from(&source.uid);
                            event.id = format!("{}:{}", source.uid, event.id);
                            event
                        });
                    schedule.events.extend(found);
                }
                // One account offline must not hide the others.
                Err(error) => log::info!("cannot read the calendar {}: {error}", source.name),
            }
        }
        Ok(schedule)
    }

    fn open(&self, event: &Event) -> Result<()> {
        // GNOME Calendar shows an event given as `<source>:<uid>`; Evolution opens its
        // calendar view.
        let uuid = format!("{}:{}", event.calendar_id, event.uid);
        crate::pim::launch_first(&["gnome-calendar"], &["--uuid".to_owned(), uuid]).or_else(|_| {
            crate::pim::launch_first(&["evolution"], &["-c".to_owned(), "calendar".to_owned()])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_write_utc_times() {
        let at: Timestamp = "2026-12-12T09:05:03Z".parse().expect("time");
        assert_eq!(query_time(at), "20261212T090503Z");
    }
}
