//! Dates, times and time zones: named days, zone lookup, formatting, and the phrase patterns
//! that are not plain expressions ("time in tokyo", "days until christmas", ...).

use std::fmt::Write as _;

use jiff::civil::{Date, Time, Weekday};
use jiff::tz::{Offset, TimeZone};
use jiff::{SignedDuration, Timestamp, Unit, ZonedDateTime};

use crate::eval::{Ctx, Qty, R, Value};
use crate::format::{NumberFormat, UNIT_DIGITS};
use crate::units::{Interp, TIME};
use crate::zones::{ABBREVIATIONS, PLACES};
use crate::{Answer, AnswerKind, Calculator, ClockFormat, Error};

/// Which way a date without a year (or a bare weekday) resolves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DateDir {
    Future,
    Past,
}

const DAY_NAMES: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Holidays and other named days.
#[derive(Debug, Clone, Copy)]
pub(crate) enum NamedDay {
    Fixed(i8, i8),
    Easter,
    /// US Thanksgiving, the fourth Thursday of November.
    Thanksgiving,
}

impl NamedDay {
    pub(crate) fn on(self, year: i16) -> Option<Date> {
        match self {
            Self::Fixed(m, d) => Date::new(year, m, d).ok(),
            Self::Easter => easter(year),
            Self::Thanksgiving => Date::new(year, 11, 1)
                .ok()?
                .nth_weekday_of_month(4, Weekday::Thursday)
                .ok(),
        }
    }
}

const NAMED_DAYS: &[(&str, NamedDay)] = &[
    ("christmas", NamedDay::Fixed(12, 25)),
    ("xmas", NamedDay::Fixed(12, 25)),
    ("christmas day", NamedDay::Fixed(12, 25)),
    ("christmas eve", NamedDay::Fixed(12, 24)),
    ("boxing day", NamedDay::Fixed(12, 26)),
    ("new year", NamedDay::Fixed(1, 1)),
    ("new years", NamedDay::Fixed(1, 1)),
    ("new years day", NamedDay::Fixed(1, 1)),
    ("new years eve", NamedDay::Fixed(12, 31)),
    ("nye", NamedDay::Fixed(12, 31)),
    ("halloween", NamedDay::Fixed(10, 31)),
    ("valentines", NamedDay::Fixed(2, 14)),
    ("valentines day", NamedDay::Fixed(2, 14)),
    ("st patricks day", NamedDay::Fixed(3, 17)),
    ("independence day", NamedDay::Fixed(7, 4)),
    ("easter", NamedDay::Easter),
    ("thanksgiving", NamedDay::Thanksgiving),
];

/// Looks up a named day; apostrophes are ignored ("new year's eve").
pub(crate) fn named_day(phrase: &str) -> Option<NamedDay> {
    let clean: String = phrase
        .chars()
        .filter(|c| !matches!(c, '\'' | '’'))
        .collect::<String>()
        .to_lowercase();
    NAMED_DAYS
        .iter()
        .find(|(n, _)| *n == clean)
        .map(|(_, d)| *d)
}

/// Western Easter Sunday (anonymous Gregorian algorithm; variable names follow it).
#[allow(clippy::many_single_char_names)]
fn easter(year: i16) -> Option<Date> {
    let y = i32::from(year);
    let a = y % 19;
    let b = y / 100;
    let c = y % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = (h + l - 7 * m + 114) % 31 + 1;
    Date::new(year, i8::try_from(month).ok()?, i8::try_from(day).ok()?).ok()
}

/// A Unix timestamp in seconds (or milliseconds, for values with 12 or more digits).
pub(crate) fn from_unix(n: f64, tz: &TimeZone) -> R<ZonedDateTime> {
    let secs = if n.abs() >= 1e11 { n / 1000.0 } else { n };
    let d = SignedDuration::try_from_secs_f64(secs).map_err(|_| Error::Domain)?;
    let ts = Timestamp::from_duration(d).map_err(|_| Error::Domain)?;
    Ok(ts.to_zoned_datetime(tz.clone()))
}

