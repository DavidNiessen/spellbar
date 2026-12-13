//! Spellbar's user-editable files.
//!
//! Snippets, quicklinks and settings live in plain text files in the config folder, so users
//! can edit them by hand, keep them in version control and share them. The app edits the same
//! files. This crate gives both sides what they need:
//!
//! - [`UserFile::write`] replaces a file atomically: a crash or a full disk never leaves a
//!   half-written file behind, and an editor that has the file open sees one complete change.
//! - [`UserFile::watch`] calls back when the file changes on disk, after changes settle, so a
//!   hand edit takes effect without a restart. Writes made through the same [`UserFile`] are
//!   not reported back: the app already knows what it wrote.
//! - [`watch_folder`] does the same for a folder of files read as a whole, such as themes.
//! - [`ConfigStore`] keeps a parsed file in memory and in step with the disk, and saves edits
//!   without overwriting what the user changed by hand.
//! - [`list`] reads and edits lists of TOML tables such as `[[snippets]]` in place, so
//!   comments and formatting survive.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

pub mod list;
mod store;

pub use store::{ConfigDocument, ConfigStore, SaveError};

/// Quiet period after the last change on disk before the file is read again. Editors often
/// save in several steps (truncate, write, rename).
pub const DEBOUNCE: Duration = Duration::from_millis(150);

/// A text file the user may edit by hand while the app reads and writes it too.
#[derive(Debug, Clone)]
pub struct UserFile {
    path: PathBuf,
    /// Hash of the contents the app last read or wrote, to tell its own writes from edits.
    known: Arc<Mutex<Option<u64>>>,
}

impl UserFile {
    /// The file at `path`, which need not exist yet.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            known: Arc::new(Mutex::new(None)),
        }
    }

    /// The file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file's contents, or `None` when it does not exist.
    ///
    /// # Errors
    ///
    /// Fails when the file exists but cannot be read, or is not UTF-8.
    pub fn read(&self) -> io::Result<Option<String>> {
        match fs::read_to_string(&self.path) {
            Ok(text) => {
                self.remember(&text);
                Ok(Some(text))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                *self.known.lock().unwrap_or_else(PoisonError::into_inner) = None;
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Replaces the file's contents atomically, creating its folder if needed.
    ///
    /// The text goes to a temporary file next to it, which is flushed to disk and then
    /// renamed over the file. The file keeps its permissions on Unix.
    ///
    /// # Errors
    ///
    /// Fails when the folder cannot be created or the file cannot be written; the file is
    /// then unchanged.
    pub fn write(&self, text: &str) -> io::Result<()> {
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir)?;
        let name = self
            .path
            .file_name()
            .map_or_else(|| "file".into(), |name| name.to_string_lossy().into_owned());
        let temp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
        let written = (|| {
            let mut file = fs::File::create(&temp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            #[cfg(unix)]
            if let Ok(metadata) = fs::metadata(&self.path) {
                fs::set_permissions(&temp, metadata.permissions())?;
            }
            // Remember before the rename, so the watcher never mistakes this write for an edit.
            self.remember(text);
            fs::rename(&temp, &self.path)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&temp);
        }
        written
    }

    /// Calls `on_change` with the new contents (`None` once the file is deleted) whenever the
    /// file changes on disk other than through this [`UserFile`], after changes settle for
    /// [`DEBOUNCE`]. The callback runs on the watcher's thread; watching stops when the
    /// returned value is dropped.
    ///
    /// The folder is watched rather than the file, so the file may be created, deleted or
    /// replaced (as most editors save) and still be followed.
    ///
    /// # Errors
    ///
    /// Fails when the folder cannot be created or watched.
    pub fn watch(
        &self,
        mut on_change: impl FnMut(Option<String>) + Send + 'static,
    ) -> io::Result<FileWatch> {
        let dir = self
            .path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        fs::create_dir_all(&dir)?;
        let (sender, receiver) = mpsc::channel();
        let target = self.path.file_name().map(ToOwned::to_owned);
        let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            match result {
                Ok(event)
                    if is_change(event.kind)
                        && event
                            .paths
                            .iter()
                            .any(|path| path.file_name() == target.as_deref()) =>
                {
                    // The receiver only goes away while the watch is being dropped.
                    let _ = sender.send(());
                }
                Ok(_) => {}
                Err(error) => log::warn!("file watcher error: {error}"),
            }
        })
        .map_err(io::Error::other)?;
        watcher
            .watch(&dir, RecursiveMode::NonRecursive)
            .map_err(io::Error::other)?;

        let file = self.clone();
        std::thread::Builder::new()
            .name("config-watch".into())
            .spawn(move || {
                while receiver.recv().is_ok() {
                    // Wait until the changes settle.
                    loop {
                        match receiver.recv_timeout(DEBOUNCE) {
                            Ok(()) => {}
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    if let Disk::Changed(contents) = file.check() {
                        on_change(contents);
                    }
                }
            })?;
        Ok(FileWatch { _watcher: watcher })
    }

    /// Reads the file and tells whether it differs from what the app last read or wrote.
    fn check(&self) -> Disk {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                log::warn!("cannot read {}: {error}", self.path.display());
                return Disk::Unchanged;
            }
        };
        let hash = text.as_deref().map(hash);
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if *known == hash {
            return Disk::Unchanged;
        }
        *known = hash;
        Disk::Changed(text)
    }

    fn remember(&self, text: &str) {
        *self.known.lock().unwrap_or_else(PoisonError::into_inner) = Some(hash(text));
    }
}

