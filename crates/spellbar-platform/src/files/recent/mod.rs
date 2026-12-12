//! The files and folders the user recently opened, as the operating system records them
//! (FILE-8).
//!
//! | Platform | Source | "Used at" |
//! | --- | --- | --- |
//! | Linux | `$XDG_DATA_HOME/recently-used.xbel`, the freedesktop recent files list that GTK, Qt and KDE applications write | The newest `modified`, `visited` and per-application `modified` time |
//! | Windows | The shortcuts in `%APPDATA%\Microsoft\Windows\Recent`, which Explorer and the common file dialogs keep, resolved with `IShellLinkW` | The shortcut's modification time |
//! | macOS | The macOS metadata index: `mdfind` for items with a `kMDItemLastUsedDate` in the last [`MACOS_DAYS`] days, in the home folder | `kMDItemLastUsedDate` |
//!
//! macOS has no single public list of recent documents. The per-application lists in
//! `com.apple.sharedfilelist` are undocumented archives of bookmark data whose format
//! changed between releases, and `NSDocumentController` only knows the calling app's own
//! documents. Launch Services sets `kMDItemLastUsedDate` whenever a file is opened through it
//! (double-click, Open dialogs, `open`), which covers what users think of as recent files,
//! and the metadata index answers queries on it through the documented `mdfind` tool.
//! Applications are left out.
//!
//! [`recent_files`] skips entries whose file no longer exists, keeps one entry per path,
//! sorts them by last use, newest first, and keeps at most [`MAX_RECENT`].
//! [`RecentWatcher`] calls back when the list may have changed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::{Error, Result};

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod macos;
#[cfg(windows)]
mod win;
#[cfg(target_os = "linux")]
mod xbel;

/// Most entries [`recent_files`] returns.
pub const MAX_RECENT: usize = 500;

/// How many days back the macOS metadata query looks.
pub const MACOS_DAYS: u32 = 60;

/// Quiet period after the last change before calling back. Applications rewrite the list
/// several times in a row when they open a file.
pub const DEBOUNCE: Duration = Duration::from_millis(400);

/// A file or folder the user recently opened.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecentFile {
    /// The absolute path.
    pub path: PathBuf,
    /// When it was last used, in Unix milliseconds.
    pub used_at: i64,
    /// Its MIME type, when the operating system recorded one (Linux).
    pub mime_type: Option<String>,
    /// The applications it was opened with, when the operating system recorded them
    /// (Linux), most recent first.
    pub applications: Vec<String>,
}

/// The recently used files and folders that still exist, newest first, at most
/// [`MAX_RECENT`]. Blocking (it reads files or runs a helper); call it off the UI thread.
///
/// Returns [`Error::Unsupported`] where the platform keeps no such list.
pub fn recent_files() -> Result<Vec<RecentFile>> {
    let entries = read_os_list()?;
    Ok(finish(entries, Path::exists, MAX_RECENT))
}

