//! The user's own automations (SYS-3): shortcuts from the macOS Shortcuts app, run from the
//! bar with input, and the Automations page that lists them next to script commands.
//!
//! On macOS every shortcut is a command in root search (`shortcuts:<identifier>`) with an
//! optional **Input** argument. Its actions run it with the typed input (or none), with the
//! clipboard's text or with the text selected in the application in front, and show what it
//! returned: in the HUD when it is one short line, otherwise in the bar with Copy and Paste;
//! or copy it straight away. The Shortcuts app's command-line tool says nothing about whether
//! a shortcut takes input, so the argument is optional for all of them.
//!
//! Windows and Linux have no automation app whose automations other programs can list and
//! run with input, so script commands (SCRIPT-1) are the user's automations there: any
//! script with a header (PowerShell, Python, shell…) is a command with arguments. **Automations** lists the shortcuts by folder and the script
//! commands on every system, and runs either, asking for arguments in a form.

mod view;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

use spellbar_core::protocol::{ActionSpec as Action, ArgumentSpec as InlineArgument, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Item, ItemId, ItemKind, Outcome, Provider,
    SectionKind,
};
use spellbar_platform::shortcuts::Shortcut;

use crate::text::TextHost;

pub use view::{AutomationsView, OutputView};

/// Provider ID of the shortcuts; items are `shortcuts:<identifier or name>`.
pub const PROVIDER: &str = "shortcuts";
/// Provider ID of the commands.
pub const COMMANDS: &str = "automations";

pub(crate) const RUN: &str = "run";
pub(crate) const RUN_SHOW: &str = "run-show-output";
pub(crate) const RUN_COPY: &str = "run-copy-output";
pub(crate) const RUN_CLIPBOARD: &str = "run-with-clipboard";
pub(crate) const RUN_SELECTION: &str = "run-with-selection";
pub(crate) const OPEN_APP: &str = "open-in-shortcuts";

/// The longest output shown in the HUD, in characters.
const HUD_CHARS: usize = 80;
/// Time for the focus to return to the application in front after the bar hid.
const FOCUS_RETURN_DELAY: Duration = Duration::from_millis(120);

/// The Shortcuts app. The app implements it with [`spellbar_platform::shortcuts`].
pub trait ShortcutsApp: Send + Sync {
    /// Every shortcut, with its folder.
    ///
    /// # Errors
    ///
    /// A message for the user.
    fn list(&self) -> Result<Vec<Shortcut>, String>;
    /// Runs a shortcut (by identifier or name) with `input`; returns its output as text.
    /// Blocks until it finishes.
    ///
    /// # Errors
    ///
    /// A message for the user.
    fn run(&self, reference: &str, input: Option<&str>) -> Result<String, String>;
    /// Opens a shortcut in the app.
    ///
    /// # Errors
    ///
    /// A message for the user.
    fn open(&self, reference: &str) -> Result<(), String>;
}

/// Where a run's input comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputSource {
    /// The Input argument; none when it is empty.
    Argument,
    /// The clipboard's text.
    Clipboard,
    /// The text selected in the application in front.
    Selection,
}

/// What happens with a run's output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMode {
    /// A short line in the HUD, anything longer in the bar.
    Auto,
    /// Always in the bar.
    Show,
    /// On the clipboard.
    Copy,
}

/// What an action of a shortcut asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunMode {
    /// The input.
    pub input: InputSource,
    /// The output.
    pub output: OutputMode,
}

impl RunMode {
    /// The mode of a shortcut action, `None` for other actions.
    pub fn of_action(action: &str) -> Option<Self> {
        let (input, output) = match action {
            RUN => (InputSource::Argument, OutputMode::Auto),
            RUN_SHOW => (InputSource::Argument, OutputMode::Show),
            RUN_COPY => (InputSource::Argument, OutputMode::Copy),
            RUN_CLIPBOARD => (InputSource::Clipboard, OutputMode::Auto),
            RUN_SELECTION => (InputSource::Selection, OutputMode::Auto),
            _ => return None,
        };
        Some(Self { input, output })
    }
}

/// What to tell the user about a finished run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// A line in the HUD.
    Hud(String),
    /// The whole output in the bar.
    Show(String),
    /// Copy this, then confirm in the HUD.
    Copy(String),
}

/// What to do with `output` of the shortcut `name` in `mode`.
pub fn report(name: &str, output: &str, mode: OutputMode) -> Report {
    let trimmed = output.trim();
    match mode {
        OutputMode::Copy => Report::Copy(trimmed.to_owned()),
        OutputMode::Auto if trimmed.is_empty() => Report::Hud(format!("Ran “{name}”")),
        OutputMode::Auto if !trimmed.contains('\n') && trimmed.chars().count() <= HUD_CHARS => {
            Report::Hud(trimmed.to_owned())
        }
        OutputMode::Show | OutputMode::Auto => Report::Show(trimmed.to_owned()),
    }
}

