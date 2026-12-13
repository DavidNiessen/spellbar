//! The bar window: creation, placement, showing and hiding, and the global hotkey.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use tauri::{
    AppHandle, Manager, Monitor, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_specta::Event;

use crate::ipc::{BarHidden, BarShown, PresentedSearch, PresentedView, ResultsChanged};

/// Window label of the bar.
pub const LABEL: &str = "bar";
/// Logical size of the bar (design spec, "Default" interface size).
const WIDTH: f64 = 760.0;
const HEIGHT: f64 = 480.0;
/// The bar's top edge sits at this share of the screen height.
const TOP_OFFSET: f64 = 0.22;
/// Set to keep the bar open when it loses focus, which helps when inspecting the UI.
const KEEP_OPEN_ENV: &str = "SPELLBAR_KEEP_OPEN";

/// How many reasons there are to keep the bar open when it loses focus, such as a file
/// dialog it opened.
static HELD_OPEN: AtomicUsize = AtomicUsize::new(0);

/// What the bar was last shown with, until it hides; see [`present`] and [`present_search`].
static PRESENTED: Mutex<Option<BarShown>> = Mutex::new(None);

/// When the bar was last hidden, to start over at root search after a while (BAR-10).
static HIDDEN_AT: Mutex<Option<Instant>> = Mutex::new(None);

/// The bar's registered hotkey: its text and the shortcut, `None` without one.
static HOTKEY: Mutex<Option<(String, Shortcut)>> = Mutex::new(None);

/// Facts the UI needs before its first paint, injected as `window.__SPELLBAR__`.
pub fn initialization_script(app: &AppHandle, view: &str) -> String {
    initialization_script_with(app, view, &serde_json::Value::Null)
}

/// Like [`initialization_script`], with `extra` facts for one window (the settings page to
/// open first).
pub fn initialization_script_with(
    app: &AppHandle,
    view: &str,
    extra: &serde_json::Value,
) -> String {
    let platform = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    };
    let appearance = app.try_state::<crate::state::AppState>().map_or_else(
        || spellbar_builtins::general::Settings::default().appearance,
        |state| state.settings().appearance,
    );
    let theme_source = crate::themes::source_of(app, &appearance.theme_id);
    let config = serde_json::json!({
        "view": view,
        "platform": platform,
        "vibrancy": cfg!(any(target_os = "macos", target_os = "windows"))
            && !matches!(view, "settings" | "onboarding" | "chat" | "translator"),
        "appearance": appearance,
        "themeSource": theme_source,
        "extra": extra,
    });
    format!("Object.defineProperty(window, '__SPELLBAR__', {{ value: Object.freeze({config}) }});")
}

/// Creates the bar window, hidden. It stays alive for the whole session so showing it is
/// instant: the webview is already loaded and painted.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("Spellbar")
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
        .initialization_script(initialization_script(app, "bar"))
        .build()?;

    apply_material(&window);

    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Focused(false) = event
            && HELD_OPEN.load(Ordering::SeqCst) == 0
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

/// Whether one of the app's windows has the keyboard focus.
pub fn app_has_focus(app: &AppHandle) -> bool {
    app.webview_windows()
        .values()
        .any(|window| window.is_focused().unwrap_or(false))
}

/// Whether the bar window is showing.
pub fn is_visible(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL)
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false)
}

/// Tells a showing bar that root search results changed on their own (a later batch for
/// the query, a script's output, a plugin): it searches again in place.
pub fn results_changed(app: &AppHandle) {
    if is_visible(app)
        && let Err(error) = ResultsChanged.emit_to(app, LABEL)
    {
        log::warn!("could not notify the bar: {error}");
    }
}

/// Shows and focuses the bar at root search, or where the user left it unless it was hidden
/// for longer than the pop-to-root delay.
pub fn show(app: &AppHandle) {
    show_with(app, BarShown::default());
}

/// Shows and focuses the bar with `view` open, replacing whatever the bar showed. Used when
/// something outside the bar needs input, such as a typed snippet keyword with arguments.
pub fn present(app: &AppHandle, view: PresentedView) {
    show_with(
        app,
        BarShown {
            view: Some(view),
            ..BarShown::default()
        },
    );
}