#[cfg(target_os = "linux")]
fn read_os_list() -> Result<Vec<RecentFile>> {
    let Some(path) = xbel::path() else {
        return Ok(Vec::new());
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => xbel::parse(&text).map_err(|message| Error::Parse { path, message }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(Error::io(path, err)),
    }
}

#[cfg(target_os = "macos")]
fn read_os_list() -> Result<Vec<RecentFile>> {
    macos::read()
}

#[cfg(windows)]
fn read_os_list() -> Result<Vec<RecentFile>> {
    win::read(MAX_RECENT)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn read_os_list() -> Result<Vec<RecentFile>> {
    Err(Error::unsupported("recent files on this platform"))
}

/// Keeps the entries that `exists`, one per path (the most recent use, with the
/// applications of all), newest first, at most `limit`.
pub(crate) fn finish(
    entries: Vec<RecentFile>,
    exists: impl Fn(&Path) -> bool,
    limit: usize,
) -> Vec<RecentFile> {
    let mut by_path: HashMap<PathBuf, RecentFile> = HashMap::with_capacity(entries.len());
    for entry in entries {
        match by_path.get_mut(&entry.path) {
            Some(known) => {
                let (newer, older) = if entry.used_at > known.used_at {
                    (entry, std::mem::take(known))
                } else {
                    (std::mem::take(known), entry)
                };
                *known = merge(newer, older);
            }
            None => {
                by_path.insert(entry.path.clone(), entry);
            }
        }
    }
    let mut files: Vec<RecentFile> = by_path.into_values().collect();
    files.sort_by(|a, b| b.used_at.cmp(&a.used_at).then_with(|| a.path.cmp(&b.path)));
    // Checking existence touches the disk, so only as many as are needed.
    let mut kept = Vec::with_capacity(limit.min(files.len()));
    for file in files {
        if kept.len() == limit {
            break;
        }
        if exists(&file.path) {
            kept.push(file);
        }
    }
    kept
}

fn merge(mut newer: RecentFile, older: RecentFile) -> RecentFile {
    if newer.mime_type.is_none() {
        newer.mime_type = older.mime_type;
    }
    for app in older.applications {
        if !newer.applications.contains(&app) {
            newer.applications.push(app);
        }
    }
    newer
}

/// What to watch for changes to the list: a path, whether to watch below it, and the file
/// name events must concern (`None`: any).
struct WatchSpec {
    path: PathBuf,
    recursive: bool,
    file_name: Option<&'static str>,
}

#[cfg(target_os = "linux")]
fn watch_spec() -> Option<WatchSpec> {
    // Applications replace the file by renaming a new one over it, so its folder is watched.
    let path = xbel::path()?;
    Some(WatchSpec {
        path: path.parent()?.to_path_buf(),
        recursive: false,
        file_name: Some(xbel::FILE_NAME),
    })
}

#[cfg(windows)]
fn watch_spec() -> Option<WatchSpec> {
    Some(WatchSpec {
        path: win::recent_dir()?,
        recursive: false,
        file_name: None,
    })
}

#[cfg(target_os = "macos")]
fn watch_spec() -> Option<WatchSpec> {
    // The metadata index cannot be watched without a live query; the shared file lists,
    // which the system updates whenever an application opens a document, can.
    Some(WatchSpec {
        path: macos::shared_file_lists()?,
        recursive: true,
        file_name: None,
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn watch_spec() -> Option<WatchSpec> {
    None
}

/// Calls back when the list of recent files may have changed, after changes settle for
/// [`DEBOUNCE`]. The callback runs on the watcher's own thread and should read the list
/// again with [`recent_files`]. Watching stops when the value is dropped.
pub struct RecentWatcher {
    // Dropping the watcher drops the sender inside its event handler, which ends the thread.
    _watcher: RecommendedWatcher,
    path: PathBuf,
}

impl std::fmt::Debug for RecentWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecentWatcher")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl RecentWatcher {
    /// Starts watching the platform's list. Returns [`Error::Unsupported`] where there is
    /// nothing to watch.
    pub fn new<F>(on_change: F) -> Result<Self>
    where
        F: FnMut() + Send + 'static,
    {
        let spec = watch_spec().ok_or_else(|| Error::unsupported("watching recent files"))?;
        Self::with_spec(spec, on_change)
    }

    fn with_spec<F>(spec: WatchSpec, on_change: F) -> Result<Self>
    where
        F: FnMut() + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel();
        let file_name = spec.file_name;
        let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            match result {
                Ok(event) if is_relevant(&event, file_name) => {
                    // The receiver only goes away while the watcher is being dropped.
                    let _ = sender.send(());
                }
                Ok(_) => {}
                Err(err) => log::warn!("recent files watcher error: {err}"),
            }
        })?;
        let mode = if spec.recursive {
            RecursiveMode::Recursive
        } else {
            RecursiveMode::NonRecursive
        };
        watcher.watch(&spec.path, mode)?;
        std::thread::Builder::new()
            .name("recent-files-watcher".into())
            .spawn(move || debounce(&receiver, on_change))
            .map_err(|err| Error::os("thread spawn", err))?;
        Ok(Self {
            _watcher: watcher,
            path: spec.path,
        })
    }

    /// The file or folder being watched.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Whether an event may change the list: a change (not a read) of the named file, or of
/// anything when no name is given.
fn is_relevant(event: &Event, file_name: Option<&str>) -> bool {
    let changes = match event.kind {
        EventKind::Access(_) | EventKind::Other => false,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) | EventKind::Any => true,
    };
    changes
        && file_name.is_none_or(|name| {
            event
                .paths
                .iter()
                .any(|path| path.file_name().is_some_and(|n| n == name))
        })
}

fn debounce<F: FnMut()>(changes: &Receiver<()>, mut on_change: F) {
    while changes.recv().is_ok() {
        loop {
            match changes.recv_timeout(DEBOUNCE) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        on_change();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::RecvTimeoutError;

    use notify::event::{AccessKind, CreateKind, ModifyKind};

    use super::*;

    fn file(path: &str, used_at: i64, app: &str) -> RecentFile {
        RecentFile {
            path: PathBuf::from(path),
            used_at,
            mime_type: None,
            applications: vec![app.into()],
        }
    }

    #[test]
    fn keeps_existing_files_once_newest_first() {
        let entries = vec![
            file("/a", 10, "Editor"),
            file("/gone", 50, "Editor"),
            file("/b", 30, "Viewer"),
            file("/a", 40, "Viewer"),
            file("/c", 20, "Editor"),
        ];
        let kept = finish(entries, |path| path != Path::new("/gone"), 10);
        let paths: Vec<_> = kept
            .iter()
            .map(|f| f.path.to_str().expect("utf-8"))
            .collect();
        assert_eq!(paths, ["/a", "/b", "/c"]);
        assert_eq!(kept[0].used_at, 40);
        assert_eq!(kept[0].applications, ["Viewer", "Editor"]);
    }

    #[test]
    fn stops_checking_once_enough_are_kept() {
        let checked = std::cell::Cell::new(0);
        let entries = (0..100)
            .map(|i| file(&format!("/f{i}"), i, "App"))
            .collect();
        let kept = finish(
            entries,
            |_| {
                checked.set(checked.get() + 1);
                true
            },
            5,
        );
        assert_eq!(kept.len(), 5);
        assert_eq!(kept[0].used_at, 99);
        assert_eq!(checked.get(), 5);
    }

    #[test]
    fn merging_keeps_a_known_mime_type() {
        let mut older = file("/a", 1, "A");
        older.mime_type = Some("text/plain".into());
        let merged = merge(file("/a", 2, "B"), older);
        assert_eq!(merged.mime_type.as_deref(), Some("text/plain"));
        assert_eq!(merged.applications, ["B", "A"]);
    }

    #[test]
    fn only_changes_of_the_list_file_count() {
        let event = |kind, path: &str| Event::new(kind).add_path(PathBuf::from(path));
        let name = Some("recently-used.xbel");
        assert!(is_relevant(
            &event(EventKind::Create(CreateKind::File), "/d/recently-used.xbel"),
            name
        ));
        assert!(!is_relevant(
            &event(EventKind::Create(CreateKind::File), "/d/other.txt"),
            name
        ));
        assert!(!is_relevant(
            &event(EventKind::Access(AccessKind::Any), "/d/recently-used.xbel"),
            name
        ));
        assert!(is_relevant(
            &event(EventKind::Modify(ModifyKind::Any), "/d/x.lnk"),
            None
        ));
    }

    #[test]
    fn the_watcher_calls_back_once_per_burst() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (sender, receiver) = mpsc::channel();
        let watcher = RecentWatcher::with_spec(
            WatchSpec {
                path: dir.path().to_path_buf(),
                recursive: false,
                file_name: Some("list.xbel"),
            },
            move || {
                let _ = sender.send(());
            },
        )
        .expect("watching");
        assert_eq!(watcher.path(), dir.path());
        std::fs::write(dir.path().join("unrelated"), "x").expect("written");
        assert_eq!(
            receiver.recv_timeout(DEBOUNCE * 3),
            Err(RecvTimeoutError::Timeout)
        );
        for i in 0..3 {
            std::fs::write(dir.path().join("list.xbel"), format!("{i}")).expect("written");
        }
        receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("called back");
        // The writes are coalesced. On a loaded machine the file system events of one burst
        // can arrive spread out, so allow a second call, but never one per write.
        let mut calls = 1;
        while receiver.recv_timeout(DEBOUNCE * 3).is_ok() {
            calls += 1;
        }
        assert!(
            calls < 3,
            "called back {calls} times for one burst of 3 writes"
        );
    }
}
