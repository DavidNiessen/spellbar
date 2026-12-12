//! Remembers where the settings window was and how large, in the data folder: a window's
//! place belongs to one machine's displays, so it stays out of the config folder, which
//! users sync.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, WebviewWindow, WebviewWindowBuilder, Wry};

/// File in the app's data folder.
const FILE: &str = "settings-window.json";

/// The window's frame in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    maximized: bool,
}

impl Placement {
    /// Gives a new window this frame.
    pub fn apply(
        self,
        builder: WebviewWindowBuilder<'_, Wry, AppHandle>,
    ) -> WebviewWindowBuilder<'_, Wry, AppHandle> {
        builder
            .inner_size(self.width, self.height)
            .position(self.x, self.y)
            .maximized(self.maximized)
    }
}

/// The saved frame, if it is still on one of the displays.
pub fn load(app: &AppHandle) -> Option<Placement> {
    let path = app.path().app_data_dir().ok()?.join(FILE);
    let text = std::fs::read_to_string(path).ok()?;
    let placement: Placement = serde_json::from_str(&text).ok()?;
    if !(placement.width.is_finite() && placement.height.is_finite())
        || placement.width < 100.0
        || placement.height < 100.0
    {
        return None;
    }
    // A display that was unplugged would leave the window out of reach.
    let monitors = app.available_monitors().ok()?;
    let visible = monitors.iter().any(|monitor| {
        let scale = monitor.scale_factor();
        let origin = monitor.position().to_logical::<f64>(scale);
        let size = monitor.size().to_logical::<f64>(scale);
        let (x, y) = (placement.x + 40.0, placement.y + 20.0);
        x >= origin.x && y >= origin.y && x < origin.x + size.width && y < origin.y + size.height
    });
    visible.then_some(placement)
}

/// Saves the window's frame.
pub fn save(app: &AppHandle, window: &WebviewWindow) {
    let Ok(scale) = window.scale_factor() else {
        return;
    };
    let maximized = window.is_maximized().unwrap_or(false);
    let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) else {
        return;
    };
    let position = position.to_logical::<f64>(scale);
    let size = size.to_logical::<f64>(scale);
    let placement = Placement {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        maximized,
    };
    let Ok(dir) = app.path().app_data_dir() else {
        return;
    };
    let written = serde_json::to_string(&placement)
        .map_err(std::io::Error::other)
        .and_then(|text| std::fs::write(dir.join(FILE), text));
    if let Err(error) = written {
        log::warn!("could not remember the settings window's place: {error}");
    }
}
