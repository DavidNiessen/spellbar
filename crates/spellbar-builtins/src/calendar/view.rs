//! "My Schedule": today and the next seven days, by day.

use std::fmt::Write as _;
use std::sync::Arc;

use jiff::Timestamp;
use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, DropdownOption, EmptyView, Icon, ItemDetail, ListItem,
    ListSection, ListView, Metadata, SearchBar, SearchDropdown, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, ViewController, ViewNotifier,
};
use spellbar_platform::calendar::{Event, EventStatus};

use super::{Calendars, Schedule, day_title, meeting_link, time_text, when_text};

/// The dropdown value for every calendar.
const ALL: &str = "all";
/// The color of events whose calendar has none.
const DEFAULT_COLOR: &str = "#7a8699";
/// Most characters of a description shown.
const MAX_NOTES: usize = 2_000;

const JOIN: &str = "join";
const OPEN: &str = "open";
const COPY_LINK: &str = "copy-link";
const COPY_TITLE: &str = "copy-title";

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

/// "My Schedule".
#[derive(Debug)]
pub struct ScheduleView {
    calendars: Arc<Calendars>,
    schedule: Arc<Schedule>,
    only: Option<String>,
}

impl ScheduleView {
    /// The schedule read last; it is read again when the view opens if it is not recent.
    pub fn new(calendars: Arc<Calendars>) -> Self {
        let schedule = calendars.schedule();
        Self {
            calendars,
            schedule,
            only: None,
        }
    }

    /// Renders the schedule as of `now`.
    pub(crate) fn render_at(&mut self, now: Timestamp) -> View {
        self.schedule = self.calendars.schedule();
        let schedule = Arc::clone(&self.schedule);
        let zone = &schedule.zone;
        let today = now.to_zoned_datetime(zone.clone()).date();
        let next = super::next_meeting(&schedule.events, now, Timestamp::MAX).map(|(at, _)| at);
        let mut sections = Vec::new();
        let mut selected = None;
        for day in schedule.days() {
            if day.date < today {
                continue;
            }
            let mut items = Vec::new();
            for &at in &day.events {
                let event = &schedule.events[at];
                if self
                    .only
                    .as_ref()
                    .is_some_and(|only| *only != event.calendar_id)
                {
                    continue;
                }
                if day.date == today
                    && !event.all_day
                    && event.end <= now
                    && event.end > event.start
                {
                    // Over already.
                    continue;
                }
                let id = format!("{}:{at}", day.date);
                if selected.is_none() && Some(at) == next {
                    selected = Some(id.clone());
                }
                items.push(self.row(id, event, &time_text(event, &day, zone), now));
            }
            if !items.is_empty() {
                sections.push(ListSection {
                    title: Some(day_title(day.date, today)),
                    items,
                });
            }
        }
        let empty = if self.calendars.needs_access() {
            EmptyView {
                title: "Allow Access to Calendars".into(),
                description: Some(
                    "Spellbar asked for your permission to read your calendars. Allow it, or add folders of iCalendar files in Settings › Contacts & Calendar."
                        .into(),
                ),
                icon: glyph("lock"),
            }
        } else if schedule.calendars.is_empty() {
            EmptyView {
                title: "No Calendars".into(),
                description: Some(
                    "Spellbar reads the system's calendars and iCalendar files. Add folders of .ics files in Settings › Contacts & Calendar."
                        .into(),
                ),
                icon: glyph("calendar"),
            }
        } else {
            EmptyView {
                title: "Nothing Scheduled".into(),
                description: Some("No events today or in the next 7 days.".into()),
                icon: glyph("calendar"),
            }
        };
        let mut calendars: Vec<_> = schedule.calendars.iter().collect();
        calendars.sort_by_cached_key(|calendar| calendar.title.to_lowercase());
        calendars.dedup_by(|a, b| a.id == b.id);
        ListView {
            search: SearchBar {
                placeholder: Some("Search events…".into()),
                filtering: true,
                dropdown: (calendars.len() > 1).then(|| SearchDropdown {
                    tooltip: "Calendar".into(),
                    options: std::iter::once(DropdownOption::new(ALL, "All calendars"))
                        .chain(calendars.iter().map(|calendar| {
                            DropdownOption::new(calendar.id.clone(), calendar.title.clone())
                        }))
                        .collect(),
                    value: self.only.clone().unwrap_or_else(|| ALL.into()),
                }),
            },
            sections,
            empty: Some(empty),
            show_detail: true,
            loading: !self.calendars.loaded(),
            selected,
            pagination: None,
        }
        .into()
    }

    fn row(&self, id: String, event: &Event, time: &str, now: Timestamp) -> ListItem {
        let calendar = self.schedule.calendar_of(event);
        let color = calendar
            .and_then(|calendar| calendar.color.clone())
            .unwrap_or_else(|| DEFAULT_COLOR.into());
        let link = meeting_link(event);
        // The list is narrow beside the details: the time goes on the right, the rest in
        // the details.
        let mut item = ListItem::new(id, title_of(event))
            .with_icon(Icon::Color { color })
            .with_keywords(
                [
                    event.location.clone(),
                    calendar
                        .map(|calendar| calendar.title.clone())
                        .unwrap_or_default(),
                    link.as_ref()
                        .and_then(|link| link.service)
                        .unwrap_or_default()
                        .to_owned(),
                ]
                .into_iter()
                .filter(|keyword| !keyword.is_empty()),
            )
            .with_detail(self.detail(event));
        if !event.all_day && event.start <= now && now < event.end {
            item = item.with_accessory(Accessory::Tag { text: "Now".into() });
        }
        if event.status == EventStatus::Tentative {
            item = item.with_accessory(Accessory::Tag {
                text: "Tentative".into(),
            });
        }
        item = item.with_accessory(Accessory::Text { text: time.into() });
        for action in actions(event) {
            item = item.with_action(action);
        }
        item
    }

