use std::sync::Mutex;

use spellbar_core::protocol::{Accessory, Metadata, View};
use spellbar_core::{ActionContext, ActionOutcome, ViewController};
use spellbar_platform::calendar::Schedule as Read;

use super::meeting::{service, urls};
use super::view::plain_text;
use super::*;

fn at(text: &str) -> Timestamp {
    text.parse().expect("timestamp")
}

fn berlin() -> TimeZone {
    TimeZone::get("Europe/Berlin").expect("zone")
}

fn event(title: &str, start: &str, end: &str) -> Event {
    Event {
        id: format!("{title}@{start}"),
        uid: title.into(),
        calendar_id: "work".into(),
        title: title.into(),
        start: at(start),
        end: at(end),
        ..Event::default()
    }
}

fn with_location(mut event: Event, location: &str) -> Event {
    event.location = location.into();
    event
}

#[test]
fn links_of_known_services_are_found_anywhere() {
    let cases: &[(&str, &str, &str, Option<&str>)] = &[
        // (field, text, link, service)
        (
            "location",
            "https://us02web.zoom.us/j/8123456789?pwd=abc",
            "https://us02web.zoom.us/j/8123456789?pwd=abc",
            Some("Zoom"),
        ),
        (
            "notes",
            "Join: https://meet.google.com/abc-defg-hij.\nAgenda: https://docs.example.com/x",
            "https://meet.google.com/abc-defg-hij",
            Some("Google Meet"),
        ),
        (
            "notes",
            "<a href=\"https://teams.microsoft.com/l/meetup-join/19%3ameeting_X%40thread.v2/0?context=%7b%7d&amp;x=1\">Join</a>",
            "https://teams.microsoft.com/l/meetup-join/19%3ameeting_X%40thread.v2/0?context=%7b%7d&x=1",
            Some("Microsoft Teams"),
        ),
        (
            "notes",
            "Click <https://teams.live.com/meet/9876543210> to join",
            "https://teams.live.com/meet/9876543210",
            Some("Microsoft Teams"),
        ),
        (
            "location",
            "Room 4 (https://acme.webex.com/meet/jdoe)",
            "https://acme.webex.com/meet/jdoe",
            Some("Webex"),
        ),
        (
            "notes",
            "https://meet.goto.com/123456789",
            "https://meet.goto.com/123456789",
            Some("GoTo Meeting"),
        ),
        (
            "url",
            "https://whereby.com/team-room",
            "https://whereby.com/team-room",
            Some("Whereby"),
        ),
        (
            "notes",
            "Jitsi: https://meet.jit.si/OurStandup",
            "https://meet.jit.si/OurStandup",
            Some("Jitsi Meet"),
        ),
        (
            "notes",
            "https://app.zoomgov.com/j/1601234567",
            "https://app.zoomgov.com/j/1601234567",
            Some("Zoom"),
        ),
        (
            "notes",
            "https://app.slack.com/huddle/T0123/C0456",
            "https://app.slack.com/huddle/T0123/C0456",
            Some("Slack Huddle"),
        ),
        (
            "notes",
            "https://chime.aws/1234567890",
            "https://chime.aws/1234567890",
            Some("Amazon Chime"),
        ),
        // Other links count in the location and URL, not in descriptions.
        (
            "location",
            "https://video.example.org/room/42",
            "https://video.example.org/room/42",
            None,
        ),
        (
            "url",
            "https://calendar.example.org/event/1",
            "https://calendar.example.org/event/1",
            None,
        ),
    ];
    for (field, text, link, known) in cases {
        let mut event = event("Call", "2026-12-14T09:00Z", "2026-12-14T09:30Z");
        match *field {
            "location" => event.location = (*text).into(),
            "notes" => event.notes = (*text).into(),
            _ => event.url = (*text).into(),
        }
        let found = meeting_link(&event).unwrap_or_else(|| panic!("no link in {text}"));
        assert_eq!(found.url, *link, "{text}");
        assert_eq!(found.service, *known, "{text}");
    }
}

#[test]
fn some_events_have_no_meeting() {
    let mut plain = event("Lunch", "2026-12-14T12:00Z", "2026-12-14T13:00Z");
    plain.location = "Canteen, 2nd floor".into();
    plain.notes = "Menu: https://canteen.example.com/today".into();
    assert_eq!(meeting_link(&plain), None);
    // Zoom's web pages are no meetings.
    assert_eq!(service("https://zoom.us/pricing"), None);
    assert_eq!(service("https://meet.google.com/"), None);
    assert_eq!(service("https://notzoom.us/j/1"), None);
}

