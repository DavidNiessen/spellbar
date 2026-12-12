//! Desktop widgets and the dock (EXT-5): a window per desktop widget and one for the dock,
//! kept in step with `widgets.toml`.
//!
//! A desktop widget's window is borderless and transparent, left out of the taskbar, and
//! either on the desktop (below every other window: the desktop window level on macOS, the
//! bottom of the window order on Windows, `_NET_WM_STATE_BELOW` on X11) or a normal window.
//! Dragging moves the window; when it comes to rest it snaps to a 16-pixel grid and its place
//! is remembered for the current arrangement of displays. A locked widget lets the pointer
//! through to whatever is below.
//!
//! The dock is a strip of widgets on a screen edge, above other windows. With auto-hide it
//! shrinks to a sliver along the edge until the pointer reaches it.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use spellbar_builtins::widgets::layout::{self, DisplayFrame};
use spellbar_builtins::widgets::{
    DesktopLevel, DesktopPosition, DockEdge, Surface, Widgets, WidgetsFile,
};
use spellbar_core::protocol::widget::{WidgetPlacement, WidgetSize};
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

use crate::error::CommandError;
use crate::state::AppState;

/// Label prefix of desktop widget windows; the placement's ID follows.
const WIDGET_LABEL: &str = "widget-";
/// Label of the dock's window.
pub const DOCK_LABEL: &str = "dock";
/// The grid desktop widgets snap to, in logical pixels.
pub const GRID: u32 = 16;
/// Width of one of the 12 columns of a widget, and the gap between columns.
const COLUMN: u32 = 52;
const GAP: u32 = 8;
/// Height of a widget on the desktop and in the dock.
const HEIGHT: u32 = 172;
/// Room around the dock's widgets, and its distance from the edge.
const DOCK_PADDING: u32 = 8;
const DOCK_MARGIN: u32 = 8;
/// What stays of a hidden dock along its edge.
const DOCK_SLIVER: u32 = 6;
/// How long a dragged widget must rest before it snaps and its place is saved.
const SETTLE: Duration = Duration::from_millis(350);

/// Whether an auto-hiding dock is out.
static DOCK_REVEALED: AtomicBool = AtomicBool::new(false);
/// Counts moves, so only the last one of a drag saves.
static MOVES: AtomicU64 = AtomicU64::new(0);

/// The size of a widget's window, in logical pixels.
pub fn window_size(size: WidgetSize) -> (u32, u32) {
    let columns = u32::from(size.columns());
    (columns * COLUMN + (columns - 1) * GAP, HEIGHT)
}

fn label(instance: &str) -> String {
    format!("{WIDGET_LABEL}{instance}")
}

/// The displays as the widgets file counts them, in logical pixels.
fn displays(app: &AppHandle) -> Vec<DisplayFrame> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|monitor| {
            let scale = monitor.scale_factor();
            let position = monitor.position().to_logical::<i32>(scale);
            let size = monitor.size().to_logical::<u32>(scale);
            DisplayFrame {
                x: position.x,
                y: position.y,
                width: size.width.max(1),
                height: size.height.max(1),
            }
        })
        .collect()
}

fn widgets(app: &AppHandle) -> Option<Widgets> {
    app.try_state::<AppState>()?.widgets.clone()
}

/// Opens, moves and closes the windows of desktop widgets and the dock as the file says.
/// Runs on the main thread.
pub fn sync(app: &AppHandle) {
    let Some(widgets) = widgets(app) else {
        return;
    };
    let file = widgets.file();
    let displays = displays(app);
    let wanted: HashSet<String> = file
        .desktop
        .iter()
        .map(|widget| label(&widget.placed.id))
        .collect();
    for (name, window) in app.webview_windows() {
        if name.starts_with(WIDGET_LABEL) && !wanted.contains(&name) {
            let _ = window.destroy();
        }
    }
    for (index, widget) in file.desktop.iter().enumerate() {
        let size = window_size(widget.placed.size);
        let window = match app.get_webview_window(&label(&widget.placed.id)) {
            Some(window) => window,
            None => match create_widget_window(app, &widget.placed.id, size) {
                Ok(window) => {
                    if let Some(position) = layout::place(widget, &displays, size, GRID, index)
                        && let Some(frame) =
                            layout::sorted(&displays).get(position.display as usize)
                    {
                        let _ = window.set_position(LogicalPosition::new(
                            f64::from(frame.x + position.x),
                            f64::from(frame.y + position.y),
                        ));
                    }
                    window
                }
                Err(error) => {
                    log::error!(
                        "could not open desktop widget {}: {error}",
                        widget.placed.id
                    );
                    continue;
                }
            },
        };
        resize(&window, size.0, size.1);
        apply_level(&window, widget.level);
        let _ = window.set_ignore_cursor_events(widget.locked);
        let _ = window.show();
    }
    sync_dock(app, &file, &displays);
}

