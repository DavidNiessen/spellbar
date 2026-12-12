//! The HUD: a small, non-interactive confirmation shown after the bar closes, such as
//! "Copied to Clipboard".

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};
use tauri_specta::Event;

use crate::ipc::HudMessage;

/// Window label of the HUD.
pub const LABEL: &str = "hud";
/// Wide enough for a line of script output; the pill inside is only as wide as its text.
const WIDTH: f64 = 560.0;
const HEIGHT: f64 = 56.0;
/// Distance from the bottom of the screen, as a share of its height.
const BOTTOM_OFFSET: f64 = 0.12;
/// Longest time the HUD stays up if the UI never reports that its animation finished.
const SAFETY_TIMEOUT: Duration = Duration::from_millis(2500);

/// Increases with every message so a stale timeout never hides a newer message.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Creates the hidden HUD window.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("Spellbar")
        .inner_size(WIDTH, HEIGHT)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .focusable(false)
        .visible(false)
        .initialization_script(crate::bar::initialization_script(app, "hud"))
        .build()?;
    Ok(())
}

/// Shows `message` near the bottom of the screen with the mouse. The UI animates it in, waits
/// and animates it out, then calls `hud_done`.
pub fn show(app: &AppHandle, message: &str) {
    show_message(app, message, false);
}

/// Shows `message` like [`show`], marked as a failure.
pub fn show_failure(app: &AppHandle, message: &str) {
    show_message(app, message, true);
}

fn show_message(app: &AppHandle, message: &str, failed: bool) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;

    if let Some(monitor) = crate::bar::monitor_with_cursor(app) {
        let size = monitor.size();
        let origin = monitor.position();
        let scale = monitor.scale_factor();
        let x = f64::from(origin.x) + (f64::from(size.width) - WIDTH * scale) / 2.0;
        let y =
            f64::from(origin.y) + f64::from(size.height) * (1.0 - BOTTOM_OFFSET) - HEIGHT * scale;
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
    let _ = window.show();
    if let Err(error) = (HudMessage {
        message: message.to_owned(),
        failed,
    })
    .emit_to(app, LABEL)
    {
        log::warn!("could not send the HUD message: {error}");
    }

    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SAFETY_TIMEOUT);
        if GENERATION.load(Ordering::SeqCst) == generation {
            hide(&app);
        }
    });
}

/// Hides the HUD window.
pub fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
}
