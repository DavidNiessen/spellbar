//! Rescans applications when an application folder changes.

use std::path::PathBuf;
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, Debouncer, new_debouncer};

use super::AppEntry;
use crate::Result;

/// Quiet period after the last change before rescanning. Installers touch many files.
pub const DEBOUNCE: Duration = Duration::from_millis(500);

/// Watches the application folders and calls back with a fresh [`super::discover`] result
/// after changes settle for [`DEBOUNCE`].
///
/// The callback runs on the watcher's own thread. Watching stops when the value is dropped.
///
/// Limitations: folders that do not exist when the watcher starts are not watched (a rescan
/// on startup or on a timer covers apps installed into them later), and packaged Windows
/// apps are installed outside the watched Start menu folders.
pub struct AppWatcher {
    _debouncer: Debouncer<RecommendedWatcher>,
    dirs: Vec<PathBuf>,
}

impl std::fmt::Debug for AppWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppWatcher")
            .field("dirs", &self.dirs)
            .finish_non_exhaustive()
    }
}

impl AppWatcher {
    /// Starts watching the platform's application folders ([`super::app_dirs`]).
    pub fn new<F>(on_change: F) -> Result<Self>
    where
        F: FnMut(Result<Vec<AppEntry>>) + Send + 'static,
    {
        Self::with_dirs(super::app_dirs(), on_change)
    }

    /// Starts watching `dirs` recursively; missing folders are skipped.
    pub fn with_dirs<F>(dirs: Vec<PathBuf>, mut on_change: F) -> Result<Self>
    where
        F: FnMut(Result<Vec<AppEntry>>) + Send + 'static,
    {
        let mut debouncer =
            new_debouncer(DEBOUNCE, move |result: DebounceEventResult| match result {
                Ok(events) if events.is_empty() => {}
                Ok(events) => {
                    log::debug!("{} application folder change(s), rescanning", events.len());
                    on_change(super::discover());
                }
                Err(err) => log::warn!("application folder watcher error: {err}"),
            })?;
        let mut watched = Vec::new();
        for dir in dirs {
            if !dir.is_dir() {
                continue;
            }
            match debouncer.watcher().watch(&dir, RecursiveMode::Recursive) {
                Ok(()) => watched.push(dir),
                Err(err) => log::warn!("cannot watch {}: {err}", dir.display()),
            }
        }
        Ok(Self {
            _debouncer: debouncer,
            dirs: watched,
        })
    }

    /// The folders being watched.
    pub fn dirs(&self) -> &[PathBuf] {
        &self.dirs
    }
}