/// Sets a window's size. The user does not resize these windows: the app does.
fn resize(window: &WebviewWindow, width: u32, height: u32) {
    let size = LogicalSize::new(f64::from(width), f64::from(height));
    #[cfg(target_os = "linux")]
    {
        // GTK keeps a window that is not resizable at its first size, so the window is
        // resizable and pinned to its size by the size constraints instead.
        let _ = window.set_min_size(Some(size));
        let _ = window.set_max_size(Some(size));
    }
    let _ = window.set_size(size);
}

/// Lets a window be smaller than a web view's default minimum, 200 px square on Linux.
fn allow_small(window: &WebviewWindow) {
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

fn create_widget_window(
    app: &AppHandle,
    instance: &str,
    size: (u32, u32),
) -> tauri::Result<WebviewWindow> {
    let extra = serde_json::json!({ "instance": instance });
    let window =
        WebviewWindowBuilder::new(app, label(instance), WebviewUrl::App("index.html".into()))
            .title("Spellbar Widget")
            .inner_size(f64::from(size.0), f64::from(size.1))
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(cfg!(target_os = "linux"))
            .maximizable(false)
            .minimizable(false)
            .skip_taskbar(true)
            .focused(false)
            .visible(false)
            .initialization_script(crate::bar::initialization_script_with(
                app,
                "desktop-widget",
                &extra,
            ))
            .build()?;
    allow_small(&window);
    let handle = app.clone();
    let id = instance.to_owned();
    window.on_window_event(move |event| {
        if let WindowEvent::Moved(_) = event {
            moved(&handle, &id);
        }
    });
    Ok(window)
}

/// Keeps a widget's window on the desktop or among the normal windows.
fn apply_level(window: &WebviewWindow, level: DesktopLevel) {
    let desktop = level == DesktopLevel::Desktop;
    let _ = window.set_always_on_bottom(desktop);
    let _ = window.set_visible_on_all_workspaces(desktop);
    #[cfg(target_os = "macos")]
    if let Ok(ns_window) = window.ns_window() {
        // SAFETY: the toolkit's live NSWindow; `sync` runs on the main thread.
        unsafe { spellbar_platform::desktop_window::set_desktop_level(ns_window, desktop) };
    }
}

/// A widget's window moved: once it rests, snap it to the grid and remember the place for
/// this arrangement of displays.
fn moved(app: &AppHandle, instance: &str) {
    let generation = MOVES.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    let instance = instance.to_owned();
    std::thread::spawn(move || {
        std::thread::sleep(SETTLE);
        if MOVES.load(Ordering::SeqCst) != generation {
            return;
        }
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || settle(&handle, &instance));
    });
}

fn settle(app: &AppHandle, instance: &str) {
    let (Some(widgets), Some(window)) = (widgets(app), app.get_webview_window(&label(instance)))
    else {
        return;
    };
    let Ok(outer) = window.outer_position() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let at = outer.to_logical::<i32>(scale);
    let displays = layout::sorted(&displays(app));
    let (x, y) = (at.x, at.y);
    let Some((index, frame)) = displays
        .iter()
        .enumerate()
        .find(|(_, frame)| contains(frame, x + 8, y + 8))
        .or_else(|| displays.iter().enumerate().next())
    else {
        return;
    };
    let position = DesktopPosition {
        display: u32::try_from(index).unwrap_or(0),
        x: layout::snap(x - frame.x, GRID),
        y: layout::snap(y - frame.y, GRID),
    };
    let snapped = (frame.x + position.x, frame.y + position.y);
    if snapped != (x, y) {
        let _ = window.set_position(LogicalPosition::new(
            f64::from(snapped.0),
            f64::from(snapped.1),
        ));
    }
    let key = layout::layout_key(&displays);
    let saved = widgets.edit(|file| {
        if let Some(widget) = file.desktop_widget_mut(instance) {
            widget.positions.insert(key, position);
        }
        Ok(())
    });
    if let Err(error) = saved {
        log::warn!("could not remember where {instance} is: {error}");
    }
}

