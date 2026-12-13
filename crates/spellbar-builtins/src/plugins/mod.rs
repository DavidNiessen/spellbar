//! Plugins in root search (EXT-1 to EXT-4): commands of the plugins the app loaded, run in
//! the plugin host, with every host API call checked by the capability broker.
//!
//! For now plugins come from development folders the user lists in `settings.toml`
//! (`[plugins] dev-folders`): a folder holding `spellbar.json` is one plugin, any other folder
//! is searched one level deep for plugins. Nothing is approved when a plugin loads: the
//! first time a command uses a capability its manifest declares, the bar asks the user
//! (allow once, always allow, don't allow), and the answer is kept by the broker.
//!
//! - `view` commands render a List, Grid, Detail or Form with `@spellbar/api` ([`view`]); the
//!   view stays live: when the plugin renders again the bar shows the new content.
//! - `no-view` commands close the bar when they finish, with the HUD or toast they asked for.
//! - `background` commands run on their manifest interval ([`scheduler`]) without UI; what
//!   they report with `updateCommandMetadata` becomes their subtitle in root search.
//! - `tray` commands render a `<Tray>` menu ([`tray`]) the app shows from an icon of its own.
//!
//! A command whose required preferences have no value asks for them in a form before its
//! first run ([`preferences`]). A folder whose plugin cannot load appears as an item that
//! lists the problems, so a developer sees them.
//!
//! `spellbar dev` adds a folder for as long as it runs ([`Plugins::develop`]): each rebuild
//! reloads that plugin alone, its open views render again in place, and what it logs goes
//! to the developer's terminal.

pub mod ai;
mod api;
mod connect;
mod controller;
mod oauth;
pub mod preferences;
mod privacy;
pub mod scheduler;
pub mod storage;
mod streams;
mod system;
pub mod tools;
pub mod tray;
pub mod view;
pub mod widget;
pub mod widgets;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock, Weak};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use spellbar_broker::Broker;
use spellbar_core::protocol::{DetailView, DropdownOption, FormErrors, FormValues, FormView};
use spellbar_core::{
    Accessory, ActionContext, ActionError, ActionOutcome, ActionSpec, ArgumentKind, ArgumentSpec,
    Icon, Item, ItemKind, Outcome, Provider, SectionKind, ToastStyle, View, ViewController, ViewId,
};
use spellbar_plugin::ipc::{Launch, Limits, RunError, RunErrorKind, RunOutcome};
use spellbar_plugin::manifest::{API_VERSION, ArgumentType, Command, CommandMode, MANIFEST_FILE};
use spellbar_plugin::{
    ApiHandler, HostConfig, HostError, Package, PackageError, PluginHost, PluginId,
};

use self::api::{Api, Effects, LogListener};
pub use self::api::{Permission, permission_answer, permission_question};
use self::controller::{LiveView, PluginViewController, ViewKind, ViewState};
pub use self::preferences::{MemorySecrets, PreferenceStore, SecretStore};
use self::preferences::{OnboardingForm, save_form, settings_form};
pub use self::privacy::{CapabilityUse, PluginPrivacy, RunRecord, ScheduledCommand};
use self::scheduler::{Job, Schedule};
use self::storage::KeyValues;
pub use self::tray::{TrayEntry, TrayMenu};

/// Provider ID; item IDs are `plugins:<plugin ID>/<command>`.
pub const PROVIDER_ID: &str = "plugins";

/// A question the app asks in the bar, such as whether a plugin may use a capability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The question.
    pub title: String,
    /// More about it.
    pub message: Option<String>,
    /// The answers in button order; the last is the default.
    pub choices: Vec<QuestionChoice>,
}

/// One answer to a [`Question`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionChoice {
    /// What [`PluginUi::ask`] returns when it is picked.
    pub id: String,
    /// Its button's text.
    pub title: String,
    /// Shown as a destructive choice.
    pub destructive: bool,
}

impl QuestionChoice {
    /// A choice.
    pub fn new(id: &str, title: &str, destructive: bool) -> Self {
        Self {
            id: id.to_owned(),
            title: title.to_owned(),
            destructive,
        }
    }
}

/// A web request of a plugin, already allowed by the broker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// An http or https URL.
    pub url: String,
    /// `GET`, `POST`, ...
    pub method: String,
    /// Header names and values.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Option<Vec<u8>>,
}

/// The answer to an [`HttpRequest`]; any status counts as an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// The URL after redirects.
    pub url: String,
    /// The status code.
    pub status: u16,
    /// The status text.
    pub status_text: String,
    /// Header names and values.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

/// What plugins need from the app beyond the broker's checks.
pub trait PluginUi: Send + Sync {
    /// Shows a HUD message outside the bar (for calls outside a command run).
    fn show_hud(&self, message: &str);
    /// Shows a failure in the HUD.
    fn show_failure(&self, message: &str);
    /// Shows a toast outside a command run: in the bar if it is open, else in the HUD.
    fn show_toast(&self, style: ToastStyle, message: &str) {
        match style {
            ToastStyle::Success => self.show_hud(message),
            ToastStyle::Failure => self.show_failure(message),
        }
    }
    /// Puts text on the clipboard.
    fn copy_text(&self, text: &str) -> Result<(), String>;
    /// The clipboard's text, if it holds text.
    fn read_text(&self) -> Result<Option<String>, String>;
    /// Opens a web or mail link.
    fn open_url(&self, url: &str) -> Result<(), String>;
    /// Opens a file or folder with its default application.
    fn open_path(&self, path: &Path) -> Result<(), String> {
        Err(format!("cannot open {} here", path.display()))
    }
    /// Shows a file or folder in the file manager.
    fn reveal_path(&self, path: &Path) -> Result<(), String> {
        Err(format!("cannot show {} here", path.display()))
    }
    /// The text selected in the frontmost application, if any.
    fn selected_text(&self) -> Result<Option<String>, String> {
        Ok(None)
    }
    /// Asks `question` in the bar and waits for the answer: the ID of the picked choice, or
    /// `None` when the user dismissed it or it cannot be asked.
    fn ask(&self, _question: &Question) -> Option<String> {
        None
    }
    /// Sends a web request.
    fn fetch(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
        Err("web requests are not available".into())
    }
    /// Starts an AI answer with the model the user chose for extensions, sending what
    /// arrives to `sink`; returns the call, for [`ai_cancel`](Self::ai_cancel).
    fn ai_generate(
        &self,
        _request: spellbar_ai::agent::Request,
        _sink: spellbar_ai::Sink,
    ) -> Result<u64, String> {
        Err("AI is not available".into())
    }
    /// Stops an AI answer.
    fn ai_cancel(&self, _call: u64) {}
    /// The plugin commands changed: root search should search again.
    fn plugins_changed(&self);
    /// The menus of tray commands changed: [`Plugins::trays`] has the new ones.
    fn trays_changed(&self) {}
    /// A plugin was reloaded and these open views of the bar cannot be shown again: the bar
    /// goes back to the view below the first of them (or to root search) and shows a toast.
    fn close_views(&self, _views: &[ViewId], _style: ToastStyle, _message: &str) {}
}

/// A line a plugin logged, or a failure of one of its commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginLog {
    /// The plugin.
    pub plugin: String,
    /// `log`, `info`, `warn`, `error` or `debug`.
    pub level: String,
    /// The message; errors carry their stack.
    pub message: String,
}

