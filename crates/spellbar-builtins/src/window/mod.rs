//! Window management (WIN-1), the window switcher (WIN-2), custom window commands and
//! multi-app layouts (WIN-3, [`custom`]).
//!
//! Window commands act on the window that was in front when the bar opened: the app calls
//! [`WindowManager::note_front_window`] before it shows the bar, and a command hides the bar,
//! waits for the focus to return to that window's application, and then moves it. Failures
//! (a window that closed, a missing permission, Wayland) show in the HUD, as the bar is gone
//! by then.
//!
//! | Command | Does |
//! | --- | --- |
//! | Left, Right, Top, Bottom Half | Half of the display |
//! | First, Center, Last Third; First, Center, Last Two Thirds | Thirds along the longer side |
//! | Top/Bottom Left/Right Quarter | Quarters |
//! | Top/Bottom Left/Center/Right Sixth | Sixths: three columns and two rows (landscape) |
//! | Maximize, Almost Maximize, Maximize Height | The whole work area, 90 % of it, its height |
//! | Center, Reasonable Size | Centred, at its size or at 60 × 75 % of the work area |
//! | Restore | Back to the frame before the last run of window commands |
//! | Next Display, Previous Display | The same relative place on the neighbouring display |
//! | Toggle Full Screen, Minimize | The system's own full screen mode (not on Windows), minimize |
//! | Switch Windows | Every window of every app, searchable; switch to, minimize, close, quit |
//!
//! The layout math lives in [`spellbar_platform::window::geometry`]; Restore keeps the frame
//! each window had before Spellbar moved it, in memory, for the most recently moved
//! [`HISTORY_CAPACITY`] windows.
//!
//! Preferences (the gap around windows) come in a [`WindowPreferences`] that the app feeds
//! from the settings file through [`WindowManager::set_preferences`].

pub mod custom;
pub mod menus;
mod switcher;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use spellbar_core::protocol::Icon;
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{ActionContext, ActionError, ActionOutcome, Outcome, SectionKind};
use spellbar_platform::apps::{self, AppEntry, LaunchOptions};
use spellbar_platform::window::geometry::{
    self, Direction, Display, Layout, Rect, SixthPosition, display_of, neighbor_display,
};
use spellbar_platform::window::{
    self as platform, RestoreHistory, WindowApp, WindowId, WindowInfo, WindowState,
};
use spellbar_platform::{Error as PlatformError, Permission};

pub use switcher::WindowSwitcher;

/// Provider ID of the window commands.
const PROVIDER: &str = "window";

/// How long to wait after hiding the bar before acting, so the window's application is in
/// front again and the system has finished hiding the bar.
const FOCUS_RETURN_DELAY: Duration = Duration::from_millis(120);

/// How many windows Restore remembers.
pub const HISTORY_CAPACITY: usize = 128;

/// The user's window management preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WindowPreferences {
    /// Space between windows and between windows and the edges of the work area, in the
    /// units the platform places windows in (physical pixels on Windows and X11, points on
    /// macOS). 0 until the app passes the settings' gap, which is
    /// [`DEFAULT_GAP`](crate::general::DEFAULT_GAP) unless the user chose one.
    pub gap: u32,
}

/// What window management needs from the operating system. [`SystemWindows`] is the real
/// one; tests use their own.
pub trait WindowSystem: Send + Sync {
    /// See [`platform::front_window`].
    fn front_window(&self) -> spellbar_platform::Result<Option<WindowId>>;
    /// See [`platform::windows`].
    fn windows(&self) -> spellbar_platform::Result<Vec<WindowInfo>>;
    /// See [`platform::state`].
    fn state(&self, window: WindowId) -> spellbar_platform::Result<WindowState>;
    /// See [`platform::set_frame`].
    fn set_frame(&self, window: WindowId, frame: Rect) -> spellbar_platform::Result<()>;
    /// See [`platform::displays`].
    fn displays(&self) -> spellbar_platform::Result<Vec<Display>>;
    /// See [`platform::minimize`].
    fn minimize(&self, window: WindowId) -> spellbar_platform::Result<()>;
    /// See [`platform::toggle_fullscreen`].
    fn toggle_fullscreen(&self, window: WindowId) -> spellbar_platform::Result<()>;
    /// See [`platform::close`].
    fn close(&self, window: WindowId) -> spellbar_platform::Result<()>;
    /// See [`platform::focus`].
    fn focus(&self, window: WindowId) -> spellbar_platform::Result<()>;
    /// See [`platform::quit_app`].
    fn quit_app(&self, window: WindowId) -> spellbar_platform::Result<()>;
}

