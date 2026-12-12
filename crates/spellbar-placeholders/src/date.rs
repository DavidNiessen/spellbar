//! Date and time formatting and offsets for `{date}`, `{time}`, `{datetime}` and `{day}`.
//!
//! Patterns follow a subset of the Unicode TR35 date field symbols. Names come from a
//! [`Names`] table so that other languages can be added without touching the formatter.

use std::fmt::Write as _;

use jiff::{SignedDuration, Span, ZonedDateTime};

/// Which of the four date placeholders is being formatted; they differ only in their default
/// format and in what the named styles mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DateKind {
    Date,
    Time,
    DateTime,
    Day,
}

impl DateKind {
    /// The pattern used without a `format` key.
    pub(crate) const fn default_pattern(self) -> &'static str {
        match self {
            Self::Date => "MMM d, y",
            Self::Time => "h:mm a",
            Self::DateTime => "MMM d, y, h:mm a",
            Self::Day => "EEEE",
        }
    }

    /// The pattern behind a named style, or `None` if `name` is not a style.
    pub(crate) fn style_pattern(self, name: &str) -> Option<&'static str> {
        let style = match name {
            "short" => 0,
            "medium" => 1,
            "long" => 2,
            "full" => 3,
            "iso" => 4,
            _ => return None,
        };
        let table: [&str; 5] = match self {
            Self::Date => [
                "M/d/yy",
                "MMM d, y",
                "MMMM d, y",
                "EEEE, MMMM d, y",
                "yyyy-MM-dd",
            ],
            Self::Time => [
                "h:mm a",
                "h:mm:ss a",
                "h:mm:ss a z",
                "h:mm:ss a ZZZZ",
                "HH:mm:ss",
            ],
            Self::DateTime => [
                "M/d/yy, h:mm a",
                "MMM d, y, h:mm:ss a",
                "MMMM d, y, h:mm:ss a z",
                "EEEE, MMMM d, y, h:mm:ss a ZZZZ",
                "yyyy-MM-dd'T'HH:mm:ssxxx",
            ],
            Self::Day => ["EEE", "EEE", "EEEE", "EEEE", "e"],
        };
        Some(table[style])
    }
}

