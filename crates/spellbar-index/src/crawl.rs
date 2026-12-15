//! Reading folders into the tree: the first crawl, checking a loaded index against the disk,
//! and reading folders again when the watcher reports changes.
//!
//! A folder is read with one directory listing; entry types come from the listing, so files
//! are never opened or `stat`ed. Each folder's modification time and those of its ignore files
//! form its stamp. A folder's modification time changes whenever an entry is added, removed or
//! renamed in it, so after a restart only folders whose stamp changed need to be read again
//! ([`Mode::Verify`]); the others only cost one `stat`.
//!
//! The tree is updated folder by folder under a short write lock, so searches keep working
//! (on what has been found so far) during a crawl. Symbolic links are indexed as entries and
//! never followed, and the crawl does not leave the file system of its root.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{PoisonError, RwLock};
use std::time::UNIX_EPOCH;

use crate::rules::{self, Markers, Rules, Scope};
use crate::text::name_bytes;
use crate::tree::{Tree, flags};

/// How far a folder's check reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Read this folder; folders that are new in it are crawled whole, the others are left
    /// alone. For watcher events.
    Changed,
    /// Check every folder below by its stamp and read those that changed. After loading the
    /// index from disk, and when the watcher lost events.
    Verify,
    /// Read every folder below, for changed ignore rules.
    Full,
}

/// What a crawl did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stats {
    pub(crate) read: usize,
    pub(crate) checked: usize,
    pub(crate) added: usize,
    pub(crate) removed: usize,
    pub(crate) errors: usize,
    pub(crate) limit_reached: bool,
}

/// A folder waiting to be checked.
#[derive(Debug)]
struct Work {
    node: u32,
    path: PathBuf,
    /// The scope of the folder's parent.
    scope: Scope,
    mode: Mode,
}

/// One crawl over parts of a tree.
pub(crate) struct Crawler<'a> {
    rules: &'a Rules,
    tree: &'a RwLock<Tree>,
    stop: &'a AtomicBool,
    pending: Vec<Work>,
    /// The file system of each root, which the crawl stays on.
    devices: HashMap<PathBuf, u64>,
    /// Folders added to the tree, for watchers that need one watch per folder.
    pub(crate) new_folders: Vec<PathBuf>,
    /// Folders read or removed, when [`track_read`](Self::track_read) asked for them.
    pub(crate) read_folders: Option<Vec<PathBuf>>,
    pub(crate) stats: Stats,
}

impl std::fmt::Debug for Crawler<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crawler")
            .field("pending", &self.pending.len())
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

/// A listed entry that passed the rules.
struct Listed {
    name: Vec<u8>,
    is_dir: bool,
}

impl<'a> Crawler<'a> {
    pub(crate) fn new(rules: &'a Rules, tree: &'a RwLock<Tree>, stop: &'a AtomicBool) -> Self {
        Self {
            rules,
            tree,
            stop,
            pending: Vec::new(),
            devices: HashMap::new(),
            new_folders: Vec::new(),
            read_folders: None,
            stats: Stats::default(),
        }
    }

    /// Lists the folders this crawl reads or finds gone in [`read_folders`](Self::read_folders).
    pub(crate) fn track_read(&mut self) {
        self.read_folders.get_or_insert_with(Vec::new);
    }

    fn note_read(&mut self, path: &Path) {
        if let Some(read) = &mut self.read_folders {
            read.push(path.to_path_buf());
        }
    }

    /// Makes the tree's roots match the rules' roots, and queues every root in `mode`.
    pub(crate) fn queue_roots(&mut self, mode: Mode) {
        let mut tree = write(self.tree);
        let wanted = &self.rules.roots;
        let stale: Vec<u32> = tree
            .roots()
            .filter(|&root| {
                let path = tree.path(root);
                !wanted.contains(&path) || !path.is_dir()
            })
            .collect();
        for root in stale {
            self.stats.removed += 1;
            tree.remove(root);
        }
        for root in wanted {
            if !root.is_dir() {
                log::info!("the file index root {} is not a folder", root.display());
                continue;
            }
            let node = match tree.root(root) {
                Some(node) => node,
                None => match tree.add_root(root) {
                    Some(node) => {
                        self.new_folders.push(root.clone());
                        node
                    }
                    None => continue,
                },
            };
            self.pending.push(Work {
                node,
                path: root.clone(),
                scope: Scope::default(),
                mode,
            });
        }
    }