/// What a development folder holds now, for `spellbar dev`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevStatus {
    /// The plugin, when it loaded.
    pub plugin: Option<DevPlugin>,
    /// Why it did not load.
    pub problems: Vec<String>,
    /// Open views that rendered again after the reload.
    pub rendered: usize,
    /// Open views that could not and were closed.
    pub closed: usize,
}

/// A loaded development plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevPlugin {
    /// Its ID.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its commands.
    pub commands: Vec<DevCommand>,
}

/// A command of a development plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevCommand {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// `view`, `no-view`, `background` or `tray`.
    pub mode: String,
}

/// Where plugins keep their data.
pub struct Stores {
    /// The app's data folder: preferences and `LocalStorage`.
    pub data: PathBuf,
    /// The app's cache folder: `Cache`.
    pub cache: PathBuf,
    /// Where `password` preferences and plugins' sign-ins go.
    pub secrets: Arc<dyn SecretStore>,
}

impl fmt::Debug for Stores {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stores")
            .field("data", &self.data)
            .field("cache", &self.cache)
            .finish_non_exhaustive()
    }
}

/// A plugin folder that could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadProblem {
    /// The folder.
    pub folder: PathBuf,
    /// The plugin's name if the manifest could be read that far, else the folder's name.
    pub name: String,
    /// Every problem, as `path: message`.
    pub problems: Vec<String>,
}

/// A loaded plugin, for the extensions settings.
#[derive(Debug, Clone)]
pub struct ExtensionInfo {
    /// Its ID.
    pub id: PluginId,
    /// Its name.
    pub name: String,
    /// What it does.
    pub description: String,
    /// Its version.
    pub version: String,
    /// Its folder.
    pub folder: PathBuf,
    /// Its icon, if it has one.
    pub icon: Option<PathBuf>,
    /// Why the host disabled it, if it did.
    pub disabled: Option<String>,
    /// Whether the user turned it off.
    pub user_disabled: bool,
    /// The capabilities its manifest declares and what the user decided.
    pub capabilities: Vec<CapabilitySetting>,
    /// The plugin's own preferences.
    pub preferences: FormView,
    /// Its commands, then its widgets.
    pub commands: Vec<CommandInfo>,
}

/// A command of a loaded plugin, for the extensions settings.
#[derive(Debug, Clone)]
pub struct CommandInfo {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// `view`, `no-view`, `background`, `tray`, or `widget` for a widget (whose name is
    /// `widget:<name>`).
    pub mode: &'static str,
    /// How often it runs, in seconds, for background and tray commands.
    pub interval_secs: Option<u64>,
    /// The command's own preferences.
    pub preferences: FormView,
}

/// A declared capability and the user's decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilitySetting {
    /// The manifest key: `network`, `clipboard`, ...
    pub key: String,
    /// One sentence for the user.
    pub summary: String,
    /// Worth a warning.
    pub warning: bool,
    /// The decision.
    pub state: CapabilityState,
}

/// What a plugin may do with a declared capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityState {
    /// Allowed.
    Allowed,
    /// Refused.
    Denied,
    /// Asked on first use.
    Ask,
}

/// What a folder held.
#[derive(Debug, Clone)]
enum Entry {
    Ready(Arc<Package>),
    Problem(LoadProblem),
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Milliseconds since the Unix epoch.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Tray commands without an interval render once and keep their live view.
const ONCE: Duration = Duration::from_hours(365 * 24);
/// The longest the scheduler sleeps, so it notices when the plugins are gone.
const MAX_SLEEP: Duration = Duration::from_secs(30);

/// When interval commands run next; the scheduler thread waits on `wake`.
#[derive(Default)]
struct Timetable {
    schedule: Mutex<Schedule>,
    wake: Condvar,
}

struct Inner {
    host: PluginHost,
    api: Arc<Api>,
    /// The development folders of the settings.
    folders: RwLock<Vec<PathBuf>>,
    /// Plugin folders `spellbar dev` added, by session.
    sessions: Mutex<Vec<(u64, PathBuf)>>,
    next_session: AtomicU64,
    /// The plugin views open in the bar.
    live: Mutex<Vec<Weak<LiveView>>>,
    entries: RwLock<Arc<[Entry]>>,
    items: RwLock<Arc<[Item]>>,
    limits: Limits,
    timetable: Arc<Timetable>,
    /// The view of each tray command that rendered.
    trays: Mutex<BTreeMap<(PluginId, String), u64>>,
    /// Plugins the user turned off.
    disabled: RwLock<BTreeSet<PluginId>>,
    /// Installed plugins their marketplace revoked, with the reason: not loaded.
    blocked: RwLock<BTreeMap<PluginId, String>>,
    /// The latest run of each background and tray command.
    runs: Mutex<HashMap<Job, RunRecord>>,
    /// The mounted view of each placed template widget, by instance.
    widgets: Mutex<HashMap<String, widgets::Mount>>,
    /// The widget service, told when a placed widget must be drawn again.
    widget_listener: RwLock<Option<widgets::WidgetListener>>,
    /// Placed widgets whose plugin was not loaded when they were drawn, by instance: drawn
    /// again once plugins load (desktop widgets can be drawn before that at start).
    unloaded_widgets: Mutex<HashSet<String>>,
}

/// The loaded plugins, their host and their root search items. Cheap to clone.
#[derive(Clone)]
pub struct Plugins {
    inner: Arc<Inner>,
}

impl fmt::Debug for Plugins {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plugins")
            .field("host", &self.inner.host)
            .finish_non_exhaustive()
    }
}

impl Plugins {
    /// Plugins run by the host `config` starts, checked by `broker`, with their data in
    /// `stores`. Starts the scheduler of interval commands.
    pub fn new(
        config: HostConfig,
        broker: Arc<Broker>,
        ui: Arc<dyn PluginUi>,
        stores: Stores,
    ) -> Self {
        let api = Arc::new(Api {
            packages: RwLock::default(),
            broker,
            ui,
            running: Mutex::default(),
            stale: std::sync::atomic::AtomicBool::new(false),
            views: Mutex::default(),
            storage: KeyValues::storage(stores.data.join("plugin-storage")),
            cache: KeyValues::cache(stores.cache.join("plugin-cache")),
            preferences: Arc::new(PreferenceStore::open(
                stores.data.join(preferences::PREFERENCES_FILE),
                Arc::clone(&stores.secrets),
            )),
            subtitles: RwLock::default(),
            asking: Mutex::default(),
            listeners: Mutex::default(),
            widget_rendered: RwLock::default(),
            system: system::SystemStats::default(),
            sockets: streams::Sockets::default(),
            answers: ai::Answers::default(),
            oauth: oauth::OAuth {
                secrets: stores.secrets,
            },
        });
        let host = PluginHost::new(config, Arc::clone(&api) as Arc<dyn ApiHandler>);
        let timetable = Arc::new(Timetable::default());
        let plugins = Self {
            inner: Arc::new(Inner {
                host,
                api,
                folders: RwLock::default(),
                sessions: Mutex::default(),
                next_session: AtomicU64::new(1),
                live: Mutex::default(),
                entries: RwLock::new(Arc::from([])),
                items: RwLock::new(Arc::from([])),
                limits: Limits::default(),
                timetable: Arc::clone(&timetable),
                trays: Mutex::default(),
                disabled: RwLock::default(),
                blocked: RwLock::default(),
                runs: Mutex::default(),
                widgets: Mutex::default(),
                widget_listener: RwLock::default(),
                unloaded_widgets: Mutex::default(),
            }),
        };
        let weak = Arc::downgrade(&plugins.inner);
        *plugins
            .inner
            .api
            .widget_rendered
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(Box::new(move |plugin, view| {
            if let Some(inner) = weak.upgrade() {
                Plugins { inner }.widget_rendered(plugin, view);
            }
        }));
        let weak = Arc::downgrade(&plugins.inner);
        if let Err(error) = std::thread::Builder::new()
            .name("plugin-scheduler".into())
            .spawn(move || schedule_loop(&weak, &timetable))
        {
            log::warn!("cannot start the plugin scheduler: {error}");
        }
        plugins
    }

