//! Timers in the desktop app (TIMER-1): their file in the data folder, telling the user when
//! one ends, and the tray showing what runs.

use std::sync::{Arc, OnceLock, Weak};

use spellbar_builtins::timers::{
    SystemClock, Timer, TimerHost, Timers, TimersProvider, TrayStatus,
};
use spellbar_config::UserFile;
use spellbar_core::SearchEngine;
use tauri::{AppHandle, Manager};

use crate::alert::Action;
use crate::notifications::{self, Notice};
use crate::tray;

/// Name of the timers file in the app's data folder.
const TIMERS_FILE: &str = "timers.json";

/// Reads the saved timers, registers the timer commands and starts ticking.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
) -> Result<Arc<Timers>, Box<dyn std::error::Error>> {
    let file = UserFile::new(app.path().app_data_dir()?.join(TIMERS_FILE));
    let host = Arc::new(DesktopHost {
        app: app.clone(),
        timers: OnceLock::new(),
    });
    let timers = Timers::new(host.clone(), Arc::new(SystemClock), Some(file));
    let _ = host.timers.set(Arc::downgrade(&timers));
    engine.register(Arc::new(TimersProvider::new(&timers)));
    timers.start_ticking()?;
    Ok(timers)
}

/// Carries out what timers ask of the app.
struct DesktopHost {
    app: AppHandle,
    /// The timers, for restarting one from the alert that says it ended.
    timers: OnceLock<Weak<Timers>>,
}

impl TimerHost for DesktopHost {
    fn countdown_started(&self, _timer: &Timer) {
        notifications::prepare(&self.app);
    }

    fn finished(&self, timer: &Timer, message: &str) {
        let restart = self.timers.get().cloned().map(|timers| {
            let id = timer.id;
            Action {
                label: "Restart".into(),
                run: Arc::new(move || {
                    if let Some(timers) = timers.upgrade() {
                        timers.update(id, Timer::restart);
                    }
                }),
            }
        });
        notifications::notify(
            &self.app,
            Notice {
                title: timer.title(),
                body: message.to_owned(),
                sound: true,
                action: restart,
            },
        );
    }

    fn set_status(&self, status: Option<&TrayStatus>) {
        tray::set_status(&self.app, status);
    }
}
