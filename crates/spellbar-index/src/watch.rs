//! Following changes on disk.
//!
//! macOS (`FSEvents`) and Windows (`ReadDirectoryChangesW`) watch a whole tree with one
//! subscription, so each root is watched recursively. Linux's inotify watches single folders,
//! and a recursive watch would also cover the excluded ones (`node_modules`, caches), which
//! can hold most folders of a home folder; there every indexed folder gets a watch of its own.
//! When the system's limit on watches (`fs.inotify.max_user_watches`) is reached, the rest is
//! not watched and the index relies on periodic checks.
//!
//! Events name folders to read again: the parent of whatever was created, removed or
//! renamed. File contents do not matter to the names, so writes only change what is indexed
//! when they are to ignore files; the files written are noted for followers of the index that
//! read contents ([`crate::IndexChange`]).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use notify::event::{EventKind, ModifyKind};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

use crate::crawl::Mode;
use crate::rules;

/// Watches the index's folders.
pub(crate) struct FolderWatch {
    watcher: RecommendedWatcher,
    /// Folders are watched one by one (Linux).
    per_folder: bool,
    /// Watches could not be added: the system's limit was reached.
    exhausted: bool,
    watched: usize,
}

impl std::fmt::Debug for FolderWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FolderWatch")
            .field("per_folder", &self.per_folder)
            .field("exhausted", &self.exhausted)
            .field("watched", &self.watched)
            .finish_non_exhaustive()
    }
}

impl FolderWatch {
    pub(crate) fn new(
        handler: impl Fn(notify::Result<Event>) + Send + 'static,
    ) -> notify::Result<Self> {
        Ok(Self {
            watcher: notify::recommended_watcher(handler)?,
            per_folder: cfg!(target_os = "linux"),
            exhausted: false,
            watched: 0,
        })
    }

    /// Whether folders must be watched one by one, see [`watch_folders`](Self::watch_folders).
    pub(crate) fn per_folder(&self) -> bool {
        self.per_folder
    }

    /// Whether every folder is watched.
    pub(crate) fn is_complete(&self) -> bool {
        !self.exhausted
    }

    /// Watches the roots with everything below them, where the platform can.
    pub(crate) fn watch_roots(&mut self, roots: &[PathBuf]) {
        if self.per_folder {
            return;
        }
        for root in roots {
            match self.watcher.watch(root, RecursiveMode::Recursive) {
                Ok(()) => self.watched += 1,
                Err(err) => {
                    log::warn!("not watching {} for changes: {err}", root.display());
                    self.exhausted = true;
                }
            }
        }
    }

    /// Watches folders one by one, where the platform needs that.
    pub(crate) fn watch_folders(&mut self, folders: &[PathBuf]) {
        if !self.per_folder || self.exhausted {
            return;
        }
        for folder in folders {
            match self.watcher.watch(folder, RecursiveMode::NonRecursive) {
                Ok(()) => self.watched += 1,
                Err(err) if matches!(err.kind, notify::ErrorKind::MaxFilesWatch) => {
                    log::warn!(
                        "the system allows no more than {} folder watches; the file index \
                         checks the remaining folders periodically",
                        self.watched
                    );
                    self.exhausted = true;
                    return;
                }
                // The folder went away meanwhile; its parent's event follows.
                Err(err) => log::debug!("not watching {}: {err}", folder.display()),
            }
        }
    }
}

/// What an event asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Changes {
    /// Folders to read again, and how far.
    pub(crate) folders: HashMap<PathBuf, Mode>,
    /// Files whose contents were written, at most [`MAX_WRITTEN`].
    pub(crate) written: HashSet<PathBuf>,
    /// Events were lost: check everything.
    pub(crate) everything: bool,
}

/// Most written files remembered between two reads of the changes; more mean that
/// everything is checked.
pub(crate) const MAX_WRITTEN: usize = 10_000;

impl Changes {
    /// Adds what `event` asks for.
    pub(crate) fn add(&mut self, event: &Event) {
        if event.need_rescan() {
            self.everything = true;
            return;
        }
        let content = match event.kind {
            EventKind::Access(_) => return,
            // Windows does not say what changed (`Modify(Any)`); renames come as their own
            // events there, so it is a write.
            EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Metadata(_) | ModifyKind::Any) => {
                true
            }
            _ => false,
        };
        for path in &event.paths {
            let name = path.file_name().unwrap_or_default();
            let rule_file = name == rules::GITIGNORE || name == rules::IGNORE;
            if content && !rule_file {
                if self.written.len() < MAX_WRITTEN {
                    self.written.insert(path.clone());
                } else {
                    self.everything = true;
                }
                continue;
            }
            let Some(parent) = path.parent() else {
                continue;
            };
            let mode = if rule_file || name == rules::GIT {
                Mode::Full
            } else {
                Mode::Changed
            };
            self.mark(parent, mode);
        }
    }

    fn mark(&mut self, folder: &Path, mode: Mode) {
        let entry = self.folders.entry(folder.to_path_buf()).or_insert(mode);
        if mode == Mode::Full {
            *entry = Mode::Full;
        }
    }
}

#[cfg(test)]
mod tests {
    use notify::event::{AccessKind, CreateKind, DataChange, RemoveKind, RenameMode};

    use super::*;

    fn event(kind: EventKind, paths: &[&str]) -> Event {
        let mut event = Event::new(kind);
        for path in paths {
            event = event.add_path(PathBuf::from(path));
        }
        event
    }

    #[test]
    fn events_name_the_folders_to_read_again() {
        let mut changes = Changes::default();
        changes.add(&event(EventKind::Access(AccessKind::Any), &["/r/a/x"]));
        changes.add(&event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &["/r/a/x"],
        ));
        assert!(
            changes.folders.is_empty(),
            "reads and writes do not change names"
        );
        assert_eq!(
            changes.written.iter().collect::<Vec<_>>(),
            [&PathBuf::from("/r/a/x")],
            "writes are noted for contents"
        );
        // How Windows reports a write.
        changes.add(&event(EventKind::Modify(ModifyKind::Any), &["/r/a/y"]));
        assert!(changes.written.contains(&PathBuf::from("/r/a/y")));
        assert!(changes.folders.is_empty());
        changes.written.clear();

        changes.add(&event(EventKind::Create(CreateKind::File), &["/r/a/new"]));
        changes.add(&event(
            EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
            &["/r/b/old", "/r/c/new"],
        ));
        changes.add(&event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &["/r/d/.gitignore"],
        ));
        changes.add(&event(EventKind::Remove(RemoveKind::Any), &["/r/d/gone"]));
        let mut folders: Vec<_> = changes
            .folders
            .iter()
            .map(|(path, mode)| (path.to_string_lossy().into_owned(), *mode))
            .collect();
        folders.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            folders,
            [
                ("/r/a".to_owned(), Mode::Changed),
                ("/r/b".to_owned(), Mode::Changed),
                ("/r/c".to_owned(), Mode::Changed),
                ("/r/d".to_owned(), Mode::Full),
            ]
        );
        assert!(!changes.everything);

        let lost = Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
        changes.add(&lost);
        assert!(changes.everything);
    }
}
