//! Events by day, and how their times read.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use spellbar_platform::calendar::Event;

/// The events of one day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Day {
    /// The day.
    pub date: Date,
    /// Where the day starts.
    pub start: Timestamp,
    /// Where the next day starts.
    pub end: Timestamp,
    /// Indexes of the events on it: all-day events first, then by start, then by title.
    pub events: Vec<usize>,
}

/// Where `date` starts in `zone`.
pub fn start_of(date: Date, zone: &TimeZone) -> Option<Timestamp> {
    date.to_zoned_datetime(zone.clone())
        .ok()
        .map(|time| time.timestamp())
}

/// The `days` days from `first` on, each with the events that take place on it. An event
/// that spans days is on each of them.
pub fn group(events: &[Event], first: Date, days: usize, zone: &TimeZone) -> Vec<Day> {
    let mut grouped = Vec::new();
    let mut date = first;
    for _ in 0..days {
        let Ok(next) = date.tomorrow() else {
            break;
        };
        let (Some(start), Some(end)) = (start_of(date, zone), start_of(next, zone)) else {
            break;
        };
        let mut on: Vec<usize> = events
            .iter()
            .enumerate()
            .filter(|(_, event)| {
                if event.end <= event.start {
                    // A moment: on the day it happens.
                    event.start >= start && event.start < end
                } else {
                    event.start < end && event.end > start
                }
            })
            .map(|(at, _)| at)
            .collect();
        on.sort_by(|a, b| {
            let (a, b) = (&events[*a], &events[*b]);
            b.all_day
                .cmp(&a.all_day)
                .then(a.start.cmp(&b.start))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        grouped.push(Day {
            date,
            start,
            end,
            events: on,
        });
        date = next;
    }
    grouped
}

/// "Today", "Tomorrow", else "Monday, December 14".
pub fn day_title(date: Date, today: Date) -> String {
    if date == today {
        "Today".into()
    } else if today.tomorrow().is_ok_and(|tomorrow| tomorrow == date) {
        "Tomorrow".into()
    } else {
        date.strftime("%A, %B %-d").to_string()
    }
}

fn clock(time: Timestamp, zone: &TimeZone) -> String {
    time.to_zoned_datetime(zone.clone())
        .strftime("%H:%M")
        .to_string()
}

/// When `event` takes place on `day`: "09:30 – 10:00", "All day", "From 22:00",
/// "Until 02:00".
pub fn time_text(event: &Event, day: &Day, zone: &TimeZone) -> String {
    let starts_before = event.start < day.start;
    let ends_after = event.end > day.end;
    if event.all_day || (starts_before && ends_after) {
        return "All day".into();
    }
    if event.end <= event.start {
        return clock(event.start, zone);
    }
    match (starts_before, ends_after) {
        (true, _) => format!("Until {}", clock(event.end, zone)),
        (false, true) => format!("From {}", clock(event.start, zone)),
        (false, false) => format!("{} – {}", clock(event.start, zone), clock(event.end, zone)),
    }
}

/// When `event` takes place, in full: "Monday, December 14, 09:30 – 10:00",
/// "Monday, December 14 – Tuesday, December 15" for all-day events.
pub fn when_text(event: &Event, zone: &TimeZone) -> String {
    let start = event.start.to_zoned_datetime(zone.clone());
    let end = event.end.to_zoned_datetime(zone.clone());
    let date = |time: &jiff::ZonedDateTime| time.strftime("%A, %B %-d").to_string();
    if event.all_day {
        // The end is the start of the day after.
        let last = end
            .date()
            .yesterday()
            .ok()
            .filter(|last| *last > start.date());
        return match last {
            Some(last) => format!("{} – {}", date(&start), last.strftime("%A, %B %-d")),
            None => date(&start),
        };
    }
    if start.date() == end.date() || event.end <= event.start {
        format!(
            "{}, {} – {}",
            date(&start),
            start.strftime("%H:%M"),
            end.strftime("%H:%M")
        )
    } else {
        format!(
            "{}, {} – {}, {}",
            date(&start),
            start.strftime("%H:%M"),
            date(&end),
            end.strftime("%H:%M")
        )
    }
}