fn contains(frame: &DisplayFrame, x: i32, y: i32) -> bool {
    let right = frame
        .x
        .saturating_add(i32::try_from(frame.width).unwrap_or(i32::MAX));
    let bottom = frame
        .y
        .saturating_add(i32::try_from(frame.height).unwrap_or(i32::MAX));
    (frame.x..right).contains(&x) && (frame.y..bottom).contains(&y)
}

/// The dock's frame on `display`: centred on its edge, or a sliver of it while hidden.
pub fn dock_frame(
    display: &DisplayFrame,
    edge: DockEdge,
    items: usize,
    hidden: bool,
) -> (i32, i32, u32, u32) {
    let count = u32::try_from(items.max(1)).unwrap_or(1);
    let (small, _) = window_size(WidgetSize::Small);
    let along = count * small + (count - 1) * GAP + 2 * DOCK_PADDING;
    let across = HEIGHT + 2 * DOCK_PADDING;
    let (width, height) = match edge {
        DockEdge::Top | DockEdge::Bottom => (along, across),
        DockEdge::Left | DockEdge::Right => (across, along),
    };
    let width = width.min(display.width);
    let height = height.min(display.height);
    let centre_x = display.x + i32::try_from((display.width - width) / 2).unwrap_or(0);
    let centre_y = display.y + i32::try_from((display.height - height) / 2).unwrap_or(0);
    let margin = i32::try_from(DOCK_MARGIN).unwrap_or(0);
    let right = display.x + i32::try_from(display.width).unwrap_or(0);
    let bottom = display.y + i32::try_from(display.height).unwrap_or(0);
    let sliver = i32::try_from(DOCK_SLIVER).unwrap_or(0);
    let w = i32::try_from(width).unwrap_or(0);
    let h = i32::try_from(height).unwrap_or(0);
    match (edge, hidden) {
        (DockEdge::Bottom, false) => (centre_x, bottom - h - margin, width, height),
        (DockEdge::Bottom, true) => (centre_x, bottom - sliver, width, DOCK_SLIVER),
        (DockEdge::Top, false) => (centre_x, display.y + margin, width, height),
        (DockEdge::Top, true) => (centre_x, display.y, width, DOCK_SLIVER),
        (DockEdge::Left, false) => (display.x + margin, centre_y, width, height),
        (DockEdge::Left, true) => (display.x, centre_y, DOCK_SLIVER, height),
        (DockEdge::Right, false) => (right - w - margin, centre_y, width, height),
        (DockEdge::Right, true) => (right - sliver, centre_y, DOCK_SLIVER, height),
    }
}

fn sync_dock(app: &AppHandle, file: &WidgetsFile, displays: &[DisplayFrame]) {
    let dock = &file.dock;
    let existing = app.get_webview_window(DOCK_LABEL);
    if !dock.enabled || dock.items.is_empty() {
        if let Some(window) = existing {
            let _ = window.destroy();
        }
        return;
    }
    let sorted = layout::sorted(displays);
    let primary = app
        .primary_monitor()
        .ok()
        .flatten()
        .and_then(|monitor| {
            let scale = monitor.scale_factor();
            let position = monitor.position().to_logical::<i32>(scale);
            sorted
                .iter()
                .position(|frame| frame.x == position.x && frame.y == position.y)
        })
        .unwrap_or(0);
    let index = dock
        .display
        .map(|display| display as usize)
        .filter(|display| *display < sorted.len())
        .unwrap_or(primary);
    let Some(display) = sorted.get(index) else {
        return;
    };
    let hidden = dock.auto_hide && !DOCK_REVEALED.load(Ordering::SeqCst);
    let (x, y, width, height) = dock_frame(display, dock.edge, dock.items.len(), hidden);
    let window = match existing {
        Some(window) => window,
        None => match create_dock_window(app, width, height) {
            Ok(window) => window,
            Err(error) => {
                log::error!("could not open the dock: {error}");
                return;
            }
        },
    };
    resize(&window, width, height);
    let _ = window.set_position(LogicalPosition::new(f64::from(x), f64::from(y)));
    let _ = window.show();
}