/// The user's automations. Share it with an `Arc`.
pub struct Automations {
    app: Option<Arc<dyn ShortcutsApp>>,
    host: Arc<dyn TextHost>,
    /// Shortcuts appear in root search.
    in_root: AtomicBool,
    shortcuts: RwLock<Vec<Shortcut>>,
    items: RwLock<Arc<[Item]>>,
    /// Why the shortcuts could not be listed.
    problem: Mutex<Option<String>>,
    /// Script commands, listed on the Automations page.
    scripts: RwLock<Option<Arc<dyn Provider>>>,
}

impl std::fmt::Debug for Automations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Automations")
            .field("shortcuts", &read(&self.shortcuts).len())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

fn write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

impl Automations {
    /// Automations with the Shortcuts app where there is one (`None` elsewhere). Nothing is
    /// listed until [`refresh`](Self::refresh).
    pub fn new(app: Option<Arc<dyn ShortcutsApp>>, host: Arc<dyn TextHost>) -> Arc<Self> {
        Arc::new(Self {
            app,
            host,
            in_root: AtomicBool::new(true),
            shortcuts: RwLock::new(Vec::new()),
            items: RwLock::new(Arc::from([])),
            problem: Mutex::new(None),
            scripts: RwLock::new(None),
        })
    }

    /// Whether this system has the Shortcuts app.
    pub fn has_shortcuts_app(&self) -> bool {
        self.app.is_some()
    }

    /// Lists the script commands on the Automations page.
    pub fn set_scripts(&self, scripts: Arc<dyn Provider>) {
        *write(&self.scripts) = Some(scripts);
    }

    pub(crate) fn scripts(&self) -> Option<Arc<dyn Provider>> {
        read(&self.scripts).clone()
    }

    /// Shows the shortcuts in root search, or only on the Automations page.
    pub fn set_in_root(&self, on: bool) {
        self.in_root.store(on, Ordering::Relaxed);
        self.rebuild();
    }

    /// Reads the shortcuts again. Blocks on the Shortcuts app's tool; call it off the UI
    /// thread.
    pub fn refresh(&self) {
        let Some(app) = &self.app else {
            return;
        };
        match app.list() {
            Ok(shortcuts) => {
                *write(&self.shortcuts) = shortcuts;
                *lock(&self.problem) = None;
            }
            Err(error) => {
                log::warn!("cannot list shortcuts: {error}");
                *lock(&self.problem) = Some(error);
            }
        }
        self.rebuild();
    }

    /// The shortcuts last read.
    pub fn shortcuts(&self) -> Vec<Shortcut> {
        read(&self.shortcuts).clone()
    }

    /// Why the shortcuts could not be read, if they could not.
    pub fn problem(&self) -> Option<String> {
        lock(&self.problem).clone()
    }

    fn rebuild(&self) {
        let items: Vec<Item> = if self.in_root.load(Ordering::Relaxed) {
            read(&self.shortcuts).iter().map(item).collect()
        } else {
            Vec::new()
        };
        *write(&self.items) = items.into();
    }

    /// The shortcut an item stands for.
    pub(crate) fn find(&self, reference: &str) -> Option<Shortcut> {
        read(&self.shortcuts)
            .iter()
            .find(|shortcut| shortcut.reference() == reference)
            .cloned()
    }

    /// Runs an action of a shortcut.
    pub(crate) fn perform_shortcut(
        self: &Arc<Self>,
        shortcut: &Shortcut,
        action: &str,
        input: Option<String>,
    ) -> Result<Outcome, ActionError> {
        let app = self
            .app
            .clone()
            .ok_or_else(|| ActionError::Failed("The Shortcuts app is not available".into()))?;
        if action == OPEN_APP {
            app.open(shortcut.reference())
                .map_err(ActionError::Failed)?;
            return Ok(ActionOutcome::Close.into());
        }
        let mode = RunMode::of_action(action).ok_or_else(|| ActionError::Unsupported {
            item: format!("{PROVIDER}:{}", shortcut.reference()),
            action: action.to_owned(),
        })?;
        self.host.hide_bar();
        let this = Arc::clone(self);
        let shortcut = shortcut.clone();
        std::thread::Builder::new()
            .name("shortcut-run".into())
            .spawn(move || this.run(app.as_ref(), &shortcut, mode, input))
            .map_err(|error| ActionError::Failed(format!("Could not run the shortcut: {error}")))?;
        Ok(ActionOutcome::Close.into())
    }

