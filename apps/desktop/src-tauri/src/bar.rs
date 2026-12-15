//! The bar window: creation, placement, showing and hiding, and the global hotkey.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use spellbar_builtins::general::BarSize;
use tauri::{
    AppHandle, LogicalSize, Manager, Monitor, PhysicalPosition, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_specta::Event;

use crate::ipc::{BarHidden, BarShown, PresentedSearch, PresentedView, ResultsChanged};

/// Window label of the bar.
pub const LABEL: &str = "bar";
/// Logical height of the bar at the default interface size (design spec); the width comes
/// from [`BarSize::width`]. Larger sizes scale both.
const HEIGHT: f64 = 480.0;
/// Logical height of the search field alone: the bar in compact mode while there is nothing to
/// show below it (BAR-11), at the default interface size.
const COMPACT_HEIGHT: f64 = 56.0;
/// The spring that animates the window's height in compact mode (design spec, section 4).
const SPRING_STIFFNESS: f64 = 520.0;
const SPRING_DAMPING: f64 = 42.0;
/// Time between the frames of a height animation.
const FRAME: Duration = Duration::from_millis(8);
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

/// How large the bar is and whether it is collapsed to its search field (BAR-11).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Layout {
    size: BarSize,
    compact: bool,
    /// In compact mode: whether the bar shows more than its search field.
    expanded: bool,
}

impl Layout {
    /// The window's logical size.
    fn window_size(self) -> (f64, f64) {
        let height = if self.compact && !self.expanded {
            COMPACT_HEIGHT
        } else {
            HEIGHT
        };
        (self.size.width(), height * self.size.scale())
    }
}

static LAYOUT: Mutex<Layout> = Mutex::new(Layout {
    size: BarSize::Default,
    compact: false,
    expanded: true,
});

/// Bumped by every change of the window's height, so an animation still running stops.
static RESIZES: AtomicU64 = AtomicU64::new(0);

fn layout() -> Layout {
    *LAYOUT.lock().unwrap_or_else(PoisonError::into_inner)
}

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
    let settings = app
        .try_state::<crate::state::AppState>()
        .map_or_else(spellbar_builtins::general::Settings::default, |state| {
            state.settings()
        });
    let appearance = settings.appearance;
    let theme_source = crate::themes::source_of(app, &appearance.theme_id);
    let config = serde_json::json!({
        "view": view,
        "platform": platform,
        "vibrancy": cfg!(any(target_os = "macos", target_os = "windows"))
            && !matches!(
                view,
                "settings" | "onboarding" | "chat" | "translator" | "notes"
            ),
        "appearance": appearance,
        "bar": settings.bar,
        "themeSource": theme_source,
        // Paths show as `~/…` in the UI (paths.ts); copy actions keep the full path.
        "home": std::env::home_dir().map(|home| home.display().to_string()),
        "extra": extra,
    });
    format!("Object.defineProperty(window, '__SPELLBAR__', {{ value: Object.freeze({config}) }});")
}

/// Creates the bar window, hidden. It stays alive for the whole session so showing it is
/// instant: the webview is already loaded and painted.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let (width, height) = layout().window_size();
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("Spellbar")
        .inner_size(width, height)
        // GTK keeps a window that is not resizable at its first size; on Linux the size
        // constraints pin the bar instead (see `set_size`).
        .resizable(cfg!(target_os = "linux"))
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

    allow_small(&window);
    set_size(&window, width, height);
    apply_material(&window);
    let scale = layout().size.scale();
    if (scale - 1.0).abs() > f64::EPSILON
        && let Err(error) = window.set_zoom(scale)
    {
        log::warn!("could not size the bar's content: {error}");
    }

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

/// Sets the bar's size (and the focus bar's). On Linux the window is resizable, so that GTK
/// lets it change size at all, and pinned to the size by its constraints, so that nobody else
/// changes it.
pub(crate) fn set_size(window: &WebviewWindow, width: f64, height: f64) {
    let size = LogicalSize::new(width, height);
    #[cfg(target_os = "linux")]
    {
        let _ = window.set_min_size(Some(size));
        let _ = window.set_max_size(Some(size));
    }
    if let Err(error) = window.set_size(size) {
        log::warn!("could not resize {}: {error}", window.label());
    }
}

