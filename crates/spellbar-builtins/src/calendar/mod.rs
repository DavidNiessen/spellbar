//! Calendars (CAL-1): "My Schedule" for today and the next seven days, and "Join Next
//! Meeting".
//!
//! Events are read from the system's calendars (see [`spellbar_platform::calendar`]) and from
//! the `.ics` files below the folders of the settings (`[calendar] folders`), or below the
//! folders sync tools usually keep them in. Recurring events are expanded to their
//! occurrences. They are read when Spellbar starts, every few minutes, and when a calendar
//! command runs on a schedule read a while ago. Calendars the settings hide
//! (`[calendar] hidden`) are left out, and so are cancelled events.
//!
//! The system's calendars are only asked for permission when the user runs a calendar
//! command or grants it in the settings, never in the background.
//!
//! "Join Next Meeting" opens the video call link (see [`meeting`]) of the meeting running now
//! or starting next today.

mod days;
pub mod meeting;
#[cfg(test)]
mod tests;
mod view;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use std::path::{Path, PathBuf};

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use spellbar_core::protocol::{ActionSpec as Action, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, SectionKind, ViewNotifier,
};
use spellbar_platform::calendar::{
    Access, Calendar, CalendarStore, Event, EventStatus, IcsFolders,
};

pub use days::{Day, day_title, group, start_of, time_text, when_text};
pub use meeting::{MeetingLink, meeting_link, next_meeting};
pub use view::ScheduleView;

/// Provider ID of the calendar commands.
pub const PROVIDER: &str = "calendar";
/// Days the schedule shows: today and the next seven.
pub const DAYS: usize = 8;
/// The schedule is read again this often in the background.
const RELOAD_EVERY: Duration = Duration::from_mins(5);
/// A schedule read longer ago than this is read again when a command needs it.
const STALE_AFTER: Duration = Duration::from_mins(1);
/// Folders below the home folder read when the settings name none.
const DEFAULT_FOLDERS: &[&str] = &[".calendars", ".local/share/calendars"];
/// Open lists refreshed when the schedule arrives; older ones are forgotten.
const MAX_NOTIFIERS: usize = 8;

/// What calendar commands need from the app.
pub trait CalendarHost: Send + Sync {
    /// Opens a meeting link with the system's handler.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn open_url(&self, url: &str) -> Result<(), String>;
}

/// The folders read when the settings name none.
pub fn default_folders(home: Option<&Path>) -> Vec<PathBuf> {
    home.map(|home| DEFAULT_FOLDERS.iter().map(|dir| home.join(dir)).collect())
        .unwrap_or_default()
}

/// A source of calendars, for the settings window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Its name: "Calendar", "iCalendar Files".
    pub name: String,
    /// Whether Spellbar may read it.
    pub access: Access,
    /// Calendars read from it.
    pub calendars: usize,
    /// Why it could not be read, if it could not.
    pub problem: Option<String>,
}

/// The days read, with their events.
#[derive(Debug, Clone)]
pub struct Schedule {
    /// The time zone the days are in.
    pub zone: TimeZone,
    /// The first day: the day it was read.
    pub first: Date,
    /// The calendars that are not hidden.
    pub calendars: Vec<Calendar>,
    /// The occurrences of their events, cancelled ones left out.
    pub events: Vec<Event>,
    /// The store of each event, at the same index.
    pub stores: Vec<Arc<dyn CalendarStore>>,
}

impl Schedule {
    fn empty(zone: TimeZone, first: Date) -> Self {
        Self {
            zone,
            first,
            calendars: Vec::new(),
            events: Vec::new(),
            stores: Vec::new(),
        }
    }

    /// The calendar of `event`.
    pub fn calendar_of(&self, event: &Event) -> Option<&Calendar> {
        self.calendars
            .iter()
            .find(|calendar| calendar.id == event.calendar_id)
    }