/// The operating system's windows, through [`spellbar_platform::window`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemWindows;

impl WindowSystem for SystemWindows {
    fn front_window(&self) -> spellbar_platform::Result<Option<WindowId>> {
        platform::front_window()
    }

    fn windows(&self) -> spellbar_platform::Result<Vec<WindowInfo>> {
        platform::windows()
    }

    fn state(&self, window: WindowId) -> spellbar_platform::Result<WindowState> {
        platform::state(window)
    }

    fn set_frame(&self, window: WindowId, frame: Rect) -> spellbar_platform::Result<()> {
        platform::set_frame(window, frame)
    }

    fn displays(&self) -> spellbar_platform::Result<Vec<Display>> {
        platform::displays()
    }

    fn minimize(&self, window: WindowId) -> spellbar_platform::Result<()> {
        platform::minimize(window)
    }

    fn toggle_fullscreen(&self, window: WindowId) -> spellbar_platform::Result<()> {
        platform::toggle_fullscreen(window)
    }

    fn close(&self, window: WindowId) -> spellbar_platform::Result<()> {
        platform::close(window)
    }

    fn focus(&self, window: WindowId) -> spellbar_platform::Result<()> {
        platform::focus(window)
    }

    fn quit_app(&self, window: WindowId) -> spellbar_platform::Result<()> {
        platform::quit_app(window)
    }
}

/// What window commands need from the app.
pub trait WindowHost: Send + Sync {
    /// Hides the bar, returning focus to the application that was in front.
    fn hide_bar(&self);
    /// Shows a short message in the HUD, styled as a failure. Window commands report only
    /// failures: success shows in the window itself.
    fn show_failure(&self, message: &str);
    /// How the switcher shows a window's application: the installed application's name
    /// and [`Icon::App`] where [`is_installed_app`] finds it, the platform's name otherwise.
    fn present_app(&self, app: &WindowApp) -> AppLook;
    /// Opens Settings › Window Management, where custom commands and layouts are edited.
    fn open_settings(&self);
    /// The installed application a window belongs to, found with [`is_installed_app`].
    fn installed_app(&self, _app: &WindowApp) -> Option<AppEntry> {
        None
    }
    /// The installed application a layout names: by its ID, or by its name (case ignored).
    fn find_app(&self, _name: &str) -> Option<AppEntry> {
        None
    }
    /// Starts `app`.
    ///
    /// # Errors
    ///
    /// Why it did not start.
    fn launch_app(&self, app: &AppEntry) -> Result<(), String> {
        apps::launch(app, &LaunchOptions::default()).map_err(|error| error.to_string())
    }
    /// Opens a file or folder with its default application.
    ///
    /// # Errors
    ///
    /// Why it did not open.
    fn open_path(&self, path: &Path) -> Result<(), String> {
        spellbar_platform::shell::open_path(path).map_err(|error| error.to_string())
    }
    /// Opens a URL with its default application.
    ///
    /// # Errors
    ///
    /// Why it did not open.
    fn open_url(&self, url: &str) -> Result<(), String> {
        spellbar_platform::shell::open_url(url).map_err(|error| error.to_string())
    }
}

/// How the switcher shows an application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppLook {
    /// Its name.
    pub name: String,
    /// Its icon.
    pub icon: Icon,
}

