//! Times: durations such as `1h30m`, and the schedules of schedule triggers (an interval, a
//! time of day on some weekdays, or a cron expression) in local time.

use std::time::Duration;

use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{ToSpan as _, ZonedDateTime as Zoned};

/// Reads a duration: a number with `s`, `m`, `h` or `d`, possibly several (`1h 30m`); a bare
/// number is seconds.
///
/// # Errors
///
/// A message for the user when the text is not a duration.
pub fn duration(text: &str) -> Result<Duration, String> {
    let wrong = || format!("“{text}” is not a duration; write it like 30s, 5m, 1h30m or 1d");
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return Err(wrong());
    }
    if let Ok(seconds) = compact.parse::<u64>() {
        return Ok(Duration::from_secs(seconds));
    }
    let mut total = 0u64;
    let mut number = String::new();
    for c in compact.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        let value: u64 = number.parse().map_err(|_| wrong())?;
        number.clear();
        let unit = match c {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            'd' => 86_400,
            _ => return Err(wrong()),
        };
        total = total.saturating_add(value.saturating_mul(unit));
    }
    if !number.is_empty() {
        return Err(wrong());
    }
    Ok(Duration::from_secs(total))
}

/// The shortest interval of a schedule.
pub const MIN_INTERVAL: Duration = Duration::from_mins(1);

/// When a schedule trigger fires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Schedule {
    /// Every interval, counted from when the workflows were loaded.
    Every(Duration),
    /// At a time of day on these weekdays (all when empty).
    At {
        /// The time.
        time: Time,
        /// The days.
        days: Vec<Weekday>,
    },
    /// A cron expression.
    Cron(Box<Cron>),
}

impl Schedule {
    /// The next time after `now`. `None` for a cron expression that never matches.
    pub fn next_after(&self, now: &Zoned) -> Option<Zoned> {
        match self {
            Self::Every(interval) => {
                let span = jiff::SignedDuration::try_from(*interval).ok()?;
                now.checked_add(span).ok()
            }
            Self::At { time, days } => {
                let tz = now.time_zone().clone();
                let mut date = now.date();
                for _ in 0..8 {
                    let candidate = date.to_datetime(*time).to_zoned_datetime(tz.clone()).ok()?;
                    if candidate > *now && (days.is_empty() || days.contains(&date.weekday())) {
                        return Some(candidate);
                    }
                    date = date.tomorrow().ok()?;
                }
                None
            }
            Self::Cron(cron) => cron.next_after(now),
        }
    }
}

/// A weekday from its name (`mon`, `monday`…).
pub fn weekday(name: &str) -> Option<Weekday> {
    let lower = name.trim().to_ascii_lowercase();
    let short = lower.get(..3)?;
    Some(match short {
        "mon" => Weekday::Monday,
        "tue" => Weekday::Tuesday,
        "wed" => Weekday::Wednesday,
        "thu" => Weekday::Thursday,
        "fri" => Weekday::Friday,
        "sat" => Weekday::Saturday,
        "sun" => Weekday::Sunday,
        _ => return None,
    })
}

/// A time of day, `HH:MM`.
///
/// # Errors
///
/// A message for the user.
pub fn time_of_day(text: &str) -> Result<Time, String> {
    let wrong = || format!("“{text}” is not a time of day; write it like 09:30");
    let (hour, minute) = text.trim().split_once(':').ok_or_else(wrong)?;
    let hour: i8 = hour.parse().map_err(|_| wrong())?;
    let minute: i8 = minute.parse().map_err(|_| wrong())?;
    Time::new(hour, minute, 0, 0).map_err(|_| wrong())
}

/// A cron expression: minute, hour, day of month, month, day of week.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    minutes: Vec<bool>,
    hours: Vec<bool>,
    days: Vec<bool>,
    months: Vec<bool>,
    weekdays: Vec<bool>,
    /// Day of month and day of week were both restricted: either matches.
    either_day: bool,
}

