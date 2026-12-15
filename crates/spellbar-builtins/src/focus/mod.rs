//! Focus sessions (FOCUS-1): a goal, a duration, and a preset of apps and sites to keep away
//! while it runs.
//!
//! "Start Focus Session" (or `focus 45m write the report` typed in root search) starts one;
//! the app shows a small floating focus bar with the goal and the time left, to pause, extend
//! or end it. A ticker checks once a second: when the session's time is up it ends and the
//! app tells the user; while it runs, the window in front is judged by the session's preset
//! ([`rules`]). A blocked app's window is minimized (or the app asked to quit, or only
//! named, as `[focus] blocked-apps` says) and the focus bar offers to quit it or allow it for
//! the session; a blocked site gets a gentle note in the focus bar. Sessions are kept with
//! their focused time and distractions in the data folder, for Focus History.
//!
//! Sites are told from window titles, so this is best effort: nothing blocks network traffic.

pub mod model;
pub mod rules;
#[cfg(test)]
mod tests;
mod view;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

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

pub use model::Session;
pub use rules::{FrontWindow, Mode, Preset, PresetsFile, Rules, Verdict};
pub use view::FocusHistoryView;

use crate::timers::{Clock, parse};

/// Provider ID of the focus commands.
pub const PROVIDER: &str = "focus";
/// ID of the inline answer.
const ANSWER_ID: &str = "focus:answer";
/// How often the ticker looks.
const TICK: Duration = Duration::from_secs(1);
/// Sessions kept in the history.
const MAX_HISTORY: usize = 1_000;
/// A note about the same blocked app or site is repeated after this long in front.
const NUDGE_AGAIN_MS: i64 = 60_000;
/// Extending without saying how long adds this.
const DEFAULT_EXTEND_MS: u64 = 5 * 60_000;
/// Longest session.
const MAX_SESSION_MS: u64 = 12 * 3_600_000;
/// Value of the preset dropdown that blocks nothing.
pub const NO_PRESET: &str = "none";
/// Open lists refreshed while sessions change; older ones are forgotten.
const MAX_NOTIFIERS: usize = 8;

/// What happens to a blocked app's window (`[focus] blocked-apps`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum BlockedApps {
    /// Minimize it, and offer to quit the app.
    #[default]
    Minimize,
    /// Ask the app to quit.
    Quit,
    /// Only say so in the focus bar.
    Warn,
}

impl BlockedApps {
    /// Reads the settings file's spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "minimize" => Some(Self::Minimize),
            "quit" => Some(Self::Quit),
            "warn" => Some(Self::Warn),
            _ => None,
        }
    }

    /// The settings file's spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Minimize => "minimize",
            Self::Quit => "quit",
            Self::Warn => "warn",
        }
    }
}

/// The settings sessions follow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// What happens to blocked apps.
    pub blocked_apps: BlockedApps,
    /// Length of a session started without one, in minutes.
    pub default_minutes: u32,
    /// The preset a session uses unless another is picked; empty or [`NO_PRESET`] for none.
    pub default_preset: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            blocked_apps: BlockedApps::Minimize,
            default_minutes: 25,
            default_preset: "deep-work".into(),
        }
    }
}

/// What the focus bar says about a blocked app or site that came to the front.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Nudge {
    /// The app's name or the site's domain.
    pub name: String,
    /// A site rather than an app.
    pub site: bool,
    /// The app's key, to allow it for the session; `None` for sites.
    pub app: Option<String>,
    /// The window, by raw ID, to quit its app.
    #[cfg_attr(feature = "specta", specta(type = Option<String>))]
    #[serde(with = "window_id")]
    pub window: Option<u64>,
    /// What was done: `minimized`, `quit`, or `none`.
    pub done: String,
    /// The session's goal, to come back to.
    pub goal: String,
}

/// Window IDs travel as strings: JavaScript numbers cannot hold every 64-bit ID.
mod window_id {
    use serde::{Deserialize, Deserializer, Serializer};