/// Whether `entry` is the installed application `app` runs. On macOS the bundle identifier
/// is the app ID. On X11 the window's `WM_CLASS` names it the way the desktop entry usually
/// does: the desktop file ID (`org.gnome.Nautilus.desktop`) or its last part, the name, or
/// the executable among the keywords (`xterm`). Start menu entries on Windows do not keep
/// the executable they start, so windows there match by the name the executable gives
/// itself (its file description, such as "Microsoft Edge").
pub fn is_installed_app(entry: &AppEntry, app: &WindowApp) -> bool {
    if entry.id.as_str() == app.id {
        return true;
    }
    let names: Vec<&str> = [
        Some(app.id.as_str()),
        Some(app.name.as_str()),
        app.instance.as_deref(),
    ]
    .into_iter()
    .flatten()
    .chain(
        app.path
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str()),
    )
    .filter(|name| !name.is_empty())
    .collect();
    let id = entry.id.as_str();
    let stem = id.strip_suffix(".desktop").unwrap_or(id);
    let last = stem.rsplit('.').next().unwrap_or(stem);
    names.iter().any(|name| {
        name.eq_ignore_ascii_case(stem)
            || name.eq_ignore_ascii_case(last)
            || name.eq_ignore_ascii_case(&entry.name)
            || entry
                .keywords
                .iter()
                .any(|keyword| name.eq_ignore_ascii_case(keyword))
    })
}

/// What a window command does to the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowAction {
    /// Puts the window into a layout on its display.
    Layout(Layout),
    /// Puts the window back where it was before the last run of window commands.
    Restore,
    /// Moves the window to the next or previous display.
    MoveToDisplay(Direction),
    /// Enters or leaves full screen mode.
    ToggleFullscreen,
    /// Minimizes the window.
    Minimize,
}

/// A command failed in a way the user should hear about, as a HUD message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure(pub(crate) String);

impl From<PlatformError> for Failure {
    fn from(error: PlatformError) -> Self {
        Self(failure_message(&error))
    }
}

/// A HUD message for a platform error.
fn failure_message(error: &PlatformError) -> String {
    match error {
        PlatformError::PermissionDenied(Permission::Accessibility) => {
            "Allow Spellbar in Accessibility Settings".into()
        }
        PlatformError::WindowNotFound => "The Window Has Closed".into(),
        PlatformError::Unsupported(reason) => {
            log::info!("window management unavailable: {reason}");
            "Window Management Is Not Available Here".into()
        }
        other => {
            log::warn!("window command failed: {other}");
            "Could Not Manage the Window".into()
        }
    }
}

/// Window commands and the switcher, sharing the window that was in front and the restore
/// history.
pub struct WindowManager {
    system: Arc<dyn WindowSystem>,
    host: Arc<dyn WindowHost>,
    preferences: RwLock<WindowPreferences>,
    history: Mutex<RestoreHistory<WindowId>>,
    target: Mutex<Option<WindowId>>,
    front_listeners: RwLock<Vec<Box<dyn Fn() + Send + Sync>>>,
}

impl std::fmt::Debug for WindowManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowManager")
            .field("preferences", &self.preferences())
            .field("target", &self.target())
            .finish_non_exhaustive()
    }
}

impl WindowManager {
    /// Window management over `system`, reporting through `host`.
    pub fn new(system: Arc<dyn WindowSystem>, host: Arc<dyn WindowHost>) -> Arc<Self> {
        Arc::new(Self {
            system,
            host,
            preferences: RwLock::new(WindowPreferences::default()),
            history: Mutex::new(RestoreHistory::new(HISTORY_CAPACITY)),
            target: Mutex::new(None),
            front_listeners: RwLock::new(Vec::new()),
        })
    }

    /// The current preferences.
    pub fn preferences(&self) -> WindowPreferences {
        *self
            .preferences
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the preferences; commands use them from their next run.
    pub fn set_preferences(&self, preferences: WindowPreferences) {
        *self
            .preferences
            .write()
            .unwrap_or_else(PoisonError::into_inner) = preferences;
    }

    /// Remembers the window in front as the one window commands act on. Call it right before
    /// the bar shows, while another application is still in front.
    pub fn note_front_window(&self) {
        let front = self
            .system
            .front_window()
            .inspect_err(|error| log::debug!("no window in front: {error}"))
            .ok()
            .flatten();
        log::debug!("window in front: {front:?}");
        *self.target.lock().unwrap_or_else(PoisonError::into_inner) = front;
        for listener in self
            .front_listeners
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            listener();
        }
    }

