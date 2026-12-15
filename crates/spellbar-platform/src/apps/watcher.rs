//! Rescans applications when an application folder changes.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use notify::event::{AccessKind, AccessMode, MetadataKind, ModifyKind};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use super::AppEntry;
use crate::{Error, Result};

/// Quiet period after the last change before rescanning. Installers touch many files.
pub const DEBOUNCE: Duration = Duration::from_millis(500);

/// Longest a rescan waits while changes keep arriving, so a long installation still shows its
/// apps as they appear rather than only at the end.
pub const MAX_DELAY: Duration = Duration::from_secs(5);

/// Watches the application folders and calls back with a fresh [`super::discover`] result
/// after changes settle for [`DEBOUNCE`] (or at the latest [`MAX_DELAY`] after the first one).
///
/// Only changes to the folders' contents count. Reading them does not: a rescan opens every
/// entry, and on Linux opening a file is itself a file system event, so reacting to it would
/// rescan forever.
///
/// The callback runs on the watcher's own thread. Watching stops when the value is dropped.
///
/// Limitations: folders that do not exist when the watcher starts are not watched (a rescan
/// on startup or on a timer covers apps installed into them later), and packaged Windows
/// apps are installed outside the watched Start menu folders.
pub struct AppWatcher {
    // Dropping the watcher drops the sender inside its event handler, which ends the thread.
    _watcher: RecommendedWatcher,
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
    pub fn with_dirs<F>(dirs: Vec<PathBuf>, on_change: F) -> Result<Self>
    where
        F: FnMut(Result<Vec<AppEntry>>) + Send + 'static,
    {
        Self::with_dirs_and_scan(dirs, super::discover, on_change)
    }

    /// [`Self::with_dirs`] with the scan injected, so tests can observe rescans without
    /// depending on the applications installed on the machine running them.
    fn with_dirs_and_scan<S, F>(dirs: Vec<PathBuf>, scan: S, on_change: F) -> Result<Self>
    where
        S: FnMut() -> Result<Vec<AppEntry>> + Send + 'static,
        F: FnMut(Result<Vec<AppEntry>>) + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            match result {
                Ok(event) if is_content_change(event.kind) => {
                    // The receiver only goes away while the watcher is being dropped.
                    let _ = sender.send(());
                }
                Ok(_) => {}
                Err(err) => log::warn!("application folder watcher error: {err}"),
            }
        })?;

        let mut watched_dirs = Vec::new();
        for dir in dirs {
            if !dir.is_dir() {
                continue;
            }
            match watcher.watch(&dir, RecursiveMode::Recursive) {
                Ok(()) => watched_dirs.push(dir),
                Err(err) => log::warn!("cannot watch {}: {err}", dir.display()),
            }
        }

        std::thread::Builder::new()
            .name("app-watcher".into())
            .spawn(move || debounce(&receiver, scan, on_change))
            .map_err(|err| Error::Os {
                api: "thread spawn",
                message: err.to_string(),
            })?;

        Ok(Self {
            _watcher: watcher,
            dirs: watched_dirs,
        })
    }

    /// The folders being watched.
    pub fn dirs(&self) -> &[PathBuf] {
        &self.dirs
    }
}

/// Whether an event can change which applications exist. Reads (opening, closing without
/// writing, access-time updates) cannot.
fn is_content_change(kind: EventKind) -> bool {
    match kind {
        EventKind::Access(access) => access == AccessKind::Close(AccessMode::Write),
        EventKind::Modify(modify) => modify != ModifyKind::Metadata(MetadataKind::AccessTime),
        EventKind::Other => false,
        // `Any` is a backend that could not classify the event, which may be a real change.
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Any => true,
    }
}