    /// The provider for root search.
    pub fn provider(&self) -> PluginsProvider {
        PluginsProvider {
            plugins: self.clone(),
        }
    }

    /// Loads the plugins in `folders` (absolute), replacing the ones loaded before.
    pub fn load(&self, folders: &[PathBuf]) {
        folders.clone_into(
            &mut self
                .inner
                .folders
                .write()
                .unwrap_or_else(PoisonError::into_inner),
        );
        self.load_all(None);
    }

    /// Reads the plugins of the session and settings folders: their entries and the loaded
    /// packages by ID (a second plugin with an ID already loaded is a problem).
    fn read_entries(&self) -> (Vec<Entry>, HashMap<PluginId, Arc<Package>>) {
        let sessions: Vec<PathBuf> = lock(&self.inner.sessions)
            .iter()
            .map(|(_, folder)| folder.clone())
            .collect();
        let folders = self
            .inner
            .folders
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        // Folders `spellbar dev` added come first: they win over the same plugin elsewhere.
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        for folder in &sessions {
            if seen.insert(canonical(folder)) {
                entries.push(load_folder(folder));
            }
        }
        for folder in &folders {
            if folder.join(MANIFEST_FILE).is_file() {
                if seen.insert(canonical(folder)) {
                    entries.push(load_folder(folder));
                }
                continue;
            }
            match std::fs::read_dir(folder) {
                Ok(children) => {
                    let mut found: Vec<PathBuf> = children
                        .filter_map(Result::ok)
                        // Hidden folders are the store's unfinished installs and removals.
                        .filter(|child| !child.file_name().to_string_lossy().starts_with('.'))
                        .map(|child| child.path())
                        .filter(|path| path.join(MANIFEST_FILE).is_file())
                        .collect();
                    found.sort();
                    for path in found {
                        if seen.insert(canonical(&path)) {
                            entries.push(load_folder(&path));
                        }
                    }
                }
                Err(error) => entries.push(Entry::Problem(LoadProblem {
                    folder: folder.clone(),
                    name: folder_name(folder),
                    problems: vec![format!("cannot read the folder: {error}")],
                })),
            }
        }
        let blocked = self
            .inner
            .blocked
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut packages = HashMap::new();
        for entry in &mut entries {
            let Entry::Ready(package) = entry else {
                continue;
            };
            let id = package.manifest.id.clone();
            if let Some(reason) = blocked.get(&id) {
                *entry = Entry::Problem(LoadProblem {
                    folder: package.root.clone(),
                    name: package.manifest.name.clone(),
                    problems: vec![format!("its marketplace withdrew this version: {reason}")],
                });
                continue;
            }
            if let Some(first) = packages
                .get(&id)
                .map(|first: &Arc<Package>| first.root.clone())
            {
                *entry = Entry::Problem(LoadProblem {
                    folder: package.root.clone(),
                    name: package.manifest.name.clone(),
                    problems: vec![format!(
                        "id: {id} is already loaded from {}",
                        first.display()
                    )],
                });
                continue;
            }
            packages.insert(id, Arc::clone(package));
        }
        (entries, packages)
    }

    /// Reads every folder again. Plugins in `only` (or every plugin, when `None`) start over
    /// with a new runtime, and their open views render again; the others keep running.
    /// Returns what happened to the views, by plugin.
    fn load_all(&self, only: Option<&Path>) -> HashMap<PluginId, (usize, usize)> {
        let (entries, packages) = self.read_entries();
        let api = &self.inner.api;
        let previous = std::mem::replace(
            &mut *api.packages.write().unwrap_or_else(PoisonError::into_inner),
            packages,
        );
        // The plugins that start over: every one, or those in the folder that changed.
        let restarted: HashSet<PluginId> = match only {
            None => previous.keys().cloned().collect(),
            Some(folder) => {
                let folder = canonical(folder);
                let current = api.packages.read().unwrap_or_else(PoisonError::into_inner);
                previous
                    .values()
                    .chain(current.values())
                    .filter(|package| canonical(&package.root) == folder)
                    .map(|package| package.manifest.id.clone())
                    .collect()
            }
        };
        lock(&self.inner.trays).retain(|(plugin, _), _| !restarted.contains(plugin));
        lock(&api.views).retain(|(plugin, _), _| !restarted.contains(plugin));
        self.reset_widgets(&|plugin| restarted.contains(plugin));
        for id in &restarted {
            self.inner.host.unload(id);
            self.inner.api.runtime_gone(id);
            if only.is_some() {
                // New code deserves a new chance.
                self.inner.host.enable(id);
            }
        }
        let ready = entries
            .iter()
            .filter(|entry| matches!(entry, Entry::Ready(_)))
            .count();
        log::info!(
            "plugins: {ready} loaded, {} with problems",
            entries.len() - ready
        );
        *self
            .inner
            .entries
            .write()
            .unwrap_or_else(PoisonError::into_inner) = entries.into();
        self.reschedule();
        self.rebuild_items();
        api.ui.plugins_changed();
        api.ui.trays_changed();
        self.redraw_unloaded_widgets();
        self.render_again(&restarted)
    }

    /// Puts the interval and tray commands of the loaded plugins on the timetable; tray
    /// commands render at once.
    fn reschedule(&self) {
        let mut jobs = Vec::new();
        let mut trays = Vec::new();
        for entry in self.entries().iter() {
            let Entry::Ready(package) = entry else {
                continue;
            };
            if self.is_disabled(&package.manifest.id) {
                continue;
            }
            for command in &package.manifest.commands {
                let job = Job {
                    plugin: package.manifest.id.clone(),
                    command: command.name.clone(),
                };
                let interval = command
                    .interval
                    .map(|interval| interval.duration().max(scheduler::MIN_INTERVAL));
                match (command.mode, interval) {
                    (CommandMode::Tray, interval) => {
                        trays.push(job.clone());
                        jobs.push((job, interval.unwrap_or(ONCE)));
                    }
                    (CommandMode::Background, Some(interval)) => jobs.push((job, interval)),
                    _ => {}
                }
            }
        }
        let timetable = &self.inner.timetable;
        let mut schedule = lock(&timetable.schedule);
        let now = Instant::now();
        schedule.set(jobs, now);
        for job in &trays {
            schedule.run_now(job, now);
        }
        drop(schedule);
        timetable.wake.notify_all();
    }

