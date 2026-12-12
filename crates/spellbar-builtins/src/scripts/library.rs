//! Where script commands come from: the folders the user lists in `scripts.toml`, plus the
//! `scripts` folder next to it, scanned for files with a header and watched for changes.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, Weak};
use std::time::{Duration, SystemTime};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use spellbar_config::{FileWatch, UserFile};
use toml_edit::{Array, DocumentMut, Item, Value};

use super::header::{self, Header, Parsed, Problem, Severity};
use super::templates;

/// The key of the folder list in `scripts.toml`.
const DIRECTORIES: &str = "directories";
/// How much of each file is read to find its header.
const HEADER_BYTES: u64 = 16 * 1024;
/// Quiet period after the last change in a folder before it is scanned again.
const DEBOUNCE: Duration = Duration::from_millis(250);
/// The most files looked at per folder, so a folder of thousands of files cannot stall.
const MAX_FILES_PER_FOLDER: usize = 2000;

/// What a new `scripts.toml` says, so that it explains itself.
pub const CONFIG_TEMPLATE: &str = "\
# Folders with script commands. Every file in them (not in their sub-folders) whose first
# lines hold a header with @spellbar. keys becomes a command in Spellbar. The scripts folder
# next to this file is always included.
#
# Paths may start with ~ for your home folder. Changes apply when you save.

directories = []
";

/// A script file with a header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    /// The file.
    pub path: PathBuf,
    /// Its settings; `None` when errors in the header keep it from running.
    pub header: Option<Header>,
    /// What is wrong with the header.
    pub problems: Vec<Problem>,
    /// Whether it may run as it is: it has the executable bit where that matters.
    pub executable: bool,
    /// When the file last changed.
    pub modified: Option<SystemTime>,
}

impl Script {
    /// The command's title, or the file name when the header has errors.
    pub fn title(&self) -> String {
        match &self.header {
            Some(header) => header.title.clone(),
            None => self.file_name(),
        }
    }

    /// The file name.
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The folder the script is in.
    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("/"))
    }

    /// The folder it runs in: its own, unless the header names another.
    pub fn working_dir(&self) -> PathBuf {
        match self
            .header
            .as_ref()
            .and_then(|h| h.current_directory.as_deref())
        {
            Some(dir) => resolve(dir, self.folder()),
            None => self.folder().to_path_buf(),
        }
    }

    /// The errors that keep it from running.
    pub fn errors(&self) -> impl Iterator<Item = &Problem> {
        self.problems
            .iter()
            .filter(|problem| problem.severity == Severity::Error)
    }
}

/// A folder scripts are read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// Where it is.
    pub path: PathBuf,
    /// The `scripts` folder in the config folder, which is always read.
    pub is_default: bool,
    /// Why it could not be read, if it could not.
    pub problem: Option<String>,
}

/// Why the folder list could not be changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The file on disk is not valid TOML; it is left alone until the user fixes it.
    Invalid(String),
    /// The file could not be read or written.
    Io(String),
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(error) => {
                write!(f, "scripts.toml has an error; fix it first: {error}")
            }
            Self::Io(error) => write!(f, "Could not save scripts.toml: {error}"),
        }
    }
}

struct State {
    folders: Vec<Folder>,
    scripts: Arc<[Arc<Script>]>,
    /// Why `scripts.toml` could not be read; the last good folder list stays in use.
    config_error: Option<String>,
}

type Listener = Box<dyn Fn() + Send + Sync>;

/// The user's script commands, kept in step with their folders. Share it with an `Arc`.
pub struct ScriptLibrary {
    config: UserFile,
    default_folder: PathBuf,
    state: RwLock<State>,
    /// Serialises read-modify-write cycles of the config file.
    edits: Mutex<()>,
    listeners: RwLock<Vec<Listener>>,
    /// Watches the folders while the library is watched; re-pointed when they change.
    folder_watch: Mutex<Option<RecommendedWatcher>>,
}

impl std::fmt::Debug for ScriptLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptLibrary")
            .field("config", &self.config.path())
            .field("scripts", &self.scripts().len())
            .finish_non_exhaustive()
    }
}

