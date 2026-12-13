//! First-run onboarding (SET-2): a small window that walks a new user through the bar's
//! hotkey, the permissions their system asks for, file search folders, clipboard history and
//! the on-device AI model, then opens the bar.
//!
//! It is shown at the first start on a computer ([`first_run`]), and again from Run Setup
//! Again in the settings, `spellbar://onboarding` and `spellbar onboarding`. Every choice it
//! offers is a setting in `settings.toml`, changed through the settings window's commands, so
//! the two never disagree; the commands here only report what the system allows and finish
//! the run.

pub mod first_run;
pub mod ipc;

use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_specta::Event as _;

/// Window label of the onboarding window.
pub const LABEL: &str = "onboarding";
/// Logical size of the window; it is not resizable.
const WIDTH: f64 = 760.0;
const HEIGHT: f64 = 560.0;
/// Set to start without onboarding, for automated runs of the app.
const SKIP_ENV: &str = "SPELLBAR_SKIP_ONBOARDING";
/// A file in the data folder that only an earlier run of the app has: the database.
const EXISTING_INSTALL_MARKER: &str = crate::state::DATABASE_FILE;

/// The hotkey step is waiting for the user to try the bar's hotkey.
static LISTENING: AtomicBool = AtomicBool::new(false);

/// The bar's hotkey was pressed while the hotkey step waited for it; the bar stayed hidden.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct BarHotkeyPressed {
    /// The hotkey, as canonical text.
    pub hotkey: String,
}

/// Whether onboarding should open at this start. Must run before the app state opens the
/// database, which marks a computer that used Spellbar before.
pub fn due_at_start(app: &AppHandle) -> bool {
    if std::env::var_os(SKIP_ENV).is_some() {
        return false;
    }
    let Ok(data_dir) = app.path().app_data_dir() else {
        return false;
    };
    let version = app.package_info().version.to_string();
    first_run::decide(&data_dir, EXISTING_INSTALL_MARKER, &version) == first_run::Decision::Show
}

/// Records how onboarding ended, unless it is recorded at this version already (a run from
/// the settings closes without changing the record).
fn record(app: &AppHandle, outcome: first_run::Outcome) {
    let Ok(data_dir) = app.path().app_data_dir() else {
        return;
    };
    if outcome == first_run::Outcome::Dismissed && !first_run::pending(&data_dir) {
        return;
    }
    let version = app.package_info().version.to_string();
    if let Err(error) = first_run::write(&data_dir, outcome, &version) {
        log::warn!("could not record that onboarding ran: {error}");
    }
}

/// When the bar's hotkey is pressed: tells the hotkey step, which is waiting for it, and
/// returns `true`; the bar then stays hidden. Returns `false` otherwise.
pub fn bar_hotkey_pressed(app: &AppHandle, hotkey: &str) -> bool {
    if !LISTENING.load(Ordering::SeqCst) || app.get_webview_window(LABEL).is_none() {
        return false;
    }
    if let Err(error) = (BarHotkeyPressed {
        hotkey: hotkey.to_owned(),
    })
    .emit_to(app, LABEL)
    {
        log::warn!("could not tell onboarding about the hotkey: {error}");
        return false;
    }
    true
}

/// Shows the onboarding window, creating it at the first step if needed. Must not run on
/// the main thread on Windows, like [`crate::settings::open`].
pub fn open(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    crate::bar::hide(app);
    if let Err(error) = create(app) {
        log::error!("could not open onboarding: {error}");
        crate::hud::show_failure(app, "Could Not Open Setup");
    }
}

fn create(app: &AppHandle) -> tauri::Result<()> {
    let mut builder =
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("onboarding.html".into()))
            .title("Welcome to Spellbar")
            .inner_size(WIDTH, HEIGHT)
            .resizable(false)
            .maximizable(false)
            .minimizable(true)
            .decorations(true)
            .center()
            .focused(true)
            .initialization_script(crate::bar::initialization_script(app, "onboarding"));
    let dark = app
        .try_state::<crate::state::AppState>()
        .is_some_and(|state| {
            state.settings().appearance.theme == spellbar_builtins::general::Theme::Dark
        });
    if dark {
        builder = builder.background_color(tauri::webview::Color(30, 30, 34, 255));
    }
    let window = builder.build()?;

    // Like the settings window: findable in the Dock and the app switcher while open.
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);

    let handle = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { .. } => record(&handle, first_run::Outcome::Dismissed),
        WindowEvent::Destroyed => {
            LISTENING.store(false, Ordering::SeqCst);
            hide_from_dock_unless_open(&handle, LABEL);
        }
        _ => {}
    });
    Ok(())
}

/// The windows that put the app in the Dock while they are open.
const DOCK_WINDOWS: &[&str] = &[
    LABEL,
    crate::settings::LABEL,
    crate::ai::chat::LABEL,
    crate::ai::translator::LABEL,
];

/// On macOS, takes the app out of the Dock again when `closed`, a window that put it there,
/// closed, unless another such window (settings, onboarding, chat, translator) is still
/// open.
pub fn hide_from_dock_unless_open(app: &AppHandle, closed: &str) {
    #[cfg(target_os = "macos")]
    if DOCK_WINDOWS
        .iter()
        .filter(|label| **label != closed)
        .all(|label| app.get_webview_window(label).is_none())
    {
        let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, closed, DOCK_WINDOWS);
}

/// Ends onboarding: records it as finished, closes the window and, when asked, opens the bar.
fn finish(app: &AppHandle, open_bar: bool) {
    record(app, first_run::Outcome::Finished);
    LISTENING.store(false, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window(LABEL)
        && let Err(error) = window.destroy()
    {
        log::warn!("could not close onboarding: {error}");
    }
    if open_bar {
        crate::bar::show(app);
    }
}