impl Cron {
    /// Parses five fields; each is `*`, a number, a range `a-b`, a step `*/n` or `a-b/n`, or a
    /// list of those separated by commas. Months and weekdays may be names (`jan`, `mon`);
    /// weekday 0 and 7 are Sunday.
    ///
    /// # Errors
    ///
    /// A message for the user.
    pub fn parse(text: &str) -> Result<Self, String> {
        let fields: Vec<&str> = text.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(format!(
                "“{text}” needs five fields: minute hour day-of-month month day-of-week"
            ));
        }
        let minutes = field(fields[0], 0, 59, &[])?;
        let hours = field(fields[1], 0, 23, &[])?;
        let days = field(fields[2], 1, 31, &[])?;
        let months = field(
            fields[3],
            1,
            12,
            &[
                "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
            ],
        )?;
        let mut weekdays = field(
            fields[4],
            0,
            7,
            &["sun", "mon", "tue", "wed", "thu", "fri", "sat"],
        )?;
        if weekdays[7] {
            weekdays[0] = true;
        }
        weekdays.truncate(7);
        Ok(Self {
            minutes,
            hours,
            days,
            months,
            weekdays,
            either_day: fields[2] != "*" && fields[4] != "*",
        })
    }

    fn day_matches(&self, date: Date) -> bool {
        let day = self.days[usize::try_from(date.day()).unwrap_or(0)];
        let weekday =
            self.weekdays[usize::try_from(date.weekday().to_sunday_zero_offset()).unwrap_or(0)];
        let all_days = self.days[1..].iter().all(|on| *on);
        let all_weekdays = self.weekdays.iter().all(|on| *on);
        if self.either_day {
            day || weekday
        } else {
            (all_days || day) && (all_weekdays || weekday)
        }
    }

    /// The next minute after `now` that matches; `None` when none does within five years.
    pub fn next_after(&self, now: &Zoned) -> Option<Zoned> {
        let tz: TimeZone = now.time_zone().clone();
        let start = now.datetime();
        let mut at: DateTime = start
            .date()
            .to_datetime(Time::new(start.hour(), start.minute(), 0, 0).ok()?)
            .checked_add(1.minute())
            .ok()?;
        let limit = start.date().checked_add(5.years()).ok()?;
        while at.date() < limit {
            let month = usize::try_from(at.month()).unwrap_or(0);
            if !self.months[month] {
                let first = Date::new(at.year(), at.month(), 1).ok()?;
                at = first
                    .checked_add(1.month())
                    .ok()?
                    .to_datetime(Time::midnight());
                continue;
            }
            if !self.day_matches(at.date()) {
                at = at.date().tomorrow().ok()?.to_datetime(Time::midnight());
                continue;
            }
            if !self.hours[usize::try_from(at.hour()).unwrap_or(0)] {
                at = at
                    .date()
                    .to_datetime(Time::new(at.hour(), 0, 0, 0).ok()?)
                    .checked_add(1.hour())
                    .ok()?;
                continue;
            }
            if !self.minutes[usize::try_from(at.minute()).unwrap_or(0)] {
                at = at.checked_add(1.minute()).ok()?;
                continue;
            }
            let zoned = at.to_zoned_datetime(tz.clone()).ok()?;
            if zoned > *now {
                return Some(zoned);
            }
            at = at.checked_add(1.minute()).ok()?;
        }
        None
    }
}