impl ScriptLibrary {
    /// The scripts of the folders `config` lists and of `default_folder`, read now. The
    /// default folder is created with an example script when it does not exist, and the
    /// config file with a commented template.
    pub fn open(config: UserFile, default_folder: PathBuf) -> Arc<Self> {
        if !default_folder.exists()
            && let Err(error) = templates::create_default_folder(&default_folder)
        {
            log::warn!(
                "cannot create the scripts folder {}: {error}",
                default_folder.display()
            );
        }
        let library = Arc::new(Self {
            config,
            default_folder,
            state: RwLock::new(State {
                folders: Vec::new(),
                scripts: Arc::from([]),
                config_error: None,
            }),
            edits: Mutex::new(()),
            listeners: RwLock::new(Vec::new()),
            folder_watch: Mutex::new(None),
        });
        let text = match library.config.read() {
            Ok(Some(text)) => Some(text),
            Ok(None) => {
                if let Err(error) = library.config.write(CONFIG_TEMPLATE) {
                    log::warn!("cannot create {}: {error}", library.config.path().display());
                }
                None
            }
            Err(error) => {
                library.write().config_error = Some(error.to_string());
                None
            }
        };
        library.load_config(text.as_deref());
        library
    }

    /// The folder new scripts are created in.
    pub fn default_folder(&self) -> &Path {
        &self.default_folder
    }

    /// The config file listing the folders.
    pub fn config_path(&self) -> &Path {
        self.config.path()
    }

    /// The scripts, sorted by title.
    pub fn scripts(&self) -> Arc<[Arc<Script>]> {
        Arc::clone(&self.read().scripts)
    }

    /// The script at `path`.
    pub fn get(&self, path: &Path) -> Option<Arc<Script>> {
        self.read()
            .scripts
            .iter()
            .find(|script| script.path == path)
            .cloned()
    }

    /// The folders, the default one first.
    pub fn folders(&self) -> Vec<Folder> {
        self.read().folders.clone()
    }

    /// Why `scripts.toml` could not be read, if it could not.
    pub fn config_error(&self) -> Option<String> {
        self.read().config_error.clone()
    }