/// A time zone found by name, with a label for display.
#[derive(Debug, Clone)]
pub(crate) struct Zone {
    pub(crate) tz: TimeZone,
    pub(crate) label: String,
}

/// Resolves a place, abbreviation, UTC offset or IANA name to a time zone.
pub(crate) fn zone(name: &str, local: &TimeZone) -> Option<Zone> {
    let name = name.trim().trim_end_matches('?').trim();
    let lower = name.to_lowercase();
    if lower.is_empty() || lower.len() > 40 {
        return None;
    }
    if matches!(lower.as_str(), "local" | "here" | "local time" | "my time") {
        return Some(Zone {
            tz: local.clone(),
            label: "local time".into(),
        });
    }
    if let Some((_, iana)) = PLACES.iter().find(|(p, _)| *p == lower) {
        let tz = TimeZone::get(iana).ok()?;
        return Some(Zone {
            tz,
            label: title_case(&lower),
        });
    }
    if let Some((abbr, minutes)) = ABBREVIATIONS.iter().find(|(a, _)| *a == lower) {
        let offset = Offset::from_seconds(minutes * 60).ok()?;
        return Some(Zone {
            tz: TimeZone::fixed(offset),
            label: abbr.to_uppercase(),
        });
    }
    if let Some(offset) = parse_utc_offset(&lower) {
        return Some(Zone {
            tz: TimeZone::fixed(offset),
            label: name.to_uppercase(),
        });
    }
    if lower.contains('/') {
        let iana = lower.replace(' ', "_");
        let tz = TimeZone::get(&iana).ok()?;
        let label = tz.iana_name().unwrap_or(name).to_string();
        return Some(Zone { tz, label });
    }
    None
}

/// `utc+3`, `gmt-5`, `utc+5:30`, `utc+0530`.
fn parse_utc_offset(s: &str) -> Option<Offset> {
    let rest = s
        .strip_prefix("utc")
        .or_else(|| s.strip_prefix("gmt"))?
        .trim_start();
    let mut chars = rest.chars();
    let sign = match chars.next()? {
        '+' => 1,
        '-' | '−' => -1,
        _ => return None,
    };
    let rest = chars.as_str();
    let (h, m) = match rest.split_once(':') {
        Some((h, m)) => (h, m),
        None if rest.len() == 4 => rest.split_at(2),
        None => (rest, "0"),
    };
    let h: i32 = h.trim().parse().ok()?;
    let m: i32 = m.trim().parse().ok()?;
    if !(0..=18).contains(&h) || !(0..60).contains(&m) {
        return None;
    }
    Offset::from_seconds(sign * (h * 3600 + m * 60)).ok()
}

fn title_case(s: &str) -> String {
    const UPPER: &[&str] = &["nyc", "ny", "la", "sf", "dc", "uk", "hk", "kl", "nz", "uae"];
    s.split(' ')
        .map(|w| {
            if UPPER.contains(&w) {
                return w.to_uppercase();
            }
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        })
        .collect::<Vec<String>>()
        .join(" ")
}

/// `Friday, 1 January 2027`
pub(crate) fn format_date(d: Date) -> String {
    format!(
        "{}, {} {} {}",
        DAY_NAMES[d.weekday().to_monday_zero_offset() as usize],
        d.day(),
        MONTH_NAMES[(d.month() - 1) as usize],
        d.year()
    )
}

/// `Fri 1 Jan 2027`
fn short_date(d: Date) -> String {
    format!(
        "{} {} {} {}",
        &DAY_NAMES[d.weekday().to_monday_zero_offset() as usize][..3],
        d.day(),
        &MONTH_NAMES[(d.month() - 1) as usize][..3],
        d.year()
    )
}

