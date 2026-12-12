//! The tray (menu bar) icon: a way to reach Glinto and its settings with the mouse, and to
//! quit it. The user can hide it in the settings.

use tauri::AppHandle;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;

/// ID of the tray icon.
const ID: &str = "main";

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

/// The menu, with the bar's current hotkey next to "Open Glinto".
fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let hotkey = crate::bar::hotkey();
    let open = MenuItem::with_id(app, "open", "Open Glinto", true, hotkey.as_deref())?;
    let settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Glinto", true, None::<&str>)?;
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
        .tooltip("Glinto")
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
    builder.build(app)?;
    Ok(())
}
