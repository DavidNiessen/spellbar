//! The file index service: the tree, its background worker and its queries.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use spellbar_platform::files::FileKind;

use crate::crawl::{Crawler, Mode, Stats, read, write};
use crate::query::{self, Query};
use crate::rules::Rules;
use crate::tree::{Tree, flags};
use crate::watch::{Changes, FolderWatch};
use crate::{IndexPreferences, snapshot};

/// Quiet time after the last change on disk before folders are read again.
const SETTLE: Duration = Duration::from_millis(300);
/// Longest wait for changes to settle, for folders that change all the time.
const MAX_SETTLE: Duration = Duration::from_secs(3);
/// Shortest time between two saves of the index.
const SAVE_INTERVAL: Duration = Duration::from_mins(5);
/// How often every folder is checked even though the watcher reports changes: it catches what
/// watchers miss (renamed watched folders on Linux, changes while events were dropped).
const VERIFY_INTERVAL: Duration = Duration::from_hours(1);
/// The same when some folders are not watched.
const VERIFY_INTERVAL_UNWATCHED: Duration = Duration::from_mins(10);

/// What the index is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexPhase {
    /// The worker has not started, or is reading the index from disk.
    Loading,
    /// Crawling the roots for the first time; searches find what was crawled so far.
    Crawling,
    /// Checking the index read from disk against the roots; searches work on the loaded index.
    Verifying,
    /// Complete, and following changes.
    Ready,
}

/// The state of the index, for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexStatus {
    /// What the index is doing.
    pub phase: IndexPhase,
    /// Indexed files and folders.
    pub entries: usize,
    /// Memory the index takes, roughly, in bytes.
    pub memory: usize,
    /// Whether every indexed folder is watched for changes.
    pub watching: bool,
    /// The index holds [`IndexPreferences::max_entries`] and has stopped growing.
    pub limit_reached: bool,
}

/// A file or folder that matched a query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatch {
    /// Its full path.
    pub path: PathBuf,
    /// Its name, as text.
    pub name: String,
    /// Whether it is a folder.
    pub is_dir: bool,
    /// Its kind, from its name.
    pub kind: FileKind,
    /// How well it matched; higher is better.
    pub score: i64,
    /// Character ranges of the name that matched, for highlighting. Empty for names with
    /// non-ASCII characters.
    pub highlights: Vec<Range<u32>>,
}

/// What changed in the index, for those that follow it, such as the content index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexChange {
    /// Folders that were read again or are gone: files in them may be new or gone, and
    /// folders below a gone one are gone too.
    pub folders: Vec<PathBuf>,
    /// Files whose contents were written.
    pub files: Vec<PathBuf>,
    /// Anything may have changed: the roots were crawled or checked, or the watcher lost
    /// events. Followers compare everything they keep with the index.
    pub everything: bool,
}

impl IndexChange {
    fn everything() -> Self {
        Self {
            everything: true,
            ..Self::default()
        }
    }

    fn is_empty(&self) -> bool {
        !self.everything && self.folders.is_empty() && self.files.is_empty()
    }
}

/// Called with each change of the index, on the index's worker thread: it should only take
/// note and return.
type Listener = Arc<dyn Fn(&IndexChange) + Send + Sync>;

/// The best matches of a query.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchResults {
    /// The best matches, best first.
    pub matches: Vec<FileMatch>,
    /// How many files and folders matched in all.
    pub total: usize,
}

/// Name matches looked at on disk for filters on time and size, and for queries of filters
/// alone, which list the newest first.
pub const METADATA_CANDIDATES: usize = 2_000;

/// Most matches looked at to order equally good ones: up to this many past the limit, so
/// that the most recently modified of many equal matches still make the cut.
const TIE_CANDIDATES: usize = 200;

/// Messages to the worker.
enum Message {
    Fs(notify::Result<notify::Event>),
    Reconfigure,
    Shutdown,
}

/// The configuration the worker and queries use.
#[derive(Debug)]
struct Config {
    rules: Rules,
    fingerprint: [u8; 32],
}

impl Config {
    fn new(prefs: &IndexPreferences, ignore_file: &str) -> Self {
        Self {
            rules: Rules::new(prefs, ignore_file),
            fingerprint: prefs.fingerprint(ignore_file),
        }
    }
}

