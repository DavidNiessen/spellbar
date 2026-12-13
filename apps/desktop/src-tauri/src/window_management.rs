//! Window management in the desktop app: the window commands, the switcher, custom commands
//! and layouts (WIN-3) and menu search (MENU-1), wired to the bar, the HUD, the installed
//! applications and the window layouts file.

use std::sync::Arc;

use serde::Serialize;
use spellbar_builtins::window::custom::{
    CommandFields, CustomWindows, CustomWindowsProvider, LayoutFields, Problem, WindowLayoutStore,
};
use spellbar_builtins::window::menus::{MenuItemsProvider, MenuSearch, SystemMenus};
use spellbar_builtins::window::{
    AppLook, SystemWindows, WindowHost, WindowManager, is_installed_app, positions,
};
use spellbar_config::{FileWatch, UserFile};
use spellbar_core::providers::ApplicationsProvider;
use spellbar_core::{Icon, SearchEngine};
use spellbar_platform::apps::AppEntry;
use spellbar_platform::window::WindowApp;
use spellbar_platform::window::region::display_numbers;
use tauri::{AppHandle, Manager, State};

use crate::error::CommandError;
use crate::state::AppState;
use crate::{bar, hud};

/// Name of the window layouts file in the app's config folder.
pub const LAYOUTS_FILE: &str = "window-layouts.toml";

/// Window management as the app runs it. Dropping it stops following the layouts file.
pub struct WindowRuntime {
    /// Window commands and the switcher; told about the window in front when the bar opens.
    pub manager: Arc<WindowManager>,
    /// Custom commands and layouts; `None` when the config folder could not be found.
    pub custom: Option<Arc<CustomWindows>>,
    /// Menu search, and the menu items of the app in front in root search when the settings
    /// ask for them.
    pub menus: Arc<MenuSearch>,
    _layouts_watch: Option<FileWatch>,
}

impl std::fmt::Debug for WindowRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowRuntime").finish_non_exhaustive()
    }
}

/// Registers the window commands, custom commands and layouts. The manager must hear about
/// every opening of the bar through [`WindowManager::note_front_window`].
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    apps: Arc<ApplicationsProvider>,
) -> WindowRuntime {
    let host = Arc::new(DesktopHost {
        app: app.clone(),
        apps,
    });
    let manager = WindowManager::new(Arc::new(SystemWindows), host);
    let store = app
        .path()
        .app_config_dir()
        .map(|dir| {
            Arc::new(WindowLayoutStore::open(UserFile::new(
                dir.join(LAYOUTS_FILE),
            )))
        })
        .inspect_err(|error| log::error!("window layouts are unavailable: {error}"))
        .ok();
    let layouts_watch = store.as_ref().and_then(|store| {
        store
            .watch()
            .inspect_err(|error| log::warn!("not watching the window layouts file: {error}"))
            .ok()
    });
    let custom = store.map(|store| CustomWindows::new(store, Arc::clone(&manager)));
    let menus = MenuSearch::new(Arc::clone(&manager), Arc::new(SystemMenus));
    menus.follow_front_window();
    engine.register(Arc::new(MenuItemsProvider::new(&menus)));
    let mut extra = spellbar_builtins::window::menus::commands(&menus);
    if let Some(custom) = &custom {
        engine.register(Arc::new(CustomWindowsProvider::new(custom)));
        extra.extend(spellbar_builtins::window::custom::commands(custom));
        let app = app.clone();
        custom
            .store()
            .on_change(move || crate::settings::ipc::commands_changed(&app));
    }
    engine.register(Arc::new(spellbar_builtins::window::commands(
        &manager, extra,
    )));
    WindowRuntime {
        manager,
        custom,
        menus,
        _layouts_watch: layouts_watch,
    }
}

/// Carries out what window commands ask of the app.
struct DesktopHost {
    app: AppHandle,
    apps: Arc<ApplicationsProvider>,
}

impl WindowHost for DesktopHost {
    fn hide_bar(&self) {
        bar::hide(&self.app);
    }

    fn show_failure(&self, message: &str) {
        hud::show_failure(&self.app, message);
    }

    fn present_app(&self, app: &WindowApp) -> AppLook {
        if let Some(entry) = self.installed_app(app) {
            return AppLook {
                name: entry.name,
                icon: Icon::App {
                    app_id: entry.id.as_str().to_owned(),
                },
            };
        }
        // The shell draws the icon of an application bundle or executable; on Linux an
        // executable only has the generic icon of its file type.
        let icon = match &app.path {
            Some(path) if !cfg!(target_os = "linux") => Icon::File {
                path: path.to_string_lossy().into_owned(),
            },
            _ => Icon::Glyph { name: "app".into() },
        };
        AppLook {
            name: app.name.clone(),
            icon,
        }
    }

    fn open_settings(&self) {
        crate::settings::open(&self.app, Some("window-management"));
    }

    fn installed_app(&self, app: &WindowApp) -> Option<AppEntry> {
        self.apps
            .entry_by_app_id(&app.id)
            .or_else(|| self.apps.find_entry(|entry| is_installed_app(entry, app)))
    }