    #[expect(clippy::ref_option, reason = "serde's `with` passes a reference")]
    pub fn serialize<S: Serializer>(id: &Option<u64>, serializer: S) -> Result<S::Ok, S::Error> {
        match id {
            Some(id) => serializer.serialize_some(&id.to_string()),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<u64>, D::Error> {
        let text = Option::<String>::deserialize(deserializer)?;
        text.map(|text| text.parse().map_err(serde::de::Error::custom))
            .transpose()
    }
}

/// What focus sessions need from the app.
pub trait FocusHost: Send + Sync {
    /// The window in front, unless it is the desktop or one of Spellbar's own.
    fn front(&self) -> Option<FrontWindow>;
    /// Minimizes the window `window`.
    ///
    /// # Errors
    ///
    /// When it cannot.
    fn minimize(&self, window: u64) -> Result<(), String>;
    /// Asks the app of `window` to quit.
    ///
    /// # Errors
    ///
    /// When it cannot.
    fn quit(&self, window: u64) -> Result<(), String>;
    /// The session started, changed or ended (`None`): the focus bar follows.
    fn changed(&self, session: Option<&Session>);
    /// A blocked app or site came to the front.
    fn nudge(&self, nudge: &Nudge);
    /// A session started: a chance to turn on Do Not Disturb.
    fn started(&self, session: &Session);
    /// A session ended: Do Not Disturb as it was, and a notification when its time ran out.
    fn ended(&self, session: &Session);
    /// Opens Settings › Focus.
    fn open_settings(&self);
}

/// The saved file.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    current: Option<Session>,
    #[serde(default)]
    history: Vec<Session>,
}

#[derive(Debug, Default)]
struct State {
    current: Option<Session>,
    history: Vec<Session>,
    /// The rules of the current session.
    rules: Rules,
    /// The blocked app or site in front at the last look, and when it was last nudged.
    blocked: Option<(String, i64)>,
}

/// Focus sessions, saved and ticking.
pub struct Focus {
    host: Arc<dyn FocusHost>,
    clock: Arc<dyn Clock>,
    file: Option<UserFile>,
    presets_file: Option<UserFile>,
    presets: Mutex<PresetsFile>,
    options: Mutex<Options>,
    state: Mutex<State>,
    items: Mutex<Arc<[Item]>>,
    notifiers: Mutex<Vec<ViewNotifier>>,
}

impl std::fmt::Debug for Focus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Focus")
            .field("running", &lock(&self.state).current.is_some())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read_json<T: for<'de> Deserialize<'de>>(file: Option<&UserFile>, what: &str) -> Option<T> {
    let text = file?
        .read()
        .inspect_err(|error| log::warn!("could not read the {what}: {error}"))
        .ok()
        .flatten()?;
    serde_json::from_str(&text)
        .inspect_err(|error| log::warn!("the {what} file is damaged: {error}"))
        .ok()
}

impl Focus {
    /// Sessions saved in `file` and presets in `presets_file` (none of either when `None`,
    /// for tests). A session that was running when the app quit goes on; one whose time ran
    /// out meanwhile ends on the first [`tick`](Self::tick).
    pub fn new(
        host: Arc<dyn FocusHost>,
        clock: Arc<dyn Clock>,
        file: Option<UserFile>,
        presets_file: Option<UserFile>,
        options: Options,
    ) -> Arc<Self> {
        let saved: Saved = read_json(file.as_ref(), "focus sessions").unwrap_or_default();
        let focus = Arc::new(Self {
            host,
            clock,
            file,
            presets_file,
            presets: Mutex::new(PresetsFile::default()),
            options: Mutex::new(options),
            state: Mutex::new(State {
                current: saved.current,
                history: saved.history,
                rules: Rules::default(),
                blocked: None,
            }),
            items: Mutex::new(Arc::from(Vec::new())),
            notifiers: Mutex::new(Vec::new()),
        });
        focus.reload_presets();
        focus
    }

    /// Starts the ticker thread, which stops once the sessions are dropped.
    ///
    /// # Errors
    ///
    /// When the thread cannot start.
    pub fn start_ticking(self: &Arc<Self>) -> std::io::Result<()> {
        let weak: Weak<Self> = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("focus".into())
            .spawn(move || {
                while let Some(focus) = weak.upgrade() {
                    focus.tick();
                    drop(focus);
                    std::thread::sleep(TICK);
                }
            })
            .map(|_| ())
    }

    /// The time now.
    pub fn now(&self) -> i64 {
        self.clock.now_ms()
    }

    /// The running or paused session.
    pub fn current(&self) -> Option<Session> {
        lock(&self.state).current.clone()
    }

