//! Custom window commands and multi-app layouts (WIN-3).
//!
//! Both live in the window layouts file ([`file`]), kept in memory by a
//! [`WindowLayoutStore`] that follows hand edits. Each command and each layout is an item in
//! root search (`window-custom:command/<id>`, `window-custom:layout/<id>`), so it takes an
//! alias and a hotkey like any command.
//!
//! - A **custom command** puts the window that was in front in a region of a display, or in a
//!   built-in position on another display: "Left 60 %", "Left Half on Display 2".
//! - A **layout** arranges several windows at once. Its slots name an application, a file or
//!   a URL; a window already open is used ([`Slot::title`] narrows the choice), the others are
//!   opened and Spellbar waits for their windows, then every window is placed and the first
//!   slot's window ends up in front.
//! - **Save Window Layout** turns the windows on the current desktop into a new layout.
//!
//! Finding the window that a file or URL opened is a guess: a new window of any application,
//! or the window in front once the system has settled when none appeared (a browser often
//! opens a tab in a window that was already there). A `title` in the slot makes it exact.

pub mod file;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant};

use spellbar_config::{ConfigStore, SaveError};
use spellbar_core::protocol::{ActionSpec, ArgumentSpec, Icon};
use spellbar_core::providers::Command;
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, Item, ItemKind, Outcome, Provider,
    SectionKind, ToastStyle,
};
use spellbar_platform::apps::AppEntry;
use spellbar_platform::window::geometry::{self, Display, Rect, display_of};
use spellbar_platform::window::region::{display_by_number, number_of_display};
use spellbar_platform::window::{Region, WindowId, WindowInfo};

pub use file::{
    CommandFields, CustomCommand, DisplayChoice, EditError, LayoutFields, Placement, Problem,
    RegionFields, Slot, SlotFields, SlotTarget, WindowEntry, WindowLayout, WindowLayoutsFile,
};

use super::{Failure, WindowManager, is_installed_app, spawn};

/// The custom commands and layouts, in step with the window layouts file.
pub type WindowLayoutStore = ConfigStore<WindowLayoutsFile>;

/// Why a change could not be saved.
pub type StoreError = SaveError<EditError>;

/// Provider ID of the custom commands and layouts.
pub const PROVIDER: &str = "window-custom";

const RUN: &str = "run";
const EDIT: &str = "edit";
const DELETE: &str = "delete";

/// How long a layout waits for the windows of what it opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// The longest wait for the windows of applications it started.
    pub launch: Duration,
    /// How long to wait for a new window of a file or URL before taking the window in front.
    pub settle: Duration,
    /// How often to look for new windows.
    pub poll: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            launch: Duration::from_secs(15),
            settle: Duration::from_secs(3),
            poll: Duration::from_millis(250),
        }
    }
}

/// Custom commands and layouts over a [`WindowManager`].
pub struct CustomWindows {
    store: Arc<WindowLayoutStore>,
    manager: Arc<WindowManager>,
    timing: Timing,
    home: Option<PathBuf>,
    items: RwLock<(usize, Arc<[Item]>)>,
}

impl std::fmt::Debug for CustomWindows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomWindows")
            .field("store", &self.store)
            .finish_non_exhaustive()
    }
}

impl CustomWindows {
    /// Commands and layouts from `store`, run through `manager`.
    pub fn new(store: Arc<WindowLayoutStore>, manager: Arc<WindowManager>) -> Arc<Self> {
        Self::with_timing(store, manager, Timing::default())
    }

