//! The settings window (SET-1) and the settings file behind it (SET-3).
//!
//! The window is a normal, decorated window created on first use and destroyed when closed;
//! only one exists. It edits the files in the config folder through the typed commands in
//! [`ipc`], and every change to `settings.toml`, from the window or by hand, is applied to
//! the running app by [`apply`] and announced with [`SettingsChanged`].

mod apply;
pub mod ipc;
pub mod library;
mod placement;

use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use spellbar_builtins::general::{Override, Problem, Settings, SettingsFile};
use spellbar_config::{ConfigStore, FileWatch, UserFile};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_specta::Event as _;

pub use apply::apply;

/// Saves where the settings window is, if it is open; for quitting, which closes it without
/// a close request.
pub fn remember_placement(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        placement::save(&window);
    }
}

/// Window label of the settings window.
pub const LABEL: &str = "settings";
/// Name of the settings file in the app's config folder.
pub const SETTINGS_FILE: &str = "settings.toml";
/// Logical size of a new settings window.
const WIDTH: f64 = 900.0;
const HEIGHT: f64 = 640.0;
/// Smallest size the window can be made.
const MIN_WIDTH: f64 = 720.0;
const MIN_HEIGHT: f64 = 480.0;

/// The pages of the window, as links and the command line name them.
pub const PAGES: &[&str] = &[
    "general",
    "appearance",
    "commands",
    "fallbacks",
    "clipboard",
    "files",
    "browsers",
    "developer",
    "contacts-calendar",
    "window-management",
    "notes",
    "focus",
    "snippets",
    "quicklinks",
    "scripts",
    "workflows",
    "ai",
    "extensions",
    "store",
    "privacy",
    "sync",
    "advanced",
    "about",
];

/// The settings file as the window shows it.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsState {
    /// The settings, with defaults where the file has none or a wrong value.
    pub settings: Settings,
    /// Settings the file has problems with, by key.
    pub problems: Vec<Problem>,
    /// Why the file cannot be read at all, such as a TOML syntax error. The settings read
    /// last stay in use and changes are refused until it is fixed.
    pub error: Option<String>,
    /// The file's path.
    pub path: String,
    /// The system whose `[os.<os>.<table>]` overrides apply: `macos`, `windows` or `linux`
    /// (SET-3).
    pub os: String,
    /// This computer's name in `[machine.<name>.<table>]`, when it has one (SET-4).
    pub machine: Option<String>,
    /// The tables kept for this computer (`[machine.<name>.<table>]`).
    pub pinned: Vec<String>,
    /// Settings whose value here comes from a table for this computer or system.
    pub overrides: Vec<Override>,
}

/// `settings.toml` changed, from the window or by hand. Sent to every window: the bar and
/// the HUD follow the appearance, the settings window shows the new values.
#[derive(Debug, Clone, Serialize, specta::Type, tauri_specta::Event)]
pub struct SettingsChanged(pub SettingsState);

/// `commands.toml` or the list of items changed: the settings window lists them again.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct CommandsChanged;

/// Ask the open settings window to show a page.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct ShowSettingsPage {
    /// The page, one of [`PAGES`].
    pub page: String,
    /// A row of the page to scroll to and focus, by its anchor (as settings search does),
    /// such as `plugin-acme.weather` in Extensions.
    pub row: Option<String>,
}

/// The settings file as the app runs it. Dropping it stops following the file.
pub struct SettingsRuntime {
    /// The file, kept in step with the disk.
    pub store: Arc<ConfigStore<SettingsFile>>,
    /// The settings last applied, to apply only what changed.
    applied: Mutex<Option<Settings>>,
    _watch: Option<FileWatch>,
}

impl std::fmt::Debug for SettingsRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsRuntime")
            .field("path", &self.store.path())
            .finish_non_exhaustive()
    }
}

impl SettingsRuntime {
    /// Opens the settings file in `dir` and follows it. Changes are applied once
    /// [`SettingsRuntime::listen`] is called.
    pub fn open(dir: &std::path::Path) -> Self {
        let store = Arc::new(ConfigStore::<SettingsFile>::open(UserFile::new(
            dir.join(SETTINGS_FILE),
        )));
        // Before anything else logs, so the file's level applies from the start.
        log::set_max_level(store.read(|file| file.settings().advanced.log_level.filter()));
        let watch = store
            .watch()
            .inspect_err(|error| log::warn!("not watching the settings file: {error}"))
            .ok();
        Self {
            store,
            applied: Mutex::new(None),
            _watch: watch,
        }
    }

