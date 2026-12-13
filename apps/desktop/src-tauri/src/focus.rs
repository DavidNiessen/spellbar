//! Focus sessions in the desktop app (FOCUS-1): the floating focus bar, keeping blocked apps
//! and sites away with the window platform layer, Do Not Disturb, and the presets file.
//!
//! The focus bar is a small window without decorations above other windows (`index.html` as
//! the `focus-bar` view), shown while a session runs, at the top of the screen with the
//! mouse; the user may drag it elsewhere. It shows the goal and the time left, with pause,
//! +5 minutes and end, and grows for a moment when a blocked app or site comes to the front.
//!
//! Do Not Disturb: where the system lets apps change it (GNOME), a session turns it on and
//! the end of the session puts it back as it was. macOS and Windows keep it to themselves.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde::{Deserialize, Serialize};
use spellbar_builtins::focus::rules::{CATEGORIES, FrontWindow};
use spellbar_builtins::focus::{
    Focus, FocusHost, FocusProvider, Nudge, Options, Preset, Session, model,
};
use spellbar_builtins::timers::SystemClock;
use spellbar_config::{FileWatch, UserFile};
use spellbar_core::SearchEngine;
use spellbar_platform::system::automation;
use spellbar_platform::window::{self, WindowId};
use tauri::{AppHandle, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindowBuilder};
use tauri_specta::Event as _;

use crate::error::CommandError;
use crate::notifications::{self, Notice};
use crate::state::AppState;

/// Label of the focus bar window.
pub const LABEL: &str = "focus-bar";
/// The sessions file in the data folder.
const SESSIONS_FILE: &str = "focus.json";
/// The presets file in the config folder.
const PRESETS_FILE: &str = "focus-presets.json";
const WIDTH: f64 = 380.0;
/// Height of the bar alone; a note about a blocked app or site makes it taller.
const HEIGHT: f64 = 56.0;
const MAX_HEIGHT: f64 = 200.0;
/// Distance from the top of the screen.
const TOP: f64 = 14.0;

/// What the focus bar shows.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FocusBarState {
    /// The goal, or "Focus".
    pub goal: String,
    /// The preset's name, when one blocks or allows.
    pub preset: Option<String>,
    /// The planned length, extensions included, in milliseconds.
    pub planned_ms: f64,
    /// Time left now, in milliseconds.
    pub remaining_ms: f64,
    /// When it ends if it keeps running (milliseconds since the Unix epoch); `None` while
    /// paused.
    pub ends_at_ms: Option<f64>,
    /// Paused.
    pub paused: bool,
    /// How often a blocked app or site came to the front.
    pub distractions: u32,
}

/// The session changed: the focus bar shows `state`, or hides when it is `None`.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct FocusChanged {
    /// The session.
    pub state: Option<FocusBarState>,
}

/// A blocked app or site came to the front.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct FocusNudge {
    /// What came to the front and what was done.
    pub nudge: Nudge,
}

/// A built-in category, for the settings page.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct FocusCategory {
    /// Its ID in presets.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The apps it lists.
    pub apps: Vec<String>,
    /// The sites it lists.
    pub sites: Vec<String>,
}

/// The presets and categories, for the settings page.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FocusPresets {
    /// The user's presets.
    pub presets: Vec<Preset>,
    /// The built-in categories.
    pub categories: Vec<FocusCategory>,
    /// Whether this system lets Spellbar turn on Do Not Disturb.
    pub do_not_disturb: bool,
    /// The presets file, to edit by hand.
    pub file: String,
}

/// Focus sessions and the watch of their presets file.
pub struct FocusRuntime {
    /// The sessions.
    pub focus: Arc<Focus>,
    _presets_watch: Option<FileWatch>,
}

impl std::fmt::Debug for FocusRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FocusRuntime").finish_non_exhaustive()
    }
}

/// The options sessions follow, from the settings file.
pub fn options(settings: &spellbar_builtins::general::FocusSettings) -> Options {
    Options {
        blocked_apps: settings.blocked_apps,
        default_minutes: settings.default_minutes,
        default_preset: settings.preset.clone(),
    }
}