    /// Queues an indexed folder; its scope comes from the folders above it.
    pub(crate) fn queue_folder(&mut self, path: &Path, mode: Mode) -> bool {
        let tree = read(self.tree);
        let Some(node) = tree.lookup(path) else {
            return false;
        };
        if !tree.node(node).is(flags::DIR) {
            return false;
        }
        let parent = tree.node(node).parent;
        let scope = if parent == crate::tree::NONE {
            Scope::default()
        } else {
            Scope::of(&tree, parent)
        };
        drop(tree);
        self.pending.push(Work {
            node,
            path: path.to_path_buf(),
            scope,
            mode,
        });
        true
    }

    /// Checks the queued folders and everything their modes reach. Returns early, with work
    /// left, when the stop flag is set.
    pub(crate) fn run(&mut self) {
        while let Some(work) = self.pending.pop() {
            if self.stop.load(Ordering::Relaxed) {
                self.pending.clear();
                return;
            }
            self.visit(&work);
        }
    }

    fn visit(&mut self, work: &Work) {
        let Some(root) = self.rules.root_of(&work.path).map(Path::to_path_buf) else {
            return;
        };
        let meta = match fs::metadata(&work.path) {
            Ok(meta) if meta.is_dir() => meta,
            Ok(_) => {
                self.remove(work.node);
                self.note_read(&work.path);
                return;
            }
            Err(err) => {
                if err.kind() == std::io::ErrorKind::PermissionDenied {
                    self.stats.errors += 1;
                } else {
                    self.remove(work.node);
                    self.note_read(&work.path);
                }
                return;
            }
        };
        let root_device = *self
            .devices
            .entry(root.clone())
            .or_insert_with(|| fs::metadata(&root).map_or(0, |meta| device(&meta)));
        if work.path != root && device(&meta) != root_device {
            // Another file system mounted inside a root: listed, not crawled.
            return;
        }
        self.stats.checked += 1;
        let node_flags = read(self.tree).node(work.node).flags;
        if work.mode == Mode::Verify {
            let stamp = stamp(&work.path, &meta, Markers::from_flags(node_flags));
            if read(self.tree).stamps.get(&work.node) == Some(&stamp) {
                self.descend_unchanged(work, node_flags);
                return;
            }
        }
        self.read_folder(work, &root, &meta);
    }

    /// Queues the subfolders of a folder that did not change, to check their stamps.
    fn descend_unchanged(&mut self, work: &Work, node_flags: u8) {
        let markers = Markers::from_flags(node_flags);
        let scope = if markers == Markers::default() {
            work.scope.clone()
        } else {
            work.scope.enter(&work.path, markers)
        };
        let tree = read(self.tree);
        for child in tree.children(work.node) {
            if tree.node(child).is(flags::DIR) {
                self.pending.push(Work {
                    node: child,
                    path: work.path.join(crate::text::os_name(tree.name(child))),
                    scope: scope.clone(),
                    mode: Mode::Verify,
                });
            }
        }
    }

    fn read_folder(&mut self, work: &Work, root: &Path, meta: &fs::Metadata) {
        let entries = match fs::read_dir(&work.path) {
            Ok(entries) => entries,
            Err(err) => {
                log::debug!("cannot read {}: {err}", work.path.display());
                self.stats.errors += 1;
                return;
            }
        };
        self.stats.read += 1;
        self.note_read(&work.path);
        let mut raw = Vec::new();
        let mut markers = Markers::default();
        let mut cache_tag = false;
        for entry in entries.flatten() {
            let name = entry.file_name();
            markers.notice(&name);
            cache_tag |= name == rules::CACHEDIR_TAG;
            raw.push(entry);
        }
        if cache_tag && rules::is_cache_dir(&work.path) && work.path != root {
            self.remove(work.node);
            return;
        }
        let scope = work.scope.enter(&work.path, markers);
        let mut listed = Vec::with_capacity(raw.len());
        for entry in raw {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let is_dir = file_type.is_dir();
            let path = entry.path();
            if self
                .rules
                .excludes(&scope, root, &path, is_dir, is_hidden(&entry))
            {
                continue;
            }
            if let Some(name) = name_bytes(&entry.file_name()) {
                listed.push(Listed {
                    name: name.into_owned(),
                    is_dir,
                });
            }
        }
        let stamp = stamp(&work.path, meta, markers);
        self.apply(work, &scope, markers, stamp, listed);
    }

