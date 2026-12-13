//! The content index service: a background worker that follows the file index, reads the
//! text of new and changed files and keeps the full-text index in step, and the searches.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, UNIX_EPOCH};

use spellbar_index::{FileIndex, IndexChange, IndexPhase};
use spellbar_platform::content_search::{
    Availability, Cancel, ContentIndex, ContentMatch, ContentQuery,
};

use crate::ContentKind;
use crate::extract::{self, ExtractError, Recognizer};
use crate::store::{Entry, Known, Store};

/// The index's name for the user.
pub const NAME: &str = "Spellbar's content index";
/// Largest file read by default, in bytes.
pub const DEFAULT_MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;
/// Smallest image read: smaller ones are icons.
const MIN_IMAGE_BYTES: u64 = 1024;
/// Files indexed between two commits at most.
const COMMIT_EVERY: usize = 100;
/// Longest time indexed files wait for a commit, so searches find them.
const COMMIT_INTERVAL: Duration = Duration::from_secs(15);
/// How often the battery is looked at while there is work.
const BATTERY_INTERVAL: Duration = Duration::from_secs(30);
/// How often the worker looks whether the file index is ready while waiting for it.
const WAIT_INTERVAL: Duration = Duration::from_secs(2);

/// What the content index reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentSettings {
    /// Keep the index at all; off deletes it.
    pub enabled: bool,
    /// The kinds of files read.
    pub kinds: Vec<ContentKind>,
    /// Larger files are left out.
    pub max_file_bytes: u64,
    /// Folders whose files are left out, on top of the file index's exclusions.
    pub excluded: Vec<PathBuf>,
    /// Wait while the computer runs on battery.
    pub pause_on_battery: bool,
}

impl Default for ContentSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            kinds: ContentKind::ALL.to_vec(),
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            excluded: Vec::new(),
            pause_on_battery: true,
        }
    }
}

impl ContentSettings {
    /// The kind of a file the index reads, by its folded name.
    fn accepts(&self, folded_name: &str) -> Option<ContentKind> {
        ContentKind::of(folded_name).filter(|kind| self.kinds.contains(kind))
    }

    fn excludes(&self, path: &Path) -> bool {
        self.excluded.iter().any(|folder| path.starts_with(folder))
    }
}

/// What the content index is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentPhase {
    /// Turned off.
    Off,
    /// Waiting for the file index to finish its crawl.
    Waiting,
    /// Reading files.
    Indexing,
    /// Waiting for a charger.
    PausedOnBattery,
    /// Complete and following changes.
    Ready,
}

/// The state of the content index, for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentStatus {
    /// What it is doing.
    pub phase: ContentPhase,
    /// Files in the index.
    pub indexed: u64,
    /// Files waiting to be read.
    pub pending: u64,
    /// Files whose text could not be read (damaged, encrypted).
    pub failed: u64,
    /// Bytes the index takes on disk.
    pub disk_bytes: u64,
}

enum Message {
    Changed(IndexChange),
    Configure(ContentSettings),
    Rebuild,
    Shutdown,
}

struct Shared {
    dir: PathBuf,
    store: RwLock<Option<Store>>,
    settings: Mutex<ContentSettings>,
    status: Mutex<ContentStatus>,
}

/// Spellbar's content index (FILE-3, FILE-5): the text of the files the file index lists,
/// read in the background and searched in full. Share it with an `Arc`.
pub struct ContentIndexer {
    shared: Arc<Shared>,
    files: Arc<FileIndex>,
    recognizer: Arc<dyn Recognizer>,
    sender: Mutex<Option<Sender<Message>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl std::fmt::Debug for ContentIndexer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContentIndexer")
            .field("dir", &self.shared.dir)
            .field("status", &*lock(&self.shared.status))
            .finish_non_exhaustive()
    }
}