    /// Like [`CustomWindows::new`], waiting for windows as `timing` says.
    pub fn with_timing(
        store: Arc<WindowLayoutStore>,
        manager: Arc<WindowManager>,
        timing: Timing,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            manager,
            timing,
            home: std::env::home_dir(),
            items: RwLock::new((0, Arc::from([]))),
        })
    }

    /// The store.
    pub fn store(&self) -> &Arc<WindowLayoutStore> {
        &self.store
    }

    /// The custom commands, in the order of the file.
    pub fn commands(&self) -> Vec<CustomCommand> {
        self.store.read(|file| file.commands().cloned().collect())
    }

    /// The layouts, in the order of the file.
    pub fn layouts(&self) -> Vec<WindowLayout> {
        self.store.read(|file| file.layouts().cloned().collect())
    }

    /// What is wrong with the file: an error that keeps it from being read at all, or
    /// problems with single entries.
    pub fn problems(&self) -> Vec<Problem> {
        match self.store.error() {
            Some(error) => vec![Problem::file(error)],
            None => self.store.read(|file| file.problems().to_vec()),
        }
    }

    /// Adds or changes a command.
    ///
    /// # Errors
    ///
    /// What [`WindowLayoutsFile::save_command`] refuses, or a file that cannot be saved.
    pub fn save_command(&self, fields: &CommandFields) -> Result<CustomCommand, StoreError> {
        self.store.edit(|file| file.save_command(fields))
    }

    /// Adds or changes a layout.
    ///
    /// # Errors
    ///
    /// What [`WindowLayoutsFile::save_layout`] refuses, or a file that cannot be saved.
    pub fn save_layout(&self, fields: &LayoutFields) -> Result<WindowLayout, StoreError> {
        self.store.edit(|file| file.save_layout(fields))
    }

    /// Deletes command `id`.
    ///
    /// # Errors
    ///
    /// An unknown `id`, or a file that cannot be saved.
    pub fn remove_command(&self, id: &str) -> Result<(), StoreError> {
        self.store.edit(|file| file.remove_command(id))
    }

    /// Deletes layout `id`.
    ///
    /// # Errors
    ///
    /// An unknown `id`, or a file that cannot be saved.
    pub fn remove_layout(&self, id: &str) -> Result<(), StoreError> {
        self.store.edit(|file| file.remove_layout(id))
    }

    /// Runs a custom command on the window that was in front when the bar opened.
    ///
    /// # Errors
    ///
    /// When no window was in front.
    pub fn run_command(&self, command: &CustomCommand) -> Result<Outcome, ActionError> {
        let command = command.clone();
        self.manager
            .run_with("window-command", move |manager, window| {
                let state = manager.system().state(window)?;
                let displays = manager.system().displays()?;
                let gap = command
                    .gap
                    .map_or_else(|| manager.gap(), |gap| i32::try_from(gap).unwrap_or(0));
                let index = choose_display(command.display, state.frame, &displays)?;
                let frame = place(command.placement, state.frame, &displays[index], gap);
                manager.move_window(window, state.frame, frame)
            })
    }

    /// Arranges the windows of `layout`, opening what is not open, on a worker thread with
    /// the bar hidden. Problems show in the HUD.
    pub fn run_layout(self: &Arc<Self>, layout: &WindowLayout) -> Outcome {
        self.manager.host().hide_bar();
        let custom = Arc::clone(self);
        let layout = layout.clone();
        spawn("window-layout", move || {
            std::thread::sleep(super::FOCUS_RETURN_DELAY);
            if let Err(Failure(message)) = custom.arrange(&layout) {
                custom.manager.host().show_failure(&message);
            }
        });
        ActionOutcome::Close.into()
    }

    /// Arranges the windows of `layout`. Blocks until every window is placed or the wait
    /// for windows ran out. Fails with a message for the HUD when a slot got no window.
    pub(crate) fn arrange(&self, layout: &WindowLayout) -> Result<(), Failure> {
        let system = self.manager.system();
        let before = system.windows()?;
        let apps: Vec<Option<AppEntry>> = layout
            .slots
            .iter()
            .map(|slot| match &slot.target {
                SlotTarget::App(app) => self.manager.host().find_app(app),
                _ => None,
            })
            .collect();
        let mut search = Search {
            slots: &layout.slots,
            apps: &apps,
            known: before.iter().map(|window| window.id).collect(),
            used: HashSet::new(),
            found: vec![None; layout.slots.len()],
            problems: Vec::new(),
        };

        // Windows already open, then the others are opened and waited for.
        for (index, (slot, app)) in layout.slots.iter().zip(&apps).enumerate() {
            search.take(index, before.iter(), |window| {
                self.matches(slot, app.as_ref(), window, false)
            });
        }
        let waiting: Vec<usize> = (0..layout.slots.len())
            .filter(|&index| search.found[index].is_none())
            .filter(
                |&index| match self.open(&layout.slots[index], apps[index].as_ref()) {
                    Ok(()) => true,
                    Err(message) => {
                        search.problems.push(message);
                        false
                    }
                },
            )
            .collect();
        self.wait_for_windows(&mut search, waiting);

        // Place them, then bring them forward so the first slot ends up in front.
        let displays = system.displays()?;
        let gap = self.manager.gap();
        for (slot, window) in layout.slots.iter().zip(&search.found) {
            let Some(window) = *window else { continue };
            let placed = system
                .state(window)
                .map_err(Failure::from)
                .and_then(|state| {
                    // A layout made with another display attached still arranges its
                    // windows: on the primary display.
                    let index = choose_display(slot.display, state.frame, &displays).unwrap_or(0);
                    let frame = place(slot.placement, state.frame, &displays[index], gap);
                    self.manager.move_window(window, state.frame, frame)
                });
            if let Err(Failure(message)) = placed {
                search.problems.push(message);
            }
        }
        for window in search.found.iter().rev().flatten() {
            if let Err(error) = system.focus(*window) {
                log::debug!("could not bring window {window} forward: {error}");
            }
        }
        let mut problems = search.problems;
        match problems.len() {
            0 => Ok(()),
            1 => Err(Failure(problems.remove(0))),
            count => {
                log::warn!("layout “{}”: {}", layout.name, problems.join("; "));
                Err(Failure(format!(
                    "{count} Windows of “{}” Could Not Be Arranged",
                    layout.name
                )))
            }
        }
    }

    /// Waits for the windows of the slots in `waiting`, which Spellbar opened: new windows
    /// that match them, or, for a file or URL that opened no new window once the system
    /// settled, the window in front (a browser loads a link in a window that was open).
    fn wait_for_windows(&self, search: &mut Search<'_>, mut waiting: Vec<usize>) {
        let system = self.manager.system();
        let started = Instant::now();
        let mut settled = false;
        while !waiting.is_empty() && started.elapsed() < self.timing.launch {
            std::thread::sleep(self.timing.poll);
            let windows = system.windows().unwrap_or_default();
            let fresh: Vec<&WindowInfo> = windows
                .iter()
                .filter(|window| !search.known.contains(&window.id))
                .collect();
            let (slots, apps) = (search.slots, search.apps);
            waiting.retain(|&index| {
                !search.take(index, fresh.iter().copied(), |window| {
                    self.matches(&slots[index], apps[index].as_ref(), window, true)
                })
            });
            if !settled && started.elapsed() >= self.timing.settle {
                settled = true;
                let position = waiting.iter().position(|&index| {
                    let slot = &search.slots[index];
                    slot.title.is_none() && !matches!(slot.target, SlotTarget::App(_))
                });
                if let (Some(position), Ok(Some(front))) = (position, system.front_window())
                    && !search.used.contains(&front)
                {
                    let index = waiting.remove(position);
                    log::debug!("slot {index} opened no new window; taking the one in front");
                    search.used.insert(front);
                    search.found[index] = Some(front);
                }
            }
        }
        for index in waiting {
            search.problems.push(format!(
                "{} Did Not Open a Window",
                self.target_name(&search.slots[index], search.apps[index].as_ref())
            ));
        }
    }

    /// Whether `window` is one the slot wants. Windows of files and URLs are known by their
    /// title, or, when `fresh` (they appeared after Spellbar opened the slot), by any title.
    fn matches(
        &self,
        slot: &Slot,
        app: Option<&AppEntry>,
        window: &WindowInfo,
        fresh: bool,
    ) -> bool {
        let title = window.title.to_lowercase();
        if let Some(wanted) = &slot.title
            && !title.contains(&wanted.to_lowercase())
        {
            return false;
        }
        match &slot.target {
            SlotTarget::App(name) => {
                app.is_some_and(|entry| is_installed_app(entry, &window.app))
                    || window.app.id.eq_ignore_ascii_case(name)
                    || window.app.name.eq_ignore_ascii_case(name)
                    || window
                        .app
                        .instance
                        .as_deref()
                        .is_some_and(|instance| instance.eq_ignore_ascii_case(name))
            }
            SlotTarget::File(path) => {
                if fresh || slot.title.is_some() {
                    return true;
                }
                // A window already open shows the file when its title names it.
                self.expand(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| title.contains(&name.to_lowercase()))
            }
            SlotTarget::Url(_) => fresh || slot.title.is_some(),
        }
    }

    /// Opens what the slot names.
    fn open(&self, slot: &Slot, app: Option<&AppEntry>) -> Result<(), String> {
        let host = self.manager.host();
        let opened = match &slot.target {
            SlotTarget::App(name) => {
                let app = app.ok_or_else(|| format!("“{name}” Is Not Installed"))?;
                host.launch_app(app)
            }
            SlotTarget::File(path) => {
                let path = self.expand(path);
                if !path.exists() {
                    return Err(format!("“{}” Was Not Found", path.display()));
                }
                host.open_path(&path)
            }
            SlotTarget::Url(url) => host.open_url(url),
        };
        opened.map_err(|error| {
            log::warn!("could not open {:?}: {error}", slot.target);
            format!("Could Not Open {}", self.target_name(slot, app))
        })
    }

    /// A short name for what a slot shows, for messages.
    fn target_name(&self, slot: &Slot, app: Option<&AppEntry>) -> String {
        match &slot.target {
            SlotTarget::App(name) => app.map_or_else(|| name.clone(), |app| app.name.clone()),
            SlotTarget::File(path) => self
                .expand(path)
                .file_name()
                .map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned()),
            SlotTarget::Url(url) => url.clone(),
        }
    }

    fn expand(&self, path: &str) -> PathBuf {
        match (path.strip_prefix('~'), &self.home) {
            (Some(""), Some(home)) => home.clone(),
            (Some(rest), Some(home)) if rest.starts_with(['/', '\\']) => home.join(&rest[1..]),
            _ => PathBuf::from(path),
        }
    }

    /// The windows on the current desktop as a layout called `name`: each window's
    /// application, display and region, front most first. Minimized windows and windows on
    /// other desktops are left out.
    ///
    /// # Errors
    ///
    /// When the windows cannot be listed, or none is open.
    pub fn capture(&self, name: &str) -> Result<LayoutFields, String> {
        let system = self.manager.system();
        let windows = system.windows().map_err(|error| Failure::from(error).0)?;
        let displays = system.displays().map_err(|error| Failure::from(error).0)?;
        let gap = self.manager.gap();
        let mut slots = Vec::new();
        for window in windows
            .iter()
            .filter(|window| !window.minimized && window.other_desktop.is_none())
        {
            if slots.len() == file::MAX_SLOTS {
                break;
            }
            let Ok(state) = system.state(window.id) else {
                continue;
            };
            if state.minimized || state.frame.is_empty() {
                continue;
            }
            let Some(index) = display_of(state.frame, &displays) else {
                continue;
            };
            let app = self.manager.host().installed_app(&window.app).map_or_else(
                || window.app.id.clone(),
                |entry| entry.id.as_str().to_owned(),
            );
            if app.is_empty() {
                continue;
            }
            let region = Region::from_frame(state.frame, displays[index].work_area, gap);
            let display = number_of_display(&displays, index)
                .map_or(DisplayChoice::PRIMARY, DisplayChoice::Number);
            // Two windows of one application are told apart by their titles.
            let twin = windows
                .iter()
                .any(|other| other.id != window.id && other.app.id == window.app.id);
            slots.push(SlotFields {
                kind: "app".into(),
                target: app,
                title: if twin {
                    window.title.clone()
                } else {
                    String::new()
                },
                display: display.to_notation(),
                position: String::new(),
                region: RegionFields::from(&region),
            });
        }
        if slots.is_empty() {
            return Err("No Windows to Save".into());
        }
        Ok(LayoutFields {
            id: String::new(),
            name: name.trim().to_owned(),
            slots,
        })
    }

    /// Saves the windows on the current desktop as a new layout.
    fn save_arrangement(&self, name: &str) -> Result<Outcome, ActionError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ActionError::Failed("Name the layout".into()));
        }
        let fields = self.capture(name).map_err(ActionError::Failed)?;
        let count = fields.slots.len();
        let layout = self
            .save_layout(&fields)
            .map_err(|error| ActionError::Failed(error.to_string()))?;
        Ok(ActionOutcome::Toast {
            style: ToastStyle::Success,
            message: format!(
                "Saved “{}” with {count} {}",
                layout.name,
                if count == 1 { "window" } else { "windows" }
            ),
        }
        .into())
    }

    /// The root search items, rebuilt when the file changes.
    fn items(&self) -> Arc<[Item]> {
        let entries = self.store.entries();
        let key = Arc::as_ptr(&entries).cast::<()>() as usize;
        {
            let cached = self.items.read().unwrap_or_else(PoisonError::into_inner);
            if cached.0 == key {
                return Arc::clone(&cached.1);
            }
        }
        let items: Arc<[Item]> = entries.iter().map(item).collect();
        *self.items.write().unwrap_or_else(PoisonError::into_inner) = (key, Arc::clone(&items));
        items
    }

    fn entry(&self, key: &str) -> Option<WindowEntry> {
        let (kind, id) = key.split_once('/')?;
        self.store
            .entries()
            .iter()
            .find(|entry| match (kind, entry) {
                ("command", WindowEntry::Command(command)) => command.id == id,
                ("layout", WindowEntry::Layout(layout)) => layout.id == id,
                _ => false,
            })
            .cloned()
    }

    fn perform(
        self: &Arc<Self>,
        entry: &WindowEntry,
        action: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        match (action, entry) {
            (RUN, WindowEntry::Command(command)) => self.run_command(command),
            (RUN, WindowEntry::Layout(layout)) => Ok(self.run_layout(layout)),
            (EDIT, _) => {
                self.manager.host().open_settings();
                Ok(ActionOutcome::Close.into())
            }
            (DELETE, _) => {
                let (name, what) = match entry {
                    WindowEntry::Command(command) => (&command.name, "Command"),
                    WindowEntry::Layout(layout) => (&layout.name, "Layout"),
                };
                if !context.confirmed {
                    return Ok(ActionOutcome::Confirm {
                        confirmation: Confirmation {
                            title: format!("Delete “{name}”?"),
                            message: Some("It is removed from the window layouts file.".into()),
                            confirm_title: format!("Delete {what}"),
                            destructive: true,
                        },
                    }
                    .into());
                }
                match entry {
                    WindowEntry::Command(command) => self.remove_command(&command.id),
                    WindowEntry::Layout(layout) => self.remove_layout(&layout.id),
                }
                .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(ActionOutcome::Toast {
                    style: ToastStyle::Success,
                    message: format!("Deleted “{name}”"),
                }
                .into())
            }
            (other, _) => Err(ActionError::Unsupported {
                item: entry_key(entry),
                action: other.to_owned(),
            }),
        }
    }
}

