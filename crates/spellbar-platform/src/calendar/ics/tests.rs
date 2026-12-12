use std::fmt::Write as _;

use super::*;

const OUTLOOK: &str = include_str!("../fixtures/outlook.ics");
const PERSONAL: &str = include_str!("../fixtures/personal.ics");

fn at(text: &str) -> Timestamp {
    text.parse().expect("timestamp")
}

/// `(uid, title, start, end)` of the occurrences in `from..to`, sorted by start.
fn occurrences(
    text: &str,
    from: &str,
    to: &str,
    zone: &str,
) -> Vec<(String, String, String, String)> {
    let mut events = IcsFile::parse(text).occurrences(at(from), at(to), zone);
    events.sort_by_key(|event| (event.start, event.uid.clone()));
    events
        .into_iter()
        .map(|event| {
            (
                event.uid,
                event.title,
                event.start.to_string(),
                event.end.to_string(),
            )
        })
        .collect()
}

fn row(uid: &str, title: &str, start: &str, end: &str) -> (String, String, String, String) {
    (uid.into(), title.into(), start.into(), end.into())
}

#[test]
fn weekly_events_keep_their_local_time_across_the_end_of_summer_time() {
    // Europe leaves summer time on 25 October 2026: 09:00 is 07:00 UTC before, 08:00 after.
    // The file's zone has a Windows name and its own definition.
    let found = occurrences(
        OUTLOOK,
        "2026-10-19T00:00:00Z",
        "2026-11-17T00:00:00Z",
        "Europe/Berlin",
    );
    assert_eq!(
        found,
        vec![
            row(
                "weekly-sync",
                "Weekly sync",
                "2026-10-19T07:00:00Z",
                "2026-10-19T07:30:00Z"
            ),
            row(
                "weekly-sync",
                "Weekly sync",
                "2026-10-26T08:00:00Z",
                "2026-10-26T08:30:00Z"
            ),
            // 2 November is excluded; 9 November moved to 11:00.
            row(
                "weekly-sync",
                "Weekly sync (moved)",
                "2026-11-09T10:00:00Z",
                "2026-11-09T10:30:00Z"
            ),
            row(
                "cancelled",
                "Lunch",
                "2026-11-10T12:00:00Z",
                "2026-11-10T13:00:00Z"
            ),
            row(
                "weekly-sync",
                "Weekly sync",
                "2026-11-16T08:00:00Z",
                "2026-11-16T08:30:00Z"
            ),
        ]
    );
}

#[test]
fn daily_events_keep_their_local_time_across_the_start_of_summer_time() {
    // The United States enter summer time on 14 March 2027. The standup began in 2015 and
    // never ends; only the range's occurrences come back.
    let found: Vec<_> = occurrences(
        PERSONAL,
        "2027-03-13T00:00:00Z",
        "2027-03-16T00:00:00Z",
        "America/New_York",
    )
    .into_iter()
    .filter(|(uid, ..)| uid == "standup")
    .collect();
    assert_eq!(
        found,
        vec![
            row(
                "standup",
                "Standup",
                "2027-03-13T14:00:00Z",
                "2027-03-13T14:15:00Z"
            ),
            row(
                "standup",
                "Standup",
                "2027-03-14T13:00:00Z",
                "2027-03-14T13:15:00Z"
            ),
            row(
                "standup",
                "Standup",
                "2027-03-15T13:00:00Z",
                "2027-03-15T13:15:00Z"
            ),
        ]
    );
}

#[test]
fn all_day_and_floating_events_follow_the_local_zone() {
    let found: Vec<_> = occurrences(
        PERSONAL,
        "2027-03-12T00:00:00Z",
        "2027-03-17T00:00:00Z",
        "Europe/Berlin",
    )
    .into_iter()
    .filter(|(uid, ..)| ["trip", "holiday", "floating"].contains(&uid.as_str()))
    .collect();
    assert_eq!(
        found,
        vec![
            // Three days from local midnight; the end is exclusive.
            row(
                "trip",
                "Trip",
                "2027-03-11T23:00:00Z",
                "2027-03-14T23:00:00Z"
            ),
            // Without an end, an all-day event takes its day.
            row(
                "holiday",
                "Holiday",
                "2027-03-12T23:00:00Z",
                "2027-03-13T23:00:00Z"
            ),
            row(
                "floating",
                "Dinner",
                "2027-03-13T17:00:00Z",
                "2027-03-13T18:00:00Z"
            ),
        ]
    );
    let event = IcsFile::parse(PERSONAL)
        .occurrences(
            at("2027-03-12T00:00:00Z"),
            at("2027-03-17T00:00:00Z"),
            "UTC",
        )
        .into_iter()
        .find(|event| event.uid == "floating")
        .expect("dinner");
    assert_eq!(event.start, at("2027-03-13T18:00:00Z"));
    assert!(!event.all_day);
    assert_eq!(event.url, "https://example.org/dinner");
}

