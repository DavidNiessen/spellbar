use spellbar_calc::{AnswerKind, Calculator, ClockFormat, Settings};

use crate::{calc, check_display, check_explanation, check_kind, check_none, check_raw, now};

#[test]
fn time_zones() {
    check_display(
        &calc(),
        &[
            ("time in tokyo", "22:30, Fri 11 Dec 2026"),
            ("Time in Tokyo", "22:30, Fri 11 Dec 2026"),
            ("tokyo time", "22:30, Fri 11 Dec 2026"),
            ("what time is it in tokyo?", "22:30, Fri 11 Dec 2026"),
            ("now in utc", "13:30, Fri 11 Dec 2026"),
            ("time in new york", "08:30, Fri 11 Dec 2026"),
            ("time in nyc", "08:30, Fri 11 Dec 2026"),
            ("time in sydney", "00:30, Sat 12 Dec 2026"),
            ("time in kathmandu", "19:15, Fri 11 Dec 2026"),
            ("time in america/chicago", "07:30, Fri 11 Dec 2026"),
            ("time in utc+3", "16:30, Fri 11 Dec 2026"),
            ("pst time", "05:30, Fri 11 Dec 2026"),
            ("3pm london in new york", "10:00"),
            ("3 pm london to new york", "10:00"),
            ("9am in tokyo", "17:00"),
            ("15:00 utc to pst", "07:00"),
            ("11pm berlin to tokyo", "07:00 (next day)"),
            ("1am tokyo in london", "16:00 (previous day)"),
            ("noon utc in ist", "17:30"),
            ("now in tokyo", "22:30, Fri 11 Dec 2026"),
        ],
    );
    check_raw(
        &calc(),
        &[
            ("time in tokyo", "22:30"),
            ("3pm london in new york", "10:00"),
        ],
    );
    check_explanation(
        &calc(),
        &[
            ("time in tokyo", "Tokyo · UTC+9 · 8 hours ahead"),
            (
                "time in kathmandu",
                "Kathmandu · UTC+5:45 · 4.75 hours ahead",
            ),
            (
                "3pm london in new york",
                "15:00 London = 10:00 New York (UTC−5)",
            ),
        ],
    );
    let twelve = Calculator::new(Settings {
        clock_format: ClockFormat::Hour12,
        ..crate::settings()
    });
    check_display(
        &twelve,
        &[
            ("time in tokyo", "10:30 PM, Fri 11 Dec 2026"),
            ("3pm london in new york", "10:00 AM"),
        ],
    );
}

#[test]
fn days_until_and_since() {
    check_display(
        &calc(),
        &[
            ("days until christmas", "14 days"),
            ("days until xmas", "14 days"),
            ("how many days until christmas?", "14 days"),
            ("days until 2027-03-01", "80 days"),
            ("days until march 1", "80 days"),
            ("days to new year's eve", "20 days"),
            ("days until new years", "21 days"),
            ("days since 2026-01-01", "344 days"),
            ("days since christmas", "351 days"),
            ("weeks until christmas", "2 weeks"),
            ("days between 2026-01-01 and 2026-12-25", "358 days"),
            ("hours until tomorrow", "9.5 hours"),
            ("time until christmas", "13d 9h 30m"),
            ("days until halloween", "324 days"),
            ("months until 2027-06-11", "6 months"),
            ("days until easter", "107 days"),
        ],
    );
    check_kind(&calc(), &[("days until christmas", AnswerKind::Duration)]);
    check_raw(&calc(), &[("days until christmas", "14")]);
    check_explanation(
        &calc(),
        &[("days until christmas", "Until Friday, 25 December 2026")],
    );
}

#[test]
fn date_arithmetic() {
    check_display(
        &calc(),
        &[
            ("today + 3 weeks", "Friday, 1 January 2027"),
            ("today + 1 month", "Monday, 11 January 2027"),
            ("today - 1 month", "Wednesday, 11 November 2026"),
            ("tomorrow + 1 day", "Sunday, 13 December 2026"),
            ("2027-03-01 - today", "80 days"),
            ("christmas - today", "14 days"),
            ("2026-12-25 - 2026-01-01", "358 days"),
            ("2027-01-31 + 1 month", "Sunday, 28 February 2027"),
            ("1 march 2027 + 2 days", "Wednesday, 3 March 2027"),
            ("march 1, 2027 - 1 day", "Sunday, 28 February 2027"),
            ("monday in 2 weeks", "Monday, 21 December 2026"),
            ("friday in 1 week", "Friday, 18 December 2026"),
            ("next monday", "Monday, 14 December 2026"),
            ("last friday", "Friday, 4 December 2026"),
            ("in 3 days", "Monday, 14 December 2026"),
            ("3 days ago", "Tuesday, 8 December 2026"),
            ("90 days from now", "Thursday, 11 March 2027"),
            ("3 days after christmas", "Monday, 28 December 2026"),
            ("2 weeks before 2027-01-01", "Friday, 18 December 2026"),
            ("in 2 hours", "16:30, Fri 11 Dec 2026"),
            ("2 hours ago", "12:30, Fri 11 Dec 2026"),
            ("now + 2h", "16:30, Fri 11 Dec 2026"),
            ("3pm + 2h", "17:00"),
            ("2027-03-01 15:00 + 1h", "16:00, Mon 1 Mar 2027"),
        ],
    );
    check_raw(
        &calc(),
        &[
            ("today + 3 weeks", "2027-01-01"),
            ("in 2 hours", "2026-12-11T16:30:00+01:00"),
        ],
    );
    check_kind(
        &calc(),
        &[
            ("today + 3 weeks", AnswerKind::Date),
            ("in 2 hours", AnswerKind::Time),
            ("monday in 2 weeks", AnswerKind::Date),
        ],
    );
}

#[test]
fn week_numbers() {
    check_display(
        &calc(),
        &[
            ("week number", "Week 50"),
            ("current week", "Week 50"),
            ("what week is it", "Week 50"),
            ("week number of 2027-01-01", "Week 53"),
            ("week of 2027-01-04", "Week 1"),
        ],
    );
    check_raw(&calc(), &[("week number", "50")]);
}

#[test]
fn unix_time() {
    let now_unix = now().timestamp().as_second().to_string();
    check_display(
        &calc(),
        &[
            ("unix 1700000000", "23:13:20, Tue 14 Nov 2023"),
            ("timestamp 1700000000", "23:13:20, Tue 14 Nov 2023"),
            ("1700000000 to date", "23:13:20, Tue 14 Nov 2023"),
            ("unix 1700000000000", "23:13:20, Tue 14 Nov 2023"),
            ("now to unix", &now_unix),
            ("now in unix", &now_unix),
            ("2027-03-01 to unix", "1803855600"),
            ("unix 0 in utc", "00:00, Thu 1 Jan 1970"),
        ],
    );
    check_raw(&calc(), &[("unix 1700000000", "2023-11-14T23:13:20+01:00")]);
    check_kind(
        &calc(),
        &[
            ("now to unix", AnswerKind::Time),
            ("unix 1700000000", AnswerKind::Time),
        ],
    );
}

#[test]
fn not_dates() {
    check_none(
        &calc(),
        &[
            "time in atlantis",
            "time",
            "now",
            "today",
            "tomorrow",
            "monday",
            "christmas",
            "12:30",
            "3pm",
            "week",
            "days until",
            "days until notes",
            "in 3 km",
            "monday in 2 days",
            "3pm atlantis in tokyo",
            "time zone",
            "days of thunder",
            "in time",
        ],
    );
}