/// The windows found for the slots of a layout while it is arranged.
struct Search<'a> {
    slots: &'a [Slot],
    apps: &'a [Option<AppEntry>],
    /// The windows that were open before the layout opened anything.
    known: HashSet<WindowId>,
    /// Windows a slot took.
    used: HashSet<WindowId>,
    /// Each slot's window.
    found: Vec<Option<WindowId>>,
    /// What went wrong, for the HUD.
    problems: Vec<String>,
}

impl Search<'_> {
    /// Gives slot `index` the first of `windows` that no slot took and that `wanted`
    /// accepts. Whether it found one.
    fn take<'w>(
        &mut self,
        index: usize,
        windows: impl IntoIterator<Item = &'w WindowInfo>,
        wanted: impl Fn(&WindowInfo) -> bool,
    ) -> bool {
        let window = windows
            .into_iter()
            .find(|window| !self.used.contains(&window.id) && wanted(window))
            .map(|window| window.id);
        if let Some(window) = window {
            self.used.insert(window);
            self.found[index] = Some(window);
        }
        window.is_some()
    }
}

/// The key of an entry's item: `command/<id>` or `layout/<id>`.
fn entry_key(entry: &WindowEntry) -> String {
    match entry {
        WindowEntry::Command(command) => format!("command/{}", command.id),
        WindowEntry::Layout(layout) => format!("layout/{}", layout.id),
    }
}