impl ContentIndexer {
    /// An index kept in `dir`, of the files `files` lists, reading images with `recognizer`.
    /// Call [`start`](Self::start) to open it and follow changes.
    pub fn new(
        dir: PathBuf,
        files: Arc<FileIndex>,
        settings: ContentSettings,
        recognizer: Arc<dyn Recognizer>,
    ) -> Self {
        let phase = if settings.enabled {
            ContentPhase::Waiting
        } else {
            ContentPhase::Off
        };
        Self {
            shared: Arc::new(Shared {
                dir,
                store: RwLock::new(None),
                settings: Mutex::new(settings),
                status: Mutex::new(ContentStatus {
                    phase,
                    indexed: 0,
                    pending: 0,
                    failed: 0,
                    disk_bytes: 0,
                }),
            }),
            files,
            recognizer,
            sender: Mutex::new(None),
            worker: Mutex::new(None),
        }
    }

    /// Starts the background worker and follows the file index. Does nothing if it runs.
    ///
    /// # Errors
    ///
    /// When the worker thread cannot be started.
    pub fn start(&self) -> std::io::Result<()> {
        let mut worker = lock(&self.worker);
        if worker.is_some() {
            return Ok(());
        }
        let (sender, receiver) = mpsc::channel();
        let changes = sender.clone();
        self.files.subscribe(move |change| {
            // Fails only after the content index stopped.
            let _ = changes.send(Message::Changed(change.clone()));
        });
        let mut state = Worker {
            shared: Arc::clone(&self.shared),
            files: Arc::clone(&self.files),
            recognizer: Arc::clone(&self.recognizer),
            receiver,
            known: HashMap::new(),
            pending: Pending::default(),
            queue: Vec::new(),
            uncommitted: 0,
            last_commit: Instant::now(),
            battery: None,
        };
        *worker = Some(
            std::thread::Builder::new()
                .name("content-index".into())
                .spawn(move || state.run())?,
        );
        *lock(&self.sender) = Some(sender);
        Ok(())
    }

    /// Applies new settings: turning the index off deletes it, other changes check every
    /// file again.
    pub fn configure(&self, settings: ContentSettings) {
        if *lock(&self.shared.settings) == settings {
            return;
        }
        self.send(Message::Configure(settings));
    }

    /// Deletes everything indexed and reads every file again.
    pub fn rebuild(&self) {
        self.send(Message::Rebuild);
    }

    /// The current state.
    pub fn status(&self) -> ContentStatus {
        let mut status = *lock(&self.shared.status);
        if let Some(store) = read(&self.shared.store).as_ref() {
            status.disk_bytes = store.disk_bytes();
        }
        status
    }

    /// Whether the index is turned on.
    pub fn is_enabled(&self) -> bool {
        lock(&self.shared.settings).enabled
    }

    fn send(&self, message: Message) {
        if let Some(sender) = lock(&self.sender).as_ref() {
            let _ = sender.send(message);
        }
    }
}

impl Drop for ContentIndexer {
    fn drop(&mut self) {
        self.send(Message::Shutdown);
        if let Some(worker) = lock(&self.worker).take()
            && worker.join().is_err()
        {
            log::error!("the content index worker panicked");
        }
    }
}

impl ContentIndex for ContentIndexer {
    fn name(&self) -> &'static str {
        NAME
    }

    fn availability(&self) -> Availability {
        if !self.is_enabled() {
            return Availability::Unavailable(
                "Spellbar's content index is off. Turn it on in Settings › Files.".into(),
            );
        }
        if read(&self.shared.store).is_none() {
            return Availability::Unavailable("Spellbar's content index is starting.".into());
        }
        Availability::Available
    }

    fn search(
        &self,
        query: &ContentQuery,
        cancel: &Cancel,
    ) -> spellbar_platform::Result<Vec<ContentMatch>> {
        let store = read(&self.shared.store);
        let Some(store) = store.as_ref() else {
            return Err(spellbar_platform::Error::Unsupported(
                "Spellbar's content index is off".into(),
            ));
        };
        store
            .search(query, cancel)
            .map_err(|error| spellbar_platform::Error::Os {
                api: "content index",
                message: error.to_string(),
            })
    }
}