/// `15:30` or `3:30 PM`. Seconds are shown only when not zero.
pub(crate) fn format_time(t: Time, clock: ClockFormat) -> String {
    let secs = if t.second() == 0 {
        String::new()
    } else {
        format!(":{:02}", t.second())
    };
    match clock {
        ClockFormat::Hour24 => format!("{:02}:{:02}{secs}", t.hour(), t.minute()),
        ClockFormat::Hour12 => {
            let h = match t.hour() % 12 {
                0 => 12,
                h => h,
            };
            let ampm = if t.hour() < 12 { "AM" } else { "PM" };
            format!("{h}:{:02}{secs} {ampm}", t.minute())
        }
    }
}

/// `15:42, Fri 11 Dec 2026`
pub(crate) fn format_instant(z: &ZonedDateTime, clock: ClockFormat) -> String {
    format!("{}, {}", format_time(z.time(), clock), short_date(z.date()))
}

/// ISO 8601 with offset, for raw values.
pub(crate) fn iso(z: &ZonedDateTime) -> String {
    z.timestamp().display_with_offset(z.offset()).to_string()
}

/// `UTC+9`, `UTC−3:30`, `UTC`
fn offset_label(o: Offset) -> String {
    let secs = o.seconds();
    if secs == 0 {
        return "UTC".into();
    }
    let sign = if secs < 0 { '−' } else { '+' };
    let (h, m) = (secs.abs() / 3600, secs.abs() % 3600 / 60);
    if m == 0 {
        format!("UTC{sign}{h}")
    } else {
        format!("UTC{sign}{h}:{m:02}")
    }
}

/// Compact duration: `3h 15m`, `2d 4h`, `14 days`, `45s`, `-1h 30m`.
pub(crate) fn format_duration(secs: f64, fmt: NumberFormat) -> String {
    let sign = if secs < 0.0 { "-" } else { "" };
    let secs = secs.abs();
    if secs < 60.0 {
        return format!("{sign}{}s", fmt.float(secs, UNIT_DIGITS));
    }
    let total = secs.round();
    if total >= 1e15 {
        return format!("{sign}{}s", fmt.float(secs, UNIT_DIGITS));
    }
    let total = total as u64;
    let (d, h, m, s) = (
        total / 86_400,
        total % 86_400 / 3600,
        total % 3600 / 60,
        total % 60,
    );
    if h == 0 && m == 0 && s == 0 {
        let days = fmt.num(crate::num::Num::Int(i128::from(d)), 12);
        return format!("{sign}{days} {}", if d == 1 { "day" } else { "days" });
    }
    let mut parts = Vec::with_capacity(4);
    if d > 0 {
        parts.push(format!(
            "{}d",
            fmt.num(crate::num::Num::Int(i128::from(d)), 12)
        ));
    }
    for (v, u) in [(h, 'h'), (m, 'm'), (s, 's')] {
        if v > 0 {
            parts.push(format!("{v}{u}"));
        }
    }
    format!("{sign}{}", parts.join(" "))
}

/// Answers phrases that are not plain expressions. `s` is lower case with single spaces.
pub(crate) fn answer(calc: &Calculator, s: &str) -> Option<Answer> {
    let s = s.trim_end_matches('?').trim();
    let s = ["what is ", "what's ", "whats "]
        .iter()
        .find_map(|p| s.strip_prefix(p))
        .unwrap_or(s);
    week_number(calc, s)
        .or_else(|| zone_now(calc, s))
        .or_else(|| zone_convert(calc, s))
        .or_else(|| until(calc, s))
        .or_else(|| weekday_in(calc, s))
        .or_else(|| relative(calc, s))
}