fn create_dock_window(app: &AppHandle, width: u32, height: u32) -> tauri::Result<WebviewWindow> {
    let window = WebviewWindowBuilder::new(app, DOCK_LABEL, WebviewUrl::App("index.html".into()))
        .title("Spellbar Dock")
        .inner_size(f64::from(width), f64::from(height))
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(cfg!(target_os = "linux"))
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .focused(false)
        .visible(false)
        .initialization_script(crate::bar::initialization_script(app, "dock"))
        .build()?;
    allow_small(&window);
    Ok(window)
}

/// Runs [`sync`] on the main thread.
pub fn sync_later(app: &AppHandle) {
    let handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || sync(&handle)) {
        log::warn!("could not update the desktop widgets: {error}");
    }
}

fn service(state: &AppState) -> Result<&Widgets, CommandError> {
    state
        .widgets
        .as_ref()
        .ok_or_else(|| CommandError::Unsupported("Widgets are unavailable".into()))
}

/// A desktop widget, for its window.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct DesktopWidgetState {
    /// The widget and its size.
    pub placement: WidgetPlacement,
    /// Below other windows or among them.
    pub level: DesktopLevel,
    /// Ignores the pointer.
    pub locked: bool,
}

/// What to change about a desktop widget; fields left out stay.
#[derive(Debug, Clone, Deserialize, specta::Type)]
pub struct DesktopWidgetChange {
    /// Below other windows or among them.
    pub level: Option<DesktopLevel>,
    /// Ignores the pointer.
    pub locked: Option<bool>,
    /// Its size.
    pub size: Option<WidgetSize>,
}

/// The dock, for its window.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DockState {
    /// Its widgets, in order.
    pub items: Vec<WidgetPlacement>,
    /// The edge it is on.
    pub edge: DockEdge,
    /// Hides until the pointer reaches the edge.
    pub auto_hide: bool,
    /// Out, while it auto-hides.
    pub revealed: bool,
}

/// What to change about the dock; fields left out stay.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DockChange {
    /// The edge.
    pub edge: Option<DockEdge>,
    /// Auto-hide.
    pub auto_hide: Option<bool>,
    /// Shown at all.
    pub enabled: Option<bool>,
}

/// A desktop widget, for its window; `null` once it is gone.
#[tauri::command]
pub async fn desktop_widget(
    state: State<'_, AppState>,
    instance: String,
) -> Result<Option<DesktopWidgetState>, CommandError> {
    Ok(service(&state)?
        .file()
        .desktop_widget(&instance)
        .map(|widget| DesktopWidgetState {
            placement: widget.placed.placement(),
            level: widget.level,
            locked: widget.locked,
        }))
}

/// Changes a desktop widget: its level, lock or size.
#[tauri::command]
pub async fn update_desktop_widget(
    state: State<'_, AppState>,
    instance: String,
    change: DesktopWidgetChange,
) -> Result<(), CommandError> {
    let widgets = service(&state)?;
    if let Some(size) = change.size {
        let widget = widgets
            .file()
            .desktop_widget(&instance)
            .map(|widget| widget.placed.widget.clone())
            .ok_or_else(|| CommandError::NotFound(format!("no desktop widget {instance:?}")))?;
        widgets
            .check(&widget, size)
            .map_err(CommandError::InvalidArgument)?;
    }
    widgets
        .edit(|file| {
            let widget = file
                .desktop_widget_mut(&instance)
                .ok_or_else(|| format!("no desktop widget {instance:?}"))?;
            if let Some(level) = change.level {
                widget.level = level;
            }
            if let Some(locked) = change.locked {
                widget.locked = locked;
            }
            if let Some(size) = change.size {
                widget.placed.size = size;
            }
            Ok(())
        })
        .map_err(CommandError::InvalidArgument)
}

/// Starts dragging a desktop widget's window with the pointer.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri passes command arguments by value"
)]
pub fn drag_desktop_widget(app: AppHandle, instance: String) -> Result<(), CommandError> {
    let window = app
        .get_webview_window(&label(&instance))
        .ok_or_else(|| CommandError::NotFound(format!("no desktop widget {instance:?}")))?;
    window
        .start_dragging()
        .map_err(|error| CommandError::Failed(error.to_string()))
}