/// What the worker still has to look at.
#[derive(Debug, Default)]
struct Pending {
    everything: bool,
    folders: HashSet<PathBuf>,
    files: HashSet<PathBuf>,
}

impl Pending {
    fn is_empty(&self) -> bool {
        !self.everything && self.folders.is_empty() && self.files.is_empty()
    }

    fn add(&mut self, change: IndexChange) {
        self.everything |= change.everything;
        if !self.everything {
            self.folders.extend(change.folders);
            self.files.extend(change.files);
        }
    }
}

/// A file to read or forget.
#[derive(Debug, Clone)]
enum Job {
    Remove(PathBuf),
    Index {
        path: PathBuf,
        kind: ContentKind,
        modified: u64,
        size: u64,
    },
}

struct Worker {
    shared: Arc<Shared>,
    files: Arc<FileIndex>,
    recognizer: Arc<dyn Recognizer>,
    receiver: Receiver<Message>,
    known: HashMap<PathBuf, Known>,
    pending: Pending,
    /// Jobs left, the next one last.
    queue: Vec<Job>,
    uncommitted: usize,
    last_commit: Instant,
    battery: Option<(Instant, bool)>,
}

impl Worker {
    fn settings(&self) -> ContentSettings {
        lock(&self.shared.settings).clone()
    }