/// Runs `scan` once per burst of changes until the watcher is dropped.
fn debounce<S, F>(changes: &Receiver<()>, mut scan: S, mut on_change: F)
where
    S: FnMut() -> Result<Vec<AppEntry>>,
    F: FnMut(Result<Vec<AppEntry>>),
{
    while changes.recv().is_ok() {
        let first = Instant::now();
        let mut count = 1_usize;
        loop {
            let wait = DEBOUNCE.min(MAX_DELAY.saturating_sub(first.elapsed()));
            if wait.is_zero() {
                break;
            }
            match changes.recv_timeout(wait) {
                Ok(()) => count += 1,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        log::debug!("{count} application folder change(s), rescanning");
        on_change(scan());
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Read;
    use std::sync::mpsc::Sender;

    use notify::event::{CreateKind, DataChange, RemoveKind, RenameMode};

    use super::*;

    #[test]
    fn only_content_changes_count() {
        for kind in [
            EventKind::Create(CreateKind::File),
            EventKind::Remove(RemoveKind::Folder),
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
            EventKind::Modify(ModifyKind::Metadata(MetadataKind::Permissions)),
            EventKind::Access(AccessKind::Close(AccessMode::Write)),
            EventKind::Any,
        ] {
            assert!(is_content_change(kind), "{kind:?}");
        }
        for kind in [
            EventKind::Access(AccessKind::Open(AccessMode::Any)),
            EventKind::Access(AccessKind::Read),
            EventKind::Access(AccessKind::Close(AccessMode::Read)),
            EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime)),
            EventKind::Other,
        ] {
            assert!(!is_content_change(kind), "{kind:?}");
        }
    }

    fn counting_watcher(dir: PathBuf) -> (AppWatcher, Receiver<()>) {
        let (sender, receiver): (Sender<()>, _) = mpsc::channel();
        let watcher = AppWatcher::with_dirs_and_scan(
            vec![dir],
            || Ok(Vec::new()),
            move |_| {
                let _ = sender.send(());
            },
        )
        .expect("watcher");
        (watcher, receiver)
    }

    #[test]
    fn reading_entries_does_not_rescan() {
        let root = tempfile::tempdir().expect("tempdir");
        let entry = root.path().join("app.desktop");
        fs::write(&entry, "[Desktop Entry]\nName=App\n").expect("write");
        let (watcher, rescans) = counting_watcher(root.path().to_path_buf());
        assert_eq!(watcher.dirs(), [root.path()]);
        // Every event the folder sees, so a failure says which one caused the rescan.
        let (event_sender, events) = mpsc::channel();
        let mut recorder = notify::recommended_watcher(move |event| {
            let _ = event_sender.send(event);
        })
        .expect("recorder");
        recorder
            .watch(root.path(), RecursiveMode::Recursive)
            .expect("watch");
        // macOS may still deliver the entry's creation, from just before watching started:
        // let that settle first.
        for _ in 0..5 {
            if rescans.recv_timeout(DEBOUNCE * 3).is_err() {
                break;
            }
        }
        events.try_iter().for_each(drop);

        // What a rescan does to every entry; reacting to it would rescan forever.
        for _ in 0..5 {
            let mut contents = String::new();
            fs::File::open(&entry)
                .and_then(|mut file| file.read_to_string(&mut contents))
                .expect("read");
        }
        let rescan = rescans.recv_timeout(DEBOUNCE * 3);
        let seen: Vec<_> = events.try_iter().collect();
        assert_eq!(
            rescan,
            Err(RecvTimeoutError::Timeout),
            "rescanned after {seen:#?}"
        );
    }

    #[test]
    fn a_burst_of_changes_rescans_once() {
        let root = tempfile::tempdir().expect("tempdir");
        let (_watcher, rescans) = counting_watcher(root.path().to_path_buf());

        let started = Instant::now();
        for index in 0..10 {
            fs::write(root.path().join(format!("app{index}.desktop")), "x").expect("write");
        }
        rescans
            .recv_timeout(Duration::from_secs(10))
            .expect("rescan");
        assert!(
            started.elapsed() >= DEBOUNCE,
            "the rescan must wait for quiet"
        );
        assert_eq!(
            rescans.recv_timeout(DEBOUNCE * 2),
            Err(RecvTimeoutError::Timeout),
            "one burst, one rescan"
        );
    }

    #[test]
    fn dropping_the_watcher_stops_the_thread() {
        let root = tempfile::tempdir().expect("tempdir");
        let (watcher, rescans) = counting_watcher(root.path().to_path_buf());
        drop(watcher);
        // The thread owns the callback; once it exits, the callback's sender is gone.
        assert_eq!(
            rescans.recv_timeout(Duration::from_secs(5)),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn missing_folders_are_skipped() {
        let root = tempfile::tempdir().expect("tempdir");
        let (watcher, _rescans) = counting_watcher(root.path().join("missing"));
        assert!(watcher.dirs().is_empty());
    }
}