struct Shared {
    tree: RwLock<Tree>,
    config: RwLock<Arc<Config>>,
    status: Mutex<IndexStatus>,
    /// Interrupts a running crawl: set on shutdown and new configurations.
    interrupt: AtomicBool,
    snapshot: Option<PathBuf>,
    listeners: RwLock<Vec<Listener>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("status", &*lock(&self.status))
            .field("snapshot", &self.snapshot)
            .finish_non_exhaustive()
    }
}

impl Shared {
    fn notify(&self, change: &IndexChange) {
        if change.is_empty() {
            return;
        }
        let listeners = self
            .listeners
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for listener in listeners {
            listener(change);
        }
    }
}

/// The file index (FILE-1): names and paths of everything below the roots, kept up to date by
/// a background worker, saved to disk and searched in memory.
///
/// [`FileIndex::new`] returns an empty index; [`start`](FileIndex::start) launches the worker,
/// which loads the saved index (searchable at once), checks it against the disk, crawls what
/// is new and then follows changes. Searches never wait for the worker beyond a short lock.
#[derive(Debug)]
pub struct FileIndex {
    shared: Arc<Shared>,
    sender: Mutex<Option<Sender<Message>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl FileIndex {
    /// An index for `prefs` and the user's ignore file (`.gitignore` syntax), saved at
    /// `snapshot` if given. Call [`start`](Self::start) to fill it.
    pub fn new(prefs: &IndexPreferences, ignore_file: &str, snapshot: Option<PathBuf>) -> Self {
        Self {
            shared: Arc::new(Shared {
                tree: RwLock::new(Tree::default()),
                config: RwLock::new(Arc::new(Config::new(prefs, ignore_file))),
                status: Mutex::new(IndexStatus {
                    phase: IndexPhase::Loading,
                    entries: 0,
                    memory: 0,
                    watching: false,
                    limit_reached: false,
                }),
                interrupt: AtomicBool::new(false),
                snapshot,
                listeners: RwLock::new(Vec::new()),
            }),
            sender: Mutex::new(None),
            worker: Mutex::new(None),
        }
    }

    /// Starts the background worker. Does nothing if it runs already.
    pub fn start(&self) -> std::io::Result<()> {
        let mut worker = lock(&self.worker);
        if worker.is_some() {
            return Ok(());
        }
        let (sender, receiver) = mpsc::channel();
        let shared = Arc::clone(&self.shared);
        let events = sender.clone();
        *worker = Some(
            std::thread::Builder::new()
                .name("file-index".into())
                .spawn(move || Worker::new(shared, events).run(&receiver))?,
        );
        *lock(&self.sender) = Some(sender);
        Ok(())
    }

    /// Searches names and paths. See [`Query`] for how words match.
    ///
    /// Equally good matches come most recently modified first, then in natural name order
    /// (`file-2` before `file-10`); their modification times are read from disk, for at most
    /// [`TIE_CANDIDATES`] matches past `limit`.
    ///
    /// Filters on time and size (`modified:`, `size:`) look at the best
    /// [`METADATA_CANDIDATES`] name matches on disk, so `total` then counts those that pass.
    /// A query of filters alone lists the newest files first.
    pub fn search(&self, query: &Query, limit: usize) -> SearchResults {
        let filters = query.filters();
        let on_disk = filters.needs_metadata() || !query.has_words();
        let fetch = if on_disk {
            METADATA_CANDIDATES.max(limit)
        } else {
            limit.saturating_add(TIE_CANDIDATES.min(limit.saturating_mul(4)))
        };
        let (mut matches, total) = {
            let tree = read(&self.shared.tree);
            let (hits, total) = query::search(&tree, query, fetch);
            let matches: Vec<FileMatch> = hits
                .into_iter()
                .map(|hit| {
                    let node = tree.node(hit.node);
                    FileMatch {
                        path: tree.path(hit.node),
                        name: String::from_utf8_lossy(tree.name(hit.node)).into_owned(),
                        is_dir: node.is(flags::DIR),
                        kind: FileKind::from_index(node.kind),
                        score: hit.score,
                        highlights: query::match_ranges(&tree, hit.node, query),
                    }
                })
                .collect();
            (matches, total)
        };
        if !on_disk {
            order_ties(&mut matches, limit);
            return SearchResults { matches, total };
        }
        // Looked at without holding the index, which the worker may be waiting for.
        let mut dated: Vec<(FileMatch, Option<SystemTime>)> = matches
            .drain(..)
            .filter_map(|found| {
                let metadata = std::fs::metadata(&found.path).ok()?;
                let modified = metadata.modified().ok();
                let size = if metadata.is_dir() { 0 } else { metadata.len() };
                filters
                    .accepts_metadata(modified, size)
                    .then_some((found, modified))
            })
            .collect();
        let total = if filters.needs_metadata() {
            dated.len()
        } else {
            total
        };
        if query.has_words() {
            // Best first; equally good ones newest first, then by name.
            dated.sort_by(|(a, a_time), (b, b_time)| {
                b.score
                    .cmp(&a.score)
                    .then_with(|| newest_then_name((a, *a_time), (b, *b_time)))
            });
        } else {
            dated.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
        }
        dated.truncate(limit);
        SearchResults {
            matches: dated.into_iter().map(|(found, _)| found).collect(),
            total,
        }
    }

    /// The current state, for the user.
    pub fn status(&self) -> IndexStatus {
        *lock(&self.shared.status)
    }

    /// Indexes other roots or rules. The current index stays searchable until the worker has
    /// crawled the new configuration.
    pub fn reconfigure(&self, prefs: &IndexPreferences, ignore_file: &str) {
        let config = Arc::new(Config::new(prefs, ignore_file));
        if config.fingerprint == read_config(&self.shared).fingerprint {
            return;
        }
        *self
            .shared
            .config
            .write()
            .unwrap_or_else(PoisonError::into_inner) = config;
        self.shared.interrupt.store(true, Ordering::Relaxed);
        self.send(Message::Reconfigure);
    }

    /// Crawls every root again from scratch, as when the preferences change. The current
    /// index stays searchable until the new crawl is done.
    pub fn rebuild(&self) {
        self.shared.interrupt.store(true, Ordering::Relaxed);
        self.send(Message::Reconfigure);
    }

    /// Drops a file or folder from the index at once, for actions that delete or move it;
    /// the watcher would notice a moment later.
    pub fn forget(&self, path: &Path) {
        let mut tree = write(&self.shared.tree);
        if let Some(node) = tree.lookup(path)
            && !tree.node(node).is(flags::ROOT)
        {
            // The folder is read again at the next check, in case the action failed.
            let parent = tree.node(node).parent;
            tree.remove(node);
            tree.stamps.remove(&parent);
            drop(tree);
            self.shared.notify(&IndexChange {
                folders: path.parent().map(Path::to_path_buf).into_iter().collect(),
                ..IndexChange::default()
            });
        }
    }

    /// Calls `listener` with every change of the index from now on, on the index's worker
    /// thread (or the thread of [`forget`](Self::forget)). It should only take note: the
    /// index waits for it.
    pub fn subscribe(&self, listener: impl Fn(&IndexChange) + Send + Sync + 'static) {
        self.shared
            .listeners
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Arc::new(listener));
    }