    /// Calls `listener` each time [`WindowManager::note_front_window`] noted the window in
    /// front. It runs on the thread that opens the bar: it must return at once.
    pub fn on_front_window(&self, listener: impl Fn() + Send + Sync + 'static) {
        self.front_listeners
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Box::new(listener));
    }

    /// The window commands act on, if one was in front when the bar opened.
    pub fn target(&self) -> Option<WindowId> {
        *self.target.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs a window command: hides the bar, waits for the focus to return and acts on the
    /// window that was in front, on a worker thread. Fails right away, with the bar still
    /// open, when no window was in front.
    pub fn run(self: &Arc<Self>, action: WindowAction) -> Result<Outcome, ActionError> {
        self.run_with("window-command", move |manager, window| {
            manager.apply(window, action)
        })
    }

    /// Runs `work` on the window that was in front, like [`WindowManager::run`] runs a
    /// command: with the bar hidden, on a thread called `name`, failures in the HUD.
    pub(crate) fn run_with(
        self: &Arc<Self>,
        name: &str,
        work: impl FnOnce(&Self, WindowId) -> Result<(), Failure> + Send + 'static,
    ) -> Result<Outcome, ActionError> {
        let Some(window) = self.target() else {
            return Err(ActionError::Failed(
                "No window was in front when Spellbar opened".into(),
            ));
        };
        self.host.hide_bar();
        let manager = Arc::clone(self);
        spawn(name, move || {
            std::thread::sleep(FOCUS_RETURN_DELAY);
            if let Err(Failure(message)) = work(&manager, window) {
                manager.host.show_failure(&message);
            }
        });
        Ok(ActionOutcome::Close.into())
    }

    /// Carries out `action` on `window`. Blocks.
    fn apply(&self, window: WindowId, action: WindowAction) -> Result<(), Failure> {
        match action {
            WindowAction::Minimize => Ok(self.system.minimize(window)?),
            WindowAction::ToggleFullscreen => Ok(self.system.toggle_fullscreen(window)?),
            WindowAction::Layout(layout) => {
                let state = self.system.state(window)?;
                let displays = self.system.displays()?;
                let display = display_of(state.frame, &displays)
                    .ok_or_else(|| Failure("No Display Found".into()))?;
                let frame =
                    geometry::place(layout, state.frame, displays[display].work_area, self.gap());
                self.move_window(window, state.frame, frame)
            }
            WindowAction::MoveToDisplay(direction) => {
                let state = self.system.state(window)?;
                let displays = self.system.displays()?;
                let from = display_of(state.frame, &displays)
                    .ok_or_else(|| Failure("No Display Found".into()))?;
                let to = neighbor_display(from, &displays, direction)
                    .ok_or_else(|| Failure("There Is No Other Display".into()))?;
                let frame = geometry::move_to_display(
                    state.frame,
                    &displays[from],
                    &displays[to],
                    self.gap(),
                );
                self.move_window(window, state.frame, frame)
            }
            WindowAction::Restore => {
                let original = self
                    .history()
                    .original(&window)
                    .ok_or_else(|| Failure("Nothing to Restore".into()))?;
                self.system.set_frame(window, original)?;
                self.history().forget(&window);
                Ok(())
            }
        }
    }

    pub(crate) fn move_window(
        &self,
        window: WindowId,
        before: Rect,
        frame: Rect,
    ) -> Result<(), Failure> {
        log::debug!("moving window {window} from {before:?} to {frame:?}");
        self.system.set_frame(window, frame)?;
        self.history().record(window, before, frame);
        Ok(())
    }

    pub(crate) fn gap(&self) -> i32 {
        i32::try_from(self.preferences().gap).unwrap_or(i32::MAX)
    }

    fn history(&self) -> std::sync::MutexGuard<'_, RestoreHistory<WindowId>> {
        self.history.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn system(&self) -> &Arc<dyn WindowSystem> {
        &self.system
    }

    pub(crate) fn host(&self) -> &Arc<dyn WindowHost> {
        &self.host
    }
}