fn week_number(calc: &Calculator, s: &str) -> Option<Answer> {
    const TODAY: &[&str] = &[
        "week number",
        "week no",
        "week nr",
        "week #",
        "current week",
        "current week number",
        "what week is it",
        "calendar week",
        "week of the year",
        "week of year",
        "iso week",
    ];
    let date = if TODAY.contains(&s) {
        calc.settings.clock.now().date()
    } else {
        let rest = [
            "week number of ",
            "week number for ",
            "week of ",
            "week number ",
        ]
        .iter()
        .find_map(|p| s.strip_prefix(p))?;
        match calc.eval_value(rest, DateDir::Future).ok()? {
            Value::Date(d) => d,
            Value::Instant(z) => z.date(),
            _ => return None,
        }
    };
    let week = date.iso_week_date();
    Some(Answer {
        display: format!("Week {}", week.week()),
        raw: week.week().to_string(),
        kind: AnswerKind::Date,
        explanation: Some(format!(
            "ISO week {} of {}, {}",
            week.week(),
            week.year(),
            format_date(date)
        )),
    })
}

fn zone_now(calc: &Calculator, s: &str) -> Option<Answer> {
    const PREFIXES: &[&str] = &[
        "what time is it in ",
        "current time in ",
        "local time in ",
        "time now in ",
        "time in ",
        "time at ",
        "now in ",
        "time ",
    ];
    let place = PREFIXES
        .iter()
        .find_map(|p| s.strip_prefix(p))
        .or_else(|| s.strip_suffix(" time"))?;
    let now = calc.settings.clock.now();
    let zone = zone(place, now.time_zone())?;
    let there = now.with_time_zone(zone.tz.clone());
    let clock = calc.settings.clock_format;
    Some(Answer {
        display: format_instant(&there, clock),
        raw: format_time(there.time(), clock),
        kind: AnswerKind::Time,
        explanation: Some(zone_explanation(&zone, &there, &now)),
    })
}

/// `Tokyo · UTC+9 · 8 hours ahead`
fn zone_explanation(zone: &Zone, there: &ZonedDateTime, here: &ZonedDateTime) -> String {
    let diff = there.offset().seconds() - here.offset().seconds();
    let offset = offset_label(there.offset());
    let mut out = if zone.label == offset {
        offset
    } else {
        format!("{} · {offset}", zone.label)
    };
    if diff != 0 {
        let hours = f64::from(diff.abs()) / 3600.0;
        let hours = if hours.fract() == 0.0 {
            format!("{hours:.0}")
        } else {
            format!("{hours}")
        };
        let unit = if hours == "1" { "hour" } else { "hours" };
        let dir = if diff > 0 { "ahead" } else { "behind" };
        let _ = write!(out, " · {hours} {unit} {dir}");
    }
    out
}

/// Parses a clock time at the start of `s`: `3pm`, `3:30 pm`, `15:00`, `noon`, `now`.
fn leading_time(s: &str) -> Option<(Option<Time>, &str)> {
    for (word, time) in [
        ("noon", Some(Time::constant(12, 0, 0, 0))),
        ("midnight", Some(Time::midnight())),
        ("now", None),
    ] {
        if let Some(rest) = s.strip_prefix(word)
            && (rest.is_empty() || rest.starts_with(' '))
        {
            return Some((time, rest.trim_start()));
        }
    }
    let end = s.find(' ').unwrap_or(s.len());
    let (first, mut rest) = s.split_at(end);
    let mut text = first.to_string();
    // `3 pm`
    if first.bytes().all(|b| b.is_ascii_digit() || b == b':')
        && let Some(r) = ["am", "pm", "a.m.", "p.m."].iter().find_map(|m| {
            rest.trim_start()
                .strip_prefix(m)
                .filter(|r| r.is_empty() || r.starts_with(' '))
                .map(|r| (m, r))
        })
    {
        text.push_str(r.0);
        rest = r.1;
    }
    let meridiem = ["a.m.", "p.m.", "am", "pm"]
        .iter()
        .find(|m| text.ends_with(*m))
        .copied();
    let digits = meridiem.map_or(text.as_str(), |m| &text[..text.len() - m.len()]);
    let (h, m) = match digits.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h, m),
        None if meridiem.is_some() => (digits, "0"),
        _ => return None,
    };
    if h.is_empty() || h.len() > 2 || !h.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut hour: i8 = h.parse().ok()?;
    let minute: i8 = m.parse().ok()?;
    if let Some(mer) = meridiem {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + if mer.starts_with('p') { 12 } else { 0 };
    }
    Some((Some(Time::new(hour, minute, 0, 0).ok()?), rest.trim_start()))
}

