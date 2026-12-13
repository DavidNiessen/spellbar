//! Script commands (SCRIPT-1): any script with a metadata header becomes a command.
//!
//! The user keeps scripts in the `scripts` folder of the config folder and in folders listed
//! in `scripts.toml` ([`ScriptLibrary`]). A script whose first lines hold `@spellbar.` keys
//! ([`header`]) is a command in root search, with up to three inline arguments. What happens
//! when it runs depends on its mode:
//!
//! - **full**: a view shows the output as it arrives, with Stop, Run Again and Copy Output.
//! - **compact**: the bar closes; the last line of output shows in the HUD.
//! - **silent**: the bar closes; only failures show in the HUD.
//! - **inline**: the first line of output is the command's subtitle, refreshed every
//!   `refreshTime` while Spellbar runs (backing off after failures), or when the user runs it.
//!
//! Scripts only run when the user runs them, apart from inline scripts, which the user put
//! in their folders for that purpose. A script with `needsConfirmation` asks first. The
//! commands "Create Script Command", "Add Script Directory", "Open Script Commands Folder"
//! and "Manage Script Commands" go with them.

pub mod adapters;
mod create;
pub mod header;
mod library;
pub mod output;
mod run;
mod templates;
mod view;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock, Weak};
use std::time::{Duration, Instant, SystemTime};

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, ArgumentKind, ArgumentSpec as InlineArgument, Icon,
};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, DropdownOption, Item, ItemKind,
    Outcome, Provider, SectionKind, ToastStyle, ViewNotifier,
};

use crate::dialogs::FileDialogs;

pub use create::CreateScriptForm;
pub use header::{Argument, ArgumentType, Filter, Header, IconSpec, Mode, Problem, Severity};
pub use library::{EditError, Folder, LibraryWatch, Script, ScriptLibrary};
pub use run::{Event, Invocation, ScriptRun, Status, Summary};
pub use templates::{Language, NewScript};
pub use view::{OutputView, ScriptsView};

/// Provider ID; script items are `scripts:<path>`.
pub const PROVIDER: &str = "scripts";

const RUN: &str = "run";
const RUN_WITH_OUTPUT: &str = "run-with-output";
const EDIT: &str = "edit";
const REVEAL: &str = "reveal";
const MAKE_EXECUTABLE: &str = "make-executable";
const SHOW_PROBLEMS: &str = "show-problems";

/// How long an inline script may run.
const INLINE_TIMEOUT: Duration = Duration::from_secs(10);
/// After this many failures in a row an inline script is no longer refreshed on its own.
const MAX_INLINE_FAILURES: u32 = 5;
/// The longest wait between refreshes of a failing inline script.
const MAX_BACKOFF: Duration = Duration::from_hours(1);
/// Longest subtitle from an inline script's output, in characters.
const INLINE_CHARS: usize = 120;
/// Longest HUD message, in characters.
const HUD_CHARS: usize = 80;

/// What scripts need from the app.
pub trait ScriptHost: Send + Sync {
    /// Shows a short message in the HUD, after the bar closed.
    fn show_hud(&self, message: &str);
    /// Shows `message` in the HUD as a failure.
    fn show_failure(&self, message: &str);
    /// The root search items changed on their own (an inline script printed something new);
    /// the bar should search again if it shows them.
    fn results_changed(&self);
    /// Opens a script in the user's text editor, never running it.
    fn edit_file(&self, path: &Path) -> Result<(), String>;
}

/// The state of an inline script's subtitle.
#[derive(Debug, Default)]
struct Inline {
    /// When the file last changed, to start over when it is edited.
    modified: Option<SystemTime>,
    refresh: Option<Duration>,
    /// A run is going.
    running: bool,
    /// The first line of the last successful run's output, or `None` before one.
    line: Option<String>,
    /// Why the last run failed.
    error: Option<String>,
    failures: u32,
    /// When to run next; `None`: only when the user runs it.
    next: Option<Instant>,
    /// The user ran it and it has not finished; the subtitle says "Running…".
    shown_running: bool,
}

/// Wakes the inline refresh thread.
#[derive(Debug, Default)]
struct Wake {
    pending: Mutex<bool>,
    condvar: Condvar,
}

impl Wake {
    fn notify(&self) {
        *lock(&self.pending) = true;
        self.condvar.notify_all();
    }