/// A window command as root search lists it.
struct Spec {
    name: &'static str,
    title: &'static str,
    keywords: &'static [&'static str],
    glyph: &'static str,
    action: WindowAction,
}

/// The layout commands: name, title, keywords and glyph.
#[rustfmt::skip]
const LAYOUTS: &[(&str, &str, &[&str], &str, Layout)] = &[
    ("left-half", "Left Half", &["half", "split", "snap"], "panel-left", Layout::LeftHalf),
    ("right-half", "Right Half", &["half", "split", "snap"], "panel-right", Layout::RightHalf),
    ("top-half", "Top Half", &["half", "split", "upper"], "panel-top", Layout::TopHalf),
    ("bottom-half", "Bottom Half", &["half", "split", "lower"], "panel-bottom", Layout::BottomHalf),
    ("first-third", "First Third", &["third", "left"], "columns", Layout::FirstThird),
    ("center-third", "Center Third", &["third", "middle"], "columns", Layout::CenterThird),
    ("last-third", "Last Third", &["third", "right"], "columns", Layout::LastThird),
    ("first-two-thirds", "First Two Thirds", &["thirds", "left"], "columns", Layout::FirstTwoThirds),
    ("center-two-thirds", "Center Two Thirds", &["thirds", "middle"], "columns", Layout::CenterTwoThirds),
    ("last-two-thirds", "Last Two Thirds", &["thirds", "right"], "columns", Layout::LastTwoThirds),
    ("top-left-quarter", "Top Left Quarter", &["quarter", "corner"], "grid", Layout::TopLeftQuarter),
    ("top-right-quarter", "Top Right Quarter", &["quarter", "corner"], "grid", Layout::TopRightQuarter),
    ("bottom-left-quarter", "Bottom Left Quarter", &["quarter", "corner"], "grid", Layout::BottomLeftQuarter),
    ("bottom-right-quarter", "Bottom Right Quarter", &["quarter", "corner"], "grid", Layout::BottomRightQuarter),
    ("top-left-sixth", "Top Left Sixth", &["sixth", "grid"], "grid", Layout::Sixth(SixthPosition::TopLeft)),
    ("top-center-sixth", "Top Center Sixth", &["sixth", "grid"], "grid", Layout::Sixth(SixthPosition::TopCenter)),
    ("top-right-sixth", "Top Right Sixth", &["sixth", "grid"], "grid", Layout::Sixth(SixthPosition::TopRight)),
    ("bottom-left-sixth", "Bottom Left Sixth", &["sixth", "grid"], "grid", Layout::Sixth(SixthPosition::BottomLeft)),
    ("bottom-center-sixth", "Bottom Center Sixth", &["sixth", "grid"], "grid", Layout::Sixth(SixthPosition::BottomCenter)),
    ("bottom-right-sixth", "Bottom Right Sixth", &["sixth", "grid"], "grid", Layout::Sixth(SixthPosition::BottomRight)),
    ("maximize", "Maximize", &["fill", "zoom", "full"], "maximize", Layout::Maximize),
    ("almost-maximize", "Almost Maximize", &["fill", "large"], "maximize", Layout::AlmostMaximize),
    ("maximize-height", "Maximize Height", &["tall", "vertical"], "maximize", Layout::MaximizeHeight),
    ("center", "Center", &["centre", "middle"], "scan", Layout::Center),
    ("reasonable-size", "Reasonable Size", &["resize", "medium"], "scan", Layout::ReasonableSize),
];