/// `3pm london in new york`, `15:00 utc to pst`, `9am in tokyo`.
fn zone_convert(calc: &Calculator, s: &str) -> Option<Answer> {
    let (time, rest) = leading_time(s)?;
    let (src, dst) = if let Some(dst) = rest
        .strip_prefix("in ")
        .or_else(|| rest.strip_prefix("to "))
    {
        ("", dst)
    } else {
        let split = [" in ", " to "]
            .iter()
            .filter_map(|k| rest.rfind(k))
            .max()?;
        (&rest[..split], &rest[split + 4..])
    };
    let now = calc.settings.clock.now();
    let local = now.time_zone();
    let src = if src.is_empty() {
        Zone {
            tz: local.clone(),
            label: "local time".into(),
        }
    } else {
        zone(src, local)?
    };
    let dst = zone(dst, local)?;
    let start = match time {
        Some(t) => {
            let date = now.with_time_zone(src.tz.clone()).date();
            date.to_datetime(t).to_zoned_datetime(src.tz.clone()).ok()?
        }
        None => now.with_time_zone(src.tz.clone()),
    };
    let end = start.with_time_zone(dst.tz.clone());
    let clock = calc.settings.clock_format;
    let mut display = format_time(end.time(), clock);
    let days = start.date().until(end.date()).ok()?.get_days();
    match days {
        0 => {}
        1 => display.push_str(" (next day)"),
        -1 => display.push_str(" (previous day)"),
        _ => {
            let _ = write!(display, ", {}", short_date(end.date()));
        }
    }
    Some(Answer {
        raw: format_time(end.time(), clock),
        display,
        kind: AnswerKind::Time,
        explanation: Some(format!(
            "{} {} = {} {} ({})",
            format_time(start.time(), clock),
            src.label,
            format_time(end.time(), clock),
            dst.label,
            offset_label(end.offset())
        )),
    })
}

/// `days until christmas`, `weeks since 2020-01-01`, `days between 2026-01-01 and 2026-12-25`.
fn until(calc: &Calculator, s: &str) -> Option<Answer> {
    let s = ["how many ", "how long "]
        .iter()
        .find_map(|p| s.strip_prefix(p))
        .unwrap_or(s);
    let (unit, rest) = s.split_once(' ')?;
    let unit = match unit {
        "days" | "day" => Unit::Day,
        "weeks" | "week" => Unit::Week,
        "months" | "month" => Unit::Month,
        "years" | "year" => Unit::Year,
        "hours" | "hour" => Unit::Hour,
        "minutes" | "minute" | "mins" => Unit::Minute,
        "seconds" | "second" | "secs" => Unit::Second,
        "time" => Unit::Nanosecond,
        _ => return None,
    };
    let (word, rest) = rest.split_once(' ')?;
    let now = Value::Instant(calc.settings.clock.now());
    let (from, to, label) = match word {
        "until" | "till" | "til" | "to" | "before" => {
            (now, calc.eval_value(rest, DateDir::Future).ok()?, "Until")
        }
        "since" | "from" | "after" => (calc.eval_value(rest, DateDir::Past).ok()?, now, "Since"),
        "between" => {
            let (a, b) = rest.split_once(" and ")?;
            let a = calc.eval_value(a, DateDir::Future).ok()?;
            let b = calc.eval_value(b, DateDir::Future).ok()?;
            (a, b, "Between")
        }
        _ => return None,
    };
    let fmt = calc.format();
    let (display, raw) = calendar_difference(unit, &from, &to, label == "Between", fmt)
        .or_else(|| exact_difference(calc, unit, &from, &to, fmt))?;
    Some(until_answer(display, raw, label, &from, &to, calc))
}