    fn wait(&self, timeout: Duration) {
        let pending = lock(&self.pending);
        let (mut pending, _) = self
            .condvar
            .wait_timeout_while(pending, timeout, |pending| !*pending)
            .unwrap_or_else(PoisonError::into_inner);
        *pending = false;
    }
}

/// A view that shows the library, told when it changes.
type ViewCell = Mutex<Option<ViewNotifier>>;

/// Everything script commands share. Create it with [`Scripts::new`].
pub struct Scripts {
    library: Arc<ScriptLibrary>,
    host: Arc<dyn ScriptHost>,
    inline: Mutex<HashMap<PathBuf, Inline>>,
    /// Counts changes of inline subtitles, so items are rebuilt.
    revision: AtomicU64,
    items: RwLock<(usize, u64, Arc<[Item]>)>,
    wake: Arc<Wake>,
    views: Mutex<Vec<Weak<ViewCell>>>,
}

impl std::fmt::Debug for Scripts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scripts")
            .field("library", &self.library)
            .finish_non_exhaustive()
    }
}

impl Scripts {
    /// Script commands from `library`. Starts refreshing inline scripts on a background
    /// thread, which ends when the returned value is dropped.
    pub fn new(library: Arc<ScriptLibrary>, host: Arc<dyn ScriptHost>) -> Arc<Self> {
        let scripts = Arc::new(Self {
            library,
            host,
            inline: Mutex::new(HashMap::new()),
            revision: AtomicU64::new(0),
            items: RwLock::new((0, u64::MAX, Arc::from([]))),
            wake: Arc::new(Wake::default()),
            views: Mutex::new(Vec::new()),
        });
        let weak = Arc::downgrade(&scripts);
        scripts.library.on_change(move || {
            if let Some(scripts) = weak.upgrade() {
                scripts.library_changed();
            }
        });
        scripts.sync_inline();
        let weak = Arc::downgrade(&scripts);
        let wake = Arc::clone(&scripts.wake);
        let spawned = std::thread::Builder::new()
            .name("script-inline".into())
            .spawn(move || refresh_inline(&weak, &wake));
        if let Err(error) = spawned {
            log::warn!("inline scripts will not refresh on their own: {error}");
        }
        scripts
    }

    /// The library.
    pub fn library(&self) -> &Arc<ScriptLibrary> {
        &self.library
    }

    fn library_changed(&self) {
        self.sync_inline();
        self.host.results_changed();
        let mut views = lock(&self.views);
        views.retain(|cell| {
            let Some(cell) = cell.upgrade() else {
                return false;
            };
            if let Some(notifier) = lock(&cell).as_ref() {
                notifier.notify();
            }
            true
        });
    }

    /// Lets a view that shows the library know when it changes.
    fn follow(&self, cell: &Arc<ViewCell>) {
        lock(&self.views).push(Arc::downgrade(cell));
    }

    /// Keeps the inline states in step with the library: new and edited inline scripts run
    /// once now, removed ones are forgotten.
    fn sync_inline(&self) {
        let scripts = self.library.scripts();
        let now = Instant::now();
        let mut inline = lock(&self.inline);
        inline.retain(|path, _| {
            scripts
                .iter()
                .any(|script| &script.path == path && is_inline(script))
        });
        for script in scripts.iter().filter(|script| is_inline(script)) {
            let refresh = script.header.as_ref().and_then(|h| h.refresh);
            let state = inline.entry(script.path.clone()).or_default();
            let fresh = state.line.is_none() && state.error.is_none() && !state.running;
            if fresh || state.modified != script.modified || state.refresh != refresh {
                state.modified = script.modified;
                state.refresh = refresh;
                state.failures = 0;
                state.next = Some(now);
            }
        }
        drop(inline);
        self.wake.notify();
    }

    /// Runs the inline scripts that are due; returns when the next one is.
    fn run_due(self: &Arc<Self>) -> Option<Instant> {
        let now = Instant::now();
        let due: Vec<PathBuf> = lock(&self.inline)
            .iter()
            .filter(|(_, state)| !state.running && state.next.is_some_and(|at| at <= now))
            .map(|(path, _)| path.clone())
            .collect();
        for path in due {
            if let Some(script) = self.library.get(&path) {
                self.start_inline(&script, false);
            }
        }
        lock(&self.inline)
            .values()
            .filter(|state| !state.running)
            .filter_map(|state| state.next)
            .min()
    }