fn item(entry: &WindowEntry) -> Item {
    let key = entry_key(entry);
    let (name, subtitle, glyph, run) = match entry {
        WindowEntry::Command(command) => (
            &command.name,
            describe_command(command),
            "app-window",
            "Move Window",
        ),
        WindowEntry::Layout(layout) => (
            &layout.name,
            format!(
                "Window Layout · {} {}",
                layout.slots.len(),
                if layout.slots.len() == 1 {
                    "window"
                } else {
                    "windows"
                }
            ),
            "layout-dashboard",
            "Arrange Windows",
        ),
    };
    let mut item = Item::new(format!("{PROVIDER}:{key}"), name.clone())
        .with_kind(ItemKind::Command)
        .with_icon(Icon::Glyph { name: glyph.into() })
        .with_keywords(["window", "layout", "move", "resize", "tile", "arrange"]);
    item.subtitle = Some(subtitle);
    item.actions = vec![
        ActionSpec::new(RUN, run).with_shortcut("Enter"),
        ActionSpec::new(EDIT, "Edit in Settings").with_shortcut("mod+e"),
        ActionSpec::new(DELETE, "Delete")
            .with_shortcut("ctrl+x")
            .destructive(),
    ];
    item.payload = Some(Arc::from(key.as_str()));
    item
}