    /// Past sessions, newest first.
    pub fn history(&self) -> Vec<Session> {
        let mut history = lock(&self.state).history.clone();
        history.reverse();
        history
    }

    /// The presets.
    pub fn presets(&self) -> PresetsFile {
        lock(&self.presets).clone()
    }

    /// The settings sessions follow.
    pub fn options(&self) -> Options {
        lock(&self.options).clone()
    }

    /// Follows changed settings.
    pub fn set_options(&self, options: Options) {
        let changed = {
            let mut current = lock(&self.options);
            let changed = *current != options;
            *current = options;
            changed
        };
        if changed {
            self.rebuild_items();
        }
    }

    /// Reads the presets file again, after an edit by hand; a new file starts with the
    /// default presets.
    pub fn reload_presets(&self) {
        let presets = match &self.presets_file {
            Some(file) => match file.read() {
                Ok(Some(text)) => match PresetsFile::parse(&text) {
                    Ok(presets) => presets,
                    Err(error) => {
                        log::warn!("the focus presets file has a mistake: {error}");
                        lock(&self.presets).clone()
                    }
                },
                Ok(None) => PresetsFile {
                    presets: rules::default_presets(),
                },
                Err(error) => {
                    log::warn!("could not read the focus presets: {error}");
                    lock(&self.presets).clone()
                }
            },
            None => PresetsFile {
                presets: rules::default_presets(),
            },
        };
        *lock(&self.presets) = presets;
        self.apply_rules();
        self.rebuild_items();
    }

    /// Adds `preset`, or replaces the one with its ID, and saves the file.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn save_preset(&self, preset: Preset) -> Result<Preset, String> {
        let mut presets = self.presets();
        let saved = if let Some(existing) = presets
            .presets
            .iter_mut()
            .find(|existing| !preset.id.is_empty() && existing.id == preset.id)
        {
            *existing = preset;
            existing.id.clone()
        } else {
            let mut preset = preset;
            preset.id = String::new();
            presets.presets.push(preset);
            presets.normalize();
            presets
                .presets
                .last()
                .map(|preset| preset.id.clone())
                .unwrap_or_default()
        };
        presets.normalize();
        self.write_presets(presets)?;
        self.presets()
            .get(&saved)
            .cloned()
            .ok_or_else(|| "The preset was not saved".to_owned())
    }