    /// The days of the schedule with their events.
    pub fn days(&self) -> Vec<Day> {
        group(&self.events, self.first, DAYS, &self.zone)
    }
}

struct State {
    enabled: bool,
    folders: Vec<String>,
    hidden: Vec<String>,
    files: Arc<IcsFolders>,
    schedule: Arc<Schedule>,
    /// Every calendar read, hidden ones too.
    all_calendars: Vec<Calendar>,
    sources: Vec<Source>,
    read_at: Option<Instant>,
}

/// The calendars of this computer.
pub struct Calendars {
    host: Arc<dyn CalendarHost>,
    system: Option<Arc<dyn CalendarStore>>,
    home: Option<PathBuf>,
    zone: TimeZone,
    state: Mutex<State>,
    reading: Mutex<()>,
    notifiers: Mutex<Vec<ViewNotifier>>,
}

impl std::fmt::Debug for Calendars {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Calendars").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn today(zone: &TimeZone) -> Date {
    Timestamp::now().to_zoned_datetime(zone.clone()).date()
}

impl Calendars {
    /// Calendars from `system`, the calendars of this system if any, and the iCalendar files
    /// below the default folders of `home` until [`set_preferences`](Self::set_preferences)
    /// names others, with days in `zone`. Nothing is read until [`reload`](Self::reload) or
    /// [`start`](Self::start).
    pub fn new(
        host: Arc<dyn CalendarHost>,
        system: Option<Arc<dyn CalendarStore>>,
        home: Option<PathBuf>,
        zone: TimeZone,
    ) -> Arc<Self> {
        let files = Arc::new(Self::files(default_folders(home.as_deref()), &zone));
        let first = today(&zone);
        Arc::new(Self {
            host,
            system,
            home,
            state: Mutex::new(State {
                enabled: true,
                folders: Vec::new(),
                hidden: Vec::new(),
                files,
                schedule: Arc::new(Schedule::empty(zone.clone(), first)),
                all_calendars: Vec::new(),
                sources: Vec::new(),
                read_at: None,
            }),
            zone,
            reading: Mutex::new(()),
            notifiers: Mutex::new(Vec::new()),
        })
    }

    fn files(folders: Vec<PathBuf>, zone: &TimeZone) -> IcsFolders {
        match zone.iana_name() {
            Some(name) => IcsFolders::with_zone(folders, name),
            None => IcsFolders::new(folders),
        }
    }

    /// Reads the schedule now and every few minutes on a thread of its own, which ends when
    /// the calendars are dropped.
    pub fn start(self: &Arc<Self>) {
        let weak: Weak<Self> = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("calendars".into())
            .spawn(move || {
                loop {
                    let Some(calendars) = weak.upgrade() else {
                        return;
                    };
                    if calendars.enabled() {
                        calendars.reload();
                    }
                    drop(calendars);
                    std::thread::sleep(RELOAD_EVERY);
                }
            });
        if let Err(error) = spawned {
            log::warn!("calendars are unavailable: {error}");
        }
    }

    /// Applies the settings: whether calendars are wanted, the folders of iCalendar files as
    /// the settings write them (`~` for the home folder; empty for the default ones), and the
    /// IDs of the calendars to leave out.
    pub fn set_preferences(
        self: &Arc<Self>,
        enabled: bool,
        folders: Vec<String>,
        hidden: Vec<String>,
    ) {
        let read = {
            let mut state = lock(&self.state);
            if state.enabled == enabled && state.folders == folders && state.hidden == hidden {
                return;
            }
            if state.folders != folders {
                state.files = Arc::new(Self::files(self.expand(&folders), &self.zone));
                state.folders = folders;
            }
            state.hidden = hidden;
            state.enabled = enabled;
            if !enabled {
                let first = state.schedule.first;
                state.schedule = Arc::new(Schedule::empty(self.zone.clone(), first));
            }
            enabled && state.read_at.is_some()
        };
        if read {
            self.reload_in_background();
        }
    }