/// "Window Management · 60 % × 100 % · Display 2".
fn describe_command(command: &CustomCommand) -> String {
    let placement = match command.placement {
        Placement::Layout(layout) => super::layout_title(layout).unwrap_or("Layout").to_owned(),
        Placement::Region(region) => format!("{} × {}", region.width, region.height),
    };
    let mut text = format!("Window Management · {placement}");
    if command.display != DisplayChoice::Current {
        text.push_str(" · ");
        text.push_str(&command.display.describe());
    }
    text
}

/// The display a command or slot goes to: `choice`, or the one the window is on.
fn choose_display(
    choice: DisplayChoice,
    frame: Rect,
    displays: &[Display],
) -> Result<usize, Failure> {
    match choice {
        DisplayChoice::Current => {
            display_of(frame, displays).ok_or_else(|| Failure("No Display Found".into()))
        }
        DisplayChoice::Number(number) => display_by_number(displays, number)
            .ok_or_else(|| Failure(format!("Display {number} Is Not Connected"))),
    }
}

/// Where `placement` puts a window whose frame is `frame` on `display`.
fn place(placement: Placement, frame: Rect, display: &Display, gap: i32) -> Rect {
    match placement {
        Placement::Layout(layout) => {
            // Layouts that keep the size (Center) or position (Maximize Height) keep the
            // window's size on the other display.
            geometry::place(layout, frame, display.work_area, gap)
        }
        Placement::Region(region) => region.place(display.work_area, gap),
    }
}