    /// Runs a shortcut on this thread and reports how it went.
    fn run(
        &self,
        app: &dyn ShortcutsApp,
        shortcut: &Shortcut,
        mode: RunMode,
        typed: Option<String>,
    ) {
        let input = match mode.input {
            InputSource::Argument => typed.filter(|text| !text.is_empty()),
            InputSource::Clipboard => match self.host.clipboard_text() {
                Some(text) => Some(text),
                None => return self.host.show_failure("The clipboard holds no text"),
            },
            InputSource::Selection => {
                std::thread::sleep(FOCUS_RETURN_DELAY);
                match self.host.selection() {
                    Some(text) => Some(text),
                    None => return self.host.show_failure("No text is selected"),
                }
            }
        };
        let output = match app.run(shortcut.reference(), input.as_deref()) {
            Ok(output) => output,
            Err(error) => {
                return self
                    .host
                    .show_failure(&format!("“{}” failed: {error}", shortcut.name));
            }
        };
        match report(&shortcut.name, &output, mode.output) {
            Report::Hud(message) => self.host.show_hud(&message),
            Report::Show(text) => self
                .host
                .present(Box::new(OutputView::new(shortcut.name.clone(), text))),
            Report::Copy(text) if text.is_empty() => self
                .host
                .show_failure(&format!("“{}” returned nothing to copy", shortcut.name)),
            Report::Copy(text) => match self.host.copy(&text) {
                Ok(()) => self.host.show_hud("Output Copied"),
                Err(error) => self.host.show_failure(&error),
            },
        }
    }
}

/// The actions of a shortcut, in the order the action panel lists them.
pub(crate) fn shortcut_actions() -> Vec<Action> {
    vec![
        Action::new(RUN, "Run Shortcut").with_shortcut("Enter"),
        Action::new(RUN_SHOW, "Run and Show Output").with_shortcut("mod+Enter"),
        Action::new(RUN_COPY, "Run and Copy Output").with_shortcut("mod+shift+c"),
        Action::new(RUN_CLIPBOARD, "Run with Clipboard Text"),
        Action::new(RUN_SELECTION, "Run with Selected Text"),
        Action::new(OPEN_APP, "Open in Shortcuts").with_shortcut("mod+o"),
    ]
}

/// The optional input of a shortcut.
pub(crate) fn input_argument() -> InlineArgument {
    InlineArgument::text("input", "Input").optional()
}

/// The root search item of a shortcut.
fn item(shortcut: &Shortcut) -> Item {
    let mut item = Item::new(
        ItemId::new(PROVIDER, shortcut.reference()),
        shortcut.name.clone(),
    )
    .with_kind(ItemKind::Command)
    .with_icon(Icon::Glyph {
        name: "workflow".into(),
    })
    .with_subtitle(match &shortcut.folder {
        Some(folder) => format!("Shortcut in {folder}"),
        None => "Shortcut".to_owned(),
    })
    .with_keywords(["shortcut", "shortcuts", "automation"])
    .with_argument(input_argument());
    if let Some(folder) = &shortcut.folder {
        item.keywords.push(folder.clone());
    }
    item.actions = shortcut_actions();
    item
}

/// Shortcuts in root search.
#[derive(Debug)]
pub struct ShortcutsProvider(Arc<Automations>);

impl ShortcutsProvider {
    /// The shortcuts of `automations`.
    pub fn new(automations: &Arc<Automations>) -> Self {
        Self(Arc::clone(automations))
    }
}

impl Provider for ShortcutsProvider {
    fn id(&self) -> &'static str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&read(&self.0.items))
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let shortcut = self
            .0
            .find(item.id.key())
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        self.0
            .perform_shortcut(&shortcut, action_id, context.arguments.first().cloned())
    }
}

/// The Automations command, and on macOS Refresh Shortcuts.
pub fn commands(automations: &Arc<Automations>) -> CommandsProvider {
    let open = Arc::clone(automations);
    let mut commands = vec![
        Command::new(
            "automations",
            "Automations",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(AutomationsView::new(Arc::clone(
                    &open,
                )))))
            },
        )
        .with_subtitle(if automations.has_shortcuts_app() {
            "Your shortcuts and script commands"
        } else {
            "Your script commands"
        })
        .with_icon(Icon::Glyph {
            name: "workflow".into(),
        })
        .with_keywords(&[
            "automations",
            "automation",
            "shortcuts",
            "workflows",
            "scripts",
            "run",
            "macros",
        ])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
    ];
    if automations.has_shortcuts_app() {
        let refresh = Arc::clone(automations);
        commands.push(
            Command::new(
                "refresh-shortcuts",
                "Refresh Shortcuts",
                move |_: &str, _: &ActionContext| {
                    let automations = Arc::clone(&refresh);
                    std::thread::Builder::new()
                        .name("shortcuts-list".into())
                        .spawn(move || {
                            automations.refresh();
                            let count = automations.shortcuts().len();
                            match automations.problem() {
                                Some(problem) => automations.host.show_failure(&problem),
                                None => automations.host.show_hud(&match count {
                                    1 => "1 Shortcut".to_owned(),
                                    count => format!("{count} Shortcuts"),
                                }),
                            }
                        })
                        .map_err(|error| ActionError::Failed(error.to_string()))?;
                    Ok(ActionOutcome::Close.into())
                },
            )
            .with_subtitle("Read the Shortcuts app's shortcuts again")
            .with_icon(Icon::Glyph {
                name: "refresh".into(),
            })
            .with_keywords(&["shortcuts", "reload", "automations"]),
        );
    }
    CommandsProvider::new(COMMANDS, SectionKind::Commands, commands)
}

#[cfg(test)]
mod tests;