    /// Folders that could not be loaded.
    pub fn problems(&self) -> Vec<LoadProblem> {
        self.entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Problem(problem) => Some(problem.clone()),
                Entry::Ready(_) => None,
            })
            .collect()
    }

    /// The IDs of the loaded plugins.
    pub fn loaded(&self) -> Vec<PluginId> {
        self.entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Ready(package) => Some(package.manifest.id.clone()),
                Entry::Problem(_) => None,
            })
            .collect()
    }

    fn entries(&self) -> Arc<[Entry]> {
        Arc::clone(
            &self
                .inner
                .entries
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// Loads the same folders again, for a developer who changed a plugin.
    pub fn reload(&self) {
        self.load_all(None);
    }

    /// Keeps the installed plugins in `blocked` (revoked by their marketplace, with the
    /// reason) from loading; they show as problems instead. Loads again when that changed.
    pub fn set_blocked(&self, blocked: BTreeMap<PluginId, String>) {
        {
            let mut current = self
                .inner
                .blocked
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            if *current == blocked {
                return;
            }
            *current = blocked;
        }
        self.load_all(None);
    }

    /// Loads the plugin in `folder` for as long as the returned session lives, as `spellbar
    /// dev` does: [`DevSession::reload`] loads it again after a change, and the session
    /// receives what the plugin logs.
    pub fn develop(&self, folder: &Path) -> Result<DevSession, String> {
        let folder = std::fs::canonicalize(folder)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
        if !folder.join(MANIFEST_FILE).is_file() {
            return Err(format!("{} has no {MANIFEST_FILE}", folder.display()));
        }
        let id = self.inner.next_session.fetch_add(1, Ordering::Relaxed);
        lock(&self.inner.sessions).push((id, folder.clone()));
        let (sender, logs) = mpsc::channel();
        lock(&self.inner.api.listeners).push(LogListener {
            id,
            folder: folder.clone(),
            sender,
        });
        let session = DevSession {
            plugins: self.clone(),
            id,
            folder,
            logs,
        };
        self.load_all(Some(&session.folder));
        Ok(session)
    }

    /// What a development folder holds, with what a reload did to its views.
    fn dev_status(&self, folder: &Path, views: (usize, usize)) -> DevStatus {
        let folder = canonical(folder);
        let mut status = DevStatus {
            rendered: views.0,
            closed: views.1,
            ..DevStatus::default()
        };
        for entry in self.entries().iter() {
            match entry {
                Entry::Ready(package) if canonical(&package.root) == folder => {
                    let manifest = &package.manifest;
                    status.plugin = Some(DevPlugin {
                        id: manifest.id.to_string(),
                        name: manifest.name.clone(),
                        version: manifest.version.to_string(),
                        commands: manifest
                            .commands
                            .iter()
                            .map(|command| DevCommand {
                                name: command.name.clone(),
                                title: command.title.clone(),
                                mode: command.mode.as_str().to_owned(),
                            })
                            .collect(),
                    });
                }
                Entry::Problem(problem) if canonical(&problem.folder) == folder => {
                    status.problems.clone_from(&problem.problems);
                }
                _ => {}
            }
        }
        status
    }

    /// Keeps track of a plugin view the bar opens.
    fn open_view(
        &self,
        plugin: &PluginId,
        command: &str,
        title: &str,
        launch: Option<Map<String, Value>>,
        view: u64,
        state: Arc<ViewState>,
    ) -> Outcome {
        let live = Arc::new(LiveView::new(plugin.clone(), command, launch, view, state));
        let mut open = lock(&self.inner.live);
        open.retain(|view| view.strong_count() > 0);
        open.push(Arc::downgrade(&live));
        drop(open);
        Outcome::Push(Box::new(PluginViewController::new(
            self.clone(),
            live,
            title,
        )))
    }

    /// The open views of plugins that were reloaded render again in their new runtime;
    /// views that cannot (pushed views, a command that no longer renders) are closed, with
    /// a toast. Returns how many rendered and how many closed, by plugin.
    fn render_again(&self, plugins: &HashSet<PluginId>) -> HashMap<PluginId, (usize, usize)> {
        let open: Vec<Arc<LiveView>> = lock(&self.inner.live)
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|view| plugins.contains(&view.plugin) && !view.is_gone())
            .collect();
        let mut report: HashMap<PluginId, (usize, usize)> = HashMap::new();
        let mut closed: Vec<ViewId> = Vec::new();
        let mut failure: Option<String> = None;
        for view in open {
            let counts = report.entry(view.plugin.clone()).or_default();
            let result = match &view.launch {
                Some(arguments) => self.run_again(&view, arguments.clone()),
                None => Err(None),
            };
            match result {
                Ok(()) => counts.0 += 1,
                Err(error) => {
                    counts.1 += 1;
                    view.set_gone();
                    if let Some(bar) = view.bar_view() {
                        closed.push(bar);
                    }
                    if failure.is_none() {
                        failure = error;
                    }
                }
            }
        }
        if !closed.is_empty() {
            let (style, message) = if let Some(message) = failure {
                (ToastStyle::Failure, message)
            } else {
                let mut names: Vec<String> =
                    report.keys().map(|plugin| self.name_of(plugin)).collect();
                names.sort();
                (
                    ToastStyle::Success,
                    format!("Reloaded {}", names.join(", ")),
                )
            };
            self.inner.api.ui.close_views(&closed, style, &message);
        }
        report
    }

    /// Runs the command of an open view again and shows its new view in place of the old;
    /// the error is the failure to show, `None` when there is nothing to report.
    fn run_again(
        &self,
        open: &LiveView,
        arguments: Map<String, Value>,
    ) -> Result<(), Option<String>> {
        let plugin = &open.plugin;
        let package = self
            .package(plugin)
            .ok_or_else(|| Some(format!("{plugin} cannot load; see its problems")))?;
        let name = &package.manifest.name;
        let command = package
            .manifest
            .command(&open.command)
            .filter(|command| command.mode == CommandMode::View)
            .ok_or_else(|| {
                Some(format!(
                    "{name} has no view command “{}” any more",
                    open.command
                ))
            })?;
        if !self
            .inner
            .api
            .preferences
            .missing(&package, Some(&command.name))
            .is_empty()
        {
            return Err(None);
        }
        let source = package
            .read_command(&command.name)
            .map_err(|error| Some(format!("{name}: {error}")))?;
        let api = &self.inner.api;
        api.begin(plugin, &command.name, false);
        let result = self.inner.host.run(
            plugin,
            &command.name,
            command.mode,
            source,
            self.inner.limits,
            Launch { arguments },
        );
        let opened = open_bar_view(api, plugin, &package.root, &result);
        let effects = api.end(plugin);
        self.discard(plugin, &effects);
        match (result, opened) {
            (Ok(RunOutcome::View { view, .. }), Some(state)) => {
                open.rebind(view, state);
                Ok(())
            }
            (Ok(RunOutcome::Done | RunOutcome::Value { .. } | RunOutcome::View { .. }), _) => {
                Err(Some(format!("{name}: {} rendered no view", command.title)))
            }
            (Ok(RunOutcome::Failed { error }), _) => {
                Err(Some(self.failure_message(plugin, name, &error)))
            }
            (Err(error), _) => Err(Some(self.host_failure_message(plugin, name, &error))),
        }
    }

    fn rebuild_items(&self) {
        let mut items: Vec<Item> = self
            .entries()
            .iter()
            .flat_map(|entry| match entry {
                Entry::Ready(package) if self.is_disabled(&package.manifest.id) => Vec::new(),
                Entry::Ready(package) => self.command_items(package),
                Entry::Problem(problem) => vec![problem_item(problem)],
            })
            .collect();
        let developing = !self
            .inner
            .folders
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty();
        if developing {
            items.push(
                Item::new(
                    spellbar_core::ItemId::new(PROVIDER_ID, RELOAD),
                    "Reload Plugins",
                )
                .with_kind(ItemKind::Command)
                .with_icon(Icon::Glyph {
                    name: "blocks".into(),
                })
                .with_subtitle("Load the plugins in the development folders again")
                .with_keywords(["plugins", "development", "refresh"])
                .with_action(ActionSpec::new(RELOAD, "Reload Plugins")),
            );
        }
        *self
            .inner
            .items
            .write()
            .unwrap_or_else(PoisonError::into_inner) = items.into();
    }

    fn command_items(&self, package: &Package) -> Vec<Item> {
        let manifest = &package.manifest;
        let disabled = self.inner.host.disabled_reason(&manifest.id);
        let subtitles = self
            .inner
            .api
            .subtitles
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        manifest
            .commands
            .iter()
            .filter(|command| command.mode != CommandMode::Tray)
            .map(|command| {
                let icon = command
                    .icon
                    .as_ref()
                    .or(manifest.icon.as_ref())
                    .map_or_else(
                        || Icon::Glyph {
                            name: "blocks".into(),
                        },
                        |icon| Icon::Image {
                            path: package.asset(icon).to_string_lossy().into_owned(),
                        },
                    );
                let reported = subtitles
                    .get(&(manifest.id.clone(), command.name.clone()))
                    .cloned();
                let mut item = Item::new(
                    spellbar_core::ItemId::new(
                        PROVIDER_ID,
                        &format!("{}/{}", manifest.id, command.name),
                    ),
                    command.title.clone(),
                )
                .with_kind(ItemKind::Command)
                .with_icon(icon)
                .with_subtitle(
                    disabled
                        .clone()
                        .or(reported)
                        .or_else(|| command.subtitle.clone())
                        .unwrap_or_else(|| manifest.name.clone()),
                )
                .with_keywords(
                    command
                        .keywords
                        .iter()
                        .cloned()
                        .chain(std::iter::once(manifest.name.clone())),
                )
                .with_action(ActionSpec::new(
                    RUN,
                    match command.mode {
                        CommandMode::View => "Open Command",
                        CommandMode::Background => "Run Now",
                        CommandMode::NoView | CommandMode::Tray => "Run Command",
                    },
                ));
                item.arguments = arguments(command);
                if disabled.is_some() {
                    item.accessories.push(Accessory::Tag {
                        text: "Disabled".into(),
                    });
                } else if command.mode == CommandMode::Background {
                    item.accessories.push(Accessory::Tag {
                        text: "Background".into(),
                    });
                }
                item
            })
            .collect()
    }

    fn package(&self, plugin: &PluginId) -> Option<Arc<Package>> {
        self.inner.api.package(plugin)
    }

    fn name_of(&self, plugin: &PluginId) -> String {
        self.package(plugin).map_or_else(
            || plugin.to_string(),
            |package| package.manifest.name.clone(),
        )
    }

    fn run(&self, item: &Item, context: &ActionContext) -> Result<Outcome, ActionError> {
        let (plugin, command_name) = item
            .id
            .key()
            .split_once('/')
            .and_then(|(plugin, command)| Some((PluginId::parse(plugin).ok()?, command)))
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        let package = self
            .package(&plugin)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        let command = package
            .manifest
            .command(command_name)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        let mut values = Map::new();
        for (spec, value) in command.arguments.iter().zip(&context.arguments) {
            if !value.is_empty() {
                values.insert(spec.name.clone(), Value::String(value.clone()));
            }
        }
        Ok(self.start(&plugin, &command.name, values))
    }

    /// Starts a command the user picked: asks for missing preferences first.
    fn start(
        &self,
        plugin: &PluginId,
        command_name: &str,
        arguments: Map<String, Value>,
    ) -> Outcome {
        let Some(package) = self.package(plugin) else {
            return failure(format!("{plugin} is not loaded"));
        };
        if self.is_disabled(plugin) {
            return failure(format!(
                "{} is turned off; turn it on in the privacy dashboard or Settings › Extensions",
                package.manifest.name
            ));
        }
        let Some(command) = package.manifest.command(command_name) else {
            return failure(format!(
                "{} has no command “{command_name}”",
                package.manifest.name
            ));
        };
        let api = &self.inner.api;
        if api
            .preferences
            .missing(&package, Some(command_name))
            .is_empty()
        {
            return self.execute(plugin, command_name, arguments);
        }
        let plugins = self.clone();
        let (id, name) = (plugin.clone(), command_name.to_owned());
        Outcome::Push(Box::new(OnboardingForm::new(
            Arc::clone(&api.preferences),
            Arc::clone(&package),
            command_name,
            &command.title,
            Box::new(move || plugins.execute(&id, &name, arguments.clone())),
        )))
    }

    /// Runs a command the user started, with its preferences set.
    fn execute(
        &self,
        plugin: &PluginId,
        command_name: &str,
        arguments: Map<String, Value>,
    ) -> Outcome {
        let Some(package) = self.package(plugin) else {
            return failure(format!("{plugin} is not loaded"));
        };
        let Some(command) = package.manifest.command(command_name) else {
            return failure(format!("{plugin} has no command “{command_name}”"));
        };
        let name = &package.manifest.name;
        if command.mode == CommandMode::Tray {
            self.render_tray(plugin, command_name);
            return ActionOutcome::Close.into();
        }
        let source = match package.read_command(&command.name) {
            Ok(source) => source,
            Err(error) => return failure(format!("{name}: {error}")),
        };
        let api = &self.inner.api;
        api.begin(plugin, &command.name, false);
        let result = self.inner.host.run(
            plugin,
            &command.name,
            command.mode,
            source,
            self.inner.limits,
            Launch {
                arguments: arguments.clone(),
            },
        );
        let opened = open_bar_view(api, plugin, &package.root, &result);
        let effects = api.end(plugin);
        match result {
            Ok(RunOutcome::Done | RunOutcome::Value { .. }) => {
                let otherwise = if command.mode == CommandMode::Background {
                    // Its subtitle may have changed.
                    self.rebuild_items();
                    ActionOutcome::Hud {
                        message: format!("{} finished", command.title),
                    }
                } else {
                    ActionOutcome::Close
                };
                self.finish(plugin, &command.name, effects)
                    .unwrap_or_else(|| otherwise.into())
            }
            Ok(RunOutcome::View { view, content }) => {
                let state = opened.unwrap_or_else(|| {
                    Arc::new(ViewState::new(content, ViewKind::Bar, package.root.clone()))
                });
                self.open_view(
                    plugin,
                    &command.name,
                    &command.title,
                    Some(arguments),
                    view,
                    state,
                )
            }
            Ok(RunOutcome::Failed { error }) => {
                self.discard(plugin, &effects);
                self.failed(plugin, name, &error)
            }
            Err(error) => self.host_failed(plugin, name, &error),
        }
    }

    /// Runs handler `handler` of view `view` for a user action, with `args`. `None` when the
    /// plugin asked for nothing: the view stays as it is (or as the plugin rendered it).
    fn run_in_view(
        &self,
        plugin: &PluginId,
        command: &str,
        view: u64,
        handler: u64,
        args: Vec<Value>,
    ) -> Option<Outcome> {
        let inner = &self.inner;
        inner.api.begin(plugin, command, false);
        let result = inner
            .host
            .action(plugin, view, handler, args, inner.limits.timeout_ms);
        let effects = inner.api.end(plugin);
        match result {
            Ok(RunOutcome::Failed { error }) => {
                self.discard(plugin, &effects);
                Some(self.failed(plugin, &self.name_of(plugin), &error))
            }
            Ok(_) => self.finish(plugin, command, effects),
            Err(error) => {
                self.discard(plugin, &effects);
                Some(self.host_failed(plugin, &self.name_of(plugin), &error))
            }
        }
    }

    /// Forgets a view a failed action pushed.
    fn discard(&self, plugin: &PluginId, effects: &Effects) {
        if let Some(view) = effects.push {
            self.close_view(plugin, view);
        }
    }

    /// What the plugin asked for during a run or action, as an outcome; `None` if nothing.
    fn finish(&self, plugin: &PluginId, command: &str, effects: Effects) -> Option<Outcome> {
        if let Some(errors) = effects.reject {
            self.discard(
                plugin,
                &Effects {
                    push: effects.push,
                    ..Effects::default()
                },
            );
            return Some(ActionOutcome::Invalid { errors }.into());
        }
        if let Some((name, arguments)) = effects.launch {
            self.discard(
                plugin,
                &Effects {
                    push: effects.push,
                    ..Effects::default()
                },
            );
            return Some(self.start(plugin, &name, arguments));
        }
        if let Some(view) = effects.push {
            let state = lock(&self.inner.api.views)
                .get(&(plugin.clone(), view))
                .cloned()?;
            let title = self
                .package(plugin)
                .and_then(|package| package.manifest.command(command).map(|c| c.title.clone()))
                .unwrap_or_default();
            return Some(self.open_view(plugin, command, &title, None, view, state));
        }
        let outcome = if let Some(text) = effects.paste {
            ActionOutcome::PasteText { text }
        } else if let Some(message) = effects.hud {
            ActionOutcome::Hud { message }
        } else if effects.close {
            ActionOutcome::Close
        } else if effects.pop {
            ActionOutcome::Pop
        } else if let Some((style, message)) = effects.toast {
            ActionOutcome::Toast { style, message }
        } else {
            return None;
        };
        Some(outcome.into())
    }

    /// Opens a link or path an action of a view names; paths need `fs.read`.
    fn open_for(&self, plugin: &PluginId, command: &str, target: &str, reveal: bool) -> Outcome {
        let Some(package) = self.package(plugin) else {
            return failure(format!("{plugin} is not loaded"));
        };
        let api = &self.inner.api;
        api.begin(plugin, command, false);
        let result = api.open(plugin, &package, target, reveal);
        api.end(plugin);
        match result {
            Ok(_) => ActionOutcome::Close.into(),
            Err(error) => failure(error.message),
        }
    }

    /// A view closed: the plugin unmounts it.
    fn close_view(&self, plugin: &PluginId, view: u64) {
        lock(&self.inner.api.views).remove(&(plugin.clone(), view));
        self.inner.host.release(plugin, view);
    }

    fn failed(&self, plugin: &PluginId, name: &str, error: &RunError) -> Outcome {
        failure(self.failure_message(plugin, name, error))
    }

    fn failure_message(&self, plugin: &PluginId, name: &str, error: &RunError) -> String {
        log::warn!(
            "plugin {plugin} failed ({:?}): {}",
            error.kind,
            error.message
        );
        self.inner.api.emit_log(plugin, "error", &error.message);
        let first_line = error.message.lines().next().unwrap_or_default();
        let message = match error.kind {
            RunErrorKind::Interrupted | RunErrorKind::TimedOut => {
                format!("{name} took too long and was stopped")
            }
            RunErrorKind::OutOfMemory => format!("{name} used too much memory and was stopped"),
            RunErrorKind::StackOverflow
            | RunErrorKind::Exception
            | RunErrorKind::InvalidModule
            | RunErrorKind::Unknown => format!("{name} failed: {first_line}"),
        };
        // A disabled plugin shows its reason in root search.
        if self.inner.api.stale.swap(false, Ordering::AcqRel) {
            self.rebuild_items();
        }
        message
    }

    fn host_failed(&self, plugin: &PluginId, name: &str, error: &HostError) -> Outcome {
        failure(self.host_failure_message(plugin, name, error))
    }

    fn host_failure_message(&self, plugin: &PluginId, name: &str, error: &HostError) -> String {
        log::warn!("plugin {name}: {error}");
        self.inner.api.emit_log(plugin, "error", &error.to_string());
        if self.inner.api.stale.swap(false, Ordering::AcqRel) {
            self.rebuild_items();
        }
        match error {
            HostError::Disabled(reason) => format!("{name}: {reason}"),
            HostError::Crashed => format!("{name} stopped the plugin host; it restarts on its own"),
            HostError::Unresponsive => format!("{name} stopped responding and was stopped"),
            HostError::Unavailable(reason) => format!("Plugins are not available: {reason}"),
        }
    }

    /// Runs an interval or tray command the scheduler says is due.
    fn run_scheduled(&self, job: &Job) {
        let Some(package) = self.package(&job.plugin) else {
            return;
        };
        let Some(command) = package.manifest.command(&job.command) else {
            return;
        };
        if self.inner.host.disabled_reason(&job.plugin).is_some() || self.is_disabled(&job.plugin) {
            return;
        }
        if !self
            .inner
            .api
            .preferences
            .missing(&package, Some(&job.command))
            .is_empty()
        {
            log::debug!("{}/{} waits for its preferences", job.plugin, job.command);
            return;
        }
        match command.mode {
            CommandMode::Tray => self.render_tray(&job.plugin, &job.command),
            CommandMode::Background => self.run_background(&package, command),
            CommandMode::View | CommandMode::NoView => {}
        }
    }

    fn run_background(&self, package: &Package, command: &Command) {
        let plugin = &package.manifest.id;
        let source = match package.read_command(&command.name) {
            Ok(source) => source,
            Err(error) => {
                log::warn!("{plugin}/{}: {error}", command.name);
                return;
            }
        };
        let api = &self.inner.api;
        let started = Instant::now();
        api.begin(plugin, &command.name, true);
        let result = self.inner.host.run(
            plugin,
            &command.name,
            CommandMode::Background,
            source,
            self.inner.limits,
            Launch::default(),
        );
        api.end(plugin);
        let name = &package.manifest.name;
        let error = match result {
            Ok(RunOutcome::Done | RunOutcome::Value { .. }) => {
                log::debug!("{plugin}/{} ran in the background", command.name);
                None
            }
            Ok(RunOutcome::View { view, .. }) => {
                self.inner.host.release(plugin, view);
                None
            }
            Ok(RunOutcome::Failed { error }) => Some(self.failure_message(plugin, name, &error)),
            Err(error) => Some(self.host_failure_message(plugin, name, &error)),
        };
        self.record_run(plugin, &command.name, started, error);
    }

    /// Runs a tray command and keeps its menu's view, in place of the one before.
    fn render_tray(&self, plugin: &PluginId, command_name: &str) {
        let Some(package) = self.package(plugin) else {
            return;
        };
        let source = match package.read_command(command_name) {
            Ok(source) => source,
            Err(error) => {
                log::warn!("{plugin}/{command_name}: {error}");
                return;
            }
        };
        let api = &self.inner.api;
        let started = Instant::now();
        api.begin(plugin, command_name, true);
        let result = self.inner.host.run(
            plugin,
            command_name,
            CommandMode::Tray,
            source,
            self.inner.limits,
            Launch::default(),
        );
        api.end(plugin);
        let name = &package.manifest.name;
        let key = (plugin.clone(), command_name.to_owned());
        let (view, error) = match result {
            Ok(RunOutcome::View { view, content }) => {
                let state = ViewState::new(content, ViewKind::Tray, package.root.clone());
                lock(&api.views).insert((plugin.clone(), view), Arc::new(state));
                (Some(view), None)
            }
            Ok(RunOutcome::Done | RunOutcome::Value { .. }) => (None, None),
            Ok(RunOutcome::Failed { error }) => {
                (None, Some(self.failure_message(plugin, name, &error)))
            }
            Err(error) => (None, Some(self.host_failure_message(plugin, name, &error))),
        };
        self.record_run(plugin, command_name, started, error);
        let previous = {
            let mut trays = lock(&self.inner.trays);
            match view {
                Some(view) => trays.insert(key, view),
                None => trays.remove(&key),
            }
        };
        if let Some(previous) = previous {
            self.close_view(plugin, previous);
        }
        api.ui.trays_changed();
    }

    /// The menus of the tray commands, in plugin and command order.
    pub fn trays(&self) -> Vec<TrayMenu> {
        let trays = lock(&self.inner.trays).clone();
        let views = lock(&self.inner.api.views).clone();
        trays
            .into_iter()
            .filter_map(|((plugin, command), view)| {
                let state = views.get(&(plugin.clone(), view))?;
                let package = self.package(&plugin)?;
                let (title, tooltip, entries) = match tray::parse_tray(&state.content()) {
                    Ok(menu) => menu,
                    Err(error) => {
                        log::warn!("tray menu of {plugin}/{command}: {error}");
                        return None;
                    }
                };
                let fallback = package
                    .manifest
                    .command(&command)
                    .map_or_else(|| package.manifest.name.clone(), |c| c.title.clone());
                Some(TrayMenu {
                    icon: package
                        .manifest
                        .icon
                        .as_ref()
                        .map(|icon| package.asset(icon)),
                    tooltip: tooltip.unwrap_or(fallback),
                    title,
                    entries,
                    plugin,
                    command,
                    view,
                })
            })
            .collect()
    }

    /// The user picked an item of a tray menu. What the plugin asks for is shown in the HUD.
    pub fn tray_action(&self, plugin: &PluginId, command: &str, handler: u64) {
        let view = lock(&self.inner.trays)
            .get(&(plugin.clone(), command.to_owned()))
            .copied();
        let Some(view) = view else {
            return;
        };
        let ui = &self.inner.api.ui;
        match self.run_in_view(plugin, command, view, handler, Vec::new()) {
            Some(Outcome::Action(outcome)) => match outcome {
                ActionOutcome::Hud { message } => ui.show_hud(&message),
                ActionOutcome::Toast { style, message } => ui.show_toast(style, &message),
                ActionOutcome::CopyText { text } | ActionOutcome::PasteText { text } => {
                    match ui.copy_text(&text) {
                        Ok(()) => ui.show_hud("Copied to Clipboard"),
                        Err(error) => ui.show_failure(&error),
                    }
                }
                ActionOutcome::Invalid { errors } => {
                    ui.show_failure(errors.message.as_deref().unwrap_or("The plugin refused"));
                }
                _ => {}
            },
            // A tray menu cannot show views.
            Some(Outcome::Push(_) | Outcome::Refresh) | None => {}
        }
    }

    /// The loaded plugins with their settings, for Settings › Extensions.
    pub fn extensions(&self) -> Vec<ExtensionInfo> {
        let api = &self.inner.api;
        self.entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Ready(package) => Some(package),
                Entry::Problem(_) => None,
            })
            .map(|package| {
                let manifest = &package.manifest;
                let declared = &manifest.capabilities;
                let unapproved: Vec<&str> = api
                    .broker
                    .unapproved(&manifest.id, declared)
                    .iter()
                    .map(|info| info.key)
                    .collect();
                let revoked = api
                    .broker
                    .grant(&manifest.id)
                    .map(|grant| grant.revoked)
                    .unwrap_or_default();
                let capabilities = declared
                    .describe()
                    .into_iter()
                    .map(|info| CapabilitySetting {
                        key: info.key.to_owned(),
                        state: if revoked.iter().any(|key| key == info.key) {
                            CapabilityState::Denied
                        } else if unapproved.contains(&info.key) {
                            CapabilityState::Ask
                        } else {
                            CapabilityState::Allowed
                        },
                        summary: info.summary,
                        warning: info.warning,
                    })
                    .collect();
                ExtensionInfo {
                    id: manifest.id.clone(),
                    name: manifest.name.clone(),
                    description: manifest.description.clone(),
                    version: manifest.version.to_string(),
                    folder: package.root.clone(),
                    icon: manifest.icon.as_ref().map(|icon| package.asset(icon)),
                    disabled: self.inner.host.disabled_reason(&manifest.id),
                    user_disabled: self.is_disabled(&manifest.id),
                    capabilities,
                    preferences: settings_form(&api.preferences, package, None),
                    commands: manifest
                        .commands
                        .iter()
                        .map(|command| CommandInfo {
                            name: command.name.clone(),
                            title: command.title.clone(),
                            mode: command.mode.as_str(),
                            interval_secs: command
                                .interval
                                .map(|interval| interval.duration().as_secs()),
                            preferences: settings_form(
                                &api.preferences,
                                package,
                                Some(&command.name),
                            ),
                        })
                        .chain(manifest.widgets.iter().map(|widget| {
                            // Widgets are listed like commands, under the name they run as.
                            let name = format!("{}{}", widgets::RUN_PREFIX, widget.name);
                            CommandInfo {
                                preferences: settings_form(&api.preferences, package, Some(&name)),
                                name,
                                title: widget.title.clone(),
                                mode: "widget",
                                interval_secs: widget
                                    .interval
                                    .map(|interval| interval.duration().as_secs()),
                            }
                        }))
                        .collect(),
                }
            })
            .collect()
    }

    /// Saves preferences from Settings › Extensions: the plugin's own (`command` `None`) or
    /// one command's.
    pub fn save_preferences(
        &self,
        plugin: &PluginId,
        command: Option<&str>,
        values: &FormValues,
    ) -> Result<(), FormErrors> {
        let package = self
            .package(plugin)
            .ok_or_else(|| FormErrors::new().with_message(format!("{plugin} is not loaded")))?;
        save_form(&self.inner.api.preferences, &package, command, values)?;
        // Interval commands that waited for their preferences can run now.
        self.reschedule();
        Ok(())
    }

    /// Changes the decision on a declared capability from Settings › Extensions.
    pub fn set_capability(
        &self,
        plugin: &PluginId,
        key: &str,
        state: CapabilityState,
    ) -> Result<(), String> {
        let package = self
            .package(plugin)
            .ok_or_else(|| format!("{plugin} is not loaded"))?;
        let broker = &self.inner.api.broker;
        let declared = &package.manifest.capabilities;
        if !declared.describe().iter().any(|info| info.key == key) {
            return Err(format!("{key} is not declared by {plugin}"));
        }
        let result = match state {
            CapabilityState::Allowed => broker.approve_key(plugin, declared, key),
            CapabilityState::Denied => broker.revoke(plugin, key),
            CapabilityState::Ask => broker
                .restore(plugin, key)
                .and_then(|()| broker.unapprove_key(plugin, key)),
        };
        result.map_err(|error| error.to_string())
    }
}