    /// Calls `listener` after the scripts or folders changed.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        self.listeners
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Box::new(listener));
    }

    /// Reads every folder again.
    pub fn rescan(&self) {
        let folders: Vec<PathBuf> = self.read().folders.iter().map(|f| f.path.clone()).collect();
        let (folders, scripts) = scan(&self.default_folder, &folders);
        {
            let mut state = self.write();
            state.folders = folders;
            state.scripts = scripts;
        }
        self.notify();
    }

    /// Adds a folder to `scripts.toml`; `Ok(false)` when it is listed already (or is the
    /// default folder).
    pub fn add_folder(&self, folder: &Path) -> Result<bool, EditError> {
        let _edit = lock(&self.edits);
        if same_path(folder, &self.default_folder) {
            return Ok(false);
        }
        let mut document = self.document()?;
        let listed = directories(&document, self.config_dir());
        if listed.iter().any(|path| same_path(path, folder)) {
            return Ok(false);
        }
        if document.get(DIRECTORIES).is_none() {
            document.insert(DIRECTORIES, Item::Value(Value::Array(Array::new())));
        }
        let Some(array) = document.get_mut(DIRECTORIES).and_then(Item::as_array_mut) else {
            return Err(EditError::Invalid(format!(
                "“{DIRECTORIES}” must be a list of folders"
            )));
        };
        array.push(display_path(folder));
        array.set_trailing_comma(true);
        for value in array.iter_mut() {
            value.decor_mut().set_prefix("\n    ");
        }
        array.set_trailing("\n");
        self.save(&document)?;
        Ok(true)
    }

    /// Removes a folder from `scripts.toml`; `Ok(false)` when it was not listed.
    pub fn remove_folder(&self, folder: &Path) -> Result<bool, EditError> {
        let _edit = lock(&self.edits);
        let mut document = self.document()?;
        let config_dir = self.config_dir().to_path_buf();
        let Some(array) = document.get_mut(DIRECTORIES).and_then(Item::as_array_mut) else {
            return Ok(false);
        };
        let before = array.len();
        array.retain(|value| {
            value
                .as_str()
                .is_none_or(|text| !same_path(&resolve(text, &config_dir), folder))
        });
        if array.len() == before {
            return Ok(false);
        }
        self.save(&document)?;
        Ok(true)
    }

    /// Follows `scripts.toml` and the folders until the returned value is dropped.
    ///
    /// # Errors
    ///
    /// Fails when the config file's folder cannot be watched.
    pub fn watch(self: &Arc<Self>) -> std::io::Result<LibraryWatch> {
        let (sender, receiver) = mpsc::channel::<()>();
        let watcher =
            notify::recommended_watcher(
                move |result: notify::Result<notify::Event>| match result {
                    Ok(event)
                        if matches!(
                            event.kind,
                            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                        ) =>
                    {
                        let _ = sender.send(());
                    }
                    Ok(_) => {}
                    Err(error) => log::warn!("script folder watcher error: {error}"),
                },
            )
            .map_err(std::io::Error::other)?;
        *lock(&self.folder_watch) = Some(watcher);
        self.watch_folders();

        let weak = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("script-folders".into())
            .spawn(move || follow_folders(&weak, &receiver))?;

        let library = Arc::downgrade(self);
        let config_watch = self.config.watch(move |text| {
            if let Some(library) = library.upgrade() {
                log::info!("scripts.toml changed on disk; reloading");
                library.load_config(text.as_deref());
                library.watch_folders();
            }
        })?;
        Ok(LibraryWatch {
            library: Arc::downgrade(self),
            _config: config_watch,
        })
    }

    /// Points the folder watcher at the current folders.
    fn watch_folders(&self) {
        let folders = self.folders();
        let mut guard = lock(&self.folder_watch);
        let Some(watcher) = guard.as_mut() else {
            return;
        };
        for folder in &folders {
            // Watching a folder twice is harmless; unwatching one that is not watched fails.
            let _ = watcher.unwatch(&folder.path);
            if folder.path.is_dir()
                && let Err(error) = watcher.watch(&folder.path, RecursiveMode::NonRecursive)
            {
                log::warn!("cannot watch {}: {error}", folder.path.display());
            }
        }
    }

    fn load_config(&self, text: Option<&str>) {
        let listed = match text.map(str::parse::<DocumentMut>) {
            None => {
                self.write().config_error = None;
                Vec::new()
            }
            Some(Ok(document)) => {
                self.write().config_error = None;
                directories(&document, self.config_dir())
            }
            Some(Err(error)) => {
                log::warn!("scripts.toml is not valid: {error}");
                let mut state = self.write();
                state.config_error = Some(error.to_string());
                // Keep the folders read last time.
                state
                    .folders
                    .iter()
                    .filter(|folder| !folder.is_default)
                    .map(|folder| folder.path.clone())
                    .collect()
            }
        };
        let (folders, scripts) = scan(&self.default_folder, &listed);
        {
            let mut state = self.write();
            state.folders = folders;
            state.scripts = scripts;
        }
        self.notify();
    }

    fn document(&self) -> Result<DocumentMut, EditError> {
        let text = self
            .config
            .read()
            .map_err(|error| EditError::Io(error.to_string()))?
            .unwrap_or_else(|| CONFIG_TEMPLATE.to_owned());
        text.parse::<DocumentMut>()
            .map_err(|error| EditError::Invalid(error.to_string()))
    }

    fn save(&self, document: &DocumentMut) -> Result<(), EditError> {
        let text = document.to_string();
        self.config
            .write(&text)
            .map_err(|error| EditError::Io(error.to_string()))?;
        self.load_config(Some(&text));
        self.watch_folders();
        Ok(())
    }

    fn config_dir(&self) -> &Path {
        self.config.path().parent().unwrap_or(Path::new("."))
    }

    fn notify(&self) {
        for listener in self
            .listeners
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            listener();
        }
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, State> {
        self.state.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Rescans after changes in the folders settle, until the library is gone.
fn follow_folders(library: &Weak<ScriptLibrary>, receiver: &mpsc::Receiver<()>) {
    while receiver.recv().is_ok() {
        loop {
            match receiver.recv_timeout(DEBOUNCE) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        let Some(library) = library.upgrade() else {
            return;
        };
        library.rescan();
    }
}

/// Follows the script folders and `scripts.toml` until dropped.
pub struct LibraryWatch {
    library: Weak<ScriptLibrary>,
    _config: FileWatch,
}

impl Drop for LibraryWatch {
    fn drop(&mut self) {
        // Dropping the folder watcher ends the rescanning thread.
        if let Some(library) = self.library.upgrade() {
            lock(&library.folder_watch).take();
        }
    }
}

impl std::fmt::Debug for LibraryWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryWatch").finish_non_exhaustive()
    }
}