/// Calls `on_change` whenever a file in `dir` (and its subfolders when `recursive`) is
/// created, changed or deleted, after changes settle for [`DEBOUNCE`]. Files whose names start
/// with a dot (such as the temporary files of [`UserFile::write`]) are left out. The callback
/// runs on the watcher's thread; watching stops when the returned value is dropped.
///
/// For folders of user files the app reads as a whole, such as themes, where every change
/// means reading the folder again.
///
/// # Errors
///
/// Fails when the folder cannot be created or watched.
pub fn watch_folder(
    dir: &Path,
    recursive: bool,
    mut on_change: impl FnMut() + Send + 'static,
) -> io::Result<FileWatch> {
    fs::create_dir_all(dir)?;
    let (sender, receiver) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
        match result {
            Ok(event)
                if is_change(event.kind)
                    && event.paths.iter().any(|path| {
                        path.file_name()
                            .is_some_and(|name| !name.to_string_lossy().starts_with('.'))
                    }) =>
            {
                // The receiver only goes away while the watch is being dropped.
                let _ = sender.send(());
            }
            Ok(_) => {}
            Err(error) => log::warn!("folder watcher error: {error}"),
        }
    })
    .map_err(io::Error::other)?;
    watcher
        .watch(
            dir,
            if recursive {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            },
        )
        .map_err(io::Error::other)?;
    std::thread::Builder::new()
        .name("folder-watch".into())
        .spawn(move || {
            while receiver.recv().is_ok() {
                loop {
                    match receiver.recv_timeout(DEBOUNCE) {
                        Ok(()) => {}
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                on_change();
            }
        })?;
    Ok(FileWatch { _watcher: watcher })
}

/// What a look at the file on disk found.
enum Disk {
    /// It holds what the app last read or wrote.
    Unchanged,
    /// It holds something else, or (`None`) was deleted.
    Changed(Option<String>),
}

/// Watches a [`UserFile`] until dropped.
pub struct FileWatch {
    // Dropping the watcher drops the sender in its handler, which ends the thread.
    _watcher: RecommendedWatcher,
}

impl std::fmt::Debug for FileWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileWatch").finish_non_exhaustive()
    }
}

fn is_change(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    )
}

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("spellbar-config-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn writes_replace_the_file_and_create_its_folder() {
        let dir = temp_dir("write");
        let file = UserFile::new(dir.join("nested").join("snippets.toml"));
        assert_eq!(file.read().expect("readable"), None);
        file.write("a = 1\n").expect("written");
        file.write("a = 2\n").expect("written");
        assert_eq!(file.read().expect("readable").as_deref(), Some("a = 2\n"));
        // No temporary files are left behind.
        let entries: Vec<_> = fs::read_dir(dir.join("nested"))
            .expect("listed")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from("snippets.toml")]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn writes_keep_permissions() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = temp_dir("mode");
        let file = UserFile::new(dir.join("private.toml"));
        file.write("x").expect("written");
        fs::set_permissions(file.path(), fs::Permissions::from_mode(0o600)).expect("chmod");
        file.write("y").expect("written");
        let mode = fs::metadata(file.path())
            .expect("exists")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    fn wait_for(receiver: &mpsc::Receiver<Option<String>>) -> Option<String> {
        receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("a change is reported")
    }

    #[test]
    fn edits_are_reported_and_own_writes_are_not() {
        let dir = temp_dir("watch");
        let file = UserFile::new(dir.join("snippets.toml"));
        file.write("one").expect("written");
        let (sender, receiver) = mpsc::channel();
        let _watch = file
            .watch(move |contents| {
                let _ = sender.send(contents);
            })
            .expect("watching");

        // A write by the app is not reported.
        file.write("two").expect("written");
        let started = Instant::now();
        assert!(
            receiver.recv_timeout(DEBOUNCE * 4).is_err(),
            "own write reported"
        );
        assert!(started.elapsed() >= DEBOUNCE);

        // A hand edit is, once.
        fs::write(file.path(), "three").expect("edited");
        assert_eq!(wait_for(&receiver).as_deref(), Some("three"));

        // So is an editor that saves by replacing the file.
        let other = dir.join("snippets.toml.new");
        fs::write(&other, "four").expect("written");
        fs::rename(&other, file.path()).expect("renamed");
        assert_eq!(wait_for(&receiver).as_deref(), Some("four"));

        fs::remove_file(file.path()).expect("deleted");
        assert_eq!(wait_for(&receiver), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_changes_are_reported_once_settled() {
        let dir = temp_dir("folder");
        let (sender, receiver) = mpsc::channel();
        let _watch = watch_folder(&dir, true, move || {
            let _ = sender.send(());
        })
        .expect("watching");
        let nested = dir.join("acme.midnight");
        fs::create_dir_all(&nested).expect("folder");
        fs::write(nested.join("theme.json"), "{}").expect("written");
        fs::write(dir.join("a.json"), "{}").expect("written");
        assert!(receiver.recv_timeout(Duration::from_secs(5)).is_ok());
        // Several changes in a row are one report.
        assert!(receiver.recv_timeout(DEBOUNCE * 3).is_err());
        // Hidden files, like the temporary files of writes, are not reported.
        fs::write(dir.join(".a.json.1.tmp"), "{}").expect("written");
        assert!(receiver.recv_timeout(DEBOUNCE * 3).is_err());
        fs::remove_file(dir.join("a.json")).expect("deleted");
        assert!(receiver.recv_timeout(Duration::from_secs(5)).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }
}