/// Runs interval and tray commands when they are due, until the plugins are dropped.
fn schedule_loop(plugins: &Weak<Inner>, timetable: &Timetable) {
    loop {
        let due = {
            let mut schedule = lock(&timetable.schedule);
            let now = Instant::now();
            let due = schedule.take_due(now);
            if due.is_empty() {
                let sleep = schedule
                    .next_due()
                    .map_or(MAX_SLEEP, |at| at.saturating_duration_since(now))
                    .min(MAX_SLEEP);
                drop(
                    timetable
                        .wake
                        .wait_timeout(schedule, sleep)
                        .unwrap_or_else(PoisonError::into_inner),
                );
            }
            due
        };
        let Some(inner) = plugins.upgrade() else {
            return;
        };
        let plugins_now = Plugins { inner };
        for job in &due {
            plugins_now.run_scheduled(job);
        }
    }
}

fn arguments(command: &Command) -> Vec<ArgumentSpec> {
    command
        .arguments
        .iter()
        .map(|argument| ArgumentSpec {
            name: argument.name.clone(),
            placeholder: if argument.placeholder.is_empty() {
                argument.name.clone()
            } else {
                argument.placeholder.clone()
            },
            kind: match argument.kind {
                ArgumentType::Text => ArgumentKind::Text,
                ArgumentType::Password => ArgumentKind::Password,
                ArgumentType::Dropdown => ArgumentKind::Dropdown {
                    options: argument
                        .options
                        .iter()
                        .map(|option| DropdownOption::new(&option.value, &option.title))
                        .collect(),
                },
            },
            required: argument.required,
        })
        .collect()
}

