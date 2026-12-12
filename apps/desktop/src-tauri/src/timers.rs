//! Timers in the desktop app (TIMER-1): their file in the data folder, the notification
//! when one ends, and the tray showing what runs.

use std::sync::Arc;

use glinto_builtins::timers::{SystemClock, Timer, TimerHost, Timers, TimersProvider, TrayStatus};
use glinto_config::UserFile;
use glinto_core::SearchEngine;
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::{hud, tray};

/// Name of the timers file in the app's data folder.
const TIMERS_FILE: &str = "timers.json";

/// The sound a finished timer plays with its notification: a system sound by the name each
/// platform's notification service knows (`NSSound` on macOS, the toast sounds on Windows, the
/// freedesktop sound theme elsewhere).
const SOUND: &str = if cfg!(target_os = "macos") {
    "Glass"
} else if cfg!(windows) {
    "Reminder"
} else {
    "alarm-clock-elapsed"
};

/// Reads the saved timers, registers the timer commands and starts ticking.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
) -> Result<Arc<Timers>, Box<dyn std::error::Error>> {
    let file = UserFile::new(app.path().app_data_dir()?.join(TIMERS_FILE));
    let timers = Timers::new(
        Arc::new(DesktopHost { app: app.clone() }),
        Arc::new(SystemClock),
        Some(file),
    );
    engine.register(Arc::new(TimersProvider::new(&timers)));
    timers.start_ticking()?;
    Ok(timers)
}

/// Carries out what timers ask of the app.
struct DesktopHost {
    app: AppHandle,
}

impl TimerHost for DesktopHost {
    fn finished(&self, timer: &Timer, message: &str) {
        let shown = self
            .app
            .notification()
            .builder()
            .title(timer.title())
            .body(message)
            .sound(SOUND)
            .show();
        if let Err(error) = shown {
            // No notification service (a bare X session): the HUD says it instead.
            log::warn!("could not show the timer notification: {error}");
            hud::show(&self.app, &format!("{}: {message}", timer.title()));
        }
    }

    fn set_status(&self, status: Option<&TrayStatus>) {
        tray::set_status(&self.app, status);
    }
}