/// Day, month and period names for one language.
#[derive(Debug)]
struct Names {
    months_wide: [&'static str; 12],
    months_abbreviated: [&'static str; 12],
    months_narrow: [&'static str; 12],
    /// Monday first.
    weekdays_wide: [&'static str; 7],
    weekdays_abbreviated: [&'static str; 7],
    weekdays_narrow: [&'static str; 7],
    am_pm: [&'static str; 2],
}

const ENGLISH: Names = Names {
    months_wide: [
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
    ],
    months_abbreviated: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ],
    months_narrow: ["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"],
    weekdays_wide: [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ],
    weekdays_abbreviated: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
    weekdays_narrow: ["M", "T", "W", "T", "F", "S", "S"],
    am_pm: ["AM", "PM"],
};

/// How long a month or weekday name is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Width {
    Abbreviated,
    Wide,
    Narrow,
}

/// How a UTC offset is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OffsetStyle {
    /// `+01`, or `+0530` when there are minutes (`x`, `X`).
    Short,
    /// `+0100` (`Z`, `xx`, `XX`).
    Basic,
    /// `+01:00` (`ZZZZZ`, `xxx`, `XXX`).
    Extended,
    /// `GMT+01:00`, or `GMT` for UTC (`ZZZZ`).
    Gmt,
}

/// One piece of a compiled date pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Field {
    Literal(String),
    /// Year padded to at least this many digits (`y`, `yyy`, `yyyy`).
    Year(usize),
    /// Last two digits of the year (`yy`).
    YearTwoDigits,
    /// Month number padded to this many digits (`M`, `MM`).
    Month(usize),
    MonthName(Width),
    /// Day of the month (`d`, `dd`).
    Day(usize),
    /// Day of the year (`D`, `DD`, `DDD`).
    DayOfYear(usize),
    WeekdayName(Width),
    /// ISO weekday number, Monday = 1 (`e`).
    WeekdayNumber,
    /// Hour 0-23 (`H`, `HH`).
    Hour24(usize),
    /// Hour 1-12 (`h`, `hh`).
    Hour12(usize),
    Minute(usize),
    Second(usize),
    /// Fraction of a second, truncated to this many digits (`S` to `SSSSSSSSS`).
    Fraction(usize),
    /// `AM` or `PM` (`a`).
    AmPm,
    /// UTC offset; `bool` is whether UTC is written as `Z`.
    Offset(OffsetStyle, bool),
    /// Time zone abbreviation such as `CET` (`z`).
    ZoneAbbreviation,
    /// IANA time zone name such as `Europe/Berlin` (`VV`).
    ZoneId,
}

/// Compiles a TR35 pattern, or explains what is wrong with it.
pub(crate) fn compile(pattern: &str) -> Result<Vec<Field>, String> {
    let mut fields = Vec::new();
    let mut literal = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            if chars.next_if_eq(&'\'').is_some() {
                literal.push('\'');
                continue;
            }
            loop {
                match chars.next() {
                    None => return Err("unterminated quoted text in `format`".into()),
                    Some('\'') if chars.next_if_eq(&'\'').is_some() => literal.push('\''),
                    Some('\'') => break,
                    Some(c) => literal.push(c),
                }
            }
        } else if c.is_ascii_alphabetic() {
            let mut count = 1;
            while chars.next_if_eq(&c).is_some() {
                count += 1;
            }
            let field = letter_field(c, count).ok_or_else(|| {
                let run: String = std::iter::repeat_n(c, count).collect();
                format!(
                    "`{run}` is not a supported date field in `format`; wrap literal letters in \
                     single quotes"
                )
            })?;
            if !literal.is_empty() {
                fields.push(Field::Literal(std::mem::take(&mut literal)));
            }
            fields.push(field);
        } else {
            literal.push(c);
        }
    }
    if !literal.is_empty() {
        fields.push(Field::Literal(literal));
    }
    Ok(fields)
}

/// The field a run of `count` copies of `letter` stands for.
fn letter_field(letter: char, count: usize) -> Option<Field> {
    let field = match (letter, count) {
        ('y', 2) => Field::YearTwoDigits,
        ('y', 1 | 3 | 4) => Field::Year(count),
        ('M', 1 | 2) => Field::Month(count),
        ('M', 3) => Field::MonthName(Width::Abbreviated),
        ('M', 4) => Field::MonthName(Width::Wide),
        ('M', 5) => Field::MonthName(Width::Narrow),
        ('d', 1 | 2) => Field::Day(count),
        ('D', 1..=3) => Field::DayOfYear(count),
        ('E', 1..=3) => Field::WeekdayName(Width::Abbreviated),
        ('E', 4) => Field::WeekdayName(Width::Wide),
        ('E', 5) => Field::WeekdayName(Width::Narrow),
        ('e', 1) => Field::WeekdayNumber,
        ('H', 1 | 2) => Field::Hour24(count),
        ('h', 1 | 2) => Field::Hour12(count),
        ('m', 1 | 2) => Field::Minute(count),
        ('s', 1 | 2) => Field::Second(count),
        ('S', 1..=9) => Field::Fraction(count),
        ('a', 1..=3) => Field::AmPm,
        ('Z', 1..=3) => Field::Offset(OffsetStyle::Basic, false),
        ('Z', 4) => Field::Offset(OffsetStyle::Gmt, false),
        ('Z', 5) => Field::Offset(OffsetStyle::Extended, true),
        ('x' | 'X', 1) => Field::Offset(OffsetStyle::Short, letter == 'X'),
        ('x' | 'X', 2) => Field::Offset(OffsetStyle::Basic, letter == 'X'),
        ('x' | 'X', 3) => Field::Offset(OffsetStyle::Extended, letter == 'X'),
        ('z', 1..=3) => Field::ZoneAbbreviation,
        ('V', 2) => Field::ZoneId,
        _ => return None,
    };
    Some(field)
}

/// Formats `time` with compiled `fields`.
pub(crate) fn format(time: &ZonedDateTime, fields: &[Field]) -> String {
    let names = &ENGLISH;
    let mut out = String::new();
    for field in fields {
        match field {
            Field::Literal(text) => out.push_str(text),
            Field::Year(width) => pad(&mut out, i64::from(time.year()), *width),
            Field::YearTwoDigits => pad(&mut out, i64::from(time.year()).rem_euclid(100), 2),
            Field::Month(width) => pad(&mut out, i64::from(time.month()), *width),
            Field::MonthName(width) => {
                let index = month_index(time);
                out.push_str(match width {
                    Width::Abbreviated => names.months_abbreviated[index],
                    Width::Wide => names.months_wide[index],
                    Width::Narrow => names.months_narrow[index],
                });
            }
            Field::Day(width) => pad(&mut out, i64::from(time.day()), *width),
            Field::DayOfYear(width) => pad(&mut out, i64::from(time.day_of_year()), *width),
            Field::WeekdayName(width) => {
                let index = weekday_index(time);
                out.push_str(match width {
                    Width::Abbreviated => names.weekdays_abbreviated[index],
                    Width::Wide => names.weekdays_wide[index],
                    Width::Narrow => names.weekdays_narrow[index],
                });
            }
            Field::WeekdayNumber => {
                pad(
                    &mut out,
                    i64::from(time.weekday().to_monday_one_offset()),
                    1,
                );
            }
            Field::Hour24(width) => pad(&mut out, i64::from(time.hour()), *width),
            Field::Hour12(width) => {
                let hour = match time.hour() % 12 {
                    0 => 12,
                    hour => hour,
                };
                pad(&mut out, i64::from(hour), *width);
            }
            Field::Minute(width) => pad(&mut out, i64::from(time.minute()), *width),
            Field::Second(width) => pad(&mut out, i64::from(time.second()), *width),
            Field::Fraction(digits) => {
                let nanos = format!("{:09}", time.subsec_nanosecond());
                out.push_str(&nanos[..*digits]);
            }
            Field::AmPm => out.push_str(names.am_pm[usize::from(time.hour() >= 12)]),
            Field::Offset(style, utc_as_z) => {
                write_offset(&mut out, time.offset().seconds(), *style, *utc_as_z);
            }
            Field::ZoneAbbreviation => {
                let info = time.time_zone().to_offset_info(time.timestamp());
                out.push_str(info.abbreviation());
            }
            Field::ZoneId => match time.time_zone().iana_name() {
                Some(name) => out.push_str(name),
                None => write_offset(&mut out, time.offset().seconds(), OffsetStyle::Gmt, false),
            },
        }
    }
    out
}

fn month_index(time: &ZonedDateTime) -> usize {
    usize::try_from(time.month() - 1).expect("months are 1 to 12")
}

fn weekday_index(time: &ZonedDateTime) -> usize {
    usize::try_from(time.weekday().to_monday_zero_offset()).expect("weekdays are 0 to 6")
}

/// Writes `value` zero-padded to `width` digits, with a leading `-` for negative values.
fn pad(out: &mut String, value: i64, width: usize) {
    if value < 0 {
        out.push('-');
    }
    write!(out, "{:0width$}", value.unsigned_abs()).expect("writing to a String cannot fail");
}

fn write_offset(out: &mut String, seconds: i32, style: OffsetStyle, utc_as_z: bool) {
    if seconds == 0 {
        if utc_as_z {
            out.push('Z');
            return;
        }
        if style == OffsetStyle::Gmt {
            out.push_str("GMT");
            return;
        }
    }
    let sign = if seconds < 0 { '-' } else { '+' };
    let total_minutes = seconds.unsigned_abs() / 60;
    let (hours, minutes) = (total_minutes / 60, total_minutes % 60);
    let written = match style {
        OffsetStyle::Short if minutes == 0 => write!(out, "{sign}{hours:02}"),
        OffsetStyle::Short | OffsetStyle::Basic => write!(out, "{sign}{hours:02}{minutes:02}"),
        OffsetStyle::Extended => write!(out, "{sign}{hours:02}:{minutes:02}"),
        OffsetStyle::Gmt => write!(out, "GMT{sign}{hours:02}:{minutes:02}"),
    };
    written.expect("writing to a String cannot fail");
}

/// A calendar-aware shift such as `+3d` or `-1y 2h`, kept as months, days and seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DateOffset {
    /// Years and months, as months.
    months: i64,
    /// Weeks and days, as days.
    days: i64,
    /// Hours, minutes and seconds, as seconds.
    seconds: i64,
}