    /// Brings the folder's entries in the tree in line with `listed`.
    fn apply(
        &mut self,
        work: &Work,
        scope: &Scope,
        markers: Markers,
        stamp: u64,
        listed: Vec<Listed>,
    ) {
        let mut tree = write(self.tree);
        let node = &mut tree.nodes[work.node as usize];
        if node.is(flags::DELETED) {
            return;
        }
        node.flags = (node.flags & !(flags::REPO | flags::IGNORE_FILES)) | markers.flags();
        tree.stamps.insert(work.node, stamp);

        let mut existing: HashMap<Vec<u8>, u32> = tree
            .children(work.node)
            .map(|child| (tree.name(child).to_vec(), child))
            .collect();
        for entry in listed {
            let child = match existing.remove(&entry.name) {
                Some(child) if tree.node(child).is(flags::DIR) == entry.is_dir => {
                    if entry.is_dir && work.mode != Mode::Changed {
                        Some((child, work.mode))
                    } else {
                        None
                    }
                }
                old => {
                    if let Some(old) = old {
                        tree.remove(old);
                        self.stats.removed += 1;
                    }
                    if tree.live() >= self.rules.max_entries {
                        if !self.stats.limit_reached {
                            log::warn!(
                                "the file index holds {} entries, its limit; not adding more",
                                tree.live()
                            );
                        }
                        self.stats.limit_reached = true;
                        continue;
                    }
                    let Some(child) = tree.add(work.node, &entry.name, entry.is_dir) else {
                        continue;
                    };
                    self.stats.added += 1;
                    entry.is_dir.then_some((child, Mode::Full))
                }
            };
            if let Some((child, mode)) = child {
                let path = work.path.join(crate::text::os_name(&entry.name));
                if mode == Mode::Full && !tree.stamps.contains_key(&child) {
                    self.new_folders.push(path.clone());
                }
                self.pending.push(Work {
                    node: child,
                    path,
                    scope: scope.clone(),
                    mode,
                });
            }
        }
        for (_, gone) in existing {
            tree.remove(gone);
            self.stats.removed += 1;
        }
    }

    fn remove(&mut self, node: u32) {
        let mut tree = write(self.tree);
        if !tree.node(node).is(flags::DELETED) {
            tree.remove(node);
            self.stats.removed += 1;
        }
    }
}

/// The stamp of a folder: its modification time, and those of its ignore files if it has any.
fn stamp(dir: &Path, meta: &fs::Metadata, markers: Markers) -> u64 {
    let mut stamp = mtime(meta);
    if markers.gitignore || markers.ignore {
        for name in [rules::GITIGNORE, rules::IGNORE] {
            if let Ok(meta) = fs::metadata(dir.join(name)) {
                stamp = stamp.rotate_left(17) ^ mtime(&meta);
            }
        }
    }
    stamp
}

fn mtime(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| {
            u64::try_from(since.as_nanos()).unwrap_or(u64::MAX)
        })
}

#[cfg(unix)]
fn device(meta: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::dev(meta)
}

#[cfg(not(unix))]
fn device(_meta: &fs::Metadata) -> u64 {
    0
}

/// The hidden or system attribute on Windows, which Explorer hides.
#[cfg(windows)]
fn is_hidden(entry: &fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    // Windows reads the attributes along with the listing, so this costs no extra call.
    entry
        .metadata()
        .is_ok_and(|meta| meta.file_attributes() & (HIDDEN | SYSTEM) != 0)
}

#[cfg(not(windows))]
fn is_hidden(_entry: &fs::DirEntry) -> bool {
    false
}

