//! Timers, stopwatches and Pomodoro sessions (TIMER-1).
//!
//! “Start Timer” reads what the user typed ([`parse`]: `5m`, `1h30`, `25 min tea`,
//! `at 14:30`); “timer 10m tea” typed in root search is offered as an inline answer that
//! starts it. “Start Stopwatch” and “Start Pomodoro” start the others, and “Timers” lists
//! them, counting live, to pause, resume, restart or cancel.
//!
//! The [`Timers`] keep every timer as wall-clock times and save them to a JSON file in the
//! app's data folder after each change, so a timer keeps running across a restart of the app
//! and one that ran out meanwhile is reported as soon as the app is back. A ticker thread
//! checks once a second: it tells the [`TimerHost`] when a countdown ends (a notification
//! with a sound), keeps the tray's title and tooltip showing what runs, and refreshes the
//! open lists.

pub mod model;
pub mod parse;
#[cfg(test)]
mod tests;
mod view;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use spellbar_config::UserFile;
use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, ArgumentKind, ArgumentSpec, DropdownOption, Icon,
};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Item, ItemId, ItemKind, Outcome, Provider,
    SectionKind, ToastStyle, ViewNotifier,
};

pub use model::{Status, Timer};
pub use parse::{Request, When};
pub use view::TimersView;

/// Provider ID of the timer commands and the inline answer.
pub const PROVIDER: &str = "timers";
/// ID of the inline answer item.
const ANSWER_ID: &str = "timers:answer";
/// How often the ticker looks at the timers.
const TICK: Duration = Duration::from_secs(1);
/// A countdown reported this long after it ended ran out while the app was closed.
const LATE_MS: i64 = 5_000;
/// Open lists refreshed every second; older ones are forgotten.
const MAX_NOTIFIERS: usize = 8;

/// What timers need from the app.
pub trait TimerHost: Send + Sync {
    /// A countdown started: a chance to ask for permission to notify the user while they
    /// look, rather than when it ends.
    fn countdown_started(&self, _timer: &Timer) {}
    /// A countdown ran out: notify the user, with a sound.
    fn finished(&self, timer: &Timer, message: &str);
    /// What runs, for the tray: `None` when nothing does.
    fn set_status(&self, status: Option<&TrayStatus>);
}

/// What the tray shows while timers run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayStatus {
    /// Short text beside the icon where the platform shows one (macOS, Linux indicators):
    /// the time left of the countdown that ends first, or a stopwatch's time.
    pub title: String,
    /// Every running or paused timer, one per line.
    pub tooltip: String,
}

/// The clock and time zone timers run by; tests use their own.
pub trait Clock: Send + Sync {
    /// Milliseconds since the Unix epoch.
    fn now_ms(&self) -> i64;
    /// The time zone `at 14:30` is read in.
    fn time_zone(&self) -> TimeZone;
}

/// The system clock and time zone.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        crate::format::now_ms()
    }

    fn time_zone(&self) -> TimeZone {
        TimeZone::system()
    }
}

/// A Pomodoro session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pomodoro {
    /// 25 minutes of focus.
    Focus,
    /// A 5-minute break.
    ShortBreak,
    /// A 15-minute break.
    LongBreak,
}

impl Pomodoro {
    fn from_value(value: &str) -> Self {
        match value {
            "short-break" => Self::ShortBreak,
            "long-break" => Self::LongBreak,
            _ => Self::Focus,
        }
    }

    fn minutes(self) -> u64 {
        match self {
            Self::Focus => 25,
            Self::ShortBreak => 5,
            Self::LongBreak => 15,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Focus => "Focus",
            Self::ShortBreak => "Short Break",
            Self::LongBreak => "Long Break",
        }
    }
}

/// The saved file.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    timers: Vec<Timer>,
}

#[derive(Debug, Default)]
struct State {
    timers: Vec<Timer>,
    last_status: Option<TrayStatus>,
}

/// The timers, saved and ticking.
pub struct Timers {
    host: Arc<dyn TimerHost>,
    clock: Arc<dyn Clock>,
    file: Option<UserFile>,
    state: Mutex<State>,
    notifiers: Mutex<Vec<ViewNotifier>>,
}

