//! The tray (menu bar) icon: a way to reach Spellbar and its settings with the mouse, and to
//! quit it. The user can hide it in the settings.

use std::sync::{Mutex, PoisonError};

use spellbar_builtins::timers::TrayStatus;
use tauri::AppHandle;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;

/// ID of the tray icon.
const ID: &str = "main";
/// The tooltip while no timer runs.
const TOOLTIP: &str = "Spellbar";

/// What running timers show in the tray, kept for a tray icon created later.
static STATUS: Mutex<Option<TrayStatus>> = Mutex::new(None);

/// Shows what timers run (TIMER-1): the time left beside the icon where the platform draws
/// a title (the macOS menu bar, Linux indicators), and every timer in the tooltip where it
/// has one (macOS, Windows).
pub fn set_status(app: &AppHandle, status: Option<&TrayStatus>) {
    *STATUS.lock().unwrap_or_else(PoisonError::into_inner) = status.cloned();
    if let Some(tray) = app.tray_by_id(ID) {
        apply_status(&tray, status);
    }
}

fn apply_status(tray: &tauri::tray::TrayIcon, status: Option<&TrayStatus>) {
    let title = status.map(|status| status.title.as_str());
    let tooltip = status.map_or(TOOLTIP, |status| status.tooltip.as_str());
    if let Err(error) = tray
        .set_title(title)
        .and_then(|()| tray.set_tooltip(Some(tooltip)))
    {
        log::warn!("could not show the timers in the tray: {error}");
    }
}

/// Shows the tray icon with an up-to-date menu, or removes it.
pub fn update(app: &AppHandle, shown: bool) {
    if !shown {
        let _ = app.remove_tray_by_id(ID);
        return;
    }
    let result = match app.tray_by_id(ID) {
        Some(tray) => menu(app).and_then(|menu| tray.set_menu(Some(menu))),
        None => create(app),
    };
    if let Err(error) = result {
        log::warn!("could not show the tray icon: {error}");
    }
}

/// The menu, with the bar's current hotkey next to "Open Spellbar".
fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let hotkey = crate::bar::hotkey();
    let open = MenuItem::with_id(app, "open", "Open Spellbar", true, hotkey.as_deref())?;
    let settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Spellbar", true, None::<&str>)?;
    Menu::with_items(
        app,
        &[
            &open,
            &settings,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )
}

fn create(app: &AppHandle) -> tauri::Result<()> {
    let mut builder = TrayIconBuilder::with_id(ID)
        .tooltip(TOOLTIP)
        .menu(&menu(app)?)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => crate::bar::show(app),
            "settings" => {
                // Not on the main thread: creating a window there can wait for itself.
                let app = app.clone();
                std::thread::spawn(move || crate::settings::open(&app, None));
            }
            "quit" => {
                crate::settings::remember_placement(app);
                app.exit(0);
            }
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    let tray = builder.build(app)?;
    let status = STATUS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    if status.is_some() {
        apply_status(&tray, status.as_ref());
    }
    Ok(())
}