/// Reads the sessions and presets, registers the focus commands and starts ticking.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    settings: &spellbar_builtins::general::FocusSettings,
) -> Result<FocusRuntime, Box<dyn std::error::Error>> {
    let sessions = UserFile::new(app.path().app_data_dir()?.join(SESSIONS_FILE));
    let presets = UserFile::new(app.path().app_config_dir()?.join(PRESETS_FILE));
    let host = Arc::new(DesktopHost {
        app: app.clone(),
        focus: OnceLock::new(),
        dnd_before: Mutex::new(None),
    });
    let focus = Focus::new(
        host.clone(),
        Arc::new(SystemClock),
        Some(sessions),
        Some(presets.clone()),
        options(settings),
    );
    let _ = host.focus.set(Arc::downgrade(&focus));
    engine.register(Arc::new(FocusProvider::new(&focus)));
    focus.start_ticking()?;

    let weak = Arc::downgrade(&focus);
    let presets_watch = presets
        .watch(move |_| {
            if let Some(focus) = weak.upgrade() {
                focus.reload_presets();
            }
        })
        .inspect_err(|error| log::warn!("not following the focus presets file: {error}"))
        .ok();

    // A session that ran when the app quit goes on, with its bar.
    if focus.current().is_some() {
        let handle = app.clone();
        let weak = Arc::downgrade(&focus);
        std::thread::spawn(move || {
            if let Some(focus) = weak.upgrade() {
                show_state(&handle, focus.current().as_ref(), focus.now());
            }
        });
    }
    Ok(FocusRuntime {
        focus,
        _presets_watch: presets_watch,
    })
}

/// Carries out what focus sessions ask of the app.
struct DesktopHost {
    app: AppHandle,
    focus: OnceLock<std::sync::Weak<Focus>>,
    /// Whether Do Not Disturb was on before the session turned it on; `None` when the
    /// session did not change it.
    dnd_before: Mutex<Option<bool>>,
}

impl DesktopHost {
    fn now(&self) -> i64 {
        self.focus
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map_or_else(
                || jiff::Timestamp::now().as_millisecond(),
                |focus| focus.now(),
            )
    }

    fn settings(&self) -> spellbar_builtins::general::FocusSettings {
        self.app
            .try_state::<AppState>()
            .map(|state| state.settings().focus)
            .unwrap_or_default()
    }
}

impl FocusHost for DesktopHost {
    fn front(&self) -> Option<FrontWindow> {
        let front = window::front_window().ok().flatten()?;
        let info = window::windows()
            .ok()?
            .into_iter()
            .find(|info| info.id == front)?;
        let browser = spellbar_builtins::browsers::is_browser(&info.app.id, &info.app.name);
        let host = if browser {
            self.app
                .try_state::<AppState>()
                .and_then(|state| state.browsers.front_page_host(&info.title))
        } else {
            None
        };
        Some(FrontWindow {
            window: info.id.raw(),
            app_name: info.app.name,
            app_id: info.app.id,
            instance: info.app.instance,
            path: info.app.path.map(|path| path.display().to_string()),
            title: info.title,
            browser,
            host,
        })
    }

    fn minimize(&self, window: u64) -> Result<(), String> {
        window::minimize(WindowId::from_raw(window)).map_err(|error| error.to_string())
    }

    fn quit(&self, window: u64) -> Result<(), String> {
        window::quit_app(WindowId::from_raw(window)).map_err(|error| error.to_string())
    }

    fn changed(&self, session: Option<&Session>) {
        show_state(&self.app, session, self.now());
    }

    fn nudge(&self, nudge: &Nudge) {
        if !self.settings().focus_bar {
            crate::hud::show(
                &self.app,
                &format!("{} is blocked while you focus", nudge.name),
            );
            return;
        }
        ensure_bar(&self.app);
        if let Err(error) = (FocusNudge {
            nudge: nudge.clone(),
        })
        .emit_to(&self.app, LABEL)
        {
            log::debug!("could not tell the focus bar: {error}");
        }
    }

    fn started(&self, _session: &Session) {
        if !self.settings().do_not_disturb {
            return;
        }
        let before = match automation::do_not_disturb() {
            Ok(on) => on,
            Err(error) => {
                log::debug!("not turning on Do Not Disturb: {error}");
                return;
            }
        };
        if !before {
            match automation::set_do_not_disturb(true) {
                Ok(()) => {
                    *self
                        .dnd_before
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(before);
                }
                Err(error) => log::warn!("could not turn on Do Not Disturb: {error}"),
            }
        }
    }