/// Lets the bar be smaller than a web view's default minimum, 200 px square on Linux, which
/// compact mode and the focus bar need.
pub(crate) fn allow_small(window: &WebviewWindow) {
    #[cfg(target_os = "linux")]
    {
        let _ = window.with_webview(|webview| {
            use gtk::prelude::WidgetExt as _;
            webview.inner().set_size_request(1, 1);
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = window;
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
    let width = layout().size.width();
    let x = f64::from(origin.x) + (f64::from(size.width) - width * scale) / 2.0;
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
fn pops_to_root(hidden_at: Option<Instant>, now: Instant, delay: Duration) -> bool {
    hidden_at.is_some_and(|hidden| now.saturating_duration_since(hidden) >= delay)
}

fn show_with(app: &AppHandle, mut shown: BarShown) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    crate::perf::showing();
    crate::hud::hide(app);
    // Window commands act on the window in front before the bar takes the focus.
    if !window.is_visible().unwrap_or(false)
        && let Some(state) = app.try_state::<crate::state::AppState>()
    {
        state.windows.manager.note_front_window();
        crate::context::capture(app);
    }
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
    // A bar that starts over in compact mode opens as its search field alone; one that opens
    // with a view or a search has something to show.
    if presented || shown.reset {
        resize(&window, presented, false);
    }
    position(app, &window);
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

/// Applies the interface size and compact mode from the settings (BAR-11): resizes the
/// window, zooms its content and centres it again when it shows.
pub fn set_layout(app: &AppHandle, size: BarSize, compact: bool) {
    let changed = {
        let mut current = LAYOUT.lock().unwrap_or_else(PoisonError::into_inner);
        let before = *current;
        current.size = size;
        current.compact = compact;
        // Turning compact mode on starts collapsed; the bar expands again as soon as it has
        // something to show.
        if !compact || !before.compact {
            current.expanded = !compact;
        }
        *current != before
    };
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    if !changed {
        return;
    }
    if let Err(error) = window.set_zoom(size.scale()) {
        log::warn!("could not size the bar's content: {error}");
    }
    RESIZES.fetch_add(1, Ordering::SeqCst);
    let (width, height) = layout().window_size();
    set_size(&window, width, height);
    if window.is_visible().unwrap_or(false) {
        position(app, &window);
    }
}

/// In compact mode, shows the whole bar (`expanded`) or only its search field, animating the
/// window's height with a spring when `animate` (BAR-11). Does nothing outside compact mode.
pub fn set_expanded(app: &AppHandle, expanded: bool, animate: bool) {
    if let Some(window) = app.get_webview_window(LABEL) {
        resize(&window, expanded, animate);
    }
}

fn resize(window: &WebviewWindow, expanded: bool, animate: bool) {
    let (from, to) = {
        let mut current = LAYOUT.lock().unwrap_or_else(PoisonError::into_inner);
        if !current.compact || current.expanded == expanded {
            return;
        }
        let from = current.window_size();
        current.expanded = expanded;
        (from, current.window_size())
    };
    let generation = RESIZES.fetch_add(1, Ordering::SeqCst) + 1;
    let (width, target) = to;
    // The window may be partway through an animation; start from where it is.
    let start = window
        .inner_size()
        .ok()
        .zip(window.scale_factor().ok())
        .map_or(from.1, |(size, scale)| f64::from(size.height) / scale);
    if !animate || !window.is_visible().unwrap_or(false) {
        set_size(window, width, target);
        return;
    }
    let frames = spring_heights(start, target, FRAME.as_secs_f64());
    let window = window.clone();
    let animation = std::thread::Builder::new()
        .name("bar-resize".into())
        .spawn(move || {
            for height in frames {
                if RESIZES.load(Ordering::SeqCst) != generation {
                    return;
                }
                set_size(&window, width, height);
                std::thread::sleep(FRAME);
            }
        });
    if let Err(error) = animation {
        log::warn!("could not animate the bar: {error}");
    }
}

/// The heights a spring (design spec: stiffness 520, damping 42) takes from `from` to `to`,
/// one per frame of `dt` seconds, ending exactly at `to`.
fn spring_heights(from: f64, to: f64, dt: f64) -> Vec<f64> {
    let mut heights = Vec::new();
    let (mut position, mut velocity) = (from, 0.0_f64);
    // At most two seconds, which the spring never needs.
    let frames = (2.0 / dt.max(0.001)).ceil().clamp(1.0, 2000.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Clamped to 1..=2000.
    let frames = frames as usize;
    for _ in 0..frames {
        let force = -SPRING_STIFFNESS * (position - to) - SPRING_DAMPING * velocity;
        velocity += force * dt;
        position += velocity * dt;
        if (position - to).abs() < 0.5 && velocity.abs() < 2.0 {
            break;
        }
        heights.push(position);
    }
    heights.push(to);
    heights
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
    // On Wayland the desktop portal binds it, and decides whether it can.
    if crate::portal_hotkeys::handles() {
        crate::portal_hotkeys::set_bar(hotkey.and_then(|text| text.parse().ok()));
        *HOTKEY.lock().unwrap_or_else(PoisonError::into_inner) = wanted;
        return Ok(());
    }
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
    if is_bar_shortcut(&shortcut) || crate::portal_hotkeys::handles() {
        // On Wayland the desktop decides when it binds the hotkey.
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
    fn compact_mode_collapses_to_the_search_field_at_every_size() {
        let collapsed = Layout {
            size: BarSize::Default,
            compact: true,
            expanded: false,
        };
        assert_eq!(collapsed.window_size(), (760.0, COMPACT_HEIGHT));
        let expanded = Layout {
            expanded: true,
            ..collapsed
        };
        assert_eq!(expanded.window_size(), (760.0, HEIGHT));
        let larger = Layout {
            size: BarSize::Larger,
            ..collapsed
        };
        let (width, height) = larger.window_size();
        assert!((width - 920.0).abs() < f64::EPSILON);
        assert!((height - COMPACT_HEIGHT * 920.0 / 760.0).abs() < 1e-9);
        // Outside compact mode the bar always has its full height.
        let full = Layout {
            compact: false,
            ..collapsed
        };
        assert_eq!(full.window_size(), (760.0, HEIGHT));
    }

    #[test]
    fn the_spring_settles_on_the_target_without_overshooting_much() {
        let frames = spring_heights(56.0, 480.0, 0.008);
        assert_eq!(frames.last().copied(), Some(480.0));
        // About a quarter of a second, as the design asks.
        assert!((20..60).contains(&frames.len()), "{}", frames.len());
        assert!(frames.iter().all(|height| *height <= 480.0 * 1.01));
        assert!(frames.windows(2).take(10).all(|pair| pair[1] > pair[0]));
        let back = spring_heights(480.0, 56.0, 0.008);
        assert_eq!(back.last().copied(), Some(56.0));
        assert!(back.iter().all(|height| *height >= 56.0 * 0.95));
        assert_eq!(spring_heights(56.0, 56.0, 0.008), [56.0]);
    }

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