    fn expand(&self, folders: &[String]) -> Vec<PathBuf> {
        if folders.is_empty() {
            return default_folders(self.home.as_deref());
        }
        folders
            .iter()
            .map(|folder| crate::general::expand_root(folder, self.home.as_deref()))
            .collect()
    }

    /// The folders of iCalendar files read.
    pub fn folders(&self) -> Vec<PathBuf> {
        lock(&self.state).files.folders().to_vec()
    }

    /// Whether the settings want calendars.
    pub fn enabled(&self) -> bool {
        lock(&self.state).enabled
    }

    /// Asks the user for access to the system's calendars where the system asks, then reads
    /// the schedule again.
    pub fn request_access(self: &Arc<Self>) -> Option<Access> {
        let access = self.system.as_ref().map(|system| system.request_access());
        self.reload_in_background();
        access
    }

    /// Reads the schedule from today on. Blocking: call it off the UI thread.
    pub fn reload(&self) {
        self.reload_at(Timestamp::now());
    }

    /// Reads the schedule from the day of `now` on.
    pub(crate) fn reload_at(&self, now: Timestamp) {
        let _reading = lock(&self.reading);
        let first = now.to_zoned_datetime(self.zone.clone()).date();
        let from = start_of(first, &self.zone).unwrap_or(now);
        let to = (0..DAYS)
            .try_fold(first, |date, _| date.tomorrow().ok())
            .and_then(|last| start_of(last, &self.zone))
            .unwrap_or(now);
        let (files, hidden): (Arc<dyn CalendarStore>, Vec<String>) = {
            let state = lock(&self.state);
            (state.files.clone(), state.hidden.clone())
        };
        let stores: Vec<Arc<dyn CalendarStore>> =
            self.system.iter().cloned().chain([files]).collect();
        let mut schedule = Schedule::empty(self.zone.clone(), first);
        let mut all_calendars = Vec::new();
        let mut sources = Vec::new();
        for store in stores {
            let access = store.access();
            let mut source = Source {
                name: store.name(),
                access: access.clone(),
                calendars: 0,
                problem: None,
            };
            if access.is_granted() {
                match store.schedule(from, to) {
                    Ok(read) => {
                        source.calendars = read.calendars.len();
                        for event in read.events {
                            if event.status == EventStatus::Cancelled
                                || hidden.contains(&event.calendar_id)
                            {
                                continue;
                            }
                            schedule.events.push(event);
                            schedule.stores.push(Arc::clone(&store));
                        }
                        for calendar in read.calendars {
                            if !hidden.contains(&calendar.id) {
                                schedule.calendars.push(calendar.clone());
                            }
                            all_calendars.push(calendar);
                        }
                    }
                    Err(error) => {
                        log::debug!("could not read {}: {error}", source.name);
                        source.problem = Some(error.to_string());
                    }
                }
            }
            sources.push(source);
        }
        {
            let mut state = lock(&self.state);
            if state.enabled {
                state.schedule = Arc::new(schedule);
            }
            state.all_calendars = all_calendars;
            state.sources = sources;
            state.read_at = Some(Instant::now());
        }
        for notifier in lock(&self.notifiers).iter() {
            notifier.notify();
        }
    }

    fn reload_in_background(self: &Arc<Self>) {
        let calendars = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("calendars-reload".into())
            .spawn(move || calendars.reload());
        if let Err(error) = spawned {
            log::warn!("could not read the calendars again: {error}");
        }
    }

    /// The schedule read last.
    pub fn schedule(&self) -> Arc<Schedule> {
        Arc::clone(&lock(&self.state).schedule)
    }

    /// Whether the schedule was read at least once.
    pub fn loaded(&self) -> bool {
        lock(&self.state).read_at.is_some()
    }