    /// Runs an inline script for its subtitle. `by_user`: the user asked, so the subtitle
    /// says it is running and failures start over.
    fn start_inline(self: &Arc<Self>, script: &Arc<Script>, by_user: bool) {
        let mut inline = lock(&self.inline);
        let state = inline.entry(script.path.clone()).or_default();
        if state.running {
            return;
        }
        state.running = true;
        if by_user {
            state.failures = 0;
            state.shown_running = true;
        }
        state.next = None;
        let changed = by_user || state.line.is_none() && state.error.is_none();
        drop(inline);
        if changed {
            self.inline_changed();
        }
        let weak = Arc::downgrade(self);
        let path = script.path.clone();
        // The run's own thread keeps it alive until it ends.
        let _run = ScriptRun::start(
            invocation(script, Vec::new()),
            Some(INLINE_TIMEOUT),
            move |run, event| {
                if event == Event::Finished
                    && let Some(scripts) = weak.upgrade()
                {
                    scripts.inline_finished(&path, &run.summary());
                }
            },
        );
    }

    fn inline_finished(&self, path: &Path, summary: &Summary) {
        let mut inline = lock(&self.inline);
        let Some(state) = inline.get_mut(path) else {
            return;
        };
        state.running = false;
        state.shown_running = false;
        if summary.status == Status::Succeeded {
            state.line = Some(
                summary
                    .first_stdout
                    .as_deref()
                    .map_or_else(String::new, |line| output::shorten(line, INLINE_CHARS)),
            );
            state.error = None;
            state.failures = 0;
            state.next = state.refresh.map(|interval| Instant::now() + interval);
        } else {
            state.error = Some(output::shorten(&summary.failure(), INLINE_CHARS));
            state.failures += 1;
            state.next = match state.refresh {
                Some(interval) if state.failures < MAX_INLINE_FAILURES => {
                    Some(Instant::now() + backoff(interval, state.failures))
                }
                _ => None,
            };
            log::info!(
                "inline script {} failed ({} in a row): {}",
                path.display(),
                state.failures,
                summary.failure()
            );
        }
        drop(inline);
        self.inline_changed();
        self.wake.notify();
    }

    fn inline_changed(&self) {
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.host.results_changed();
    }

    /// The root search items, rebuilt when the scripts or inline subtitles change.
    fn items(&self) -> Arc<[Item]> {
        let scripts = self.library.scripts();
        let key = Arc::as_ptr(&scripts).cast::<()>() as usize;
        let revision = self.revision.load(Ordering::Acquire);
        {
            let cached = self.items.read().unwrap_or_else(PoisonError::into_inner);
            if cached.0 == key && cached.1 == revision {
                return Arc::clone(&cached.2);
            }
        }
        let inline = lock(&self.inline);
        let items: Arc<[Item]> = scripts
            .iter()
            .map(|script| item(script, inline.get(&script.path)))
            .collect();
        drop(inline);
        *self.items.write().unwrap_or_else(PoisonError::into_inner) =
            (key, revision, Arc::clone(&items));
        items
    }

    /// Runs `action` on `script`; `arguments` are the inline arguments' values.
    pub(crate) fn perform(
        self: &Arc<Self>,
        script: &Arc<Script>,
        action: &str,
        arguments: &[String],
        confirmed: bool,
    ) -> Result<Outcome, ActionError> {
        match action {
            RUN | RUN_WITH_OUTPUT => {
                self.run(script, action == RUN_WITH_OUTPUT, arguments, confirmed)
            }
            EDIT => {
                self.host
                    .edit_file(&script.path)
                    .map_err(ActionError::Failed)?;
                Ok(ActionOutcome::Close.into())
            }
            REVEAL => {
                spellbar_platform::shell::reveal(&script.path)
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(ActionOutcome::Close.into())
            }
            MAKE_EXECUTABLE => {
                self.make_executable(script)?;
                Ok(ActionOutcome::Toast {
                    style: ToastStyle::Success,
                    message: format!("“{}” Is Executable", script.title()),
                }
                .into())
            }
            SHOW_PROBLEMS => Ok(Outcome::Push(Box::new(view::ProblemsView::new(
                Arc::clone(self),
                Arc::clone(script),
            )))),
            other => Err(ActionError::Unsupported {
                item: script.path.display().to_string(),
                action: other.to_owned(),
            }),
        }
    }