fn failure(message: String) -> Outcome {
    ActionOutcome::Toast {
        style: ToastStyle::Failure,
        message,
    }
    .into()
}

/// A folder with links resolved, to tell whether two paths name the same plugin.
fn canonical(folder: &Path) -> PathBuf {
    std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf())
}

/// A development folder `spellbar dev` added; dropping it removes the folder again.
pub struct DevSession {
    plugins: Plugins,
    id: u64,
    folder: PathBuf,
    logs: Receiver<PluginLog>,
}

impl fmt::Debug for DevSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DevSession")
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

impl DevSession {
    /// The plugin's folder.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// What the folder holds now.
    pub fn status(&self) -> DevStatus {
        self.plugins.dev_status(&self.folder, (0, 0))
    }

    /// Loads the plugin again after a change: its runtime starts over, its open views
    /// render again where they can, and the rest of the plugins keep running.
    pub fn reload(&self) -> DevStatus {
        let report = self.plugins.load_all(Some(&self.folder));
        let views = report
            .into_values()
            .fold((0, 0), |sum, (rendered, closed)| {
                (sum.0 + rendered, sum.1 + closed)
            });
        self.plugins.dev_status(&self.folder, views)
    }

    /// What the plugin logs and how its commands fail, as it happens.
    pub fn logs(&self) -> &Receiver<PluginLog> {
        &self.logs
    }
}