    /// Whether the schedule was read a while ago, or on another day.
    pub(crate) fn stale(&self) -> bool {
        let state = lock(&self.state);
        state.read_at.is_none_or(|at| at.elapsed() > STALE_AFTER)
            || state.schedule.first != today(&self.zone)
    }

    /// Every calendar read, hidden ones too, by account and title.
    pub fn calendars(&self) -> Vec<Calendar> {
        let mut calendars = lock(&self.state).all_calendars.clone();
        calendars.sort_by_cached_key(|calendar| {
            (
                calendar.account.to_lowercase(),
                calendar.title.to_lowercase(),
            )
        });
        calendars.dedup_by(|a, b| a.id == b.id);
        calendars
    }

    /// The sources, and how reading them went last.
    pub fn sources(&self) -> Vec<Source> {
        lock(&self.state).sources.clone()
    }

    /// Whether the system's calendars still wait for the user's permission.
    pub(crate) fn needs_access(&self) -> bool {
        self.system
            .as_ref()
            .is_some_and(|system| system.access() == Access::NotDetermined)
    }

    pub(crate) fn host(&self) -> &dyn CalendarHost {
        self.host.as_ref()
    }

    pub(crate) fn attach(&self, notifier: ViewNotifier) {
        let mut notifiers = lock(&self.notifiers);
        notifiers.push(notifier);
        let excess = notifiers.len().saturating_sub(MAX_NOTIFIERS);
        notifiers.drain(..excess);
    }

    /// Opens the link of the meeting to join at `now`, and says which it was.
    ///
    /// # Errors
    ///
    /// When the link cannot be opened.
    pub fn join_next(&self, now: Timestamp) -> Result<Outcome, ActionError> {
        if self.needs_access()
            && let Some(system) = &self.system
        {
            system.request_access();
        }
        if self.stale() {
            self.reload_at(now);
        }
        let schedule = self.schedule();
        let today = now.to_zoned_datetime(self.zone.clone()).date();
        let until = today
            .tomorrow()
            .ok()
            .and_then(|tomorrow| start_of(tomorrow, &self.zone))
            .unwrap_or(now);
        let Some((at, link)) = next_meeting(&schedule.events, now, until) else {
            let message = if schedule.calendars.is_empty() {
                "No calendars to look in. Add some in Settings › Contacts & Calendar."
            } else {
                "No more meetings with a link today"
            };
            return Ok(ActionOutcome::Hud {
                message: message.into(),
            }
            .into());
        };
        self.host.open_url(&link.url).map_err(ActionError::Failed)?;
        Ok(ActionOutcome::Hud {
            message: format!("Joining {}", schedule.events[at].title),
        }
        .into())
    }
}

/// "My Schedule" and "Join Next Meeting".
pub fn commands(calendars: &Arc<Calendars>) -> CommandsProvider {
    let glyph = |name: &str| Icon::Glyph { name: name.into() };
    let schedule = {
        let calendars = Arc::clone(calendars);
        Command::new(
            "schedule",
            "My Schedule",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(ScheduleView::new(Arc::clone(
                    &calendars,
                )))))
            },
        )
        .with_subtitle("Today and the next 7 days")
        .with_icon(glyph("calendar"))
        .with_keywords(&[
            "calendar", "agenda", "events", "meetings", "today", "upcoming",
        ])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
    };
    let join = {
        let calendars = Arc::clone(calendars);
        Command::new(
            "join-next-meeting",
            "Join Next Meeting",
            move |_: &str, _: &ActionContext| calendars.join_next(Timestamp::now()),
        )
        .with_subtitle("Open the video call of your next meeting")
        .with_icon(glyph("video"))
        .with_keywords(&[
            "calendar",
            "call",
            "video",
            "zoom",
            "meet",
            "teams",
            "conference",
        ])
        .with_action(Action::new("run", "Join Meeting").with_shortcut("Enter"))
    };
    CommandsProvider::new(PROVIDER, SectionKind::Commands, vec![schedule, join])
}