    fn run(&mut self) {
        spellbar_platform::thread::lower_current_thread_priority();
        self.open();
        loop {
            // Messages first, without waiting while there is work.
            loop {
                match self.receiver.try_recv() {
                    Ok(Message::Shutdown) | Err(mpsc::TryRecvError::Disconnected) => {
                        self.commit();
                        return;
                    }
                    Ok(message) => self.handle(message),
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
            if !self.settings().enabled {
                self.set_phase(ContentPhase::Off);
                if !self.wait(Duration::from_hours(1)) {
                    return;
                }
                continue;
            }
            if self.queue.is_empty() && !self.pending.is_empty() {
                if self.files.status().phase != IndexPhase::Ready {
                    self.set_phase(ContentPhase::Waiting);
                    if !self.wait(WAIT_INTERVAL) {
                        return;
                    }
                    continue;
                }
                self.plan();
            }
            if let Some(job) = self.queue.pop() {
                if self.paused() {
                    self.queue.push(job);
                    self.commit();
                    self.set_phase(ContentPhase::PausedOnBattery);
                    if !self.wait(BATTERY_INTERVAL) {
                        return;
                    }
                    continue;
                }
                self.set_phase(ContentPhase::Indexing);
                self.perform(job);
                if self.uncommitted >= COMMIT_EVERY || self.last_commit.elapsed() >= COMMIT_INTERVAL
                {
                    self.commit();
                }
                continue;
            }
            self.commit();
            self.set_phase(ContentPhase::Ready);
            if !self.wait(Duration::from_hours(1)) {
                return;
            }
        }
    }

    /// Waits for a message up to `timeout`; returns whether to go on.
    fn wait(&mut self, timeout: Duration) -> bool {
        match self.receiver.recv_timeout(timeout) {
            Ok(Message::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                self.commit();
                false
            }
            Ok(message) => {
                self.handle(message);
                true
            }
            Err(RecvTimeoutError::Timeout) => true,
        }
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Changed(change) => self.pending.add(change),
            Message::Configure(settings) => {
                let was = self.settings().enabled;
                let now = settings.enabled;
                *lock(&self.shared.settings) = settings;
                if was && !now {
                    self.close_and_delete();
                } else if !was && now {
                    self.open();
                } else {
                    self.queue.clear();
                    self.pending.everything = true;
                }
            }
            Message::Rebuild => {
                if let Some(store) = write(&self.shared.store).as_mut()
                    && let Err(error) = store.clear()
                {
                    log::warn!("cannot clear the content index: {error}");
                }
                self.known.clear();
                self.queue.clear();
                self.pending.everything = true;
                self.update_counts();
            }
            Message::Shutdown => {}
        }
    }

    /// Opens the index when it is on; deletes it when it is off.
    fn open(&mut self) {
        if !self.settings().enabled {
            self.close_and_delete();
            return;
        }
        match Store::open(&self.shared.dir) {
            Ok(store) => {
                self.known = store.known().unwrap_or_else(|error| {
                    log::warn!("cannot read the content index: {error}");
                    HashMap::new()
                });
                log::info!("opened the content index ({} files)", self.known.len());
                *write(&self.shared.store) = Some(store);
            }
            Err(error) => log::error!("cannot open the content index: {error}"),
        }
        self.pending.everything = true;
        self.update_counts();
    }

    fn close_and_delete(&mut self) {
        *write(&self.shared.store) = None;
        self.known.clear();
        self.queue.clear();
        self.pending = Pending::default();
        if self.shared.dir.exists() {
            match std::fs::remove_dir_all(&self.shared.dir) {
                Ok(()) => log::info!("the content index is off; deleted it"),
                Err(error) => log::warn!("cannot delete the content index: {error}"),
            }
        }
        self.update_counts();
        self.set_phase(ContentPhase::Off);
    }

    /// Turns what is pending into jobs.
    fn plan(&mut self) {
        let settings = self.settings();
        let pending = std::mem::take(&mut self.pending);
        let mut candidates: Vec<PathBuf> = Vec::new();
        let mut gone: Vec<PathBuf> = Vec::new();
        if pending.everything {
            candidates = self
                .files
                .files_where(|name| settings.accepts(name).is_some());
            let listed: HashSet<&PathBuf> = candidates.iter().collect();
            gone.extend(
                self.known
                    .keys()
                    .filter(|path| !listed.contains(path))
                    .cloned(),
            );
        } else {
            for folder in &pending.folders {
                let in_folder = self.files.files_in(folder);
                let listed: HashSet<&PathBuf> = in_folder.iter().flatten().collect();
                for path in self.known.keys() {
                    if !path.starts_with(folder) || listed.contains(path) {
                        continue;
                    }
                    let parent = path.parent().unwrap_or(folder);
                    if in_folder.is_none() || parent == folder || !self.files.contains(parent) {
                        gone.push(path.clone());
                    }
                }
                candidates.extend(in_folder.into_iter().flatten());
            }
            candidates.extend(
                pending
                    .files
                    .into_iter()
                    .filter(|path| self.files.contains(path)),
            );
        }
        let mut jobs: Vec<(u64, Job)> = Vec::new();
        let mut seen = HashSet::new();
        for path in candidates {
            if !seen.insert(path.clone()) {
                continue;
            }
            let kind = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| settings.accepts(&spellbar_index::fold(name)));
            let Some(kind) = kind.filter(|_| path.to_str().is_some() && !settings.excludes(&path))
            else {
                gone.push(path);
                continue;
            };
            let Ok(meta) = std::fs::metadata(&path) else {
                gone.push(path);
                continue;
            };
            let size = meta.len();
            let too_small = kind == ContentKind::Image && size < MIN_IMAGE_BYTES;
            if !meta.is_file() || size > settings.max_file_bytes || too_small {
                gone.push(path);
                continue;
            }
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_secs());
            let known = self.known.get(&path);
            if known.is_some_and(|known| known.modified == modified && known.size == size) {
                continue;
            }
            jobs.push((
                modified,
                Job::Index {
                    path,
                    kind,
                    modified,
                    size,
                },
            ));
        }
        // The newest files first; the queue pops from its end.
        jobs.sort_by_key(|(modified, _)| *modified);
        self.queue = jobs.into_iter().map(|(_, job)| job).collect();
        self.queue.extend(
            gone.into_iter()
                .filter(|path| self.known.contains_key(path))
                .map(Job::Remove),
        );
        lock(&self.shared.status).pending = self.queue.len() as u64;
    }

    fn perform(&mut self, job: Job) {
        match job {
            Job::Remove(path) => self.remove(&path),
            Job::Index {
                path,
                kind,
                modified,
                size,
            } => match extract::extract(&path, kind, self.recognizer.as_ref()) {
                Ok(text) => self.put(&path, kind, modified, size, &text, false),
                // Read again when recognition becomes available.
                Err(ExtractError::NoRecognizer) => {}
                Err(ExtractError::Io(error)) => {
                    log::debug!("cannot read {}: {error}", path.display());
                    self.remove(&path);
                }
                Err(ExtractError::Unreadable(error)) => {
                    log::debug!("no text in {}: {error}", path.display());
                    // Kept as failed, so it is not read again until it changes.
                    self.put(&path, kind, modified, size, "", true);
                }
            },
        }
        let mut status = lock(&self.shared.status);
        status.pending = self.queue.len() as u64;
    }

    fn put(
        &mut self,
        path: &Path,
        kind: ContentKind,
        modified: u64,
        size: u64,
        text: &str,
        failed: bool,
    ) {
        let Some(key) = path.to_str() else { return };
        let entry = Entry {
            path: key,
            kind,
            modified,
            size,
            text,
            failed,
        };
        let result = write(&self.shared.store)
            .as_mut()
            .map(|store| store.put(&entry));
        match result {
            Some(Ok(())) => {
                self.known.insert(
                    path.to_path_buf(),
                    Known {
                        modified,
                        size,
                        failed,
                    },
                );
                self.uncommitted += 1;
            }
            Some(Err(error)) => log::warn!("cannot index {}: {error}", path.display()),
            None => {}
        }
    }

    fn remove(&mut self, path: &Path) {
        if self.known.remove(path).is_none() {
            return;
        }
        if let (Some(key), Some(store)) = (path.to_str(), write(&self.shared.store).as_mut())
            && let Err(error) = store.remove(key)
        {
            log::warn!(
                "cannot remove {} from the content index: {error}",
                path.display()
            );
        }
        self.uncommitted += 1;
    }

    fn commit(&mut self) {
        if self.uncommitted == 0 {
            return;
        }
        if let Some(store) = write(&self.shared.store).as_mut()
            && let Err(error) = store.commit()
        {
            log::warn!("cannot save the content index: {error}");
        }
        self.uncommitted = 0;
        self.last_commit = Instant::now();
        self.update_counts();
    }

    fn update_counts(&self) {
        let indexed = read(&self.shared.store).as_ref().map_or(0, Store::len);
        let failed = self.known.values().filter(|known| known.failed).count() as u64;
        let mut status = lock(&self.shared.status);
        status.indexed = indexed;
        status.failed = failed;
        status.pending = self.queue.len() as u64;
    }

    fn set_phase(&self, phase: ContentPhase) {
        lock(&self.shared.status).phase = phase;
    }

    /// Whether to wait for a charger.
    fn paused(&mut self) -> bool {
        if !self.settings().pause_on_battery {
            return false;
        }
        match self.battery {
            Some((at, on_battery)) if at.elapsed() < BATTERY_INTERVAL => on_battery,
            _ => {
                let on_battery = spellbar_platform::power::on_battery();
                self.battery = Some((Instant::now(), on_battery));
                on_battery
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read(lock: &RwLock<Option<Store>>) -> std::sync::RwLockReadGuard<'_, Option<Store>> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

fn write(lock: &RwLock<Option<Store>>) -> std::sync::RwLockWriteGuard<'_, Option<Store>> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