    /// Removes preset `id` and saves the file.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn remove_preset(&self, id: &str) -> Result<(), String> {
        let mut presets = self.presets();
        presets.presets.retain(|preset| preset.id != id);
        self.write_presets(presets)
    }

    fn write_presets(&self, presets: PresetsFile) -> Result<(), String> {
        if let Some(file) = &self.presets_file {
            file.write(&presets.to_text())
                .map_err(|error| format!("Could not save the focus presets: {error}"))?;
        }
        *lock(&self.presets) = presets;
        self.apply_rules();
        self.rebuild_items();
        Ok(())
    }

    /// The preset a session started with `preset` uses: that one, else the default.
    fn resolve_preset(&self, preset: Option<&str>) -> Result<Option<Preset>, String> {
        let wanted = match preset.map(str::trim).filter(|id| !id.is_empty()) {
            Some(id) => id.to_owned(),
            None => self.options().default_preset,
        };
        if wanted.is_empty() || wanted == NO_PRESET {
            return Ok(None);
        }
        let presets = self.presets();
        let found = presets.get(&wanted).or_else(|| {
            presets
                .presets
                .iter()
                .find(|candidate| candidate.name.eq_ignore_ascii_case(&wanted))
        });
        match (found, preset.is_some()) {
            (Some(found), _) => Ok(Some(found.clone())),
            // A default that no longer exists blocks nothing rather than refusing to start.
            (None, false) => Ok(None),
            (None, true) => Err(format!("There is no focus preset “{wanted}”")),
        }
    }

    /// Starts a session toward `goal` for `planned_ms` (the default length when `None`) with
    /// `preset` (the default one when `None`). A session already running ends first.
    ///
    /// # Errors
    ///
    /// When the preset does not exist or the length is out of range.
    pub fn start(
        &self,
        goal: &str,
        planned_ms: Option<u64>,
        preset: Option<&str>,
    ) -> Result<Session, String> {
        let planned_ms =
            planned_ms.unwrap_or_else(|| u64::from(self.options().default_minutes.max(1)) * 60_000);
        if planned_ms == 0 || planned_ms > MAX_SESSION_MS {
            return Err("A focus session lasts between a minute and 12 hours".into());
        }
        let preset = self.resolve_preset(preset)?;
        self.end_current(false);
        let now = self.now();
        let session = {
            let mut state = lock(&self.state);
            let id = state
                .history
                .iter()
                .chain(state.current.iter())
                .map(|session| session.id)
                .max()
                .unwrap_or(0)
                + 1;
            let mut session = Session::new(id, goal, planned_ms, now);
            session.preset = preset.as_ref().map(|preset| preset.id.clone());
            session.preset_name = preset.as_ref().map(|preset| preset.name.clone());
            state.current = Some(session.clone());
            state.blocked = None;
            session
        };
        self.apply_rules();
        self.host.started(&session);
        self.changed();
        Ok(session)
    }

    /// Pauses the session, or resumes it; `None` when none runs.
    pub fn toggle_pause(&self) -> Option<Session> {
        self.update(|session, now| {
            if session.is_paused() {
                session.resume(now);
            } else {
                session.pause(now);
            }
        })
    }

    /// Pauses the session.
    pub fn pause(&self) -> Option<Session> {
        self.update(Session::pause)
    }

    /// Resumes the session.
    pub fn resume(&self) -> Option<Session> {
        self.update(Session::resume)
    }

    /// Adds `ms` (five minutes when `None`) to the session.
    pub fn extend(&self, ms: Option<u64>) -> Option<Session> {
        let ms = ms.unwrap_or(DEFAULT_EXTEND_MS);
        self.update(|session, now| {
            let total = session
                .focused_ms(now)
                .saturating_add(session.remaining_ms(now));
            if total.saturating_add(ms) <= MAX_SESSION_MS {
                session.extend(ms);
            }
        })
    }

    /// Lets the app with `key` through for the rest of the session.
    pub fn allow_app(&self, key: &str) -> Option<Session> {
        let key = key.to_owned();
        let session = self.update(move |session, _| {
            if !session.allowed_apps.contains(&key) {
                session.allowed_apps.push(key);
            }
        });
        lock(&self.state).blocked = None;
        session
    }

    /// Ends the session early; `None` when none runs.
    pub fn end(&self) -> Option<Session> {
        self.end_current(false)
    }

    /// Removes session `id` from the history; `false` when there is none.
    pub fn forget(&self, id: u64) -> bool {
        let removed = {
            let mut state = lock(&self.state);
            let before = state.history.len();
            state.history.retain(|session| session.id != id);
            state.history.len() != before
        };
        if removed {
            self.save();
            self.refresh_views();
        }
        removed
    }

    /// Empties the history.
    pub fn clear_history(&self) {
        lock(&self.state).history.clear();
        self.save();
        self.refresh_views();
    }

    /// Lets an open list be refreshed while sessions change.
    pub fn attach(&self, notifier: ViewNotifier) {
        let mut notifiers = lock(&self.notifiers);
        notifiers.push(notifier);
        let excess = notifiers.len().saturating_sub(MAX_NOTIFIERS);
        notifiers.drain(..excess);
    }

    /// Ends a session whose time ran out and judges the window in front. Called once a
    /// second by the ticker; tests call it themselves.
    pub fn tick(&self) {
        let now = self.now();
        let (due, running) = {
            let state = lock(&self.state);
            match &state.current {
                Some(session) => (
                    session.remaining_ms(now) == 0,
                    !session.is_paused() && !state.rules.is_empty(),
                ),
                None => (false, false),
            }
        };
        if due {
            self.end_current(true);
            return;
        }
        if running {
            self.watch_front(now);
        }
    }

    /// Looks at the window in front and acts on a blocked one.
    fn watch_front(&self, now: i64) {
        let Some(front) = self.host.front() else {
            lock(&self.state).blocked = None;
            return;
        };
        let (verdict, goal) = {
            let state = lock(&self.state);
            let Some(session) = &state.current else {
                return;
            };
            (
                state.rules.judge(&front, &session.allowed_apps),
                session.title(),
            )
        };
        let (target, mut nudge) = match &verdict {
            Verdict::Allowed => {
                lock(&self.state).blocked = None;
                return;
            }
            Verdict::App { name, key } => (
                format!("app:{key}"),
                Nudge {
                    name: name.clone(),
                    site: false,
                    app: Some(key.clone()),
                    window: Some(front.window),
                    done: "none".into(),
                    goal,
                },
            ),
            Verdict::Site { domain } => (
                format!("site:{domain}"),
                Nudge {
                    name: domain.clone(),
                    site: true,
                    app: None,
                    window: Some(front.window),
                    done: "none".into(),
                    goal,
                },
            ),
        };
        let (new, nudge_due) = {
            let mut state = lock(&self.state);
            match &mut state.blocked {
                Some((last, at)) if *last == target => {
                    let due = now - *at >= NUDGE_AGAIN_MS;
                    if due {
                        *at = now;
                    }
                    (false, due)
                }
                _ => {
                    state.blocked = Some((target, now));
                    if let Some(session) = &mut state.current {
                        session.distractions += 1;
                    }
                    (true, true)
                }
            }
        };
        if new {
            self.save();
        }
        if !nudge.site {
            let action = self.options().blocked_apps;
            let result = match action {
                BlockedApps::Minimize => Some(("minimized", self.host.minimize(front.window))),
                BlockedApps::Quit if new => Some(("quit", self.host.quit(front.window))),
                BlockedApps::Quit | BlockedApps::Warn => None,
            };
            match result {
                Some((done, Ok(()))) => done.clone_into(&mut nudge.done),
                Some((_, Err(error))) => log::debug!("could not keep {} away: {error}", nudge.name),
                None => {}
            }
        }
        if nudge_due {
            self.host.nudge(&nudge);
        }
        if new {
            self.changed();
        }
    }

    fn update(&self, change: impl FnOnce(&mut Session, i64)) -> Option<Session> {
        let now = self.now();
        let session = {
            let mut state = lock(&self.state);
            let session = state.current.as_mut()?;
            change(session, now);
            session.clone()
        };
        self.changed();
        Some(session)
    }

    fn end_current(&self, timed_out: bool) -> Option<Session> {
        let now = self.now();
        let session = {
            let mut state = lock(&self.state);
            let mut session = state.current.take()?;
            session.end(now);
            if timed_out {
                session.completed = true;
            }
            state.history.push(session.clone());
            let excess = state.history.len().saturating_sub(MAX_HISTORY);
            state.history.drain(..excess);
            state.blocked = None;
            session
        };
        self.apply_rules();
        self.host.ended(&session);
        self.changed();
        Some(session)
    }

    /// Builds the rules of the current session's preset.
    fn apply_rules(&self) {
        let preset = lock(&self.state)
            .current
            .as_ref()
            .and_then(|session| session.preset.clone());
        let rules = preset
            .and_then(|id| self.presets().get(&id).cloned())
            .map(|preset| Rules::of(&preset))
            .unwrap_or_default();
        lock(&self.state).rules = rules;
    }

    /// Saves, tells the host and refreshes the commands and lists.
    fn changed(&self) {
        self.save();
        let current = self.current();
        self.host.changed(current.as_ref());
        self.rebuild_items();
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
        let saved = {
            let state = lock(&self.state);
            Saved {
                current: state.current.clone(),
                history: state.history.clone(),
            }
        };
        let written = serde_json::to_string_pretty(&saved)
            .map_err(|error| error.to_string())
            .and_then(|text| file.write(&text).map_err(|error| error.to_string()));
        if let Err(error) = written {
            log::warn!("could not save the focus sessions: {error}");
        }
    }

    fn rebuild_items(&self) {
        let items: Arc<[Item]> = commands(self).items();
        *lock(&self.items) = items;
    }
}

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

