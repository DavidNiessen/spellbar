//! The color picker in the desktop app (COLOR-1): the history file, and where the system has
//! no color picker of its own (Windows, X11), a window of ours over a capture of the screen.
//!
//! Picking with our window: the monitor under the pointer is captured, then the picker
//! window covers it and shows the capture with a magnifier. The page fetches the pixels as
//! raw RGBA from `media:picker/<generation>`; a click sends the point back with
//! `picker_done`, which reads the pixel from the capture here, so the color is exact whatever
//! the page drew. Escape answers `None`. The capture is dropped as soon as the pick is over.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use spellbar_builtins::color::{Color, ColorHost, Colors, ColorsProvider};
use spellbar_config::UserFile;
use spellbar_core::SearchEngine;
use spellbar_platform::color::{self, Capture, Rgb};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
use tauri_specta::Event;

use crate::output::Output;
use crate::{bar, hud};

/// Window label of the picker.
pub const LABEL: &str = "picker";
/// Name of the color history in the app's data folder.
const HISTORY_FILE: &str = "colors.json";
/// The longest a pick waits for the user before giving up.
const PICK_TIMEOUT: Duration = Duration::from_mins(5);

/// A capture waiting for the user to pick from it.
struct Session {
    frame: PickerFrame,
    capture: Capture,
    answer: mpsc::Sender<Option<Rgb>>,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// The capture the picker window shows; its pixels are at `media:picker/<generation>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PickerFrame {
    /// Changes with every pick, so a page never shows an old capture.
    pub generation: u32,
    /// Width of the capture in physical pixels.
    pub width: u32,
    /// Height of the capture in physical pixels.
    pub height: u32,
}

/// A pixel of the capture, from its top left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PickerPoint {
    /// Column.
    pub x: u32,
    /// Row.
    pub y: u32,
}

/// A capture is waiting in the picker window.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
pub struct PickerStarted {
    /// The capture.
    pub frame: PickerFrame,
}

/// Opens the color history and registers the color commands.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    output: Arc<Output>,
) -> Result<Arc<Colors>, Box<dyn std::error::Error>> {
    let file = UserFile::new(app.path().app_data_dir()?.join(HISTORY_FILE));
    let colors = Colors::new(
        Arc::new(DesktopHost {
            app: app.clone(),
            output,
        }),
        Some(file),
    );
    engine.register(Arc::new(ColorsProvider::new(&colors)));
    Ok(colors)
}

/// Carries out what the color commands ask of the app.
struct DesktopHost {
    app: AppHandle,
    output: Arc<Output>,
}

impl ColorHost for DesktopHost {
    fn hide_bar(&self) {
        bar::hide(&self.app);
    }

    fn pick(&self) -> Result<Option<Color>, String> {
        Ok(pick_from_screen(&self.app)?.map(|rgb| Color::rgb(rgb.r, rgb.g, rgb.b)))
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        self.output.copy_text(text)
    }

    fn show_hud(&self, message: &str) {
        hud::show(&self.app, message);
    }

    fn show_failure(&self, message: &str) {
        hud::show_failure(&self.app, message);
    }
}

/// Picks a color from the screen: with the system's picker where there is one, else with the
/// picker window. `None` when the user cancelled.
pub fn pick_from_screen(app: &AppHandle) -> Result<Option<Rgb>, String> {
    match color::pick() {
        Ok(picked) => Ok(picked),
        Err(spellbar_platform::Error::Unsupported(_)) => pick_with_window(app),
        Err(error) => Err(format!("Could not pick a color: {error}")),
    }
}

/// Captures the monitor under the pointer, shows it in the picker window and waits for the
/// user's pick.
fn pick_with_window(app: &AppHandle) -> Result<Option<Rgb>, String> {
    let monitor = bar::monitor_with_cursor(app).ok_or("No display to pick a color from")?;
    let origin = *monitor.position();
    let size = *monitor.size();
    let capture =
        color::capture(origin.x, origin.y, size.width, size.height).map_err(
            |error| match error {
                spellbar_platform::Error::Unsupported(_) => {
                    "Picking colors here needs the desktop portal's color picker".to_owned()
                }
                other => format!("Could not read the screen: {other}"),
            },
        )?;
    let frame = PickerFrame {
        generation: GENERATION.fetch_add(1, Ordering::SeqCst) + 1,
        width: capture.width,
        height: capture.height,
    };
    let (answer, answers) = mpsc::channel();
    *SESSION.lock().unwrap_or_else(PoisonError::into_inner) = Some(Session {
        frame,
        capture,
        answer,
    });

    let shown = show_window(app, origin, size).map(|()| {
        if let Err(error) = (PickerStarted { frame }).emit_to(app, LABEL) {
            log::warn!("could not start the color picker page: {error}");
        }
        answers.recv_timeout(PICK_TIMEOUT).ok().flatten()
    });
    SESSION
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.set_fullscreen(false);
        let _ = window.hide();
    }
    shown.map_err(|error| format!("Could not show the color picker: {error}"))
}

/// Shows the picker window over the monitor at `origin` of `size`, creating it on first use.
fn show_window(
    app: &AppHandle,
    origin: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
) -> tauri::Result<()> {
    let window = match app.get_webview_window(LABEL) {
        Some(window) => window,
        None => WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
            .title("Pick Color")
            .decorations(false)
            .resizable(false)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .visible(false)
            .initialization_script(bar::initialization_script(app, "picker"))
            .build()?,
    };
    window.set_position(origin)?;
    window.set_size(size)?;
    window.show()?;
    // Above panels and docks where a window manager places windows; the position and size
    // already cover the monitor where none does.
    if !cfg!(target_os = "macos") {
        let _ = window.set_fullscreen(true);
    }
    window.set_focus()?;
    Ok(())
}

/// The capture waiting to be picked from, for a page that loads after it started.
pub fn frame() -> Option<PickerFrame> {
    SESSION
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|session| session.frame)
}

/// The pixels of capture `generation` as RGBA, while it waits.
pub fn pixels(generation: u32) -> Option<Vec<u8>> {
    SESSION
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .filter(|session| session.frame.generation == generation)
        .map(|session| session.capture.rgba.clone())
}

/// Ends the pick: the color at `point` of capture `generation`, or none when cancelled.
pub fn done(generation: u32, point: Option<PickerPoint>) {
    let mut session = SESSION.lock().unwrap_or_else(PoisonError::into_inner);
    if session
        .as_ref()
        .is_none_or(|session| session.frame.generation != generation)
    {
        return;
    }
    if let Some(session) = session.take() {
        let picked = point.and_then(|point| session.capture.pixel(point.x, point.y));
        let _ = session.answer.send(picked);
    }
}