    fn find_app(&self, name: &str) -> Option<AppEntry> {
        let name = name.trim();
        self.apps.entry_by_app_id(name).or_else(|| {
            self.apps.find_entry(|entry| {
                entry.name.eq_ignore_ascii_case(name)
                    || entry.id.as_str().eq_ignore_ascii_case(name)
                    || entry
                        .id
                        .as_str()
                        .strip_suffix(".desktop")
                        .is_some_and(|stem| stem.eq_ignore_ascii_case(name))
            })
        })
    }
}

/// A display as the layout editor draws it.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LayoutDisplay {
    /// Its number in layouts: 1 is the primary display.
    pub number: u32,
    /// Its frame in desktop coordinates.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: i32,
    /// Height.
    pub height: i32,
    /// The work area, without menu bars, docks and panels, relative to the frame.
    pub work_x: i32,
    /// Top edge of the work area, relative to the frame.
    pub work_y: i32,
    /// Width of the work area.
    pub work_width: i32,
    /// Height of the work area.
    pub work_height: i32,
}

/// A built-in position a command or slot can name.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct LayoutPosition {
    /// Its name in the file, such as `left-half`.
    pub name: String,
    /// Its title, such as "Left Half".
    pub title: String,
}

/// Custom commands and layouts for Settings › Window Management.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WindowLayouts {
    /// The custom commands.
    pub commands: Vec<CommandFields>,
    /// The layouts.
    pub layouts: Vec<LayoutFields>,
    /// What is wrong in the file.
    pub problems: Vec<Problem>,
    /// The displays attached now; empty where Spellbar cannot see them (Wayland).
    pub displays: Vec<LayoutDisplay>,
    /// The built-in positions.
    pub positions: Vec<LayoutPosition>,
    /// The file, to edit by hand.
    pub file: String,
}

fn custom(state: &AppState) -> Result<Arc<CustomWindows>, CommandError> {
    state
        .windows
        .custom
        .clone()
        .ok_or_else(|| CommandError::Failed("Window layouts are unavailable".into()))
}

/// The displays, numbered as layouts number them.
fn layout_displays() -> Vec<LayoutDisplay> {
    let displays = spellbar_platform::window::displays()
        .inspect_err(|error| log::debug!("no displays for the layout editor: {error}"))
        .unwrap_or_default();
    display_numbers(&displays)
        .into_iter()
        .zip(1..)
        .map(|(index, number)| {
            let display = displays[index];
            LayoutDisplay {
                number,
                x: display.frame.x,
                y: display.frame.y,
                width: display.frame.width,
                height: display.frame.height,
                work_x: display.work_area.x - display.frame.x,
                work_y: display.work_area.y - display.frame.y,
                work_width: display.work_area.width,
                work_height: display.work_area.height,
            }
        })
        .collect()
}

/// The custom commands and layouts, for Settings › Window Management.
#[tauri::command]
pub async fn window_layouts(state: State<'_, AppState>) -> Result<WindowLayouts, CommandError> {
    let custom = custom(&state)?;
    tauri::async_runtime::spawn_blocking(move || WindowLayouts {
        commands: custom.commands().iter().map(CommandFields::from).collect(),
        layouts: custom.layouts().iter().map(LayoutFields::from).collect(),
        problems: custom.problems(),
        displays: layout_displays(),
        positions: positions()
            .map(|(name, title)| LayoutPosition {
                name: name.into(),
                title: title.into(),
            })
            .collect(),
        file: custom.store().path().display().to_string(),
    })
    .await
    .map_err(|error| CommandError::Failed(error.to_string()))
}

/// Adds a custom command, or changes the one with its ID; the saved command.
#[tauri::command]
pub async fn window_save_command(
    state: State<'_, AppState>,
    command: CommandFields,
) -> Result<CommandFields, CommandError> {
    custom(&state)?
        .save_command(&command)
        .map(|command| CommandFields::from(&command))
        .map_err(|error| CommandError::InvalidArgument(error.to_string()))
}

/// Removes custom command `id`.
#[tauri::command]
pub async fn window_remove_command(
    state: State<'_, AppState>,
    id: String,
) -> Result<(), CommandError> {
    custom(&state)?
        .remove_command(&id)
        .map_err(|error| CommandError::Failed(error.to_string()))
}

/// Adds a layout, or changes the one with its ID; the saved layout.
#[tauri::command]
pub async fn window_save_layout(
    state: State<'_, AppState>,
    layout: LayoutFields,
) -> Result<LayoutFields, CommandError> {
    custom(&state)?
        .save_layout(&layout)
        .map(|layout| LayoutFields::from(&layout))
        .map_err(|error| CommandError::InvalidArgument(error.to_string()))
}

/// Removes layout `id`.
#[tauri::command]
pub async fn window_remove_layout(
    state: State<'_, AppState>,
    id: String,
) -> Result<(), CommandError> {
    custom(&state)?
        .remove_layout(&id)
        .map_err(|error| CommandError::Failed(error.to_string()))
}

/// The windows on the current desktop as an unsaved layout called `name`, for the editor's
/// "Use Current Windows".
#[tauri::command]
pub async fn window_capture_layout(
    state: State<'_, AppState>,
    name: String,
) -> Result<LayoutFields, CommandError> {
    let custom = custom(&state)?;
    tauri::async_runtime::spawn_blocking(move || custom.capture(&name))
        .await
        .map_err(|error| CommandError::Failed(error.to_string()))?
        .map_err(CommandError::Failed)
}