/// "Focusing on Write the report for 50 min, until 14:20" for the HUD.
fn started_message(session: &Session, now: i64) -> String {
    let until = session
        .ends_at_ms(now)
        .and_then(crate::format::local)
        .map(|at| format!(", until {}", at.strftime("%H:%M")))
        .unwrap_or_default();
    format!(
        "Focus: {} · {}{until}",
        session.title(),
        model::describe(session.planned_ms)
    )
}

/// A duration the user typed, such as `45m` or `1h30`.
fn duration(text: &str) -> Result<Option<u64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match parse::parse(text) {
        Some(parse::Request {
            when: parse::When::In(duration),
            label,
        }) if label.is_empty() => Ok(Some(
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
        )),
        _ => Err("Enter a duration such as 25m, 50 min or 1h30".into()),
    }
}

/// Reads `focus 45m write the report`: the length and the goal; `None` unless the query
/// starts with “focus” and says more.
fn answer_query(query: &str) -> Option<(String, Option<u64>)> {
    let (first, rest) = query.trim().split_once(char::is_whitespace)?;
    if !first.eq_ignore_ascii_case("focus") {
        return None;
    }
    let rest = rest.trim();
    if rest.is_empty() {
        return None;
    }
    let (goal, ms) = match parse::parse(rest) {
        Some(parse::Request {
            when: parse::When::In(duration),
            label,
        }) => (
            label,
            Some(u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)),
        ),
        Some(_) => return None,
        None => (rest.to_owned(), None),
    };
    let goal = goal
        .strip_prefix("on ")
        .map_or(goal.as_str(), str::trim)
        .to_owned();
    if ms.is_some_and(|ms| ms == 0 || ms > MAX_SESSION_MS) {
        return None;
    }
    Some((goal, ms))
}