    fn ended(&self, session: &Session) {
        let before = self
            .dnd_before
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(before) = before
            && let Err(error) = automation::set_do_not_disturb(before)
        {
            log::warn!("could not put Do Not Disturb back: {error}");
        }
        if session.completed {
            let focused = session.focused_ms(self.now());
            let mut body = format!("{} focused", model::describe(focused));
            if session.distractions > 0 {
                body = format!(
                    "{body}, {} distraction{} kept away",
                    session.distractions,
                    if session.distractions == 1 { "" } else { "s" }
                );
            }
            body.push('.');
            notifications::notify(
                &self.app,
                Notice {
                    title: format!("Focus Complete: {}", session.title()),
                    body,
                    sound: true,
                    action: None,
                },
            );
        }
    }

    fn open_settings(&self) {
        crate::settings::open(&self.app, Some("focus"));
    }
}

/// The bar's state for `session` at `now`.
fn bar_state(session: &Session, now: i64) -> FocusBarState {
    #[allow(
        clippy::cast_precision_loss,
        reason = "milliseconds fit a double exactly"
    )]
    FocusBarState {
        goal: session.title(),
        preset: session.preset_name.clone(),
        planned_ms: session.planned_ms as f64,
        remaining_ms: session.remaining_ms(now) as f64,
        ends_at_ms: session.ends_at_ms(now).map(|at| at as f64),
        paused: session.is_paused(),
        distractions: session.distractions,
    }
}

/// Shows the focus bar with `session`, or hides it.
fn show_state(app: &AppHandle, session: Option<&Session>, now: i64) {
    let wanted = app
        .try_state::<AppState>()
        .is_none_or(|state| state.settings().focus.focus_bar);
    let state = session.map(|session| bar_state(session, now));
    match &state {
        Some(_) if wanted => ensure_bar(app),
        _ => {
            if let Some(window) = app.get_webview_window(LABEL) {
                let _ = window.hide();
            }
        }
    }
    if app.get_webview_window(LABEL).is_some()
        && let Err(error) = (FocusChanged { state }).emit_to(app, LABEL)
    {
        log::debug!("could not update the focus bar: {error}");
    }
}

/// Shows the focus bar, creating it at the top of the screen with the mouse first.
fn ensure_bar(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        if !window.is_visible().unwrap_or(false) {
            let _ = window.show();
        }
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if handle.get_webview_window(LABEL).is_some() {
            return;
        }
        let built = WebviewWindowBuilder::new(&handle, LABEL, WebviewUrl::App("index.html".into()))
            .title("Focus")
            .inner_size(WIDTH, HEIGHT)
            // GTK keeps a window that is not resizable at its first size; on Linux the size
            // constraints pin the focus bar instead (see `bar::set_size`).
            .resizable(cfg!(target_os = "linux"))
            .maximizable(false)
            .minimizable(false)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .skip_taskbar(true)
            .focused(false)
            .visible(false)
            .initialization_script(crate::bar::initialization_script(&handle, "focus-bar"))
            .build();
        match built {
            Ok(window) => {
                crate::bar::allow_small(&window);
                crate::bar::set_size(&window, WIDTH, HEIGHT);
                if let Some(monitor) = crate::bar::monitor_with_cursor(&handle) {
                    let scale = monitor.scale_factor();
                    let x = f64::from(monitor.position().x)
                        + (f64::from(monitor.size().width) - WIDTH * scale) / 2.0;
                    let y = f64::from(monitor.position().y) + TOP * scale;
                    let _ = window.set_position(PhysicalPosition::new(x, y));
                }
                let _ = window.show();
            }
            Err(error) => log::error!("could not open the focus bar: {error}"),
        }
    });
}

fn runtime(state: &AppState) -> Result<Arc<Focus>, CommandError> {
    state
        .focus
        .as_ref()
        .map(|runtime| Arc::clone(&runtime.focus))
        .ok_or_else(|| CommandError::Unsupported("Focus sessions are not available".into()))
}

const NOT_RUNNING: &str = "No focus session is running";

/// What the focus bar shows now; `None` when no session runs.
#[tauri::command]
pub async fn focus_state(
    state: State<'_, AppState>,
) -> Result<Option<FocusBarState>, CommandError> {
    let focus = runtime(&state)?;
    let now = focus.now();
    Ok(focus.current().map(|session| bar_state(&session, now)))
}

/// Pauses the session, or resumes it.
#[tauri::command]
pub async fn focus_toggle_pause(state: State<'_, AppState>) -> Result<(), CommandError> {
    runtime(&state)?
        .toggle_pause()
        .map(|_| ())
        .ok_or_else(|| CommandError::NotFound(NOT_RUNNING.into()))
}

