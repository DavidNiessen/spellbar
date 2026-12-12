//! Windows calendars through `Windows.ApplicationModel.Appointments`.
//!
//! Windows hands its appointment store only to apps with package identity that declare the
//! `appointments` capability, and with the user's consent in Settings › Privacy › Calendar.
//! An unpackaged build is refused; the store then reports itself as unavailable and events
//! come from iCalendar files only (an export, or the calendar a sync tool keeps on disk).
//! The store expands recurring appointments itself.

use jiff::Timestamp;
use windows::ApplicationModel::Appointments::{
    Appointment, AppointmentManager, AppointmentProperties, AppointmentStore,
    AppointmentStoreAccessType, FindAppointmentsOptions,
};
use windows::Foundation::{DateTime, TimeSpan};

use super::{Access, Calendar, CalendarStore, Event, EventStatus, Schedule};
use crate::{Error, Result};

#[derive(Debug)]
pub(super) struct SystemCalendar;

const REFUSED: &str =
    "Windows only lets packaged apps read its calendar. Add a folder of iCalendar files instead.";

/// `DateTime` counts 100 ns ticks since 1601; this many lie before the Unix epoch.
const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: i64 = 10_000_000;

fn open() -> windows::core::Result<AppointmentStore> {
    AppointmentManager::RequestStoreAsync(AppointmentStoreAccessType::AllCalendarsReadOnly)?.join()
}

fn to_ticks(at: Timestamp) -> DateTime {
    DateTime {
        UniversalTime: at.as_second() * TICKS_PER_SECOND + UNIX_EPOCH_TICKS,
    }
}

fn from_ticks(at: DateTime) -> Option<Timestamp> {
    Timestamp::from_second((at.UniversalTime - UNIX_EPOCH_TICKS) / TICKS_PER_SECOND).ok()
}

fn text(value: windows::core::Result<windows::core::HSTRING>) -> String {
    value
        .map(|text| text.to_string_lossy())
        .unwrap_or_default()
        .trim()
        .to_owned()
}

impl CalendarStore for SystemCalendar {
    fn name(&self) -> String {
        "Calendar".into()
    }

    fn access(&self) -> Access {
        match open() {
            Ok(_) => Access::Granted,
            Err(error) => {
                log::debug!("the appointment store is not available: {error}");
                Access::Unavailable(REFUSED.into())
            }
        }
    }

    fn schedule(&self, from: Timestamp, to: Timestamp) -> Result<Schedule> {
        let failed = |error: windows::core::Error| Error::os("AppointmentManager", error.message());
        let store = open().map_err(failed)?;
        let calendars = store
            .FindAppointmentCalendarsAsync()
            .map_err(failed)?
            .join()
            .map_err(failed)?;
        let mut schedule = Schedule::default();
        for calendar in calendars {
            let color = calendar
                .DisplayColor()
                .map(|color| format!("#{:02x}{:02x}{:02x}", color.R, color.G, color.B))
                .ok();
            schedule.calendars.push(Calendar {
                id: text(calendar.LocalId()),
                title: text(calendar.DisplayName()),
                account: text(calendar.SourceDisplayName()),
                color,
            });
        }
        let options = FindAppointmentsOptions::new().map_err(failed)?;
        let wanted = options.FetchProperties().map_err(failed)?;
        for property in [
            AppointmentProperties::Subject(),
            AppointmentProperties::Location(),
            AppointmentProperties::StartTime(),
            AppointmentProperties::Duration(),
            AppointmentProperties::AllDay(),
            AppointmentProperties::Details(),
            AppointmentProperties::Uri(),
            AppointmentProperties::Organizer(),
            AppointmentProperties::Invitees(),
            AppointmentProperties::IsCanceledMeeting(),
            AppointmentProperties::OnlineMeetingLink(),
        ] {
            wanted.Append(&property.map_err(failed)?).map_err(failed)?;
        }
        let length = TimeSpan {
            Duration: (to.as_second() - from.as_second()) * TICKS_PER_SECOND,
        };
        let found = store
            .FindAppointmentsAsyncWithOptions(to_ticks(from), length, &options)
            .map_err(failed)?
            .join()
            .map_err(failed)?;
        schedule.events.extend(
            found
                .into_iter()
                .filter_map(|appointment| convert(&appointment)),
        );
        Ok(schedule)
    }

    fn open(&self, _event: &Event) -> Result<()> {
        // The Calendar app has no link to one appointment.
        crate::shell::open_url("outlookcal:")
    }
}

fn convert(appointment: &Appointment) -> Option<Event> {
    let start = from_ticks(appointment.StartTime().ok()?)?;
    let duration = appointment.Duration().map_or(0, |span| span.Duration) / TICKS_PER_SECOND;
    let end = start
        .checked_add(jiff::SignedDuration::from_secs(duration.max(0)))
        .unwrap_or(start);
    let uid = text(appointment.LocalId());
    let link = text(appointment.OnlineMeetingLink());
    Some(Event {
        id: format!("{uid}@{}", start.as_second()),
        uid,
        calendar_id: text(appointment.CalendarId()),
        title: text(appointment.Subject()),
        start,
        end,
        all_day: appointment.AllDay().unwrap_or(false),
        location: text(appointment.Location()),
        notes: text(appointment.Details()),
        url: appointment
            .Uri()
            .map(|uri| text(uri.AbsoluteUri()))
            .unwrap_or_default(),
        conference: if link.starts_with("https://") {
            vec![link]
        } else {
            Vec::new()
        },
        status: if appointment.IsCanceledMeeting().unwrap_or(false) {
            EventStatus::Cancelled
        } else {
            EventStatus::Confirmed
        },
        organizer: appointment
            .Organizer()
            .map(|organizer| {
                let name = text(organizer.DisplayName());
                if name.is_empty() {
                    text(organizer.Address())
                } else {
                    name
                }
            })
            .unwrap_or_default(),
        attendees: appointment
            .Invitees()
            .map(|invitees| {
                invitees
                    .into_iter()
                    .map(|invitee| {
                        let name = text(invitee.DisplayName());
                        if name.is_empty() {
                            text(invitee.Address())
                        } else {
                            name
                        }
                    })
                    .collect()
            })
            .unwrap_or_default(),
        file: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_convert_both_ways() {
        let at: Timestamp = "2026-12-12T09:30:00Z".parse().expect("time");
        assert_eq!(from_ticks(to_ticks(at)), Some(at));
        assert_eq!(
            from_ticks(DateTime {
                UniversalTime: UNIX_EPOCH_TICKS
            }),
            Some(Timestamp::UNIX_EPOCH)
        );
    }
}