/// Whole-calendar difference in days, weeks, months or years between dates.
fn calendar_difference(
    unit: Unit,
    from: &Value,
    to: &Value,
    between: bool,
    fmt: NumberFormat,
) -> Option<(String, String)> {
    if !matches!(unit, Unit::Day | Unit::Week | Unit::Month | Unit::Year) {
        return None;
    }
    let date_of = |v: &Value| match v {
        Value::Date(d) => Some(*d),
        Value::Instant(z) if !between => Some(z.date()),
        _ => None,
    };
    let (a, b) = (date_of(from)?, date_of(to)?);
    let days = f64::from(a.until(b).ok()?.get_days());
    let (amount, singular, plural) = match unit {
        Unit::Day => (days, "day", "days"),
        Unit::Week => (days / 7.0, "week", "weeks"),
        Unit::Month => {
            let span = a.until((Unit::Month, b)).ok()?;
            (span.total((Unit::Month, a)).ok()?, "month", "months")
        }
        _ => {
            let span = a.until((Unit::Year, b)).ok()?;
            (span.total((Unit::Year, a)).ok()?, "year", "years")
        }
    };
    Some(amount_text(amount, singular, plural, fmt))
}

/// Exact difference between instants, in a fixed unit or as a compact duration.
fn exact_difference(
    calc: &Calculator,
    unit: Unit,
    from: &Value,
    to: &Value,
    fmt: NumberFormat,
) -> Option<(String, String)> {
    let ctx = Ctx::new(&calc.settings, Interp::default(), false);
    let a = ctx.instant(from.clone()).ok()?;
    let b = ctx.instant(to.clone()).ok()?;
    let secs = a.duration_until(&b).as_secs_f64();
    let (div, singular, plural) = match unit {
        Unit::Hour => (3600.0, "hour", "hours"),
        Unit::Minute => (60.0, "minute", "minutes"),
        Unit::Second => (1.0, "second", "seconds"),
        Unit::Day => (86_400.0, "day", "days"),
        Unit::Week => (604_800.0, "week", "weeks"),
        _ => {
            return Some((
                format_duration(secs, fmt),
                format_duration(secs, fmt.plain()),
            ));
        }
    };
    Some(amount_text(secs / div, singular, plural, fmt))
}

fn amount_text(amount: f64, singular: &str, plural: &str, fmt: NumberFormat) -> (String, String) {
    let shown = fmt.float(amount, 4);
    let name = if shown == "1" { singular } else { plural };
    (
        format!("{shown} {name}"),
        fmt.plain().float(amount, UNIT_DIGITS),
    )
}

fn until_answer(
    display: String,
    raw: String,
    label: &str,
    from: &Value,
    to: &Value,
    calc: &Calculator,
) -> Answer {
    let clock = calc.settings.clock_format;
    let describe = |v: &Value| match v {
        Value::Date(d) => format_date(*d),
        Value::Instant(z) => format_instant(z, clock),
        Value::Time(t) => format_time(*t, clock),
        _ => String::new(),
    };
    let explanation = match label {
        "Until" => format!("Until {}", describe(to)),
        "Since" => format!("Since {}", describe(from)),
        _ => format!("From {} to {}", describe(from), describe(to)),
    };
    Answer {
        display,
        raw,
        kind: AnswerKind::Duration,
        explanation: Some(explanation),
    }
}

fn count_word(word: &str) -> Option<i64> {
    const WORDS: [&str; 11] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    if matches!(word, "a" | "an") {
        return Some(1);
    }
    WORDS
        .iter()
        .position(|w| *w == word)
        .and_then(|i| i64::try_from(i).ok())
        .or_else(|| word.parse().ok().filter(|n| (0..=520).contains(n)))
}