impl DateOffset {
    /// Parses an offset such as `+3d`, `-2w`, `+1M`, `+1y 2h` or `-30m`.
    ///
    /// Each term is a number and a unit. A `+` or `-` sets the direction for its term and every
    /// following term until the next sign; a leading term without a sign counts forwards.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        const LIMIT: &str = "is too large";
        let mut offset = Self::default();
        let mut negative = false;
        let mut rest = text.trim_start();
        if rest.is_empty() {
            return Err("`offset` is empty; write something like `+3d` or `-2h`".into());
        }
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix('+') {
                negative = false;
                rest = after.trim_start();
            } else if let Some(after) = rest.strip_prefix('-') {
                negative = true;
                rest = after.trim_start();
            }
            let digits = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            if digits == 0 {
                return Err(format!("expected a number in `offset` before `{rest}`"));
            }
            let amount: i64 = rest[..digits]
                .parse()
                .map_err(|_| format!("`offset` amount {LIMIT}"))?;
            let amount = if negative { -amount } else { amount };
            rest = rest[digits..].trim_start();
            let letters = rest
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(rest.len());
            let unit = &rest[..letters];
            let (slot, factor) = match unit {
                "y" | "yr" | "yrs" | "year" | "years" => (&mut offset.months, 12),
                "M" | "mo" | "month" | "months" => (&mut offset.months, 1),
                "w" | "wk" | "week" | "weeks" => (&mut offset.days, 7),
                "d" | "day" | "days" => (&mut offset.days, 1),
                "h" | "hr" | "hrs" | "hour" | "hours" => (&mut offset.seconds, 3600),
                "m" | "min" | "mins" | "minute" | "minutes" => (&mut offset.seconds, 60),
                "s" | "sec" | "secs" | "second" | "seconds" => (&mut offset.seconds, 1),
                "" => return Err(format!("`offset` amount {amount} needs a unit such as `d`")),
                _ => {
                    return Err(format!(
                        "unknown `offset` unit `{unit}`; use y, M, w, d, h, m or s"
                    ));
                }
            };
            *slot = amount
                .checked_mul(factor)
                .and_then(|value| slot.checked_add(value))
                .ok_or_else(|| format!("`offset` {LIMIT}"))?;
            rest = rest[letters..].trim_start();
        }
        if Span::new().try_months(offset.months).is_err()
            || Span::new().try_days(offset.days).is_err()
        {
            return Err(format!("`offset` {LIMIT}"));
        }
        Ok(offset)
    }

    /// Shifts `time`: first by months (the day is clamped to the end of shorter months), then by
    /// calendar days (keeping the wall-clock time across daylight saving changes), then by an
    /// exact number of seconds. `None` when the result is out of range.
    pub(crate) fn apply(self, time: &ZonedDateTime) -> Option<ZonedDateTime> {
        let mut time = time.clone();
        if self.months != 0 {
            time = time
                .checked_add(Span::new().try_months(self.months).ok()?)
                .ok()?;
        }
        if self.days != 0 {
            time = time
                .checked_add(Span::new().try_days(self.days).ok()?)
                .ok()?;
        }
        if self.seconds != 0 {
            time = time
                .checked_add(SignedDuration::from_secs(self.seconds))
                .ok()?;
        }
        Some(time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> ZonedDateTime {
        text.parse().expect("a valid zoned date-time")
    }

    fn fmt(time: &str, pattern: &str) -> String {
        format(&at(time), &compile(pattern).expect("a valid pattern"))
    }

    fn shifted(time: &str, offset: &str) -> String {
        let offset = DateOffset::parse(offset).expect("a valid offset");
        offset.apply(&at(time)).expect("in range").to_string()
    }

    const BERLIN: &str = "2026-03-05T09:07:03.012345678+01:00[Europe/Berlin]";

    #[test]
    fn numeric_fields() {
        assert_eq!(fmt(BERLIN, "y yy yyy yyyy"), "2026 26 2026 2026");
        assert_eq!(fmt(BERLIN, "M MM d dd D DD DDD"), "3 03 5 05 64 64 064");
        assert_eq!(fmt(BERLIN, "H HH h hh m mm s ss"), "9 09 9 09 7 07 3 03");
        assert_eq!(fmt(BERLIN, "S SS SSS SSSSSSSSS"), "0 01 012 012345678");
        assert_eq!(fmt(BERLIN, "e"), "4");
    }

    #[test]
    fn names() {
        assert_eq!(fmt(BERLIN, "MMM MMMM MMMMM"), "Mar March M");
        assert_eq!(fmt(BERLIN, "E EEE EEEE EEEEE"), "Thu Thu Thursday T");
        assert_eq!(fmt(BERLIN, "a"), "AM");
        assert_eq!(fmt("2026-03-05T12:00+01:00[Europe/Berlin]", "h a"), "12 PM");
        assert_eq!(
            fmt("2026-03-05T00:30+01:00[Europe/Berlin]", "h:mm a"),
            "12:30 AM"
        );
        assert_eq!(
            fmt("2026-03-05T23:59+01:00[Europe/Berlin]", "h:mm a"),
            "11:59 PM"
        );
    }

    #[test]
    fn zones_and_offsets() {
        let expected = "+0100|GMT+01:00|+01:00|+01|+0100|+01:00|+01|CET|Europe/Berlin";
        assert_eq!(fmt(BERLIN, "Z|ZZZZ|ZZZZZ|x|xx|xxx|X|z|VV"), expected);
        let utc = "2026-03-05T09:07:03+00:00[UTC]";
        assert_eq!(
            fmt(utc, "Z|ZZZZ|ZZZZZ|xxx|X|XX|XXX|z"),
            "+0000|GMT|Z|+00:00|Z|Z|Z|UTC"
        );
        let kolkata = "2026-03-05T09:07:03+05:30[Asia/Kolkata]";
        assert_eq!(
            fmt(kolkata, "x|xx|xxx|ZZZZ"),
            "+0530|+0530|+05:30|GMT+05:30"
        );
        let new_york = "2026-07-05T09:07:03-04:00[America/New_York]";
        assert_eq!(fmt(new_york, "Z|ZZZZZ|z"), "-0400|-04:00|EDT");
        let fixed = "2026-03-05T09:07:03-02:30[-02:30]";
        assert_eq!(fmt(fixed, "VV"), "GMT-02:30");
    }

    #[test]
    fn literals_and_quotes() {
        assert_eq!(fmt(BERLIN, "yyyy-MM-dd'T'HH:mm"), "2026-03-05T09:07");
        assert_eq!(fmt(BERLIN, "h 'o''clock'"), "9 o'clock");
        assert_eq!(fmt(BERLIN, "''yy"), "'26");
        assert_eq!(fmt(BERLIN, "'yyyy' / . , : 1"), "yyyy / . , : 1");
        assert_eq!(fmt(BERLIN, "dd.MM. ÄÖ ☃"), "05.03. ÄÖ ☃");
        assert_eq!(fmt(BERLIN, ""), "");
    }

    #[test]
    fn bad_patterns_are_rejected() {
        for bad in [
            "yyyyy",
            "MMMMMM",
            "ddd",
            "q",
            "HHH",
            "SSSSSSSSSS",
            "ZZZZZZ",
            "V",
            "it's",
        ] {
            assert!(compile(bad).is_err(), "{bad} should be rejected");
        }
        let message = compile("Q").expect_err("Q is unsupported");
        assert!(message.contains("`Q`"), "{message}");
    }

    #[test]
    fn styles_compile_for_every_kind() {
        for kind in [
            DateKind::Date,
            DateKind::Time,
            DateKind::DateTime,
            DateKind::Day,
        ] {
            assert!(compile(kind.default_pattern()).is_ok());
            for style in ["short", "medium", "long", "full", "iso"] {
                let pattern = kind.style_pattern(style).expect("a known style");
                assert!(compile(pattern).is_ok(), "{pattern}");
            }
            assert_eq!(kind.style_pattern("tiny"), None);
        }
    }

    #[test]
    fn negative_and_small_years() {
        assert_eq!(
            fmt("-000044-03-15T12:00+00:00[UTC]", "y|yy|yyyy"),
            "-44|56|-0044"
        );
        assert_eq!(fmt("0007-01-01T00:00+00:00[UTC]", "y|yy|yyy"), "7|07|007");
    }

    #[test]
    fn offset_syntax() {
        let parse = |text: &str| DateOffset::parse(text).expect("a valid offset");
        assert_eq!(
            parse("+3d"),
            DateOffset {
                days: 3,
                ..DateOffset::default()
            }
        );
        assert_eq!(
            parse("3d"),
            DateOffset {
                days: 3,
                ..DateOffset::default()
            }
        );
        assert_eq!(
            parse("-2w"),
            DateOffset {
                days: -14,
                ..DateOffset::default()
            }
        );
        assert_eq!(
            parse("+1y 2h"),
            DateOffset {
                months: 12,
                days: 0,
                seconds: 7200
            }
        );
        assert_eq!(
            parse("-1d 2h +30m"),
            DateOffset {
                months: 0,
                days: -1,
                seconds: -5400
            }
        );
        assert_eq!(
            parse("+ 1 month 2 days"),
            DateOffset {
                months: 1,
                days: 2,
                seconds: 0
            }
        );
        assert_eq!(
            parse("1M1m1s"),
            DateOffset {
                months: 1,
                days: 0,
                seconds: 61
            }
        );
        assert_eq!(parse("+0d"), DateOffset::default());
    }

    #[test]
    fn bad_offsets_are_rejected() {
        for bad in [
            "",
            " ",
            "+",
            "d",
            "+3",
            "+3x",
            "+3D",
            "3 d e",
            "++3d",
            "+3d,",
            "+9999999999999999999d",
            "+99999999999y",
            "+9999999999999d",
        ] {
            assert!(
                DateOffset::parse(bad).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn month_offsets_clamp_to_month_end() {
        let jan31 = "2024-01-31T10:00+01:00[Europe/Berlin]";
        assert_eq!(
            shifted(jan31, "+1M"),
            "2024-02-29T10:00:00+01:00[Europe/Berlin]"
        );
        assert_eq!(
            shifted(jan31, "+1M 1d"),
            "2024-03-01T10:00:00+01:00[Europe/Berlin]"
        );
        assert_eq!(
            shifted(jan31, "-2M"),
            "2023-11-30T10:00:00+01:00[Europe/Berlin]"
        );
        let leap = "2024-02-29T10:00+01:00[Europe/Berlin]";
        assert_eq!(
            shifted(leap, "+1y"),
            "2025-02-28T10:00:00+01:00[Europe/Berlin]"
        );
        assert_eq!(
            shifted(leap, "+1y 1M"),
            "2025-03-29T10:00:00+01:00[Europe/Berlin]"
        );
    }

    #[test]
    fn day_offsets_keep_wall_clock_across_dst() {
        // Clocks in Berlin went forward on 2026-03-29 at 02:00.
        let before = "2026-03-28T12:00+01:00[Europe/Berlin]";
        assert_eq!(
            shifted(before, "+1d"),
            "2026-03-29T12:00:00+02:00[Europe/Berlin]"
        );
        assert_eq!(
            shifted(before, "+24h"),
            "2026-03-29T13:00:00+02:00[Europe/Berlin]"
        );
        // A day offset landing in the gap moves forward instead of failing.
        let night = "2026-03-28T02:30+01:00[Europe/Berlin]";
        assert_eq!(
            shifted(night, "+1d"),
            "2026-03-29T03:30:00+02:00[Europe/Berlin]"
        );
        // And back in autumn (clocks went back on 2026-10-25 at 03:00).
        let autumn = "2026-10-24T12:00+02:00[Europe/Berlin]";
        assert_eq!(
            shifted(autumn, "+1w"),
            "2026-10-31T12:00:00+01:00[Europe/Berlin]"
        );
        assert_eq!(
            shifted(autumn, "-30m"),
            "2026-10-24T11:30:00+02:00[Europe/Berlin]"
        );
    }

    #[test]
    fn offsets_out_of_range_give_none() {
        let late = at("9999-12-30T12:00+00:00[UTC]");
        let offset = DateOffset::parse("+1d").expect("a valid offset");
        assert!(offset.apply(&late).is_none());
        let offset = DateOffset::parse("+999999999h").expect("a valid offset");
        assert!(offset.apply(&late).is_none());
    }
}