/// The folders listed in a config document, resolved.
fn directories(document: &DocumentMut, config_dir: &Path) -> Vec<PathBuf> {
    let Some(array) = document.get(DIRECTORIES).and_then(Item::as_array) else {
        return Vec::new();
    };
    array
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| resolve(text, config_dir))
        .collect()
}

/// Reads the default folder and `listed`, skipping folders listed twice.
fn scan(default_folder: &Path, listed: &[PathBuf]) -> (Vec<Folder>, Arc<[Arc<Script>]>) {
    let mut folders = vec![Folder {
        path: default_folder.to_path_buf(),
        is_default: true,
        problem: None,
    }];
    for path in listed {
        if folders.iter().all(|folder| !same_path(&folder.path, path)) {
            folders.push(Folder {
                path: path.clone(),
                is_default: false,
                problem: None,
            });
        }
    }
    let mut scripts = Vec::new();
    for folder in &mut folders {
        match scan_folder(&folder.path) {
            Ok(found) => scripts.extend(found),
            Err(error) => folder.problem = Some(error),
        }
    }
    scripts.sort_by_cached_key(|script: &Arc<Script>| {
        (script.title().to_lowercase(), script.path.clone())
    });
    (folders, scripts.into())
}

/// The scripts directly in `folder`.
fn scan_folder(folder: &Path) -> Result<Vec<Arc<Script>>, String> {
    let entries = std::fs::read_dir(folder).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => "The folder does not exist".to_owned(),
        _ => format!("The folder cannot be read: {error}"),
    })?;
    let mut scripts = Vec::new();
    for entry in entries.flatten().take(MAX_FILES_PER_FOLDER) {
        let path = entry.path();
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        // Follow links to files, as `metadata` does.
        let is_file = std::fs::metadata(&path).is_ok_and(|meta| meta.is_file());
        if hidden || !is_file {
            continue;
        }
        if let Some(script) = read_script(&path) {
            scripts.push(Arc::new(script));
        }
    }
    Ok(scripts)
}

/// The script at `path`, or `None` when the file has no header.
pub(super) fn read_script(path: &Path) -> Option<Script> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(HEADER_BYTES).read_to_end(&mut bytes).ok()?;
    // Binary files have no header; a cut-off character at the end is fine.
    if bytes.contains(&0) {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    let Parsed { header, problems } = header::parse(&text)?;
    Some(Script {
        path: path.to_path_buf(),
        header,
        problems,
        executable: spellbar_platform::script::is_executable(path),
        modified: std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok(),
    })
}

/// `text` as a path: `~` is the home folder, relative paths start at `base`.
pub(super) fn resolve(text: &str, base: &Path) -> PathBuf {
    let text = text.trim();
    let home = std::env::home_dir();
    if text == "~" {
        if let Some(home) = home {
            return home;
        }
    } else if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\"))
        && let Some(home) = home
    {
        return home.join(rest);
    }
    let path = Path::new(text);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

/// How a folder is written into `scripts.toml`: with `~` for the home folder.
fn display_path(folder: &Path) -> String {
    if let Some(home) = std::env::home_dir()
        && let Ok(rest) = folder.strip_prefix(&home)
    {
        if rest.as_os_str().is_empty() {
            return "~".into();
        }
        return format!("~/{}", rest.to_string_lossy().replace('\\', "/"));
    }
    folder.to_string_lossy().into_owned()
}

/// Whether two paths name the same folder, also through links or with different spelling.
fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