/// `monday in 2 weeks`, `friday after next`.
fn weekday_in(calc: &Calculator, s: &str) -> Option<Answer> {
    let (day, rest) = s.split_once(' ')?;
    let wd = crate::parser::weekday(day)?;
    let weeks = if rest == "after next" {
        2
    } else {
        let mut words = rest.split(' ');
        if words.next()? != "in" {
            return None;
        }
        let n = count_word(words.next()?)?;
        if !matches!(words.next()?, "week" | "weeks") || words.next().is_some() {
            return None;
        }
        n
    };
    let today = calc.settings.clock.now().date();
    let base = today
        .checked_add(jiff::Span::new().try_weeks(weeks).ok()?)
        .ok()?;
    let offset =
        i64::from(wd.to_monday_zero_offset()) - i64::from(base.weekday().to_monday_zero_offset());
    let date = base
        .checked_add(jiff::Span::new().try_days(offset).ok()?)
        .ok()?;
    Some(date_answer(
        date,
        Some(format!(
            "{} of the week {weeks} weeks from today",
            DAY_NAMES[wd.to_monday_zero_offset() as usize]
        )),
    ))
}

fn date_answer(date: Date, explanation: Option<String>) -> Answer {
    Answer {
        display: format_date(date),
        raw: date.to_string(),
        kind: AnswerKind::Date,
        explanation,
    }
}

pub(crate) fn instant_answer(
    z: &ZonedDateTime,
    clock: ClockFormat,
    explanation: Option<String>,
) -> Answer {
    Answer {
        display: format_instant(z, clock),
        raw: iso(z),
        kind: AnswerKind::Time,
        explanation,
    }
}

/// `in 3 days`, `2 weeks ago`, `90 days from now`, `3 days after christmas`.
fn relative(calc: &Calculator, s: &str) -> Option<Answer> {
    let (duration, base, sign) = if let Some(rest) = s.strip_prefix("in ") {
        (rest, None, 1.0)
    } else if let Some(rest) = s.strip_suffix(" ago") {
        (rest, None, -1.0)
    } else if let Some(rest) = ["from now", "from today"]
        .iter()
        .find_map(|p| s.strip_suffix(&format!(" {p}")))
    {
        (rest, None, 1.0)
    } else {
        let (d, b, sign) = [(" after ", 1.0), (" before ", -1.0), (" from ", 1.0)]
            .iter()
            .find_map(|(k, sign)| s.split_once(k).map(|(d, b)| (d, b, *sign)))?;
        (d, Some(b), sign)
    };
    let Value::Qty(q) = calc.eval_value(duration, DateDir::Future).ok()? else {
        return None;
    };
    if q.dim != TIME {
        return None;
    }
    let mut ctx = Ctx::new(&calc.settings, Interp::default(), false);
    let start = match base {
        Some(b) => calc.eval_value(b, DateDir::Future).ok()?,
        None if whole_days(&q) => Value::Date(ctx.today()),
        None => Value::Instant(ctx.now().clone()),
    };
    if !matches!(start, Value::Date(_) | Value::Instant(_)) {
        return None;
    }
    let negated = Qty { si: -q.si, ..q };
    let result = ctx
        .add(
            start,
            Value::Qty(if sign < 0.0 { negated } else { q }),
            false,
        )
        .ok()?;
    let clock = calc.settings.clock_format;
    match result {
        Value::Date(d) => Some(date_answer(d, None)),
        Value::Instant(z) => Some(instant_answer(&z, clock, None)),
        _ => None,
    }
}

