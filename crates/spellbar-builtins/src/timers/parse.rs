//! Reading what the user types to start a timer: `5m`, `1h30`, `25 min tea`, `1:30`,
//! `at 14:30`, `tea at 7pm`.
//!
//! A duration is one or more amounts with units (`1h 30m 10s`, `1.5 hours`), an amount with
//! hours and the minutes after it (`1h30`), a clock-like `m:ss` or `h:mm:ss`, or a bare
//! number of minutes (`10`). A time of day follows `at` (`at 14:30`, `at 2:30pm`, `at 7`)
//! and means its next occurrence. Words that are neither are the timer's label, before or
//! after the time.

use std::time::Duration;

/// When a timer ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// After this long.
    In(Duration),
    /// At the next occurrence of this time of day (hour 0–23, minute 0–59).
    At {
        /// Hour.
        hour: u8,
        /// Minute.
        minute: u8,
    },
}

/// A timer the user asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// When it ends.
    pub when: When,
    /// Its label; empty when none was given.
    pub label: String,
}

/// Longest timer: 7 days.
pub const MAX_DURATION: Duration = Duration::from_hours(7 * 24);

/// Reads a timer request, `None` when the text names no duration or time, names more than
/// one, or the duration is 0 or longer than [`MAX_DURATION`].
pub fn parse(text: &str) -> Option<Request> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut when: Option<When> = None;
    let mut label: Vec<&str> = Vec::new();
    let mut total = Duration::ZERO;
    let mut amounts = 0;
    let mut i = 0;
    while i < tokens.len() {
        let token = tokens[i];
        if token.eq_ignore_ascii_case("at") && i + 1 < tokens.len() {
            let (time, used) = time_of_day(&tokens[i + 1..])?;
            if when.is_some() || amounts > 0 {
                return None;
            }
            when = Some(time);
            i += 1 + used;
            continue;
        }
        if let Some((duration, used)) = duration(&tokens[i..]) {
            if when.is_some() {
                return None;
            }
            total += duration;
            amounts += 1;
            i += used;
            continue;
        }
        label.push(token);
        i += 1;
    }
    let when = match when {
        Some(when) => when,
        None if amounts > 0 && !total.is_zero() && total <= MAX_DURATION => When::In(total),
        None => return None,
    };
    let label = label
        .into_iter()
        .filter(|word| !matches!(word.to_ascii_lowercase().as_str(), "for" | "in" | "and"))
        .collect::<Vec<_>>()
        .join(" ");
    Some(Request { when, label })
}

/// Seconds per unit name.
fn unit_seconds(unit: &str) -> Option<u32> {
    Some(match unit.to_ascii_lowercase().as_str() {
        "s" | "sec" | "secs" | "second" | "seconds" => 1,
        "m" | "min" | "mins" | "minute" | "minutes" => 60,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
        "d" | "day" | "days" => 86_400,
        _ => return None,
    })
}

fn from_seconds(seconds: f64) -> Option<Duration> {
    (seconds.is_finite() && seconds >= 0.0 && seconds <= MAX_DURATION.as_secs_f64())
        .then(|| Duration::from_secs_f64(seconds))
}

/// A duration at the start of `tokens`, with how many tokens it took.
fn duration(tokens: &[&str]) -> Option<(Duration, usize)> {
    let token = tokens.first()?;
    // `m:ss` or `h:mm:ss`.
    if token.contains(':') {
        let parts: Vec<&str> = token.split(':').collect();
        let numbers: Option<Vec<u64>> = parts.iter().map(|p| p.parse().ok()).collect();
        let numbers = numbers?;
        let seconds = match numbers.as_slice() {
            [m, s] if *s < 60 && parts[1].len() == 2 => m * 60 + s,
            [h, m, s] if *m < 60 && *s < 60 && parts[1].len() == 2 && parts[2].len() == 2 => {
                h * 3600 + m * 60 + s
            }
            _ => return None,
        };
        return Some((Duration::from_secs(seconds), 1));
    }
    // A number and a unit: `5m`, `1.5h`, `1h30`, `1h30m`, or `5` `min`.
    let split = token
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(token.len());
    let (number, rest) = token.split_at(split);
    let amount: f64 = number.parse().ok()?;
    if rest.is_empty() {
        if let Some(unit) = tokens.get(1).and_then(|unit| unit_seconds(unit)) {
            return Some((from_seconds(amount * f64::from(unit))?, 2));
        }
        // A bare number is minutes.
        return Some((from_seconds(amount * 60.0)?, 1));
    }
    let unit_end = rest
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(rest.len());
    let (unit, after) = rest.split_at(unit_end);
    let seconds = unit_seconds(unit)?;
    let mut total = amount * f64::from(seconds);
    if !after.is_empty() {
        // `1h30` (minutes after hours) or `1h30m`, `2m30s`.
        let split = after
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after.len());
        let (number, unit) = after.split_at(split);
        let amount: f64 = number.parse().ok()?;
        let next = if unit.is_empty() {
            match seconds {
                3600 => 60,
                60 => 1,
                _ => return None,
            }
        } else {
            unit_seconds(unit).filter(|next| *next < seconds)?
        };
        total += amount * f64::from(next);
    }
    Some((from_seconds(total)?, 1))
}