fn hud(message: String) -> Outcome {
    ActionOutcome::Hud { message }.into()
}

fn toast_failure(message: impl Into<String>) -> Outcome {
    ActionOutcome::Toast {
        style: ToastStyle::Failure,
        message: message.into(),
    }
    .into()
}

/// The commands, as they are now: the session's only while one runs.
fn commands(focus: &Focus) -> CommandsProvider {
    let presets = focus.presets();
    let options = focus.options();
    let current = focus.current();
    let default_name = presets
        .get(&options.default_preset)
        .map_or_else(|| "No Blocking".to_owned(), |preset| preset.name.clone());
    let mut choices = vec![DropdownOption::new("", format!("Default · {default_name}"))];
    choices.extend(
        presets
            .presets
            .iter()
            .map(|preset| DropdownOption::new(preset.id.clone(), preset.name.clone())),
    );
    choices.push(DropdownOption::new(NO_PRESET, "No Blocking"));

    // The handlers only name what to do; `FocusProvider` does it.
    let noop = |_: &str, _: &ActionContext| Ok(ActionOutcome::Close.into());
    let mut list = vec![
        Command::new("start", "Start Focus Session", noop)
            .with_subtitle(format!(
                "A goal and {} min, blocking distractions",
                options.default_minutes
            ))
            .with_icon(glyph("target"))
            .with_keywords(&["focus", "deep work", "concentrate", "block", "distraction"])
            .with_argument(ArgumentSpec::text("goal", "Goal"))
            .with_argument(ArgumentSpec::text("duration", "25m").optional())
            .with_argument(
                ArgumentSpec::text("preset", "Preset")
                    .optional()
                    .with_kind(ArgumentKind::Dropdown { options: choices }),
            )
            .with_action(Action::new("open", "Start Focus").with_shortcut("Enter")),
    ];
    if let Some(session) = &current {
        let title = session.title();
        list.push(
            Command::new("end", "End Focus Session", noop)
                .with_subtitle(title.clone())
                .with_icon(glyph("stop"))
                .with_keywords(&["focus", "stop", "finish", "done"]),
        );
        list.push(
            Command::new(
                "pause",
                if session.is_paused() {
                    "Resume Focus Session"
                } else {
                    "Pause Focus Session"
                },
                noop,
            )
            .with_subtitle(title.clone())
            .with_icon(glyph(if session.is_paused() {
                "play"
            } else {
                "hourglass"
            }))
            .with_keywords(&["focus", "pause", "resume", "break"]),
        );
        list.push(
            Command::new("extend", "Extend Focus Session", noop)
                .with_subtitle(title)
                .with_icon(glyph("plus"))
                .with_keywords(&["focus", "more time", "longer"])
                .with_argument(ArgumentSpec::text("duration", "5m").optional()),
        );
    }
    list.push(
        Command::new("history", "Focus History", noop)
            .with_subtitle("Past sessions and focused time")
            .with_icon(glyph("history"))
            .with_keywords(&["focus", "sessions", "summary", "statistics"])
            .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
    );
    list.push(
        Command::new("presets", "Focus Presets", noop)
            .with_subtitle("Apps and sites to block or allow")
            .with_icon(glyph("shield"))
            .with_keywords(&[
                "focus",
                "block list",
                "allow list",
                "categories",
                "settings",
            ]),
    );
    CommandsProvider::new(PROVIDER, SectionKind::Commands, list)
}