    fn make_executable(&self, script: &Script) -> Result<(), ActionError> {
        spellbar_platform::script::make_executable(&script.path).map_err(|error| {
            ActionError::Failed(format!("Could not make the script executable: {error}"))
        })?;
        self.library.rescan();
        Ok(())
    }

    fn run(
        self: &Arc<Self>,
        script: &Arc<Script>,
        show_output: bool,
        arguments: &[String],
        confirmed: bool,
    ) -> Result<Outcome, ActionError> {
        let Some(header) = &script.header else {
            return self.perform(script, SHOW_PROBLEMS, arguments, confirmed);
        };
        let mut script = Arc::clone(script);
        if !spellbar_platform::script::is_executable(&script.path) {
            if !confirmed {
                return Ok(ActionOutcome::Confirm {
                    confirmation: Confirmation {
                        title: format!("Make “{}” executable?", header.title),
                        message: Some(
                            "Spellbar runs scripts directly, so the file needs permission to run \
                             (chmod +x). The script runs right after."
                                .into(),
                        ),
                        confirm_title: "Make Executable".into(),
                        destructive: false,
                    },
                }
                .into());
            }
            self.make_executable(&script)?;
            script = self.library.get(&script.path).unwrap_or(script);
        } else if header.needs_confirmation && !confirmed {
            return Ok(ActionOutcome::Confirm {
                confirmation: Confirmation {
                    title: format!("Run “{}”?", header.title),
                    message: header.description.clone(),
                    confirm_title: "Run Script".into(),
                    destructive: false,
                },
            }
            .into());
        }
        let args = script_arguments(header, arguments);
        match header.mode {
            Mode::List | Mode::Dmenu => {
                let format = if header.mode == Mode::List {
                    adapters::Format::Json
                } else {
                    adapters::Format::Lines
                };
                return Ok(Outcome::Push(Box::new(adapters::AdapterListView::new(
                    script, args, format,
                ))));
            }
            Mode::JsonRpc => {
                return Ok(Outcome::Push(Box::new(adapters::RpcView::new(
                    script, args,
                ))));
            }
            _ => {}
        }
        if show_output || header.mode == Mode::Full {
            return Ok(Outcome::Push(Box::new(OutputView::new(
                Arc::clone(self),
                script,
                args,
            ))));
        }
        match header.mode {
            Mode::Inline => {
                self.start_inline(&script, true);
                Ok(ActionOutcome::KeepOpen.into())
            }
            mode => {
                self.run_in_background(&script, args, mode == Mode::Silent);
                Ok(ActionOutcome::Close.into())
            }
        }
    }

    /// Runs a compact or silent script after the bar closed and reports in the HUD.
    fn run_in_background(&self, script: &Arc<Script>, args: Vec<String>, silent: bool) {
        let host = Arc::clone(&self.host);
        let title = script.title();
        // The run's own thread keeps it alive until it ends.
        let _run = ScriptRun::start(invocation(script, args), None, move |run, event| {
            if event != Event::Finished {
                return;
            }
            let summary = run.summary();
            if summary.status == Status::Succeeded {
                if !silent {
                    let message = summary
                        .last_stdout
                        .unwrap_or_else(|| format!("“{title}” Finished"));
                    host.show_hud(&output::shorten(&message, HUD_CHARS));
                }
            } else {
                host.show_failure(&output::shorten(&summary.failure(), HUD_CHARS));
            }
        });
    }
}

/// The wait before the next try after `failures` failures in a row.
fn backoff(interval: Duration, failures: u32) -> Duration {
    let factor = 2u32.saturating_pow(failures.min(16));
    interval
        .saturating_mul(factor)
        .min(MAX_BACKOFF.max(interval))
}

/// Refreshes inline scripts until the scripts are dropped.
fn refresh_inline(scripts: &Weak<Scripts>, wake: &Wake) {
    loop {
        let next = match scripts.upgrade() {
            Some(scripts) => scripts.run_due(),
            None => return,
        };
        let wait = next.map_or(Duration::from_mins(1), |at| {
            at.saturating_duration_since(Instant::now())
                .min(Duration::from_mins(1))
        });
        wake.wait(wait);
    }
}

fn is_inline(script: &Script) -> bool {
    script
        .header
        .as_ref()
        .is_some_and(|header| header.mode == Mode::Inline)
}