pub(crate) fn read(lock: &RwLock<Tree>) -> std::sync::RwLockReadGuard<'_, Tree> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn write(lock: &RwLock<Tree>) -> std::sync::RwLockWriteGuard<'_, Tree> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IndexPreferences;
    use crate::query::{Query, search};

    fn prefs(root: &Path) -> IndexPreferences {
        IndexPreferences {
            roots: vec![root.to_path_buf()],
            excluded: vec![root.join("excluded")],
            excluded_names: vec!["node_modules".into()],
            include_hidden: false,
            max_entries: 1000,
        }
    }

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, b"x").expect("write");
    }

    fn crawl(rules: &Rules, tree: &RwLock<Tree>, mode: Mode) -> Stats {
        let stop = AtomicBool::new(false);
        let mut crawler = Crawler::new(rules, tree, &stop);
        crawler.queue_roots(mode);
        crawler.run();
        crawler.stats
    }

    fn names(tree: &RwLock<Tree>, query: &str) -> Vec<String> {
        let tree = read(tree);
        search(&tree, &Query::new(query), 100)
            .0
            .iter()
            .map(|hit| tree.path(hit.node).to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn crawls_with_the_rules() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        touch(&root.join("docs/report.pdf"));
        touch(&root.join("docs/.secret"));
        touch(&root.join(".hidden/report.txt"));
        touch(&root.join("excluded/report.doc"));
        touch(&root.join("app/node_modules/report/index.js"));
        touch(&root.join("repo/.git/HEAD"));
        fs::write(root.join("repo/.gitignore"), "build/\n").expect("write");
        touch(&root.join("repo/build/report.o"));
        touch(&root.join("repo/src/report.rs"));
        touch(&root.join("target/debug/report"));
        fs::write(
            root.join("target/CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55",
        )
        .expect("write");
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("docs"), root.join("docs-link")).expect("symlink");

        let rules = Rules::new(&prefs(root), "");
        let tree = RwLock::new(Tree::default());
        let stats = crawl(&rules, &tree, Mode::Full);
        assert_eq!(stats.errors, 0);
        let mut found = names(&tree, "report");
        found.sort();
        let expected = [
            root.join("docs").join("report.pdf"),
            root.join("repo").join("src").join("report.rs"),
        ];
        assert_eq!(
            found,
            expected
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        );
        #[cfg(unix)]
        {
            assert_eq!(names(&tree, "docs-link").len(), 1, "links are entries");
            assert_eq!(
                names(&tree, "report.pdf").len(),
                1,
                "links are not followed"
            );
        }
    }

    #[test]
    fn verification_reads_only_changed_folders() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        for folder in ["a", "b", "c/d"] {
            touch(&root.join(folder).join("file.txt"));
        }
        let rules = Rules::new(&prefs(root), "");
        let tree = RwLock::new(Tree::default());
        let first = crawl(&rules, &tree, Mode::Full);
        assert_eq!(first.read, 5);

        let unchanged = crawl(&rules, &tree, Mode::Verify);
        assert_eq!((unchanged.read, unchanged.checked), (0, 5));

        // Stamps have nanosecond precision on most file systems; make sure the change shows.
        std::thread::sleep(std::time::Duration::from_millis(20));
        touch(&root.join("c/d/new.txt"));
        fs::remove_file(root.join("a/file.txt")).expect("remove");
        let changed = crawl(&rules, &tree, Mode::Verify);
        assert_eq!(changed.read, 2, "{changed:?}");
        assert_eq!((changed.added, changed.removed), (1, 1));
        assert_eq!(names(&tree, "new.txt").len(), 1);
        assert_eq!(names(&tree, "file.txt").len(), 2);
    }

    #[test]
    fn changed_folders_pick_up_new_subtrees_and_rule_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        touch(&root.join("repo/.git/HEAD"));
        touch(&root.join("repo/out.log"));
        let rules = Rules::new(&prefs(root), "");
        let tree = RwLock::new(Tree::default());
        crawl(&rules, &tree, Mode::Full);
        assert_eq!(names(&tree, "out.log").len(), 1);

        touch(&root.join("repo/new/deep/er/file.md"));
        let stop = AtomicBool::new(false);
        let mut crawler = Crawler::new(&rules, &tree, &stop);
        assert!(crawler.queue_folder(&root.join("repo"), Mode::Changed));
        crawler.run();
        assert_eq!(names(&tree, "file.md").len(), 1);
        assert_eq!(crawler.new_folders.len(), 3);

        fs::write(root.join("repo/.gitignore"), "*.log\n").expect("write");
        let mut crawler = Crawler::new(&rules, &tree, &stop);
        assert!(crawler.queue_folder(&root.join("repo"), Mode::Full));
        crawler.run();
        assert!(names(&tree, "out.log").is_empty());
        assert!(!crawler.queue_folder(&root.join("missing"), Mode::Changed));
    }

    #[test]
    fn stops_at_the_entry_limit_and_on_request() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        for i in 0..20 {
            touch(&root.join(format!("f{i}.txt")));
        }
        let mut limited = prefs(root);
        limited.max_entries = 10;
        let rules = Rules::new(&limited, "");
        let tree = RwLock::new(Tree::default());
        let stats = crawl(&rules, &tree, Mode::Full);
        assert!(stats.limit_reached);
        assert_eq!(read(&tree).live(), 10);

        let stop = AtomicBool::new(true);
        let tree = RwLock::new(Tree::default());
        let mut crawler = Crawler::new(&rules, &tree, &stop);
        crawler.queue_roots(Mode::Full);
        crawler.run();
        assert_eq!(crawler.stats.read, 0);
    }
}