/// Root search's view of focus sessions.
#[derive(Debug)]
pub struct FocusProvider(Arc<Focus>);

impl FocusProvider {
    /// The focus commands over `focus`.
    pub fn new(focus: &Arc<Focus>) -> Self {
        Self(Arc::clone(focus))
    }

    fn run(&self, key: &str, context: &ActionContext) -> Result<Outcome, ActionError> {
        let focus = &self.0;
        let argument = |index: usize| context.arguments.get(index).map_or("", String::as_str);
        match key {
            "start" => {
                let ms = match duration(argument(1)) {
                    Ok(ms) => ms,
                    Err(error) => return Ok(toast_failure(error)),
                };
                let preset = Some(argument(2)).filter(|preset| !preset.is_empty());
                let session = focus
                    .start(argument(0), ms, preset)
                    .map_err(ActionError::Failed)?;
                Ok(hud(started_message(&session, focus.now())))
            }
            "end" => match focus.end() {
                Some(session) => Ok(hud(format!(
                    "Focus Ended · {} focused",
                    model::describe(session.focused_ms(focus.now()))
                ))),
                None => Ok(toast_failure("No focus session is running")),
            },
            "pause" => match focus.toggle_pause() {
                Some(session) if session.is_paused() => Ok(hud("Focus Paused".into())),
                Some(_) => Ok(hud("Focus Resumed".into())),
                None => Ok(toast_failure("No focus session is running")),
            },
            "extend" => {
                let ms = match duration(argument(0)) {
                    Ok(ms) => ms,
                    Err(error) => return Ok(toast_failure(error)),
                };
                match focus.extend(ms) {
                    Some(session) => Ok(hud(format!(
                        "Focus Extended · {} left",
                        model::describe(session.remaining_ms(focus.now()))
                    ))),
                    None => Ok(toast_failure("No focus session is running")),
                }
            }
            "history" => Ok(Outcome::Push(Box::new(FocusHistoryView::new(Arc::clone(
                focus,
            ))))),
            "presets" => {
                focus.host.open_settings();
                Ok(ActionOutcome::Close.into())
            }
            other => Err(ActionError::ItemNotFound(format!("{PROVIDER}:{other}"))),
        }
    }
}

impl Provider for FocusProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&lock(&self.0.items))
    }

    fn answer(&self, query: &str) -> Option<Item> {
        // “focus hist” is someone typing Focus History, not a session about “hist”: ↵ would
        // start a session instead of opening the command.
        let typed = query.trim().to_lowercase();
        if self
            .items()
            .iter()
            .any(|item| item.title.to_lowercase().starts_with(&typed))
        {
            return None;
        }
        let (goal, ms) = answer_query(query)?;
        let planned = ms.unwrap_or_else(|| u64::from(self.0.options().default_minutes) * 60_000);
        // Like a timer's answer: “45 min Focus · write the report” ends at 10:45, with the
        // preset that will apply under the question.
        let end = crate::format::local(
            self.0
                .now()
                .saturating_add(i64::try_from(planned).unwrap_or(i64::MAX)),
        )?;
        let question = format!("{} Focus", model::describe(planned));
        let subtitle = if goal.is_empty() {
            question
        } else {
            format!("{question} · {goal}")
        };
        let preset = self
            .0
            .resolve_preset(None)
            .ok()
            .flatten()
            .map_or_else(|| "No Blocking".to_owned(), |preset| preset.name);
        let mut item = Item::new(
            ItemId::from(ANSWER_ID),
            format!("Ends at {}", end.strftime("%H:%M")),
        )
        .with_subtitle(subtitle)
        .with_kind(ItemKind::Answer)
        .with_icon(glyph("target"))
        .with_action(Action::new("start", "Start Focus Session").with_shortcut("Enter"));
        item.accessories.push(Accessory::Tag {
            text: format!("Focus · {preset}"),
        });
        item.payload = Some(query.into());
        Some(item)
    }

    fn perform(
        &self,
        item: &Item,
        _action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if item.id.as_str() == ANSWER_ID {
            let (goal, ms) = item
                .payload
                .as_deref()
                .and_then(answer_query)
                .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
            let session = self.0.start(&goal, ms, None).map_err(ActionError::Failed)?;
            return Ok(hud(started_message(&session, self.0.now())));
        }
        self.run(item.id.key(), context)
    }
}