impl std::fmt::Debug for Timers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Timers")
            .field("timers", &lock(&self.state).timers.len())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Timers {
    /// Timers saved in `file` (none when `None`, for tests), reading the timers saved there.
    /// Countdowns that ran out while the app was closed are reported on the first
    /// [`tick`](Self::tick).
    pub fn new(
        host: Arc<dyn TimerHost>,
        clock: Arc<dyn Clock>,
        file: Option<UserFile>,
    ) -> Arc<Self> {
        let timers = file
            .as_ref()
            .and_then(|file| {
                file.read()
                    .inspect_err(|error| log::warn!("could not read the timers: {error}"))
                    .ok()
                    .flatten()
            })
            .and_then(|text| {
                serde_json::from_str::<Saved>(&text)
                    .inspect_err(|error| log::warn!("the timers file is damaged: {error}"))
                    .ok()
            })
            .map(|saved| saved.timers)
            .unwrap_or_default();
        Arc::new(Self {
            host,
            clock,
            file,
            state: Mutex::new(State {
                timers,
                last_status: None,
            }),
            notifiers: Mutex::new(Vec::new()),
        })
    }

    /// Starts the ticker thread, which stops once the timers are dropped.
    ///
    /// # Errors
    ///
    /// When the thread cannot start.
    pub fn start_ticking(self: &Arc<Self>) -> std::io::Result<()> {
        let weak: Weak<Self> = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("timers".into())
            .spawn(move || {
                while let Some(timers) = weak.upgrade() {
                    timers.tick();
                    drop(timers);
                    std::thread::sleep(TICK);
                }
            })
            .map(|_| ())
    }

    /// The time now.
    pub fn now(&self) -> i64 {
        self.clock.now_ms()
    }

    /// Every timer, running ones first, then paused, then finished; newest first within each.
    pub fn list(&self) -> Vec<Timer> {
        let mut timers = lock(&self.state).timers.clone();
        timers.sort_by_key(|timer| {
            let rank = match timer.status() {
                Status::Running => 0,
                Status::Paused => 1,
                Status::Finished => 2,
            };
            (rank, std::cmp::Reverse(timer.id))
        });
        timers
    }

    /// Checks for countdowns that ran out, updates the tray and refreshes open lists.
    /// Called once a second by the ticker; tests call it themselves.
    pub fn tick(&self) {
        let now = self.now();
        let (finished, status, changed, running) = {
            let mut state = lock(&self.state);
            let finished: Vec<Timer> = state
                .timers
                .iter_mut()
                .filter_map(|timer| timer.finish_if_due(now).then(|| timer.clone()))
                .collect();
            let status = tray_status(&state.timers, now);
            let changed = state.last_status != status;
            state.last_status.clone_from(&status);
            let running = state
                .timers
                .iter()
                .any(|timer| timer.status() == Status::Running);
            (finished, status, changed, running)
        };
        if !finished.is_empty() {
            self.save();
        }
        if changed {
            self.host.set_status(status.as_ref());
        }
        if running || !finished.is_empty() {
            self.refresh_views();
        }
        for timer in &finished {
            self.host.finished(timer, &finished_message(timer, now));
        }
    }

    /// Starts a countdown.
    ///
    /// # Errors
    ///
    /// When a time of day cannot be placed in the local time zone.
    pub fn start(&self, request: &Request) -> Result<Timer, String> {
        let now = self.now();
        let total = match request.when {
            When::In(duration) => u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
            When::At { hour, minute } => {
                let end = next_occurrence(now, &self.clock.time_zone(), hour, minute)?;
                u64::try_from(end - now).unwrap_or(0)
            }
        };
        Ok(self.add(|id| Timer::countdown(id, request.label.clone(), total, now)))
    }

    /// Starts a stopwatch.
    pub fn start_stopwatch(&self, label: &str) -> Timer {
        let now = self.now();
        self.add(|id| Timer::stopwatch(id, label, now))
    }

    /// Starts a Pomodoro session.
    pub fn start_pomodoro(&self, session: Pomodoro) -> Timer {
        let now = self.now();
        self.add(|id| {
            let mut timer = Timer::countdown(id, session.label(), session.minutes() * 60_000, now);
            timer.pomodoro = true;
            timer
        })
    }

    fn add(&self, make: impl FnOnce(u64) -> Timer) -> Timer {
        let timer = {
            let mut state = lock(&self.state);
            let id = state.timers.iter().map(|t| t.id).max().unwrap_or(0) + 1;
            let timer = make(id);
            state.timers.push(timer.clone());
            timer
        };
        self.changed();
        if !timer.is_stopwatch() {
            self.host.countdown_started(&timer);
        }
        timer
    }

    /// Changes the timer `id`; `false` when there is none.
    pub fn update(&self, id: u64, change: impl FnOnce(&mut Timer, i64)) -> bool {
        let now = self.now();
        let found = {
            let mut state = lock(&self.state);
            match state.timers.iter_mut().find(|timer| timer.id == id) {
                Some(timer) => {
                    change(timer, now);
                    true
                }
                None => false,
            }
        };
        if found {
            self.changed();
        }
        found
    }

    /// Removes the timer `id`; `false` when there is none.
    pub fn remove(&self, id: u64) -> bool {
        let removed = {
            let mut state = lock(&self.state);
            let before = state.timers.len();
            state.timers.retain(|timer| timer.id != id);
            state.timers.len() != before
        };
        if removed {
            self.changed();
        }
        removed
    }

    /// Removes every finished countdown.
    pub fn clear_finished(&self) {
        lock(&self.state)
            .timers
            .retain(|timer| timer.status() != Status::Finished);
        self.changed();
    }

    /// Lets an open list be refreshed while timers run.
    pub fn attach(&self, notifier: ViewNotifier) {
        let mut notifiers = lock(&self.notifiers);
        notifiers.push(notifier);
        let excess = notifiers.len().saturating_sub(MAX_NOTIFIERS);
        notifiers.drain(..excess);
    }

    /// Saves, refreshes the tray and the lists right away.
    fn changed(&self) {
        self.save();
        self.tick();
        self.refresh_views();
    }

    fn refresh_views(&self) {
        for notifier in lock(&self.notifiers).iter() {
            notifier.notify();
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let saved = Saved {
            timers: lock(&self.state).timers.clone(),
        };
        let written = serde_json::to_string_pretty(&saved)
            .map_err(|error| error.to_string())
            .and_then(|text| file.write(&text).map_err(|error| error.to_string()));
        if let Err(error) = written {
            log::warn!("could not save the timers: {error}");
        }
    }
}

/// The tray's status for `timers` at `now`.
fn tray_status(timers: &[Timer], now: i64) -> Option<TrayStatus> {
    let active: Vec<&Timer> = timers
        .iter()
        .filter(|timer| timer.status() != Status::Finished)
        .collect();
    if active.is_empty() {
        return None;
    }
    let running = active
        .iter()
        .filter(|timer| timer.status() == Status::Running);
    let shown = running
        .clone()
        .filter(|timer| !timer.is_stopwatch())
        .min_by_key(|timer| timer.ends_at_ms())
        .or_else(|| running.clone().next())
        .or_else(|| active.first())?;
    let title = face(shown, now);
    let tooltip = active
        .iter()
        .map(|timer| {
            let paused = if timer.status() == Status::Paused {
                " (paused)"
            } else {
                ""
            };
            format!("{}: {}{paused}", timer.title(), face(timer, now))
        })
        .collect::<Vec<_>>()
        .join("\n");
    Some(TrayStatus { title, tooltip })
}

/// The time a timer shows: left for a countdown, counted for a stopwatch.
pub(crate) fn face(timer: &Timer, now: i64) -> String {
    match timer.remaining_ms(now) {
        Some(left) => model::clock(left, true),
        None => model::clock(timer.elapsed_ms(now), false),
    }
}

fn finished_message(timer: &Timer, now: i64) -> String {
    let late = timer.finished_at_ms.is_some_and(|at| now - at > LATE_MS);
    let base = match (timer.pomodoro, timer.label.as_str()) {
        (true, "Focus") => "Time for a break.".to_owned(),
        (true, _) => "Break is over. Back to focus.".to_owned(),
        _ => format!(
            "{} is up.",
            timer.total_ms.map_or_else(String::new, model::describe)
        ),
    };
    if late && let Some(at) = timer.finished_at_ms.and_then(crate::format::local) {
        return format!(
            "{base} It ended at {} while Spellbar was closed.",
            at.strftime("%H:%M")
        );
    }
    base
}

/// The next time the clock in `zone` shows `hour:minute`, after `now`.
fn next_occurrence(now: i64, zone: &TimeZone, hour: u8, minute: u8) -> Result<i64, String> {
    let now_zoned = jiff::Timestamp::from_millisecond(now)
        .map_err(|error| error.to_string())?
        .to_zoned_datetime(zone.clone());
    let mut date = now_zoned.date();
    for _ in 0..2 {
        let time = jiff::civil::time(hour.cast_signed(), minute.cast_signed(), 0, 0);
        let candidate = date
            .to_datetime(time)
            .to_zoned_datetime(zone.clone())
            .map_err(|error| error.to_string())?
            .timestamp()
            .as_millisecond();
        if candidate > now {
            return Ok(candidate);
        }
        date = date.tomorrow().map_err(|error| error.to_string())?;
    }
    Err("That time cannot be reached".into())
}

/// The ID of a timer in a row or payload.
fn parse_id(text: &str) -> Option<u64> {
    text.parse().ok()
}

/// "Timer Started: Tea, 25 min" for the HUD.
fn started_message(timer: &Timer) -> String {
    let end = timer
        .ends_at_ms()
        .and_then(crate::format::local)
        .map(|at| format!(", ends at {}", at.strftime("%H:%M")));
    match timer.total_ms {
        Some(total) if timer.label.is_empty() => {
            format!(
                "{} Timer Started{}",
                model::describe(total),
                end.unwrap_or_default()
            )
        }
        Some(total) => format!(
            "{} Started: {}{}",
            timer.label,
            model::describe(total),
            end.unwrap_or_default()
        ),
        None if timer.label.is_empty() => "Stopwatch Started".into(),
        None => format!("Stopwatch Started: {}", timer.label),
    }
}

/// Root search's view of the timers: the commands and the inline answer.
pub struct TimersProvider {
    timers: Arc<Timers>,
    commands: CommandsProvider,
}

impl std::fmt::Debug for TimersProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimersProvider").finish_non_exhaustive()
    }
}