/// One cron field as a table of which values match (index = value).
fn field(text: &str, min: u32, max: u32, names: &[&str]) -> Result<Vec<bool>, String> {
    let wrong = |part: &str| format!("“{part}” is not a valid cron value ({min}–{max})");
    let value = |part: &str| -> Result<u32, String> {
        let lower = part.to_ascii_lowercase();
        if let Some(index) = names.iter().position(|name| *name == lower) {
            let offset = u32::try_from(index).map_err(|_| wrong(part))?;
            return Ok(offset + u32::from(min == 1));
        }
        let number: u32 = part.parse().map_err(|_| wrong(part))?;
        if number < min || number > max {
            return Err(wrong(part));
        }
        Ok(number)
    };
    let mut table = vec![false; usize::try_from(max).unwrap_or(0) + 1];
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (
                range,
                step.parse::<u32>()
                    .ok()
                    .filter(|step| *step > 0)
                    .ok_or_else(|| wrong(part))?,
            ),
            None => (part, 1),
        };
        let (from, to) = if range == "*" {
            (min, max)
        } else if let Some((from, to)) = range.split_once('-') {
            (value(from)?, value(to)?)
        } else {
            let single = value(range)?;
            (single, if part.contains('/') { max } else { single })
        };
        if from > to {
            return Err(wrong(part));
        }
        let mut current = from;
        while current <= to {
            table[usize::try_from(current).unwrap_or(0)] = true;
            current += step;
        }
    }
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Zoned {
        format!("{text}[UTC]").parse().expect("a time")
    }

    #[test]
    fn durations() {
        assert_eq!(duration("30s"), Ok(Duration::from_secs(30)));
        assert_eq!(duration("1h 30m"), Ok(Duration::from_mins(90)));
        assert_eq!(duration("2d"), Ok(Duration::from_hours(48)));
        assert_eq!(duration("45"), Ok(Duration::from_secs(45)));
        assert!(duration("5 minutes").is_err());
        assert!(duration("m").is_err());
        assert!(duration("").is_err());
    }

    #[test]
    fn times_of_day_on_weekdays() {
        let schedule = Schedule::At {
            time: time_of_day("09:30").expect("valid"),
            days: vec![
                weekday("mon").expect("mon"),
                weekday("Friday").expect("fri"),
            ],
        };
        // 2026-12-09 is a Wednesday.
        let next = schedule
            .next_after(&at("2026-12-09T10:00:00Z"))
            .expect("a next time");
        assert_eq!(next.to_string(), "2026-12-11T09:30:00+00:00[UTC]");
        let daily = Schedule::At {
            time: time_of_day("09:30").expect("valid"),
            days: Vec::new(),
        };
        let next = daily
            .next_after(&at("2026-12-09T08:00:00Z"))
            .expect("today");
        assert_eq!(next.to_string(), "2026-12-09T09:30:00+00:00[UTC]");
        assert!(time_of_day("25:00").is_err());
        assert!(weekday("someday").is_none());
    }

    #[test]
    fn cron_expressions() {
        let next = |expression: &str, now: &str| {
            Cron::parse(expression)
                .expect(expression)
                .next_after(&at(now))
                .map(|time| time.to_string())
        };
        assert_eq!(
            next("*/15 * * * *", "2026-12-09T10:07:30Z").as_deref(),
            Some("2026-12-09T10:15:00+00:00[UTC]")
        );
        // Weekdays at nine: from Friday evening to Monday.
        assert_eq!(
            next("0 9 * * mon-fri", "2026-12-11T18:00:00Z").as_deref(),
            Some("2026-12-14T09:00:00+00:00[UTC]")
        );
        assert_eq!(
            next("30 8 1 jan *", "2026-12-09T00:00:00Z").as_deref(),
            Some("2027-01-01T08:30:00+00:00[UTC]")
        );
        // Day of month or Sunday, as cron has it.
        assert_eq!(
            next("0 0 13 * 0", "2026-12-09T00:00:00Z").as_deref(),
            Some("2026-12-13T00:00:00+00:00[UTC]")
        );
        assert_eq!(next("0 0 31 2 *", "2026-12-09T00:00:00Z"), None);
        assert!(Cron::parse("* * * *").is_err());
        assert!(Cron::parse("60 * * * *").is_err());
        assert!(Cron::parse("*/0 * * * *").is_err());
        assert!(Cron::parse("5-1 * * * *").is_err());
    }

    #[test]
    fn intervals() {
        let next = Schedule::Every(Duration::from_secs(90))
            .next_after(&at("2026-12-09T10:00:00Z"))
            .expect("later");
        assert_eq!(next.to_string(), "2026-12-09T10:01:30+00:00[UTC]");
    }
}