#[test]
fn stated_conference_links_come_first() {
    let mut call = with_location(
        event("Sync", "2026-12-14T09:00Z", "2026-12-14T09:30Z"),
        "https://meet.google.com/aaa-bbbb-ccc",
    );
    call.conference = vec!["https://example.zoom.us/j/1".into()];
    assert_eq!(
        meeting_link(&call).expect("link").url,
        "https://example.zoom.us/j/1"
    );
    call.conference = vec!["tel:+1555".into(), "https://dial.example.com/x".into()];
    assert_eq!(
        meeting_link(&call).expect("link").url,
        "https://meet.google.com/aaa-bbbb-ccc"
    );
    call.location = String::new();
    assert_eq!(
        meeting_link(&call).expect("link").url,
        "https://dial.example.com/x"
    );
}

#[test]
fn urls_end_at_punctuation_and_brackets() {
    assert_eq!(
        urls("see (https://a.example/x_(y)) and https://b.example/z."),
        ["https://a.example/x_(y)", "https://b.example/z"]
    );
    assert_eq!(urls("HTTPS://C.example/Q, then"), ["HTTPS://C.example/Q"]);
    assert!(urls("https:// nothing").is_empty());
}

#[test]
fn the_next_meeting_is_the_closest_one_running_or_about_to_start() {
    let zoom = "https://zoom.us/j/1";
    let events = vec![
        with_location(
            event("Long", "2026-12-14T08:00Z", "2026-12-14T11:00Z"),
            zoom,
        ),
        with_location(
            event("Standup", "2026-12-14T09:30Z", "2026-12-14T09:45Z"),
            zoom,
        ),
        with_location(
            event("Review", "2026-12-14T14:00Z", "2026-12-14T15:00Z"),
            zoom,
        ),
        event("No link", "2026-12-14T09:25Z", "2026-12-14T09:40Z"),
    ];
    let until = at("2026-12-15T00:00Z");
    let pick =
        |now: &str| next_meeting(&events, at(now), until).map(|(at, _)| events[at].title.clone());
    // A long meeting runs, and the standup starts in five minutes.
    assert_eq!(pick("2026-12-14T09:25Z").as_deref(), Some("Standup"));
    // Two minutes into the standup, it is still the one.
    assert_eq!(pick("2026-12-14T09:32Z").as_deref(), Some("Standup"));
    // Only the long one runs.
    assert_eq!(pick("2026-12-14T08:10Z").as_deref(), Some("Long"));
    // Nothing runs: the next one later today.
    assert_eq!(pick("2026-12-14T12:00Z").as_deref(), Some("Review"));
    assert_eq!(pick("2026-12-14T16:00Z"), None);
    // Not beyond today.
    assert_eq!(
        next_meeting(&events, at("2026-12-14T12:00Z"), at("2026-12-14T13:00Z")),
        None
    );
}

#[test]
fn all_day_and_cancelled_events_are_no_meetings() {
    let mut cancelled = with_location(
        event("Cancelled", "2026-12-14T10:00Z", "2026-12-14T11:00Z"),
        "https://zoom.us/j/2",
    );
    cancelled.status = EventStatus::Cancelled;
    let mut all_day = with_location(
        event("Offsite", "2026-12-14T00:00Z", "2026-12-15T00:00Z"),
        "https://zoom.us/j/3",
    );
    all_day.all_day = true;
    assert_eq!(
        next_meeting(
            &[cancelled, all_day],
            at("2026-12-14T09:55Z"),
            Timestamp::MAX
        ),
        None
    );
}

#[test]
fn days_hold_their_events_all_day_first() {
    let zone = berlin();
    let mut holiday = event("Holiday", "2026-10-24T22:00Z", "2026-10-25T23:00Z");
    holiday.all_day = true;
    let events = vec![
        event("Late", "2026-10-25T21:00Z", "2026-10-25T22:00Z"),
        // 23:30 to 00:30 Berlin time on the night the clocks go back.
        event("Night", "2026-10-25T22:30Z", "2026-10-25T23:30Z"),
        holiday,
        event("Early", "2026-10-25T06:00Z", "2026-10-25T07:00Z"),
        event("Moment", "2026-10-26T08:00Z", "2026-10-26T08:00Z"),
    ];
    let first = Date::new(2026, 10, 25).expect("date");
    let days = group(&events, first, 2, &zone);
    assert_eq!(days.len(), 2);
    // The day the clocks go back has 25 hours.
    assert_eq!(days[0].end.duration_since(days[0].start).as_hours(), 25);
    let titles = |day: &Day| -> Vec<&str> {
        day.events
            .iter()
            .map(|at| events[*at].title.as_str())
            .collect()
    };
    assert_eq!(titles(&days[0]), ["Holiday", "Early", "Late", "Night"]);
    assert_eq!(titles(&days[1]), ["Night", "Moment"]);
    assert_eq!(time_text(&events[1], &days[0], &zone), "From 23:30");
    assert_eq!(time_text(&events[1], &days[1], &zone), "Until 00:30");
    assert_eq!(time_text(&events[3], &days[0], &zone), "07:00 – 08:00");
    assert_eq!(time_text(&events[2], &days[0], &zone), "All day");
    assert_eq!(time_text(&events[4], &days[1], &zone), "09:00");
}