impl TimersProvider {
    /// The timer commands over `timers`.
    pub fn new(timers: &Arc<Timers>) -> Self {
        Self {
            timers: Arc::clone(timers),
            commands: commands(timers),
        }
    }
}

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

fn hud(message: String) -> Outcome {
    ActionOutcome::Hud { message }.into()
}

fn failure(message: &str) -> Outcome {
    ActionOutcome::Toast {
        style: ToastStyle::Failure,
        message: message.into(),
    }
    .into()
}

const NOT_A_DURATION: &str = "Enter a duration such as 5m, 1h30 or at 14:30";

fn commands(timers: &Arc<Timers>) -> CommandsProvider {
    let start = {
        let timers = Arc::clone(timers);
        Command::new(
            "start",
            "Start Timer",
            move |_: &str, context: &ActionContext| {
                let duration = context.arguments.first().map_or("", String::as_str);
                let label = context.arguments.get(1).map_or("", |l| l.trim());
                let Some(mut request) = parse::parse(duration) else {
                    return Ok(failure(NOT_A_DURATION));
                };
                if !label.is_empty() {
                    label.clone_into(&mut request.label);
                }
                let timer = timers.start(&request).map_err(ActionError::Failed)?;
                Ok(hud(started_message(&timer)))
            },
        )
        .with_subtitle("Count down, then notify")
        .with_icon(glyph("timer"))
        .with_keywords(&["countdown", "alarm", "remind", "kitchen timer"])
        .with_argument(ArgumentSpec::text("duration", "5m, 1h30, at 14:30"))
        .with_argument(ArgumentSpec::text("label", "Label").optional())
    };
    let stopwatch = {
        let timers = Arc::clone(timers);
        Command::new(
            "stopwatch",
            "Start Stopwatch",
            move |_: &str, context: &ActionContext| {
                let label = context.arguments.first().map_or("", |l| l.trim());
                let timer = timers.start_stopwatch(label);
                Ok(hud(started_message(&timer)))
            },
        )
        .with_subtitle("Count up")
        .with_icon(glyph("timer"))
        .with_keywords(&["chronometer", "time", "measure"])
        .with_argument(ArgumentSpec::text("label", "Label").optional())
    };
    let pomodoro = {
        let timers = Arc::clone(timers);
        Command::new(
            "pomodoro",
            "Start Pomodoro",
            move |_: &str, context: &ActionContext| {
                let session =
                    Pomodoro::from_value(context.arguments.first().map_or("", String::as_str));
                let timer = timers.start_pomodoro(session);
                Ok(hud(started_message(&timer)))
            },
        )
        .with_subtitle("25 minutes of focus, or a break")
        .with_icon(glyph("hourglass"))
        .with_keywords(&["focus", "break", "tomato", "work session"])
        .with_argument(
            ArgumentSpec::text("session", "Session")
                .optional()
                .with_kind(ArgumentKind::Dropdown {
                    options: vec![
                        DropdownOption::new("focus", "Focus · 25 min"),
                        DropdownOption::new("short-break", "Short Break · 5 min"),
                        DropdownOption::new("long-break", "Long Break · 15 min"),
                    ],
                }),
        )
    };
    let list = {
        let timers = Arc::clone(timers);
        Command::new("list", "Timers", move |_: &str, _: &ActionContext| {
            Ok(Outcome::Push(Box::new(TimersView::new(Arc::clone(
                &timers,
            )))))
        })
        .with_subtitle("Running timers and stopwatches")
        .with_icon(glyph("timer"))
        .with_keywords(&["show timers", "running", "stopwatch", "countdown"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
    };
    CommandsProvider::new(
        PROVIDER,
        SectionKind::Commands,
        vec![start, stopwatch, pomodoro, list],
    )
}

impl Provider for TimersProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        self.commands.items()
    }

    fn answer(&self, query: &str) -> Option<Item> {
        let request = parse::answer_query(query)?;
        let now = self.timers.now();
        // The question on the left, the answer on the right: “10 min Timer · tea” ends at
        // 09:01; “Timer until 14:30” ends in 5 h 29 min. ↵ starts it.
        let (question, answer) = match request.when {
            When::In(duration) => {
                let ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
                let end = crate::format::local(
                    now.saturating_add(i64::try_from(ms).unwrap_or(i64::MAX)),
                )?;
                (
                    format!("{} Timer", model::describe(ms)),
                    format!("Ends at {}", end.strftime("%H:%M")),
                )
            }
            When::At { hour, minute } => {
                let end =
                    next_occurrence(now, &self.timers.clock.time_zone(), hour, minute).ok()?;
                (
                    format!("Timer until {hour:02}:{minute:02}"),
                    format!(
                        "Ends in {}",
                        model::describe(u64::try_from(end - now).unwrap_or(0))
                    ),
                )
            }
        };
        let subtitle = if request.label.is_empty() {
            question
        } else {
            format!("{question} · {}", request.label)
        };
        let title = answer;
        let mut item = Item::new(ItemId::from(ANSWER_ID), title)
            .with_subtitle(subtitle)
            .with_kind(ItemKind::Answer)
            .with_icon(glyph("timer"))
            .with_action(Action::new("start", "Start Timer").with_shortcut("Enter"));
        item.accessories.push(Accessory::Tag {
            text: "Timer".into(),
        });
        item.payload = Some(query.into());
        Some(item)
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if item.id.as_str() != ANSWER_ID {
            return self.commands.perform(item, action_id, context);
        }
        let request = item
            .payload
            .as_deref()
            .and_then(parse::answer_query)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        let timer = self.timers.start(&request).map_err(ActionError::Failed)?;
        Ok(hud(started_message(&timer)))
    }
}