    /// The settings, with defaults where the file has none or a wrong value.
    pub fn settings(&self) -> Settings {
        self.store.read(|file| file.settings().clone())
    }

    /// The file as the window shows it.
    pub fn state(&self) -> SettingsState {
        let (settings, problems, os, pinned, overrides) = self.store.read(|file| {
            (
                file.settings().clone(),
                file.problems().to_vec(),
                file.os(),
                file.pinned(),
                file.overrides().to_vec(),
            )
        });
        SettingsState {
            settings,
            problems,
            error: self.store.error(),
            path: self.store.path().display().to_string(),
            os: os.to_owned(),
            machine: spellbar_builtins::general::machine().map(str::to_owned),
            pinned,
            overrides,
        }
    }

    /// Applies every change of the file to the running app from now on.
    pub fn listen(&self, app: &AppHandle) {
        let app = app.clone();
        self.store.on_change(move || apply(&app));
    }

    /// Remembers `settings` as applied; returns the ones applied before.
    fn swap_applied(&self, settings: Settings) -> Option<Settings> {
        self.applied
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(settings)
    }
}

/// Writes `change` to the settings file, as the settings window would; the change is applied
/// like any other edit of the file.
pub fn change(
    app: &AppHandle,
    change: &spellbar_builtins::general::SettingChange,
) -> Result<(), String> {
    let state = app
        .try_state::<crate::state::AppState>()
        .ok_or("The app is not running yet")?;
    state
        .settings_runtime()
        .store
        .edit(|file| file.apply(change))
        .map_err(|error| error.to_string())
}

/// Shows the settings window at `page` (or where it was), creating it if needed. Must not
/// run on the main thread on Windows, where creating a window there waits for itself; the
/// commands and handlers that call it run elsewhere.
pub fn open(app: &AppHandle, page: Option<&str>) {
    open_at(app, page, None);
}

/// Opens the settings window at `page`, scrolled to `row` (a row's anchor, such as
/// `plugin-acme.weather` on the Extensions page).
pub fn open_at(app: &AppHandle, page: Option<&str>, row: Option<&str>) {
    let page = page.filter(|page| PAGES.contains(page));
    let row = row.filter(|_| page.is_some());
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        if let Some(page) = page
            && let Err(error) = (ShowSettingsPage {
                page: page.to_owned(),
                row: row.map(str::to_owned),
            })
            .emit_to(app, LABEL)
        {
            log::warn!("could not switch the settings page: {error}");
        }
        return;
    }
    crate::bar::hide(app);
    if let Err(error) = create(app, page, row) {
        log::error!("could not open the settings window: {error}");
        crate::hud::show_failure(app, "Could Not Open Settings");
    }
}

fn create(app: &AppHandle, page: Option<&str>, row: Option<&str>) -> tauri::Result<()> {
    let extra = serde_json::json!({ "page": page, "row": row });
    let mut builder =
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("settings.html".into()))
            .title("Spellbar Settings")
            .inner_size(WIDTH, HEIGHT)
            .min_inner_size(MIN_WIDTH, MIN_HEIGHT)
            .resizable(true)
            .decorations(true)
            .center()
            .focused(true)
            .initialization_script(crate::bar::initialization_script_with(
                app, "settings", &extra,
            ));
    // A dark window would flash white while the page loads.
    let dark = app
        .try_state::<crate::state::AppState>()
        .is_some_and(|state| {
            state.settings().appearance.theme == spellbar_builtins::general::Theme::Dark
        });
    if dark {
        builder = builder.background_color(tauri::webview::Color(30, 30, 34, 255));
    }
    if let Some(saved) = placement::load(app) {
        builder = saved.apply(builder);
    }
    let window = builder.build()?;

    // The app has no Dock icon while only the bar is open; a settings window needs one to be
    // found again behind other windows.
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);

    let handle = app.clone();
    let tracked = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { .. } => placement::save(&tracked),
        WindowEvent::Destroyed => {
            crate::onboarding::hide_from_dock_unless_open(&handle, LABEL);
        }
        _ => {}
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::PAGES;

    /// Links and the command line accept the pages the window has, and only those.
    #[test]
    fn pages_match_the_window() {
        let catalog = include_str!("../../../src/settings/catalog.ts");
        let start = catalog.find("export type PageId").expect("PageId");
        let end = start + catalog[start..].find(';').expect("end of PageId");
        let ids: Vec<&str> = catalog[start..end].split('"').skip(1).step_by(2).collect();
        assert_eq!(ids, PAGES);
    }
}