/// The commands that manage custom commands and layouts: Save Window Layout and Manage
/// Window Layouts.
pub fn commands(custom: &Arc<CustomWindows>) -> Vec<Command> {
    let save = Arc::clone(custom);
    let manage = Arc::clone(custom);
    vec![
        Command::new(
            "save-window-layout",
            "Save Window Layout",
            move |_: &str, context: &ActionContext| {
                let name = context.arguments.first().map_or("", String::as_str);
                save.save_arrangement(name)
            },
        )
        .with_subtitle("Window Management")
        .with_icon(Icon::Glyph {
            name: "layout-dashboard".into(),
        })
        .with_keywords(&[
            "window",
            "layout",
            "arrangement",
            "workspace",
            "save",
            "capture",
        ])
        .with_argument(ArgumentSpec::text("name", "Layout Name")),
        Command::new(
            "manage-window-layouts",
            "Manage Window Layouts",
            move |_: &str, _: &ActionContext| {
                manage.manager.host().open_settings();
                Ok(ActionOutcome::Close.into())
            },
        )
        .with_subtitle("Window Management")
        .with_icon(Icon::Glyph {
            name: "layout-dashboard".into(),
        })
        .with_keywords(&[
            "window", "layouts", "custom", "commands", "edit", "settings",
        ]),
    ]
}

/// Custom commands and layouts as root search items.
#[derive(Debug)]
pub struct CustomWindowsProvider(Arc<CustomWindows>);

impl CustomWindowsProvider {
    /// Items for `custom`.
    pub fn new(custom: &Arc<CustomWindows>) -> Self {
        Self(Arc::clone(custom))
    }
}

impl Provider for CustomWindowsProvider {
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
        let key = item.payload.as_deref().unwrap_or_else(|| item.id.key());
        let entry = self
            .0
            .entry(key)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        self.0.perform(&entry, action_id, context)
    }
}
