//! Performance events for the harness (`crates/spellbar-perf`, `pnpm perf`).
//!
//! Off unless `SPELLBAR_PERF_REPORT` names a file. Then the app appends one JSON object per
//! line to it: `{"event":"ready","at":…}` once the bar's page has rendered its first state
//! (it starts hidden, so nothing is painted yet; `at` in milliseconds since the Unix epoch, so the harness can measure from the moment it
//! started the process), and `{"event":"barShown","ms":…}` each time the bar was shown and
//! painted, measured from the moment the app started showing it (as for the hotkey).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use specta::Type;

/// The environment variable naming the report file.
const REPORT_ENV: &str = "SPELLBAR_PERF_REPORT";

/// The open report, when the harness asked for one.
static REPORT: OnceLock<Option<Mutex<File>>> = OnceLock::new();

/// When the bar last started showing.
static SHOWING: Mutex<Option<Instant>> = Mutex::new(None);

fn report() -> Option<&'static Mutex<File>> {
    REPORT
        .get_or_init(|| {
            let path = std::env::var_os(REPORT_ENV)?;
            match OpenOptions::new().create(true).append(true).open(&path) {
                Ok(file) => Some(Mutex::new(file)),
                Err(error) => {
                    log::error!("could not open the performance report: {error}");
                    None
                }
            }
        })
        .as_ref()
}

fn write(line: &serde_json::Value) {
    let Some(report) = report() else {
        return;
    };
    let mut file = report.lock().unwrap_or_else(PoisonError::into_inner);
    if let Err(error) = writeln!(file, "{line}").and_then(|()| file.flush()) {
        log::warn!("could not write the performance report: {error}");
    }
}

/// Whether the harness asked for a report.
pub fn enabled() -> bool {
    report().is_some()
}

/// Notes that the bar starts showing.
pub fn showing() {
    if enabled() {
        *SHOWING.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }
}

/// What the bar's page has just painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PerfMark {
    /// Its first state after loading.
    Ready,
    /// The bar after it was shown.
    BarShown,
}

/// Whether the page should report what it painted.
#[tauri::command]
pub fn perf_enabled() -> bool {
    enabled()
}

/// Reports that the bar's page painted `mark`.
#[tauri::command]
pub fn perf_mark(mark: PerfMark) {
    match mark {
        PerfMark::Ready => {
            let at = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0.0, |since| since.as_secs_f64() * 1000.0);
            write(&serde_json::json!({ "event": "ready", "at": at }));
        }
        PerfMark::BarShown => {
            let started = SHOWING
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(started) = started {
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                write(&serde_json::json!({ "event": "barShown", "ms": ms }));
            }
        }
    }
}