/// What to run for `script` with `args`.
fn invocation(script: &Script, args: Vec<String>) -> Invocation {
    Invocation {
        script: script.path.clone(),
        args,
        working_dir: script.working_dir(),
        ..Invocation::default()
    }
}

/// The values to pass, one per declared argument: missing ones are empty, and those that ask
/// for it are percent-encoded.
fn script_arguments(header: &Header, values: &[String]) -> Vec<String> {
    header
        .arguments
        .iter()
        .enumerate()
        .map(|(index, argument)| {
            let value = values.get(index).map_or("", String::as_str);
            if argument.percent_encoded {
                percent_encode(value)
            } else {
                value.to_owned()
            }
        })
        .collect()
}

/// Encodes everything but unreserved URL characters.
fn percent_encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The icon a script names, resolved against its folder.
fn icon(script: &Script) -> Icon {
    let spec = script
        .header
        .as_ref()
        .and_then(|header| header.icon.as_ref());
    match spec {
        Some(IconSpec::Emoji(emoji)) => Icon::Emoji {
            emoji: emoji.clone(),
        },
        Some(IconSpec::Glyph(name)) => Icon::Glyph { name: name.clone() },
        Some(IconSpec::Image(path)) => {
            let path = library::resolve(path, script.folder());
            Icon::Image {
                path: path.to_string_lossy().into_owned(),
            }
        }
        None if script.header.is_none() => Icon::Glyph {
            name: "warning".into(),
        },
        None => Icon::Glyph {
            name: "script".into(),
        },
    }
}

/// The root search item of a script.
fn item(script: &Script, inline: Option<&Inline>) -> Item {
    let mut item = Item::new(
        format!("{PROVIDER}:{}", script.path.display()),
        script.title(),
    );
    item.kind = ItemKind::Command;
    item.icon = icon(script);
    item.payload = Some(Arc::from(script.path.to_string_lossy().as_ref()));
    let stem = script
        .path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned());
    item.keywords.extend(stem);
    item.keywords.push("script".into());
    let Some(header) = &script.header else {
        item.subtitle = script.errors().next().map(ToString::to_string);
        item.accessories.push(Accessory::Tag {
            text: "Error".into(),
        });
        item.actions = vec![
            Action::new(SHOW_PROBLEMS, "Show Problems").with_shortcut("Enter"),
            Action::new(EDIT, "Edit Script").with_shortcut("mod+e"),
            Action::new(REVEAL, crate::files::reveal_title()).with_shortcut("mod+shift+f"),
        ];
        return item;
    };
    item.keywords.extend(header.keywords.iter().cloned());
    item.keywords.extend(header.package_name.iter().cloned());
    item.subtitle = header
        .package_name
        .clone()
        .or_else(|| header.description.clone());
    if let Some(state) = inline {
        if state.shown_running || state.line.is_none() && state.error.is_none() && state.running {
            item.subtitle = Some("Running…".into());
        } else if let Some(error) = &state.error {
            item.subtitle = Some(error.clone());
            item.accessories.push(Accessory::Tag {
                text: if state.next.is_none() && state.refresh.is_some() {
                    "Refresh Paused".into()
                } else {
                    "Failed".into()
                },
            });
        } else if let Some(line) = &state.line {
            item.subtitle = Some(if line.is_empty() {
                "No output".into()
            } else {
                line.clone()
            });
        }
    }
    if !script.executable {
        item.accessories.push(Accessory::Tag {
            text: "Not Executable".into(),
        });
    }
    item.actions
        .push(Action::new(RUN, "Run Script").with_shortcut("Enter"));
    if header.mode != Mode::Full && !header.mode.is_adapter() {
        item.actions
            .push(Action::new(RUN_WITH_OUTPUT, "Run and Show Output").with_shortcut("mod+Enter"));
    }
    item.actions
        .push(Action::new(EDIT, "Edit Script").with_shortcut("mod+e"));
    item.actions
        .push(Action::new(REVEAL, crate::files::reveal_title()).with_shortcut("mod+shift+f"));
    if !script.executable {
        item.actions
            .push(Action::new(MAKE_EXECUTABLE, "Make Executable"));
    }
    item.arguments = header
        .arguments
        .iter()
        .enumerate()
        .map(|(index, argument)| inline_argument(index, argument))
        .collect();
    item
}