/// The other window commands: name, title, keywords, glyph and action.
#[rustfmt::skip]
const OTHERS: &[(&str, &str, &[&str], &str, WindowAction)] = &[
    ("restore", "Restore", &["undo", "previous", "back", "unsnap"], "rotate-ccw", WindowAction::Restore),
    ("next-display", "Next Display", &["monitor", "screen", "move"], "monitor", WindowAction::MoveToDisplay(Direction::Next)),
    ("previous-display", "Previous Display", &["monitor", "screen", "move"], "monitor", WindowAction::MoveToDisplay(Direction::Previous)),
    ("toggle-fullscreen", "Toggle Full Screen", &["fullscreen", "full", "screen"], "fullscreen", WindowAction::ToggleFullscreen),
    ("minimize", "Minimize", &["hide", "iconify", "dock"], "minimize", WindowAction::Minimize),
];

/// The built-in layout a custom command or layout slot names as its `position`, by the
/// name of its command (`left-half`, `top-right-sixth`).
pub fn layout_by_name(name: &str) -> Option<Layout> {
    LAYOUTS
        .iter()
        .find(|(layout_name, ..)| layout_name.eq_ignore_ascii_case(name.trim()))
        .map(|&(.., layout)| layout)
}

/// The name [`layout_by_name`] knows `layout` by.
pub fn layout_name(layout: Layout) -> Option<&'static str> {
    LAYOUTS
        .iter()
        .find(|(.., other)| *other == layout)
        .map(|&(name, ..)| name)
}

/// The title of the command of `layout`, such as "Left Half".
pub fn layout_title(layout: Layout) -> Option<&'static str> {
    LAYOUTS
        .iter()
        .find(|(.., other)| *other == layout)
        .map(|&(_, title, ..)| title)
}

/// Every built-in position a custom command or layout slot can name: name and title.
pub fn positions() -> impl Iterator<Item = (&'static str, &'static str)> {
    LAYOUTS.iter().map(|&(name, title, ..)| (name, title))
}

/// Every window command this platform supports, in the order they are listed.
fn specs() -> impl Iterator<Item = Spec> {
    let layouts = LAYOUTS
        .iter()
        .map(|&(name, title, keywords, glyph, layout)| Spec {
            name,
            title,
            keywords,
            glyph,
            action: WindowAction::Layout(layout),
        });
    let others = OTHERS
        .iter()
        .filter(|(_, _, _, _, action)| {
            platform::FULLSCREEN_SUPPORTED || *action != WindowAction::ToggleFullscreen
        })
        .map(|&(name, title, keywords, glyph, action)| Spec {
            name,
            title,
            keywords,
            glyph,
            action,
        });
    layouts.chain(others)
}

/// Words every window command is found by.
const COMMON_KEYWORDS: &[&str] = &["window", "move", "resize", "tile"];

/// The window commands and Switch Windows, followed by `extra` commands of window
/// management, such as those of [`custom`] and menu search.
pub fn commands(
    manager: &Arc<WindowManager>,
    extra: impl IntoIterator<Item = Command>,
) -> CommandsProvider {
    let mut commands: Vec<Command> = specs()
        .map(|spec| {
            let manager = Arc::clone(manager);
            let action = spec.action;
            Command::new(spec.name, spec.title, move |_: &str, _: &ActionContext| {
                manager.run(action)
            })
            .with_subtitle("Window Management")
            .with_icon(Icon::Glyph {
                name: spec.glyph.into(),
            })
            .with_keywords(COMMON_KEYWORDS)
            .with_keywords(spec.keywords)
        })
        .collect();
    let manager = Arc::clone(manager);
    commands.push(
        Command::new(
            "switch-windows",
            "Switch Windows",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(WindowSwitcher::new(Arc::clone(
                    &manager,
                )))))
            },
        )
        .with_subtitle("Window Management")
        .with_icon(Icon::Glyph {
            name: "layers".into(),
        })
        .with_keywords(&[
            "window",
            "windows",
            "switcher",
            "focus",
            "desktop",
            "workspace",
        ]),
    );
    commands.extend(extra);
    CommandsProvider::new(PROVIDER, SectionKind::Commands, commands)
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(work) {
        log::error!("could not start {name}: {error}");
    }
}