/// Shows and focuses the bar at root search with `search`, replacing whatever the bar
/// showed. Used for links, the command line, and item hotkeys whose command needs input.
pub fn present_search(app: &AppHandle, search: PresentedSearch) {
    show_with(
        app,
        BarShown {
            search: Some(search),
            ..BarShown::default()
        },
    );
}

/// Whether the bar, hidden since `hidden_at`, should start over at root search, after
/// `delay`. A bar never hidden keeps its state.
fn pops_to_root(hidden_at: Option<Instant>, now: Instant, delay: std::time::Duration) -> bool {
    hidden_at.is_some_and(|hidden| now.saturating_duration_since(hidden) >= delay)
}

fn show_with(app: &AppHandle, mut shown: BarShown) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    crate::hud::hide(app);
    // Window commands act on the window in front before the bar takes the focus.
    if !window.is_visible().unwrap_or(false)
        && let Some(state) = app.try_state::<crate::state::AppState>()
    {
        state.windows.note_front_window();
    }
    position(app, &window);
    let presented = shown.view.is_some() || shown.search.is_some();
    // A presented view or search replaces whatever the bar showed anyway; only a plain show
    // starts over after the delay.
    if !presented && !window.is_visible().unwrap_or(false) {
        let delay = app.try_state::<crate::state::AppState>().map_or(
            spellbar_builtins::general::DEFAULT_POP_TO_ROOT_AFTER,
            |state| state.pop_to_root_after(),
        );
        let hidden_at = *HIDDEN_AT.lock().unwrap_or_else(PoisonError::into_inner);
        shown.reset = pops_to_root(hidden_at, Instant::now(), delay);
    }
    *PRESENTED.lock().unwrap_or_else(PoisonError::into_inner) = presented.then(|| shown.clone());
    if let Err(error) = window.show().and_then(|()| window.set_focus()) {
        log::error!("could not show the bar: {error}");
        return;
    }
    crate::widgets::bar_visible(app, true);
    if let Err(error) = shown.emit_to(app, LABEL) {
        log::warn!("could not notify the bar: {error}");
    }
}

/// How the bar is showing; `None` while it is hidden.
pub fn shown_state(app: &AppHandle) -> Option<BarShown> {
    is_visible(app).then(|| {
        PRESENTED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_default()
    })
}

/// Keeps the bar open when it loses focus until the guard is dropped, then focuses it
/// again. Hold it while a window the bar opened, such as a file dialog, is in front.
pub fn hold_open(app: &AppHandle) -> HeldOpen {
    HELD_OPEN.fetch_add(1, Ordering::SeqCst);
    HeldOpen { app: app.clone() }
}

/// Returned by [`hold_open`].
#[must_use = "the bar may hide as soon as this is dropped"]
pub struct HeldOpen {
    app: AppHandle,
}

impl Drop for HeldOpen {
    fn drop(&mut self) {
        HELD_OPEN.fetch_sub(1, Ordering::SeqCst);
        if let Some(window) = self.app.get_webview_window(LABEL)
            && window.is_visible().unwrap_or(false)
        {
            let _ = window.set_focus();
        }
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
    *HIDDEN_AT.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    // A program waiting for a choice learns that the user went elsewhere.
    crate::route::cancel_choices();
    crate::plugins::cancel_questions();
    PRESENTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    // An accessory app keeps focus after hiding its window; hiding the app returns it.
    #[cfg(target_os = "macos")]
    let _ = app.hide();
    crate::widgets::bar_visible(app, false);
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

/// The global shortcut plugin: the bar's hotkey toggles the bar, every other one runs the
/// item it belongs to.
pub fn hotkey_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut, event| {
            if event.state() != ShortcutState::Pressed {
                return;
            }
            if is_bar_shortcut(shortcut) {
                let tried =
                    hotkey().is_some_and(|text| crate::onboarding::bar_hotkey_pressed(app, &text));
                if !tried {
                    toggle(app);
                }
            } else if let Some(state) = app.try_state::<crate::state::AppState>()
                && let Some(hotkeys) = state.hotkeys()
            {
                hotkeys.pressed(shortcut);
            }
        })
        .build()
}