    /// The paths of the indexed files (not folders) whose folded name (lower case, without
    /// accents) `keep` accepts.
    pub fn files_where(&self, keep: impl Fn(&str) -> bool) -> Vec<PathBuf> {
        let tree = read(&self.shared.tree);
        (0..tree.nodes.len())
            .map(crate::tree::id_of)
            .filter(|&id| {
                let node = tree.node(id);
                node.is_searchable()
                    && !node.is(flags::DIR)
                    && std::str::from_utf8(tree.folded(id)).is_ok_and(&keep)
            })
            .map(|id| tree.path(id))
            .collect()
    }

    /// The files (not folders) directly in an indexed folder; `None` when the folder is not
    /// indexed.
    pub fn files_in(&self, folder: &Path) -> Option<Vec<PathBuf>> {
        let tree = read(&self.shared.tree);
        let node = tree.lookup(folder)?;
        if !tree.node(node).is(flags::DIR) {
            return None;
        }
        Some(
            tree.children(node)
                .filter(|&child| !tree.node(child).is(flags::DIR))
                .map(|child| folder.join(crate::text::os_name(tree.name(child))))
                .collect(),
        )
    }

    /// Whether a file or folder is in the index.
    pub fn contains(&self, path: &Path) -> bool {
        read(&self.shared.tree).lookup(path).is_some()
    }

    fn send(&self, message: Message) {
        if let Some(sender) = lock(&self.sender).as_ref() {
            // The worker only stops when it is told to; a failed send means it panicked.
            let _ = sender.send(message);
        }
    }
}