impl Drop for DevSession {
    fn drop(&mut self) {
        let inner = &self.plugins.inner;
        lock(&inner.sessions).retain(|(id, _)| *id != self.id);
        lock(&inner.api.listeners).retain(|listener| listener.id != self.id);
        self.plugins.load_all(Some(&self.folder));
    }
}

fn folder_name(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || folder.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn load_folder(folder: &Path) -> Entry {
    let problem = |problems: Vec<String>| {
        Entry::Problem(LoadProblem {
            folder: folder.to_path_buf(),
            name: folder_name(folder),
            problems,
        })
    };
    match Package::load(folder) {
        Ok(package) => {
            let manifest = &package.manifest;
            if !manifest.supports_api() {
                return problem(vec![format!(
                    "engine: needs plugin API {}, this Spellbar provides {API_VERSION}",
                    manifest.engine
                )]);
            }
            if !manifest.supports_current_platform() {
                return problem(vec![
                    "platforms: does not support this operating system".into(),
                ]);
            }
            Entry::Ready(Arc::new(package))
        }
        Err(PackageError::Manifest(errors)) => {
            problem(errors.0.iter().map(ToString::to_string).collect())
        }
        Err(error @ PackageError::Io { .. }) => problem(vec![error.to_string()]),
    }
}

const RUN: &str = "run";
const SHOW_PROBLEMS: &str = "problems";
const RELOAD: &str = "reload";

fn problem_item(problem: &LoadProblem) -> Item {
    let key = format!("problem/{}", problem.folder.display());
    let mut item = Item::new(
        spellbar_core::ItemId::new(PROVIDER_ID, &key),
        problem.name.clone(),
    )
    .with_kind(ItemKind::Command)
    .with_icon(Icon::Glyph {
        name: "blocks".into(),
    })
    .with_subtitle(format!(
        "Plugin cannot load: {}",
        problem.problems.first().map_or("", String::as_str)
    ))
    .with_keywords(["plugin"])
    .with_action(ActionSpec::new(SHOW_PROBLEMS, "Show Problems"));
    item.accessories.push(Accessory::Tag {
        text: "Invalid".into(),
    });
    item.payload = Some(Arc::from(problem.folder.to_string_lossy().as_ref()));
    item
}

/// Root search items of plugin commands and plugin folders with problems.
#[derive(Debug)]
pub struct PluginsProvider {
    plugins: Plugins,
}

impl Provider for PluginsProvider {
    fn id(&self) -> &str {
        PROVIDER_ID
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        let inner = &self.plugins.inner;
        if inner.api.stale.swap(false, Ordering::AcqRel) {
            self.plugins.rebuild_items();
        }
        Arc::clone(&inner.items.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        match action_id {
            RUN => self.plugins.run(item, context),
            RELOAD => {
                self.plugins.reload();
                let loaded = self.plugins.loaded().len();
                let problems = self.plugins.problems().len();
                let mut message = match loaded {
                    1 => "1 plugin loaded".to_owned(),
                    count => format!("{count} plugins loaded"),
                };
                if problems > 0 {
                    message = format!("{message}, {problems} with problems");
                }
                Ok(ActionOutcome::Hud { message }.into())
            }
            SHOW_PROBLEMS => {
                let folder = item.payload.as_deref().unwrap_or_default();
                let problem = self
                    .plugins
                    .problems()
                    .into_iter()
                    .find(|problem| problem.folder.to_string_lossy() == folder)
                    .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
                Ok(Outcome::Push(Box::new(ProblemsView { problem })))
            }
            _ => Err(ActionError::Unsupported {
                item: item.id.to_string(),
                action: action_id.to_owned(),
            }),
        }
    }
}

/// Why a plugin folder could not be loaded.
struct ProblemsView {
    problem: LoadProblem,
}

impl ViewController for ProblemsView {
    fn title(&self) -> String {
        format!("{} Problems", self.problem.name)
    }

    fn render(&mut self, _query: &str) -> View {
        let mut markdown = format!(
            "# {} cannot load\n\n`{}`\n\n",
            self.problem.name,
            self.problem.folder.display()
        );
        for problem in &self.problem.problems {
            markdown.push_str("- ");
            markdown.push_str(&problem.replace('\n', " "));
            markdown.push('\n');
        }
        markdown.push_str("\nFix the folder's `");
        markdown.push_str(MANIFEST_FILE);
        markdown.push_str("`, then run Reload Plugins.");
        DetailView {
            markdown,
            ..DetailView::default()
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        Err(ActionError::Unsupported {
            item: item_id.to_owned(),
            action: action_id.to_owned(),
        })
    }
}

/// Registers the bar view a run opened before the run ends. The calls the view makes while
/// it loads are answered on other threads and may arrive after the run: they still come from
/// a view the user opened, so they may ask for permission.
fn open_bar_view(
    api: &Api,
    plugin: &PluginId,
    root: &Path,
    result: &Result<RunOutcome, HostError>,
) -> Option<Arc<ViewState>> {
    let Ok(RunOutcome::View { view, content }) = result else {
        return None;
    };
    let state = Arc::new(ViewState::new(
        content.clone(),
        ViewKind::Bar,
        root.to_path_buf(),
    ));
    lock(&api.views).insert((plugin.clone(), *view), Arc::clone(&state));
    Some(state)
}

#[cfg(test)]
mod tests;