/// Whether a duration is a whole number of days (so a date is the natural answer).
fn whole_days(q: &Qty) -> bool {
    let days = q.si / 86_400.0;
    days.abs() >= 1.0 && days.fract() == 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easter_dates() {
        assert_eq!(easter(2024), Some(Date::constant(2024, 3, 31)));
        assert_eq!(easter(2025), Some(Date::constant(2025, 4, 20)));
        assert_eq!(easter(2027), Some(Date::constant(2027, 3, 28)));
    }

    #[test]
    fn thanksgiving() {
        assert_eq!(
            NamedDay::Thanksgiving.on(2026),
            Some(Date::constant(2026, 11, 26))
        );
    }

    #[test]
    fn zones() {
        let utc = TimeZone::UTC;
        let name = |s: &str| zone(s, &utc).map(|z| (z.tz.iana_name().map(String::from), z.label));
        assert_eq!(
            name("tokyo"),
            Some((Some("Asia/Tokyo".into()), "Tokyo".into()))
        );
        assert_eq!(
            name("New York"),
            Some((Some("America/New_York".into()), "New York".into()))
        );
        assert_eq!(name("nyc").map(|z| z.1), Some("NYC".into()));
        assert_eq!(
            name("europe/berlin").map(|z| z.0),
            Some(Some("Europe/Berlin".into()))
        );
        assert!(zone("pst", &utc).is_some());
        assert!(zone("utc+5:30", &utc).is_some());
        assert!(zone("gmt-3", &utc).is_some());
        assert!(zone("utc+25", &utc).is_none());
        assert!(zone("notes", &utc).is_none());
        assert!(zone("", &utc).is_none());
    }

    #[test]
    fn offsets() {
        let o = |s| parse_utc_offset(s).map(Offset::seconds);
        assert_eq!(o("utc+3"), Some(3 * 3600));
        assert_eq!(o("utc-5"), Some(-5 * 3600));
        assert_eq!(o("utc+5:30"), Some(5 * 3600 + 1800));
        assert_eq!(o("gmt+0530"), Some(5 * 3600 + 1800));
        assert_eq!(o("utc"), None);
        assert_eq!(o("utc+"), None);
    }

    #[test]
    fn durations() {
        let fmt = NumberFormat {
            decimal: '.',
            group: Some(','),
        };
        assert_eq!(format_duration(11_700.0, fmt), "3h 15m");
        assert_eq!(format_duration(14.0 * 86_400.0, fmt), "14 days");
        assert_eq!(format_duration(86_400.0, fmt), "1 day");
        assert_eq!(format_duration(90_061.0, fmt), "1d 1h 1m 1s");
        assert_eq!(format_duration(1.5, fmt), "1.5s");
        assert_eq!(format_duration(-5400.0, fmt), "-1h 30m");
    }

    #[test]
    fn clock_times() {
        let t = |s| leading_time(s).map(|(t, rest)| (t.map(|t| t.to_string()), rest.to_string()));
        assert_eq!(
            t("3pm london"),
            Some((Some("15:00:00".into()), "london".into()))
        );
        assert_eq!(
            t("3 pm in x"),
            Some((Some("15:00:00".into()), "in x".into()))
        );
        assert_eq!(
            t("15:30 utc"),
            Some((Some("15:30:00".into()), "utc".into()))
        );
        assert_eq!(t("12am"), Some((Some("00:00:00".into()), String::new())));
        assert_eq!(t("noon"), Some((Some("12:00:00".into()), String::new())));
        assert_eq!(t("now in utc").map(|x| x.0), Some(None));
        assert_eq!(t("3 london"), None);
        assert_eq!(t("13pm"), None);
        assert_eq!(t("nowhere"), None);
    }

    #[test]
    fn formats() {
        let d = Date::constant(2027, 1, 1);
        assert_eq!(format_date(d), "Friday, 1 January 2027");
        assert_eq!(short_date(d), "Fri 1 Jan 2027");
        let t = Time::constant(15, 5, 0, 0);
        assert_eq!(format_time(t, ClockFormat::Hour24), "15:05");
        assert_eq!(format_time(t, ClockFormat::Hour12), "3:05 PM");
        assert_eq!(
            format_time(Time::midnight(), ClockFormat::Hour12),
            "12:00 AM"
        );
        assert_eq!(offset_label(Offset::constant(9)), "UTC+9");
        assert_eq!(offset_label(Offset::UTC), "UTC");
    }
}