    fn detail(&self, event: &Event) -> ItemDetail {
        let zone = &self.schedule.zone;
        let mut markdown = format!(
            "## {}\n\n{}\n",
            escape(&title_of(event)),
            when_text(event, zone)
        );
        let notes = plain_text(&event.notes);
        if !notes.is_empty() {
            let shown: String = notes.chars().take(MAX_NOTES).collect();
            let _ = write!(markdown, "\n{}\n", escape(&shown).replace('\n', "  \n"));
        }
        let mut metadata = Vec::new();
        if let Some(calendar) = self.schedule.calendar_of(event) {
            metadata.push(Metadata::Label {
                title: "Calendar".into(),
                text: calendar.title.clone(),
            });
        }
        let link = meeting_link(event);
        let location = event.location.trim();
        if let Some(link) = link.clone() {
            metadata.push(Metadata::Link {
                title: "Meeting".into(),
                text: link.service.map_or_else(|| link.url.clone(), str::to_owned),
                url: link.url,
            });
        }
        // A location that is only the meeting's link says nothing more.
        if !location.is_empty() && link.is_none_or(|link| link.url != location) {
            metadata.push(Metadata::Label {
                title: "Location".into(),
                text: event.location.trim().to_owned(),
            });
        }
        if !event.organizer.is_empty() {
            metadata.push(Metadata::Label {
                title: "Organizer".into(),
                text: event.organizer.clone(),
            });
        }
        if !event.attendees.is_empty() {
            metadata.push(Metadata::Label {
                title: "Attendees".into(),
                text: event.attendees.join(", "),
            });
        }
        ItemDetail {
            markdown: Some(markdown),
            metadata,
        }
    }

    fn event(&self, item_id: &str) -> Option<usize> {
        let (_, at) = item_id.rsplit_once(':')?;
        let at: usize = at.parse().ok()?;
        (at < self.schedule.events.len()).then_some(at)
    }
}

fn title_of(event: &Event) -> String {
    if event.title.trim().is_empty() {
        "Untitled Event".into()
    } else {
        event.title.trim().to_owned()
    }
}

/// What can be done with an event; joining first when it has a link.
fn actions(event: &Event) -> Vec<Action> {
    let mut actions = Vec::new();
    let link = meeting_link(event);
    if let Some(link) = &link {
        actions.push(Action::new(JOIN, link.join_title()));
    }
    actions.push(Action::new(OPEN, "Open in Calendar").with_shortcut("mod+o"));
    if link.is_some() {
        actions.push(Action::new(COPY_LINK, "Copy Meeting Link").with_shortcut("mod+shift+c"));
    }
    actions.push(Action::new(COPY_TITLE, "Copy Title").with_shortcut("mod+shift+t"));
    actions
}

/// A description without HTML tags, as descriptions from some services come.
pub(crate) fn plain_text(notes: &str) -> String {
    let notes = notes.trim();
    if !(notes.contains("</") || notes.contains("<br") || notes.contains("<p>")) {
        return notes.to_owned();
    }
    let mut text = String::with_capacity(notes.len());
    let mut rest = notes;
    while let Some(open) = rest.find('<') {
        text.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            rest = &rest[open..];
            break;
        };
        let tag = rest[open + 1..open + close]
            .trim_start_matches('/')
            .to_ascii_lowercase();
        if tag.starts_with("br")
            || tag.starts_with('p')
            || tag.starts_with("div")
            || tag.starts_with("li")
        {
            text.push('\n');
        }
        rest = &rest[open + close + 1..];
    }
    text.push_str(rest);
    let text = text
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let mut lines: Vec<&str> = text.lines().map(str::trim).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_owned()
}

/// Markdown that shows `text` as it is.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '<' | '>' | '|' | '!'
        ) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

impl ViewController for ScheduleView {
    fn title(&self) -> String {
        "My Schedule".into()
    }

    fn render(&mut self, _query: &str) -> View {
        self.render_at(Timestamp::now())
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let at = self
            .event(item_id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
        let event = &self.schedule.events[at];
        let unsupported = || ActionError::Unsupported {
            item: item_id.into(),
            action: action_id.into(),
        };
        match action_id {
            JOIN => {
                let link = meeting_link(event).ok_or_else(unsupported)?;
                self.calendars
                    .host()
                    .open_url(&link.url)
                    .map_err(ActionError::Failed)?;
                Ok(ActionOutcome::Close.into())
            }
            OPEN => {
                self.schedule.stores[at]
                    .open(event)
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(ActionOutcome::Close.into())
            }
            COPY_LINK => Ok(ActionOutcome::CopyText {
                text: meeting_link(event).ok_or_else(unsupported)?.url,
            }
            .into()),
            COPY_TITLE => Ok(ActionOutcome::CopyText {
                text: title_of(event),
            }
            .into()),
            _ => Err(unsupported()),
        }
    }

    fn set_dropdown(&mut self, value: &str) {
        self.only = (value != ALL).then(|| value.to_owned());
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.calendars.attach(notifier);
        if self.calendars.needs_access() || self.calendars.stale() {
            self.calendars.request_access();
        }
    }
}