/// A time of day at the start of `tokens` (after `at`), with how many tokens it took:
/// `14:30`, `2:30pm`, `2pm`, `2 pm`, `7`.
fn time_of_day(tokens: &[&str]) -> Option<(When, usize)> {
    let token = tokens.first()?.to_ascii_lowercase();
    let (clock, suffix, used) = if let Some(clock) = token.strip_suffix("am") {
        (clock.to_owned(), Some(false), 1)
    } else if let Some(clock) = token.strip_suffix("pm") {
        (clock.to_owned(), Some(true), 1)
    } else {
        match tokens.get(1).map(|t| t.to_ascii_lowercase()).as_deref() {
            Some("am") => (token, Some(false), 2),
            Some("pm") => (token, Some(true), 2),
            _ => (token, None, 1),
        }
    };
    let (hour, minute) = match clock.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h.parse::<u8>().ok()?, m.parse::<u8>().ok()?),
        Some(_) => return None,
        None => (clock.parse::<u8>().ok()?, 0),
    };
    if minute > 59 {
        return None;
    }
    let hour = match suffix {
        Some(pm) => {
            if !(1..=12).contains(&hour) {
                return None;
            }
            (hour % 12) + if pm { 12 } else { 0 }
        }
        None if hour < 24 => hour,
        None => return None,
    };
    Some((When::At { hour, minute }, used))
}

/// The query of an inline answer, when it asks for a timer: `timer 10m tea`, `10m timer`,
/// `countdown 5 min`. The word alone is not enough.
pub fn answer_query(query: &str) -> Option<Request> {
    let lower = query.trim().to_ascii_lowercase();
    let rest = ["timer ", "countdown "]
        .iter()
        .find_map(|word| lower.strip_prefix(word).map(|rest| (rest, word.len())))
        .map(|(_, len)| &query.trim()[len..])
        .or_else(|| {
            [" timer", " countdown"]
                .iter()
                .find_map(|word| lower.strip_suffix(word).map(|_| word.len()))
                .map(|len| &query.trim()[..query.trim().len() - len])
        })?;
    parse(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(text: &str) -> (u64, String) {
        let request = parse(text).unwrap_or_else(|| panic!("{text} parses"));
        match request.when {
            When::In(duration) => (duration.as_secs(), request.label),
            When::At { .. } => panic!("{text}: expected a duration"),
        }
    }

    fn at(text: &str) -> (u8, u8, String) {
        let request = parse(text).unwrap_or_else(|| panic!("{text} parses"));
        match request.when {
            When::At { hour, minute } => (hour, minute, request.label),
            When::In(_) => panic!("{text}: expected a time of day"),
        }
    }

    #[test]
    fn reads_durations() {
        assert_eq!(after("5m"), (300, String::new()));
        assert_eq!(after("5 min"), (300, String::new()));
        assert_eq!(after("90s"), (90, String::new()));
        assert_eq!(after("1h30"), (5400, String::new()));
        assert_eq!(after("1h30m"), (5400, String::new()));
        assert_eq!(after("2m30s"), (150, String::new()));
        assert_eq!(after("1h 30m 10s"), (5410, String::new()));
        assert_eq!(after("1.5 hours"), (5400, String::new()));
        assert_eq!(after("10"), (600, String::new()));
        assert_eq!(after("1:30"), (90, String::new()));
        assert_eq!(after("1:00:00"), (3600, String::new()));
    }

    #[test]
    fn keeps_the_rest_as_label() {
        assert_eq!(after("25 min tea"), (1500, "tea".into()));
        assert_eq!(
            after("Pizza in the oven 12m"),
            (720, "Pizza the oven".into())
        );
        assert_eq!(after("tea for 4 minutes"), (240, "tea".into()));
    }

    #[test]
    fn reads_times_of_day() {
        assert_eq!(at("at 14:30"), (14, 30, String::new()));
        assert_eq!(at("at 2:30pm"), (14, 30, String::new()));
        assert_eq!(at("at 12am"), (0, 0, String::new()));
        assert_eq!(at("at 12 pm call"), (12, 0, "call".into()));
        assert_eq!(at("standup at 9.45"), (9, 45, "standup".into()));
        assert_eq!(at("at 7"), (7, 0, String::new()));
    }

    #[test]
    fn refuses_what_is_not_a_timer() {
        for text in [
            "",
            "tea",
            "0m",
            "at 25:00",
            "at 13pm",
            "at 10:7",
            "5m at 14:00",
            "8d",
            "1:75",
            "1h30x",
            "5x",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn answers_need_the_word_timer() {
        assert_eq!(
            answer_query("timer 10m tea").map(|r| r.label),
            Some("tea".into())
        );
        assert!(answer_query("10m Timer").is_some());
        assert!(answer_query("countdown 5 min").is_some());
        assert_eq!(answer_query("10m"), None);
        assert_eq!(answer_query("timer"), None);
        assert_eq!(answer_query("timer tea"), None);
    }
}