#[test]
fn day_titles_read_naturally() {
    let today = Date::new(2026, 12, 12).expect("date");
    assert_eq!(day_title(today, today), "Today");
    assert_eq!(
        day_title(Date::new(2026, 12, 13).expect("date"), today),
        "Tomorrow"
    );
    assert_eq!(
        day_title(Date::new(2026, 12, 14).expect("date"), today),
        "Monday, December 14"
    );
}

#[test]
fn when_texts_name_the_days() {
    let zone = berlin();
    let mut trip = event("Trip", "2026-12-13T23:00Z", "2026-12-15T23:00Z");
    trip.all_day = true;
    assert_eq!(
        when_text(&trip, &zone),
        "Monday, December 14 – Tuesday, December 15"
    );
    let call = event("Call", "2026-12-14T08:00Z", "2026-12-14T08:30Z");
    assert_eq!(
        when_text(&call, &zone),
        "Monday, December 14, 09:00 – 09:30"
    );
}

#[test]
fn html_descriptions_become_text() {
    assert_eq!(
        plain_text("<p>Hello&nbsp;team</p><br><b>Agenda</b> &amp; notes"),
        "Hello team\n\nAgenda & notes"
    );
    assert_eq!(plain_text("a < b and c > d"), "a < b and c > d");
}

#[derive(Default)]
struct FakeHost {
    opened: Mutex<Vec<String>>,
}

impl CalendarHost for FakeHost {
    fn open_url(&self, url: &str) -> Result<(), String> {
        self.opened.lock().expect("opened").push(url.to_owned());
        Ok(())
    }
}

#[derive(Debug)]
struct FakeStore {
    read: Read,
}

impl CalendarStore for FakeStore {
    fn name(&self) -> String {
        "Calendar".into()
    }

    fn access(&self) -> Access {
        Access::Granted
    }

    fn schedule(&self, from: Timestamp, to: Timestamp) -> spellbar_platform::Result<Read> {
        let mut read = self.read.clone();
        read.events
            .retain(|event| event.start < to && event.end > from);
        Ok(read)
    }

    fn open(&self, _event: &Event) -> spellbar_platform::Result<()> {
        Ok(())
    }
}

fn calendar(id: &str, title: &str, color: &str) -> Calendar {
    Calendar {
        id: id.into(),
        title: title.into(),
        account: "Test".into(),
        color: Some(color.into()),
    }
}