#[test]
fn counts_and_ends_of_rules_are_kept() {
    let found: Vec<_> = occurrences(
        PERSONAL,
        "2027-03-01T00:00:00Z",
        "2027-03-20T00:00:00Z",
        "UTC",
    )
    .into_iter()
    .filter(|(uid, ..)| uid == "counted" || uid == "until")
    .map(|(uid, _, start, _)| format!("{uid} {start}"))
    .collect();
    assert_eq!(
        found,
        vec![
            "counted 2027-03-10T08:00:00Z",
            "until 2027-03-10T10:00:00Z",
            "counted 2027-03-11T08:00:00Z",
            "until 2027-03-11T10:00:00Z",
            "counted 2027-03-12T08:00:00Z",
            "until 2027-03-12T10:00:00Z",
        ]
    );
}

#[test]
fn events_that_began_before_the_range_count_while_they_last() {
    let found = occurrences(
        PERSONAL,
        "2027-03-13T12:00:00Z",
        "2027-03-13T13:00:00Z",
        "Europe/Berlin",
    );
    let uids: Vec<_> = found.iter().map(|(uid, ..)| uid.as_str()).collect();
    assert_eq!(uids, vec!["trip", "holiday"]);
}

#[test]
fn reads_names_colors_people_status_and_conference_links() {
    let file = IcsFile::parse(OUTLOOK);
    assert_eq!(file.name().as_deref(), Some("Work"));
    assert_eq!(file.color().as_deref(), Some("#1badf8"));
    let personal = IcsFile::parse(PERSONAL);
    assert_eq!(personal.name().as_deref(), Some("Personal"));
    assert_eq!(personal.color().as_deref(), Some("#008080"));

    let events = file.occurrences(
        at("2026-10-19T00:00:00Z"),
        at("2026-11-11T00:00:00Z"),
        "Europe/Berlin",
    );
    let sync = events
        .iter()
        .find(|event| event.title == "Weekly sync")
        .expect("sync");
    assert_eq!(sync.id, "weekly-sync@1792393200");
    assert_eq!(sync.organizer, "Grace Hopper");
    assert_eq!(sync.attendees, vec!["Ada Lovelace", "alan@example.org"]);
    assert_eq!(sync.location, "Microsoft Teams Meeting");
    assert_eq!(
        sync.conference,
        vec![
            "https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0?context=%7b%7d"
        ]
    );
    assert!(sync.notes.starts_with("Join on your computer, mobile app"));
    assert!(
        sync.notes
            .contains("https://teams.microsoft.com/l/meetup-join/")
    );
    assert_eq!(sync.status, EventStatus::Confirmed);
    let lunch = events
        .iter()
        .find(|event| event.uid == "cancelled")
        .expect("lunch");
    assert_eq!(lunch.status, EventStatus::Cancelled);

    let standup = personal
        .occurrences(
            at("2027-03-13T00:00:00Z"),
            at("2027-03-14T00:00:00Z"),
            "UTC",
        )
        .into_iter()
        .find(|event| event.uid == "standup")
        .expect("standup");
    assert_eq!(
        standup.conference,
        vec!["https://meet.google.com/abc-defg-hij"]
    );
}

#[test]
fn loose_components_are_wrapped_with_their_time_zones() {
    let event = "BEGIN:VEVENT\r\nUID:e\r\nDTSTART;TZID=Europe/Berlin:20261214T093000\r\nDTEND;TZID=Europe/Berlin:20261214T100000\r\nSUMMARY:Loose\r\nEND:VEVENT\r\n";
    let file = IcsFile::from_components([event]);
    assert_eq!(file.time_zone_ids(), vec!["Europe/Berlin"]);
    let found = file.occurrences(
        at("2026-12-14T00:00:00Z"),
        at("2026-12-15T00:00:00Z"),
        "UTC",
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].start, at("2026-12-14T08:30:00Z"));
}

#[test]
fn many_long_running_rules_in_one_file_all_expand() {
    // Each rule is cut off after the range, so one rule cannot use up the others' share.
    let mut text = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n");
    for n in 0..40 {
        write!(
            text,
            "BEGIN:VEVENT\r\nUID:r{n}\r\nDTSTART:20000101T{:02}0000Z\r\nDURATION:PT10M\r\nRRULE:FREQ=DAILY\r\nSUMMARY:R{n}\r\nEND:VEVENT\r\n",
            n % 24
        )
        .expect("write to a string");
    }
    text.push_str("END:VCALENDAR\r\n");
    let started = std::time::Instant::now();
    let events = IcsFile::parse(&text).occurrences(
        at("2026-12-12T00:00:00Z"),
        at("2026-12-20T00:00:00Z"),
        "UTC",
    );
    assert_eq!(events.len(), 40 * 8);
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[test]
fn garbage_gives_nothing() {
    assert!(IcsFile::parse("").is_empty());
    assert!(IcsFile::parse("not a calendar").is_empty());
    assert!(
        IcsFile::parse(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:No start\nEND:VEVENT\nEND:VCALENDAR\n"
        )
        .occurrences(
            at("2026-01-01T00:00:00Z"),
            at("2027-01-01T00:00:00Z"),
            "UTC"
        )
        .is_empty()
    );
}