/// Whether `shortcut` is the bar's own hotkey.
pub fn is_bar_shortcut(shortcut: &Shortcut) -> bool {
    HOTKEY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|(_, bar)| bar.id() == shortcut.id())
}

/// The bar's hotkey as text, such as `Alt+Space`; `None` without one.
pub fn hotkey() -> Option<String> {
    HOTKEY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|(text, _)| text.clone())
}

/// Makes `hotkey` the bar's hotkey (`None`: no hotkey), releasing the one before.
///
/// # Errors
///
/// When the new hotkey cannot be registered. The bar is then left without a hotkey, and
/// `spellbar toggle` still works; where global shortcuts are not available (Wayland), the user
/// binds it in their desktop instead.
pub fn set_hotkey(app: &AppHandle, hotkey: Option<&str>) -> Result<(), String> {
    // One change at a time. `HOTKEY` itself is never held while the OS is asked: the
    // shortcut handler reads it on the main thread, which registering may wait for.
    static CHANGING: Mutex<()> = Mutex::new(());
    let _changing = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    let wanted = match hotkey {
        Some(text) => Some((
            text.to_owned(),
            text.parse::<Shortcut>()
                .map_err(|error| format!("{text} is not a hotkey: {error}"))?,
        )),
        None => None,
    };
    let current = HOTKEY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    if current.as_ref().map(|(_, shortcut)| shortcut.id())
        == wanted.as_ref().map(|(_, shortcut)| shortcut.id())
    {
        *HOTKEY.lock().unwrap_or_else(PoisonError::into_inner) = wanted;
        return Ok(());
    }
    let manager = app.global_shortcut();
    *HOTKEY.lock().unwrap_or_else(PoisonError::into_inner) = None;
    if let Some((text, shortcut)) = current
        && let Err(error) = manager.unregister(shortcut)
    {
        log::warn!("could not release the bar hotkey {text}: {error}");
    }
    let Some((text, shortcut)) = wanted else {
        log::info!("the bar has no hotkey");
        return Ok(());
    };
    match manager.register(shortcut) {
        Ok(()) => {
            log::info!("the bar hotkey is {text}");
            *HOTKEY.lock().unwrap_or_else(PoisonError::into_inner) = Some((text, shortcut));
            Ok(())
        }
        Err(error) => {
            log::warn!(
                "could not register {text} ({error}); bind `spellbar toggle` to a key instead"
            );
            Err(format!("Could not register {text}: {error}"))
        }
    }
}

/// Why `hotkey` cannot become the bar's hotkey, if it cannot: the operating system or
/// another application holds it. The bar's own hotkey is always fine.
pub fn check_hotkey(app: &AppHandle, hotkey: &str) -> Result<(), String> {
    let shortcut: Shortcut = hotkey
        .parse()
        .map_err(|error| format!("{hotkey} cannot be registered: {error}"))?;
    if is_bar_shortcut(&shortcut) {
        return Ok(());
    }
    let manager = app.global_shortcut();
    if manager.is_registered(shortcut) {
        // Registered by Spellbar for an item; the caller names the item.
        return Ok(());
    }
    match manager.register(shortcut) {
        Ok(()) => {
            if let Err(error) = manager.unregister(shortcut) {
                log::warn!("could not release {hotkey} after checking it: {error}");
            }
            Ok(())
        }
        Err(error) => {
            let message = error.to_string();
            Err(if message.contains("already registered") {
                format!("{hotkey} is taken by another application")
            } else {
                format!("{hotkey} cannot be registered here: {message}")
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn pops_to_root_after_the_delay() {
        let hidden = Instant::now();
        let delay = Duration::from_secs(90);
        assert!(!pops_to_root(None, hidden, delay));
        assert!(!pops_to_root(
            Some(hidden),
            hidden + Duration::from_secs(89),
            delay
        ));
        assert!(pops_to_root(Some(hidden), hidden + delay, delay));
        assert!(pops_to_root(Some(hidden), hidden, Duration::ZERO));
    }
}