impl Drop for FileIndex {
    /// Stops the worker, which saves the index first.
    fn drop(&mut self) {
        self.shared.interrupt.store(true, Ordering::Relaxed);
        self.send(Message::Shutdown);
        if let Some(worker) = lock(&self.worker).take()
            && worker.join().is_err()
        {
            log::error!("the file index worker panicked");
        }
    }
}

/// The background worker's state.
struct Worker {
    shared: Arc<Shared>,
    events: Sender<Message>,
    watch: Option<FolderWatch>,
    changes: Changes,
    first_change: Option<Instant>,
    last_change: Instant,
    last_save: Instant,
    last_verify: Instant,
    dirty: bool,
    limit_reached: bool,
}

impl Worker {
    fn new(shared: Arc<Shared>, events: Sender<Message>) -> Self {
        let now = Instant::now();
        Self {
            shared,
            events,
            watch: None,
            changes: Changes::default(),
            first_change: None,
            last_change: now,
            last_save: now,
            last_verify: now,
            dirty: false,
            limit_reached: false,
        }
    }

    fn run(mut self, receiver: &mpsc::Receiver<Message>) {
        spellbar_platform::thread::lower_current_thread_priority();
        self.initial();
        loop {
            match receiver.recv_timeout(self.timeout()) {
                Ok(Message::Fs(Ok(event))) => {
                    self.changes.add(&event);
                    let now = Instant::now();
                    self.first_change.get_or_insert(now);
                    self.last_change = now;
                }
                Ok(Message::Fs(Err(err))) => {
                    log::debug!("file watcher: {err}");
                }
                Ok(Message::Reconfigure) => self.reconfigure(),
                Ok(Message::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.housekeeping();
        }
        if self.dirty {
            self.save();
        }
    }

    /// Loads the saved index, checks it or crawls, then starts watching.
    fn initial(&mut self) {
        let started = Instant::now();
        let config = read_config(&self.shared);
        let loaded = self.shared.snapshot.as_deref().and_then(|path| {
            snapshot::load(path, &config.fingerprint)
                .inspect_err(|err| log::warn!("cannot read the file index: {err}"))
                .ok()
                .flatten()
        });
        let mode = if let Some(tree) = loaded {
            log::info!(
                "loaded the file index ({} entries) in {:?}",
                tree.live(),
                started.elapsed()
            );
            *write(&self.shared.tree) = tree;
            self.set_phase(IndexPhase::Verifying);
            Mode::Verify
        } else {
            self.set_phase(IndexPhase::Crawling);
            Mode::Full
        };
        self.start_watching(&config);
        let stats = self.crawl_roots(&config, mode);
        self.dirty = true;
        log::info!(
            "file index {} in {:?}: {} entries, {} folders read, {} checked, {} errors",
            if mode == Mode::Full {
                "crawled"
            } else {
                "checked"
            },
            started.elapsed(),
            read(&self.shared.tree).live(),
            stats.read,
            stats.checked,
            stats.errors,
        );
        if !self.shared.interrupt.load(Ordering::Relaxed) {
            self.save();
        }
        self.last_verify = Instant::now();
        self.set_phase(IndexPhase::Ready);
        self.shared.notify(&IndexChange::everything());
    }

    fn start_watching(&mut self, config: &Config) {
        let events = self.events.clone();
        match FolderWatch::new(move |event| {
            let _ = events.send(Message::Fs(event));
        }) {
            Ok(mut watch) => {
                watch.watch_roots(&config.rules.roots);
                self.watch = Some(watch);
            }
            Err(err) => log::warn!("the file index does not follow changes: {err}"),
        }
    }

    /// Crawls the roots in `mode`, then watches folders that need their own watch.
    fn crawl_roots(&mut self, config: &Config, mode: Mode) -> Stats {
        self.shared.interrupt.store(false, Ordering::Relaxed);
        let mut crawler = Crawler::new(&config.rules, &self.shared.tree, &self.shared.interrupt);
        crawler.queue_roots(mode);
        crawler.run();
        let stats = crawler.stats;
        let new_folders = std::mem::take(&mut crawler.new_folders);
        self.after_crawl(stats);
        if let Some(watch) = &mut self.watch
            && watch.per_folder()
        {
            // After loading from disk every folder needs a watch, not only the new ones.
            let folders = if mode == Mode::Full {
                new_folders
            } else {
                all_folders(&read(&self.shared.tree))
            };
            watch.watch_folders(&folders);
        }
        stats
    }

    fn after_crawl(&mut self, crawled: Stats) {
        if crawled.added > 0 || crawled.removed > 0 || crawled.read > 0 {
            self.dirty = true;
        }
        self.limit_reached |= crawled.limit_reached;
        let mut tree = write(&self.shared.tree);
        if tree.deleted > tree.live() / 4 {
            tree.compact();
        }
        let watching = self.watch.as_ref().is_some_and(FolderWatch::is_complete);
        let mut status = lock(&self.shared.status);
        status.entries = tree.live();
        status.memory = tree.memory();
        status.watching = watching;
        status.limit_reached = self.limit_reached;
    }

    fn reconfigure(&mut self) {
        let config = read_config(&self.shared);
        log::info!("the file index preferences changed; crawling again");
        self.set_phase(IndexPhase::Crawling);
        // Crawl into a new tree, so the old one answers searches until the new one is ready.
        let fresh = RwLock::new(Tree::default());
        self.shared.interrupt.store(false, Ordering::Relaxed);
        let mut crawler = Crawler::new(&config.rules, &fresh, &self.shared.interrupt);
        crawler.queue_roots(Mode::Full);
        crawler.run();
        if self.shared.interrupt.load(Ordering::Relaxed) {
            // Another configuration or shutdown came in; it starts over.
            return;
        }
        let stats = crawler.stats;
        *write(&self.shared.tree) = fresh.into_inner().unwrap_or_else(PoisonError::into_inner);
        self.limit_reached = false;
        self.watch = None;
        self.start_watching(&config);
        if let Some(watch) = &mut self.watch {
            watch.watch_folders(&all_folders(&read(&self.shared.tree)));
        }
        self.after_crawl(stats);
        self.dirty = true;
        self.save();
        self.set_phase(IndexPhase::Ready);
        self.shared.notify(&IndexChange::everything());
    }

    /// How long to wait for the next message before there is something to do.
    fn timeout(&self) -> Duration {
        let now = Instant::now();
        let mut deadlines = vec![self.last_verify + self.verify_interval()];
        if let Some(first) = self.first_change {
            deadlines.push((self.last_change + SETTLE).min(first + MAX_SETTLE));
        }
        if self.dirty {
            deadlines.push(self.last_save + SAVE_INTERVAL);
        }
        deadlines
            .into_iter()
            .min()
            .map_or(SAVE_INTERVAL, |deadline| {
                deadline.saturating_duration_since(now)
            })
    }

    fn verify_interval(&self) -> Duration {
        if self.watch.as_ref().is_some_and(FolderWatch::is_complete) {
            VERIFY_INTERVAL
        } else {
            VERIFY_INTERVAL_UNWATCHED
        }
    }

    fn housekeeping(&mut self) {
        let now = Instant::now();
        if let Some(first) = self.first_change
            && (now >= self.last_change + SETTLE || now >= first + MAX_SETTLE)
        {
            self.first_change = None;
            let changes = std::mem::take(&mut self.changes);
            self.apply(&changes);
        }
        if now >= self.last_verify + self.verify_interval() {
            let config = read_config(&self.shared);
            self.crawl_roots(&config, Mode::Verify);
            self.last_verify = Instant::now();
            self.shared.notify(&IndexChange::everything());
        }
        if self.dirty && now >= self.last_save + SAVE_INTERVAL {
            self.save();
        }
    }

    /// Reads the folders that changed on disk.
    fn apply(&mut self, changes: &Changes) {
        let config = read_config(&self.shared);
        if changes.everything {
            log::info!("the file watcher lost events; checking every folder");
            self.crawl_roots(&config, Mode::Verify);
            self.shared.notify(&IndexChange::everything());
            return;
        }
        let mut crawler = Crawler::new(&config.rules, &self.shared.tree, &self.shared.interrupt);
        crawler.track_read();
        for (folder, mode) in &changes.folders {
            crawler.queue_folder(folder, *mode);
        }
        crawler.run();
        let stats = crawler.stats;
        let read_folders = crawler.read_folders.take().unwrap_or_default();
        if let Some(watch) = &mut self.watch {
            watch.watch_folders(&crawler.new_folders);
        }
        drop(crawler);
        self.after_crawl(stats);
        self.shared.notify(&IndexChange {
            folders: read_folders,
            files: changes.written.iter().cloned().collect(),
            everything: false,
        });
    }

    fn save(&mut self) {
        let Some(path) = self.shared.snapshot.clone() else {
            self.dirty = false;
            return;
        };
        let started = Instant::now();
        let fingerprint = read_config(&self.shared).fingerprint;
        write(&self.shared.tree).compact();
        let tree = read(&self.shared.tree);
        match snapshot::save(&path, &tree, &fingerprint) {
            Ok(bytes) => {
                log::info!(
                    "saved the file index ({} entries, {bytes} bytes) in {:?}",
                    tree.live(),
                    started.elapsed()
                );
                self.dirty = false;
            }
            Err(err) => log::warn!("cannot save the file index: {err}"),
        }
        self.last_save = Instant::now();
    }

    fn set_phase(&self, phase: IndexPhase) {
        let tree = read(&self.shared.tree);
        let mut status = lock(&self.shared.status);
        status.phase = phase;
        status.entries = tree.live();
        status.memory = tree.memory();
    }
}

/// The paths of every indexed folder.
fn all_folders(tree: &Tree) -> Vec<PathBuf> {
    (0..tree.nodes.len())
        .map(crate::tree::id_of)
        .filter(|&id| {
            let node = tree.node(id);
            node.is(flags::DIR) && !node.is(flags::DELETED)
        })
        .map(|id| tree.path(id))
        .collect()
}

fn read_config(shared: &Shared) -> Arc<Config> {
    Arc::clone(&shared.config.read().unwrap_or_else(PoisonError::into_inner))
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Orders runs of equally good matches (`matches` is sorted best first) most recently
/// modified first, then by name, and keeps the best `limit`. Only runs that reach into the
/// first `limit` are read from disk.
fn order_ties(matches: &mut Vec<FileMatch>, limit: usize) {
    let mut start = 0;
    while start < matches.len().min(limit) {
        let score = matches[start].score;
        let end = start
            + matches[start..]
                .iter()
                .take_while(|found| found.score == score)
                .count();
        if end - start > 1 {
            let mut run: Vec<(FileMatch, Option<SystemTime>)> = matches
                .drain(start..end)
                .map(|found| {
                    let modified = std::fs::metadata(&found.path)
                        .and_then(|metadata| metadata.modified())
                        .ok();
                    (found, modified)
                })
                .collect();
            run.sort_by(|(a, a_time), (b, b_time)| newest_then_name((a, *a_time), (b, *b_time)));
            matches.splice(start..start, run.into_iter().map(|(found, _)| found));
        }
        start = end;
    }
    matches.truncate(limit);
}

/// The tie-break for equally good matches: the most recently modified first (unknown times
/// last), then natural name order, then the path.
fn newest_then_name(
    (a, a_time): (&FileMatch, Option<SystemTime>),
    (b, b_time): (&FileMatch, Option<SystemTime>),
) -> std::cmp::Ordering {
    b_time
        .cmp(&a_time)
        .then_with(|| crate::natural_cmp(&a.name, &b.name))
        .then_with(|| a.path.cmp(&b.path))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn prefs(root: &Path) -> IndexPreferences {
        IndexPreferences {
            roots: vec![root.to_path_buf()],
            excluded: Vec::new(),
            excluded_names: Vec::new(),
            include_hidden: false,
            max_entries: 10_000,
        }
    }

    fn found(index: &FileIndex, query: &str) -> Vec<PathBuf> {
        index
            .search(&Query::new(query), 10)
            .matches
            .into_iter()
            .map(|m| m.path)
            .collect()
    }

    #[test]
    fn equal_matches_come_newest_first_then_in_natural_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("root");
        fs::create_dir_all(&root).expect("mkdir");
        let old = SystemTime::now() - Duration::from_secs(86_400);
        for name in ["file-33", "file-100", "file-3", "file-4", "file-38"] {
            let file = fs::File::create(root.join(name)).expect("create");
            let modified = if name == "file-38" {
                SystemTime::now()
            } else {
                old
            };
            file.set_modified(modified).expect("set time");
        }
        fs::write(root.join("a file"), "x").expect("write");

        let index = FileIndex::new(&prefs(&root), "", None);
        index.start().expect("start");
        wait_for("the crawl", || index.status().phase == IndexPhase::Ready);
        let names = |limit| -> Vec<String> {
            index
                .search(&Query::new("file"), limit)
                .matches
                .into_iter()
                .map(|m| m.name)
                .collect()
        };
        // Prefix matches, newest first, then by name with numbers by value; the length of the
        // name does not count. The weaker word match comes last.
        assert_eq!(
            names(10),
            [
                "file-38", "file-3", "file-4", "file-33", "file-100", "a file"
            ]
        );
        // The newest still makes a tight cut.
        assert_eq!(names(1), ["file-38"]);
    }

    #[test]
    fn crawls_follows_changes_saves_and_loads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("root");
        fs::create_dir_all(root.join("docs")).expect("mkdir");
        fs::write(root.join("docs/plan.md"), "x").expect("write");
        let saved = dir.path().join("index.bin");

        let index = FileIndex::new(&prefs(&root), "", Some(saved.clone()));
        index.start().expect("start");
        wait_for("the crawl", || index.status().phase == IndexPhase::Ready);
        assert_eq!(found(&index, "plan"), [root.join("docs/plan.md")]);
        assert!(saved.is_file());
        let status = index.status();
        assert_eq!(status.entries, 3);
        assert!(status.memory > 0);

        fs::write(root.join("docs/budget.xlsx"), "x").expect("write");
        fs::create_dir_all(root.join("new/deeper")).expect("mkdir");
        fs::write(root.join("new/deeper/budget.txt"), "x").expect("write");
        wait_for("the new files", || found(&index, "budget").len() == 2);
        fs::remove_file(root.join("docs/plan.md")).expect("remove");
        wait_for("the removal", || found(&index, "plan").is_empty());

        index.forget(&root.join("docs/budget.xlsx"));
        assert_eq!(
            found(&index, "budget"),
            [root.join("new/deeper/budget.txt")]
        );
        drop(index);

        // The saved index answers before the worker has checked it.
        let index = FileIndex::new(&prefs(&root), "", Some(saved.clone()));
        index.start().expect("start");
        wait_for("loading", || index.status().phase != IndexPhase::Loading);
        assert_eq!(found(&index, "budget.txt").len(), 1);
        // The check reads the folder of the forgotten file again, which is still there.
        wait_for("the check", || index.status().phase == IndexPhase::Ready);
        assert_eq!(found(&index, "budget").len(), 2);

        // Other rules crawl again and replace the index.
        index.reconfigure(&prefs(&root), "*.txt\n");
        wait_for("the new rules", || found(&index, "budget").len() == 1);
    }

    #[test]
    fn lists_files_and_tells_followers_what_changed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("root");
        fs::create_dir_all(root.join("docs/deep")).expect("mkdir");
        fs::write(root.join("docs/Notes.MD"), "x").expect("write");
        fs::write(root.join("docs/deep/plan.txt"), "x").expect("write");
        fs::write(root.join("photo.png"), "x").expect("write");

        let index = FileIndex::new(&prefs(&root), "", None);
        let changes = Arc::new(Mutex::new(Vec::<IndexChange>::new()));
        let seen = Arc::clone(&changes);
        index.subscribe(move |change| lock(&seen).push(change.clone()));
        index.start().expect("start");
        wait_for("the crawl", || index.status().phase == IndexPhase::Ready);
        wait_for("the first change", || {
            lock(&changes).iter().any(|change| change.everything)
        });

        let mut texts = index.files_where(|name| {
            matches!(
                Path::new(name).extension().and_then(|ext| ext.to_str()),
                Some("md" | "txt")
            )
        });
        texts.sort();
        assert_eq!(
            texts,
            [root.join("docs/Notes.MD"), root.join("docs/deep/plan.txt")]
        );
        let mut in_docs = index.files_in(&root.join("docs")).expect("indexed folder");
        in_docs.sort();
        assert_eq!(in_docs, [root.join("docs/Notes.MD")]);
        assert!(index.files_in(&root.join("missing")).is_none());
        assert!(index.contains(&root.join("docs/deep")));

        lock(&changes).clear();
        fs::write(root.join("docs/deep/plan.txt"), "changed").expect("write");
        fs::write(root.join("docs/new.md"), "x").expect("write");
        wait_for("the write and the new file", || {
            let changes = lock(&changes);
            changes
                .iter()
                .any(|change| change.files.contains(&root.join("docs/deep/plan.txt")))
                && changes
                    .iter()
                    .any(|change| change.folders.contains(&root.join("docs")))
        });

        lock(&changes).clear();
        index.forget(&root.join("photo.png"));
        assert_eq!(lock(&changes)[0].folders, std::slice::from_ref(&root));
        assert!(!index.contains(&root.join("photo.png")));
    }
}