fn service_with(events: Vec<Event>, hidden: &[&str]) -> (Arc<Calendars>, Arc<FakeHost>) {
    let host = Arc::new(FakeHost::default());
    let store: Arc<dyn CalendarStore> = Arc::new(FakeStore {
        read: Read {
            calendars: vec![
                calendar("work", "Work", "#3366ff"),
                calendar("home", "Home", "#33aa55"),
            ],
            events,
        },
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let calendars = Calendars::new(host.clone(), Some(store), None, berlin());
    calendars.set_preferences(
        true,
        vec![dir.path().display().to_string()],
        hidden.iter().map(|id| (*id).to_owned()).collect(),
    );
    calendars.reload_at(at("2026-12-14T08:00Z"));
    (calendars, host)
}

fn sample() -> Vec<Event> {
    let mut gym = event("Gym", "2026-12-14T17:00Z", "2026-12-14T18:00Z");
    gym.calendar_id = "home".into();
    let mut dropped = event("Dropped", "2026-12-14T11:00Z", "2026-12-14T12:00Z");
    dropped.status = EventStatus::Cancelled;
    vec![
        with_location(
            event("Standup", "2026-12-14T08:30Z", "2026-12-14T08:45Z"),
            "https://meet.google.com/abc-defg-hij",
        ),
        event("Earlier", "2026-12-14T06:00Z", "2026-12-14T07:00Z"),
        gym,
        dropped,
        event("Planning", "2026-12-16T09:00Z", "2026-12-16T10:00Z"),
        event("Far away", "2026-12-30T09:00Z", "2026-12-30T10:00Z"),
    ]
}

#[test]
fn the_schedule_lists_the_week_by_day() {
    let (calendars, _) = service_with(sample(), &[]);
    let mut view = ScheduleView::new(Arc::clone(&calendars));
    let View::List(list) = view.render_at(at("2026-12-14T08:00Z")) else {
        panic!("a list");
    };
    let titles: Vec<(String, Vec<String>)> = list
        .sections
        .iter()
        .map(|section| {
            (
                section.title.clone().unwrap_or_default(),
                section
                    .items
                    .iter()
                    .map(|item| item.title.clone())
                    .collect(),
            )
        })
        .collect();
    // Over and cancelled events and those beyond the week are left out.
    assert_eq!(
        titles,
        [
            (
                "Today".to_owned(),
                vec!["Standup".to_owned(), "Gym".to_owned()]
            ),
            (
                "Wednesday, December 16".to_owned(),
                vec!["Planning".to_owned()]
            ),
        ]
    );
    let standup = &list.sections[0].items[0];
    assert_eq!(standup.subtitle, None);
    assert!(standup.accessories.contains(&Accessory::Text {
        text: "09:30 – 09:45".into()
    }));
    assert!(
        standup
            .keywords
            .iter()
            .any(|keyword| keyword == "Google Meet")
    );
    assert_eq!(
        standup.icon,
        Icon::Color {
            color: "#3366ff".into()
        }
    );
    assert_eq!(standup.actions[0].title, "Join Google Meet");
    assert_eq!(list.selected.as_deref(), Some(standup.id.as_str()));
    let detail = standup.detail.as_ref().expect("detail");
    // The location is only the link, which the meeting entry shows.
    assert!(
        !detail
            .metadata
            .iter()
            .any(|entry| matches!(entry, Metadata::Label { title, .. } if title == "Location"))
    );
    assert!(detail.metadata.contains(&Metadata::Link {
        title: "Meeting".into(),
        text: "Google Meet".into(),
        url: "https://meet.google.com/abc-defg-hij".into(),
    }));
    let gym = &list.sections[0].items[1];
    assert_eq!(
        gym.icon,
        Icon::Color {
            color: "#33aa55".into()
        }
    );
    // Only one calendar.
    view.set_dropdown("home");
    let View::List(list) = view.render_at(at("2026-12-14T08:00Z")) else {
        panic!("a list");
    };
    assert_eq!(list.sections.len(), 1);
    assert_eq!(list.sections[0].items[0].title, "Gym");
}

#[test]
fn events_join_open_and_copy() {
    let (calendars, host) = service_with(sample(), &[]);
    let mut view = ScheduleView::new(Arc::clone(&calendars));
    let View::List(list) = view.render_at(at("2026-12-14T08:00Z")) else {
        panic!("a list");
    };
    let id = list.sections[0].items[0].id.clone();
    let context = ActionContext::default();
    view.perform(&id, "join", &context).expect("join");
    assert_eq!(
        *host.opened.lock().expect("opened"),
        ["https://meet.google.com/abc-defg-hij"]
    );
    assert_eq!(
        view.perform(&id, "copy-title", &context)
            .expect("copy")
            .into_action(),
        Some(ActionOutcome::CopyText {
            text: "Standup".into()
        })
    );
    view.perform(&id, "open", &context).expect("open");
    let gym = list.sections[0].items[1].id.clone();
    assert!(view.perform(&gym, "join", &context).is_err());
}

#[test]
fn hidden_calendars_are_left_out() {
    let (calendars, _) = service_with(sample(), &["home"]);
    let schedule = calendars.schedule();
    assert!(
        schedule
            .events
            .iter()
            .all(|event| event.calendar_id != "home")
    );
    assert_eq!(schedule.calendars.len(), 1);
    // The settings still list them.
    assert_eq!(calendars.calendars().len(), 2);
    assert_eq!(calendars.sources()[0].calendars, 2);
}

#[test]
fn joining_opens_the_next_meeting_or_says_there_is_none() {
    let (calendars, host) = service_with(sample(), &[]);
    let outcome = calendars
        .join_next(at("2026-12-14T08:25Z"))
        .expect("join")
        .into_action();
    assert_eq!(
        outcome,
        Some(ActionOutcome::Hud {
            message: "Joining Standup".into()
        })
    );
    assert_eq!(host.opened.lock().expect("opened").len(), 1);
    let outcome = calendars
        .join_next(at("2026-12-14T09:00Z"))
        .expect("none")
        .into_action();
    assert_eq!(
        outcome,
        Some(ActionOutcome::Hud {
            message: "No more meetings with a link today".into()
        })
    );
}

#[test]
fn every_glyph_exists() {
    let glyphs = crate::testing::known_glyphs();
    for name in ["calendar", "video", "lock"] {
        assert!(glyphs.contains(name), "{name}");
    }
}