/// How a script argument is asked for in the search bar.
fn inline_argument(index: usize, argument: &Argument) -> InlineArgument {
    let mut spec = InlineArgument::text(
        format!("argument{}", index + 1),
        argument.placeholder.clone(),
    );
    spec = match &argument.kind {
        ArgumentType::Text => spec,
        ArgumentType::Password => spec.with_kind(ArgumentKind::Password),
        ArgumentType::Dropdown(choices) => spec.with_kind(ArgumentKind::Dropdown {
            options: choices
                .iter()
                .map(|(title, value)| DropdownOption::new(value.clone(), title.clone()))
                .collect(),
        }),
    };
    if argument.optional {
        spec = spec.optional();
    }
    spec
}

/// Script commands in root search.
#[derive(Debug)]
pub struct ScriptsProvider(Arc<Scripts>);

impl ScriptsProvider {
    /// Items for `scripts`.
    pub fn new(scripts: &Arc<Scripts>) -> Self {
        Self(Arc::clone(scripts))
    }
}

impl Provider for ScriptsProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        self.0.items()
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let path = Path::new(item.payload.as_deref().unwrap_or_default());
        let script = self
            .0
            .library
            .get(path)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        self.0
            .perform(&script, action_id, &context.arguments, context.confirmed)
    }
}

/// The script commands' own commands: create, add a folder, open the folder, manage.
pub fn commands(scripts: &Arc<Scripts>, dialogs: Arc<dyn FileDialogs>) -> CommandsProvider {
    let create = Arc::clone(scripts);
    let add = Arc::clone(scripts);
    let open = Arc::clone(scripts);
    let manage = Arc::clone(scripts);
    let commands = vec![
        Command::new(
            "create",
            "Create Script Command",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(CreateScriptForm::new(Arc::clone(
                    &create,
                )))))
            },
        )
        .with_subtitle("Write a script that runs from Spellbar")
        .with_icon(Icon::Glyph {
            name: "plus".into(),
        })
        .with_keywords(&["script", "new", "shell", "bash", "python", "automation"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
        Command::new(
            "add-folder",
            "Add Script Directory",
            move |_: &str, _: &ActionContext| add_folder(&add, dialogs.as_ref()),
        )
        .with_subtitle("Use the scripts in a folder of yours as commands")
        .with_icon(Icon::Glyph {
            name: "folder-plus".into(),
        })
        .with_keywords(&["script", "folder", "directory", "import"]),
        Command::new(
            "open-folder",
            "Open Script Commands Folder",
            move |_: &str, _: &ActionContext| {
                let folder = open.library.default_folder();
                std::fs::create_dir_all(folder)
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                spellbar_platform::shell::open_path(folder)
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(ActionOutcome::Close.into())
            },
        )
        .with_subtitle("Where Spellbar keeps your scripts")
        .with_icon(Icon::Glyph {
            name: "folder-open".into(),
        })
        .with_keywords(&["script", "scripts", "folder", "directory"]),
        Command::new(
            "manage",
            "Manage Script Commands",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(ScriptsView::new(Arc::clone(
                    &manage,
                )))))
            },
        )
        .with_subtitle("See your scripts, their folders and problems")
        .with_icon(Icon::Glyph {
            name: "script".into(),
        })
        .with_keywords(&["script", "scripts", "commands", "folders", "problems"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
    ];
    CommandsProvider::new("script-commands", SectionKind::Commands, commands)
}

fn add_folder(scripts: &Scripts, dialogs: &dyn FileDialogs) -> Result<Outcome, ActionError> {
    let Some(folder) = dialogs.pick_folder("Add Script Directory") else {
        return Ok(ActionOutcome::KeepOpen.into());
    };
    let added = scripts
        .library
        .add_folder(&folder)
        .map_err(|error| ActionError::Failed(error.to_string()))?;
    let name = folder.file_name().map_or_else(
        || folder.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    if !added {
        return Ok(ActionOutcome::Toast {
            style: ToastStyle::Success,
            message: format!("“{name}” Is Already Listed"),
        }
        .into());
    }
    let count = scripts
        .library
        .scripts()
        .iter()
        .filter(|script| script.folder() == folder)
        .count();
    Ok(ActionOutcome::Toast {
        style: ToastStyle::Success,
        message: match count {
            0 => format!("Added “{name}”; it has no script commands yet"),
            1 => format!("Added “{name}” with 1 script command"),
            n => format!("Added “{name}” with {n} script commands"),
        },
    }
    .into())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