/// Adds `minutes` to the session.
#[tauri::command]
pub async fn focus_extend(state: State<'_, AppState>, minutes: u32) -> Result<(), CommandError> {
    runtime(&state)?
        .extend(Some(u64::from(minutes.clamp(1, 120)) * 60_000))
        .map(|_| ())
        .ok_or_else(|| CommandError::NotFound(NOT_RUNNING.into()))
}

/// Ends the session.
#[tauri::command]
pub async fn focus_end(state: State<'_, AppState>) -> Result<(), CommandError> {
    runtime(&state)?
        .end()
        .map(|_| ())
        .ok_or_else(|| CommandError::NotFound(NOT_RUNNING.into()))
}

/// Lets the app `key` through for the rest of the session.
#[tauri::command]
pub async fn focus_allow_app(state: State<'_, AppState>, key: String) -> Result<(), CommandError> {
    runtime(&state)?
        .allow_app(&key)
        .map(|_| ())
        .ok_or_else(|| CommandError::NotFound(NOT_RUNNING.into()))
}

/// Asks the app of `window` (a raw window ID, as nudges carry it) to quit.
#[tauri::command]
pub async fn focus_quit_app(window: String) -> Result<(), CommandError> {
    let id: u64 = window
        .parse()
        .map_err(|_| CommandError::InvalidArgument(format!("not a window: {window}")))?;
    tauri::async_runtime::spawn_blocking(move || window::quit_app(WindowId::from_raw(id)))
        .await
        .map_err(|error| CommandError::Failed(error.to_string()))?
        .map_err(|error| CommandError::Failed(error.to_string()))
}

/// Starts moving the focus bar with the mouse.
#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri passes command arguments by value"
)]
pub fn focus_bar_drag(app: AppHandle) -> Result<(), CommandError> {
    let window = app
        .get_webview_window(LABEL)
        .ok_or_else(|| CommandError::NotFound("the focus bar is closed".into()))?;
    window
        .start_dragging()
        .map_err(|error| CommandError::Failed(error.to_string()))
}

/// Makes the focus bar `height` logical pixels tall, for a note under it.
#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri passes command arguments by value"
)]
pub fn focus_bar_resize(app: AppHandle, height: f64) -> Result<(), CommandError> {
    let window = app
        .get_webview_window(LABEL)
        .ok_or_else(|| CommandError::NotFound("the focus bar is closed".into()))?;
    let height = if height.is_finite() {
        height.clamp(HEIGHT, MAX_HEIGHT)
    } else {
        HEIGHT
    };
    crate::bar::set_size(&window, WIDTH, height);
    Ok(())
}

/// The presets and categories, for Settings › Focus.
#[tauri::command]
pub async fn focus_presets(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<FocusPresets, CommandError> {
    let focus = runtime(&state)?;
    let file = app
        .path()
        .app_config_dir()
        .map(|dir| dir.join(PRESETS_FILE).display().to_string())
        .unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || FocusPresets {
        presets: focus.presets().presets,
        categories: CATEGORIES
            .iter()
            .map(|category| FocusCategory {
                id: category.id.into(),
                name: category.name.into(),
                apps: category.apps.iter().map(|app| (*app).to_owned()).collect(),
                sites: category
                    .sites
                    .iter()
                    .map(|(site, _)| (*site).to_owned())
                    .collect(),
            })
            .collect(),
        do_not_disturb: automation::do_not_disturb().is_ok(),
        file,
    })
    .await
    .map_err(|error| CommandError::Failed(error.to_string()))
}

/// Adds `preset` or replaces the one with its ID; the saved preset.
#[tauri::command]
pub async fn focus_save_preset(
    state: State<'_, AppState>,
    preset: Preset,
) -> Result<Preset, CommandError> {
    if preset.name.trim().is_empty() {
        return Err(CommandError::InvalidArgument(
            "Give the preset a name".into(),
        ));
    }
    runtime(&state)?
        .save_preset(preset)
        .map_err(CommandError::Failed)
}

/// Removes preset `id`.
#[tauri::command]
pub async fn focus_remove_preset(
    state: State<'_, AppState>,
    id: String,
) -> Result<(), CommandError> {
    runtime(&state)?
        .remove_preset(&id)
        .map_err(CommandError::Failed)
}

impl FocusRuntime {
    /// Follows changed settings.
    pub fn apply(&self, app: &AppHandle, settings: &spellbar_builtins::general::FocusSettings) {
        self.focus.set_options(options(settings));
        let current = self.focus.current();
        show_state(app, current.as_ref(), self.focus.now());
    }
}
