//! The bar window: creation, placement, showing and hiding, and the global hotkey.

use tauri::{
    AppHandle, Manager, Monitor, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_specta::Event;

use crate::ipc::{BarHidden, BarShown};

/// Window label of the bar.
pub const LABEL: &str = "bar";
/// Logical size of the bar (design spec, "Default" interface size).
const WIDTH: f64 = 760.0;
const HEIGHT: f64 = 480.0;
/// The bar's top edge sits at this share of the screen height.
const TOP_OFFSET: f64 = 0.22;
/// Hotkey used until the user picks another one.
const DEFAULT_HOTKEY: &str = "Alt+Space";
/// Set to keep the bar open when it loses focus, which helps when inspecting the UI.
const KEEP_OPEN_ENV: &str = "GLINTO_KEEP_OPEN";

/// Facts the UI needs before its first paint, injected as `window.__GLINTO__`.
pub fn initialization_script(view: &str) -> String {
    let platform = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    };
    let config = serde_json::json!({
        "view": view,
        "platform": platform,
        "vibrancy": cfg!(any(target_os = "macos", target_os = "windows")),
    });
    format!("Object.defineProperty(window, '__GLINTO__', {{ value: Object.freeze({config}) }});")
}

/// Creates the bar window, hidden. It stays alive for the whole session so showing it is
/// instant: the webview is already loaded and painted.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("Glinto")
        .inner_size(WIDTH, HEIGHT)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .visible(false)
        .initialization_script(initialization_script("bar"))
        .build()?;

    apply_material(&window);

    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Focused(false) = event
            && std::env::var_os(KEEP_OPEN_ENV).is_none()
        {
            hide(&handle);
        }
    });
    Ok(())
}

/// Applies the platform's translucent window material behind the web content.
fn apply_material(window: &WebviewWindow) {
    #[cfg(target_os = "macos")]
    {
        use window_vibrancy::{NSVisualEffectMaterial, NSVisualEffectState, apply_vibrancy};
        if let Err(error) = apply_vibrancy(
            window,
            NSVisualEffectMaterial::HudWindow,
            Some(NSVisualEffectState::Active),
            Some(14.0),
        ) {
            log::warn!("vibrancy unavailable: {error}");
        }
    }
    #[cfg(target_os = "windows")]
    {
        // Mica on Windows 11, acrylic on Windows 10.
        if window_vibrancy::apply_mica(window, None).is_err()
            && let Err(error) = window_vibrancy::apply_acrylic(window, Some((24, 24, 28, 160)))
        {
            log::warn!("translucent material unavailable: {error}");
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = window;
}

/// The monitor under the mouse pointer, falling back to the primary monitor.
pub fn monitor_with_cursor(app: &AppHandle) -> Option<Monitor> {
    let window = app.get_webview_window(LABEL)?;
    window
        .cursor_position()
        .ok()
        .and_then(|point| window.monitor_from_point(point.x, point.y).ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten())
}

/// Centres the bar horizontally on the monitor with the mouse, near the top.
fn position(app: &AppHandle, window: &WebviewWindow) {
    let Some(monitor) = monitor_with_cursor(app) else {
        return;
    };
    let size = monitor.size();
    let origin = monitor.position();
    let scale = monitor.scale_factor();
    let x = f64::from(origin.x) + (f64::from(size.width) - WIDTH * scale) / 2.0;
    let y = f64::from(origin.y) + f64::from(size.height) * TOP_OFFSET;
    // Wayland doesn't let clients place windows; the compositor decides there.
    let _ = window.set_position(PhysicalPosition::new(x.round(), y.round()));
}

/// Whether the bar window is showing.
pub fn is_visible(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL)
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false)
}

/// Shows and focuses the bar.
pub fn show(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    crate::hud::hide(app);
    position(app, &window);
    if let Err(error) = window.show().and_then(|()| window.set_focus()) {
        log::error!("could not show the bar: {error}");
        return;
    }
    if let Err(error) = BarShown.emit_to(app, LABEL) {
        log::warn!("could not notify the bar: {error}");
    }
}

/// Hides the bar and gives focus back to the previous application.
pub fn hide(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    if !window.is_visible().unwrap_or(false) {
        return;
    }
    let _ = window.hide();
    // An accessory app keeps focus after hiding its window; hiding the app returns it.
    #[cfg(target_os = "macos")]
    let _ = app.hide();
    if let Err(error) = BarHidden.emit_to(app, LABEL) {
        log::warn!("could not notify the bar: {error}");
    }
}

/// Shows the bar, or hides it when it is already in front.
pub fn toggle(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let in_front = window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false);
    if in_front { hide(app) } else { show(app) }
}

/// The global shortcut plugin, wired to toggle the bar.
pub fn hotkey_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                toggle(app);
            }
        })
        .build()
}

/// Registers the default hotkey. Where global shortcuts aren't available (Wayland), the
/// user binds `glinto --toggle` in their compositor instead.
pub fn register_default_hotkey(app: &AppHandle) {
    let shortcut: Shortcut = match DEFAULT_HOTKEY.parse() {
        Ok(shortcut) => shortcut,
        Err(error) => {
            log::error!("invalid default hotkey {DEFAULT_HOTKEY}: {error}");
            return;
        }
    };
    if let Err(error) = app.global_shortcut().register(shortcut) {
        log::warn!(
            "could not register {DEFAULT_HOTKEY} ({error}); bind `glinto {}` to a key instead",
            crate::TOGGLE_FLAG
        );
    }
}