/// Places a copy of a placement on the desktop (`desktop`) or in the dock (`dock`); returns
/// the new placement.
#[tauri::command]
pub async fn copy_widget_to(
    state: State<'_, AppState>,
    instance: String,
    surface: String,
) -> Result<String, CommandError> {
    let widgets = service(&state)?;
    let surface = match surface.as_str() {
        "desktop" => Surface::Desktop,
        "dock" => Surface::Dock,
        other => {
            return Err(CommandError::InvalidArgument(format!(
                "widgets go to the desktop or the dock, not {other:?}"
            )));
        }
    };
    let id = widgets
        .copy_to(&instance, surface)
        .map_err(CommandError::InvalidArgument)?;
    if surface == Surface::Dock {
        // The dock holds small widgets where the widget has a small size.
        let widget = widgets
            .file()
            .find(&id)
            .map(|(_, placed)| placed.widget.clone());
        if let Some(widget) = widget
            && widgets.check(&widget, WidgetSize::Small).is_ok()
        {
            widgets
                .edit(|file| {
                    if let Some(item) = file.dock.items.iter_mut().find(|item| item.id == id) {
                        item.size = WidgetSize::Small;
                    }
                    Ok(())
                })
                .map_err(CommandError::Failed)?;
        }
    }
    Ok(id)
}

/// Removes a placement from wherever it is: the row, the desktop or the dock.
#[tauri::command]
pub async fn remove_widget(
    state: State<'_, AppState>,
    instance: String,
) -> Result<(), CommandError> {
    service(&state)?
        .remove(&instance)
        .map_err(CommandError::Failed)
}

/// The dock, for its window.
#[tauri::command]
pub async fn dock_state(state: State<'_, AppState>) -> Result<DockState, CommandError> {
    let file = service(&state)?.file();
    Ok(DockState {
        items: file
            .dock
            .items
            .iter()
            .map(layout::Placed::placement)
            .collect(),
        edge: file.dock.edge,
        auto_hide: file.dock.auto_hide,
        revealed: DOCK_REVEALED.load(Ordering::SeqCst),
    })
}

/// Changes the dock: its edge, auto-hide, or whether it shows.
#[tauri::command]
pub async fn update_dock(
    state: State<'_, AppState>,
    change: DockChange,
) -> Result<(), CommandError> {
    service(&state)?
        .edit(|file| {
            if let Some(edge) = change.edge {
                file.dock.edge = edge;
            }
            if let Some(auto_hide) = change.auto_hide {
                file.dock.auto_hide = auto_hide;
            }
            if let Some(enabled) = change.enabled {
                file.dock.enabled = enabled;
            }
            Ok(())
        })
        .map_err(CommandError::Failed)
}

/// Slides an auto-hiding dock out (the pointer reached it) or back.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri passes command arguments by value"
)]
pub fn dock_reveal(app: AppHandle, revealed: bool) {
    if DOCK_REVEALED.swap(revealed, Ordering::SeqCst) != revealed {
        sync_later(&app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISPLAY: DisplayFrame = DisplayFrame {
        x: 0,
        y: 0,
        width: 1600,
        height: 1000,
    };

    #[test]
    fn sizes_follow_the_columns() {
        assert_eq!(window_size(WidgetSize::Small), (172, 172));
        assert_eq!(window_size(WidgetSize::Medium), (352, 172));
        assert_eq!(window_size(WidgetSize::Large), (712, 172));
    }

    #[test]
    fn the_dock_sits_centred_on_its_edge_and_hides_to_a_sliver() {
        let shown = dock_frame(&DISPLAY, DockEdge::Bottom, 3, false);
        assert_eq!(shown, (526, 804, 548, 188));
        let hidden = dock_frame(&DISPLAY, DockEdge::Bottom, 3, true);
        assert_eq!(hidden, (526, 994, 548, DOCK_SLIVER));
        let left = dock_frame(&DISPLAY, DockEdge::Left, 2, false);
        assert_eq!(left, (8, 316, 188, 368));
        let right = dock_frame(&DISPLAY, DockEdge::Right, 2, true);
        assert_eq!(right, (1594, 316, DOCK_SLIVER, 368));
        let top = dock_frame(
            &DisplayFrame {
                x: 1600,
                y: -200,
                ..DISPLAY
            },
            DockEdge::Top,
            1,
            false,
        );
        assert_eq!(top, (1600 + 706, -192, 188, 188));
    }

    #[test]
    fn a_full_dock_never_outgrows_its_display() {
        let (_, _, width, _) = dock_frame(&DISPLAY, DockEdge::Bottom, 12, false);
        assert_eq!(width, DISPLAY.width);
    }
}
