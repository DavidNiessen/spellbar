//! Recent files and folders (FILE-8): what the user opened lately, from the operating
//! system's list and from Glinto's own history, with the cheap file actions of FILE-2 (open,
//! reveal, copy the path, copy the file).
//!
//! [`RecentFiles`] merges two sources:
//!
//! - The operating system's list ([`glinto_platform::files::recent`]), read on a background
//!   thread at startup and again whenever its [watcher](RecentFiles::watch) reports a change.
//! - Glinto's own history: each entry is an item `recent:<path>`, so opening one from root
//!   search is learned like any other result (frecency, global usage, the empty state's
//!   "Recent" section), and opening one from the "Recent Files" view records the same usage
//!   through the store. The view then lists it even when the operating system did not
//!   record it. File search will add its own items to this history the same way.
//!
//! Each entry's last use is the newest of the two. Entries whose file is gone are left out.
//!
//! In root search the newest entries and everything opened through Glinto appear in the
//! "Files" section, but only for queries of two or more characters that match a name well
//! ([`RecentFiles::min_score`]), so recent files never crowd out applications and commands.

mod kind;
mod view;

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use glinto_core::protocol::{ActionSpec as Action, Icon};
use glinto_core::providers::{Command, CommandsProvider};
use glinto_core::{
    ActionContext, ActionError, ActionOutcome, Item, ItemId, ItemKind, Outcome, Provider,
    SectionKind,
};
use glinto_platform::files::recent::{RecentFile, RecentWatcher};
use glinto_store::Store;

pub(crate) use kind::FileKind;
pub use view::RecentFilesView;

/// Provider ID; items are `recent:<path>`.
pub const PROVIDER: &str = "recent";

/// Entries kept at most, newest first.
const MAX_ENTRIES: usize = 500;
/// Files opened through Glinto that are read back from the store.
const OWN_HISTORY: usize = 200;
/// The newest entries offered in root search, besides those opened through Glinto.
const ROOT_ENTRIES: usize = 60;
/// Lowest score of a root search match, see [`glinto_core::ranking`]: a good title match,
/// not a subtitle (folder) or scattered one.
const MIN_SCORE: f64 = 60.0;

const OPEN: &str = "open";
const REVEAL: &str = "reveal";
const COPY_PATH: &str = "copy-path";
const COPY_FILE: &str = "copy-file";

/// Puts files on the clipboard. The app implements it with its clipboard.
pub trait FileClipboard: Send + Sync {
    /// Puts `paths` on the clipboard as files, as a file manager's Copy does.
    fn copy_files(&self, paths: &[PathBuf]) -> Result<(), String>;
}

/// Reads the operating system's list; replaced in tests.
type Source = dyn Fn() -> glinto_platform::Result<Vec<RecentFile>> + Send + Sync;

/// A recent file or folder as the list shows it.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub path: PathBuf,
    /// The path as text: the item key and the row ID.
    pub key: String,
    pub name: String,
    /// The containing folder, with the home folder shortened to `~`.
    pub folder: String,
    /// Lower-cased name and path, to search.
    pub haystack: String,
    pub kind: FileKind,
    pub mime_type: Option<String>,
    /// Last use, Unix milliseconds.
    pub used_at: i64,
    /// Size in bytes; `None` for folders.
    pub size: Option<u64>,
    /// Last modification, Unix milliseconds.
    pub modified: Option<i64>,
    /// Applications the operating system says opened it.
    pub applications: Vec<String>,
    /// How often it was opened through Glinto.
    pub opened_in_glinto: u32,
}

#[derive(Debug, Default)]
pub(crate) struct State {
    entries: Vec<Entry>,
    /// Entry index by key.
    by_key: HashMap<String, usize>,
    /// The root search snapshot.
    items: Arc<[Item]>,
}

/// Recent files and folders, for root search and the "Recent Files" view. Share it with an
/// `Arc`.
pub struct RecentFiles {
    store: Store,
    clipboard: Arc<dyn FileClipboard>,
    source: Box<Source>,
    /// The operating system's list as last read.
    os: Mutex<Vec<RecentFile>>,
    /// Whether the operating system's list can be read here.
    available: AtomicBool,
    state: RwLock<Arc<State>>,
    home: Option<PathBuf>,
}

impl fmt::Debug for RecentFiles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecentFiles")
            .field("entries", &self.state().entries.len())
            .finish_non_exhaustive()
    }
}

impl RecentFiles {
    /// A service over the operating system's list and the history in `store`. It starts
    /// with Glinto's own history only; call [`refresh`](Self::refresh) on a background
    /// thread to read the operating system's list.
    pub fn new(store: Store, clipboard: Arc<dyn FileClipboard>) -> Arc<Self> {
        Self::with_source(
            store,
            clipboard,
            Box::new(glinto_platform::files::recent::recent_files),
            std::env::home_dir(),
        )
    }

    fn with_source(
        store: Store,
        clipboard: Arc<dyn FileClipboard>,
        source: Box<Source>,
        home: Option<PathBuf>,
    ) -> Arc<Self> {
        let service = Arc::new(Self {
            store,
            clipboard,
            source,
            os: Mutex::new(Vec::new()),
            available: AtomicBool::new(true),
            state: RwLock::new(Arc::default()),
            home,
        });
        service.rebuild();
        service
    }

    /// Reads the operating system's list again and rebuilds the entries. Blocking.
    pub fn refresh(&self) {
        match (self.source)() {
            Ok(files) => {
                *self.os.lock().unwrap_or_else(PoisonError::into_inner) = files;
                self.available.store(true, Ordering::Relaxed);
            }
            Err(glinto_platform::Error::Unsupported(reason)) => {
                log::info!("no recent files from the operating system: {reason}");
                self.available.store(false, Ordering::Relaxed);
            }
            Err(err) => log::warn!("could not read the recent files: {err}"),
        }
        self.rebuild();
    }

    /// Refreshes whenever the operating system's list changes, until the returned watcher
    /// is dropped. Holds only a weak reference to the service.
    pub fn watch(self: &Arc<Self>) -> glinto_platform::Result<RecentWatcher> {
        let weak = Arc::downgrade(self);
        RecentWatcher::new(move || {
            if let Some(service) = weak.upgrade() {
                service.refresh();
            }
        })
    }

    /// Merges the operating system's list with Glinto's own history and checks the files.
    /// Touches the disk once per entry.
    pub(crate) fn rebuild(&self) {
        let own = self
            .store
            .recent_items_with_prefix(&format!("{PROVIDER}:"), OWN_HISTORY)
            .unwrap_or_else(|err| {
                log::warn!("could not read the recent files opened in Glinto: {err}");
                Vec::new()
            });
        let mut merged: HashMap<PathBuf, (RecentFile, u32)> = HashMap::new();
        for file in self
            .os
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            merged.insert(file.path.clone(), (file.clone(), 0));
        }
        for usage in own {
            let path = PathBuf::from(ItemId::from(usage.item_id).key());
            let (file, count) = merged.entry(path.clone()).or_insert_with(|| {
                (
                    RecentFile {
                        path,
                        ..RecentFile::default()
                    },
                    0,
                )
            });
            file.used_at = file.used_at.max(usage.last_used);
            *count = usage.count;
        }
        let mut files: Vec<(RecentFile, u32)> = merged.into_values().collect();
        files.sort_by(|a, b| {
            b.0.used_at
                .cmp(&a.0.used_at)
                .then_with(|| a.0.path.cmp(&b.0.path))
        });
        let entries: Vec<Entry> = files
            .into_iter()
            .filter_map(|(file, count)| self.entry(file, count))
            .take(MAX_ENTRIES)
            .collect();
        let by_key = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.key.clone(), index))
            .collect();
        let items: Vec<Item> = entries
            .iter()
            .enumerate()
            .filter(|(index, entry)| *index < ROOT_ENTRIES || entry.opened_in_glinto > 0)
            .map(|(_, entry)| item(entry))
            .collect();
        *self.state.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(State {
            entries,
            by_key,
            items: items.into(),
        });
    }

    /// An entry for a file that still exists.
    fn entry(&self, file: RecentFile, opened_in_glinto: u32) -> Option<Entry> {
        let metadata = std::fs::metadata(&file.path).ok()?;
        let is_dir = metadata.is_dir();
        let mime_type = file
            .mime_type
            .or_else(|| glinto_platform::files::guess_mime_type(&file.path).map(str::to_owned));
        let key = file.path.to_string_lossy().into_owned();
        let name = file
            .path
            .file_name()
            .map_or_else(|| key.clone(), |name| name.to_string_lossy().into_owned());
        let folder = file
            .path
            .parent()
            .map(|parent| self.display_folder(parent))
            .unwrap_or_default();
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| jiff::Timestamp::try_from(time).ok())
            .map(jiff::Timestamp::as_millisecond);
        Some(Entry {
            kind: FileKind::of(&file.path, is_dir, mime_type.as_deref()),
            haystack: format!("{name}\n{key}").to_lowercase(),
            path: file.path,
            key,
            name,
            folder,
            mime_type,
            used_at: file.used_at,
            size: (!is_dir).then_some(metadata.len()),
            modified,
            applications: file.applications,
            opened_in_glinto,
        })
    }

    /// `folder` with the home folder shown as `~`.
    fn display_folder(&self, folder: &Path) -> String {
        if let Some(home) = &self.home
            && let Ok(rest) = folder.strip_prefix(home)
        {
            let rest = rest.to_string_lossy();
            return if rest.is_empty() {
                "~".to_owned()
            } else {
                format!("~{}{rest}", std::path::MAIN_SEPARATOR)
            };
        }
        folder.to_string_lossy().into_owned()
    }

    pub(crate) fn state(&self) -> Arc<State> {
        Arc::clone(&self.state.read().unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn is_available(&self) -> bool {
        self.available.load(Ordering::Relaxed)
    }

    /// Learns that the user opened `entry` through Glinto, outside root search (which learns
    /// by itself).
    pub(crate) fn record_open(&self, entry: &Entry) {
        let id = ItemId::new(PROVIDER, &entry.key);
        if let Err(err) = self.store.record_selection("", id.as_str()) {
            log::warn!("could not record opening {}: {err}", entry.path.display());
        }
        self.rebuild();
    }

    /// Runs one of the file actions on `entry`.
    pub(crate) fn act(&self, entry: &Entry, action_id: &str) -> Result<ActionOutcome, ActionError> {
        match action_id {
            OPEN => {
                glinto_platform::shell::open_path(&entry.path)?;
                Ok(ActionOutcome::Close)
            }
            REVEAL => {
                glinto_platform::shell::reveal(&entry.path)?;
                Ok(ActionOutcome::Close)
            }
            COPY_PATH => Ok(ActionOutcome::CopyText {
                text: entry.path.to_string_lossy().into_owned(),
            }),
            COPY_FILE => {
                self.clipboard
                    .copy_files(std::slice::from_ref(&entry.path))
                    .map_err(ActionError::Failed)?;
                Ok(ActionOutcome::Hud {
                    message: if entry.kind == FileKind::Folder {
                        "Folder Copied".into()
                    } else {
                        "File Copied".into()
                    },
                })
            }
            _ => Err(ActionError::Unsupported {
                item: entry.key.clone(),
                action: action_id.to_owned(),
            }),
        }
    }
}

impl State {
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Entry> {
        self.by_key.get(key).map(|&index| &self.entries[index])
    }
}

/// "Show in Finder", "Show in Explorer" or "Show in File Manager".
fn reveal_title() -> &'static str {
    if cfg!(target_os = "macos") {
        "Show in Finder"
    } else if cfg!(windows) {
        "Show in Explorer"
    } else {
        "Show in File Manager"
    }
}

/// The actions of an entry, in root search and in the view.
pub(crate) fn actions(entry: &Entry) -> Vec<Action> {
    let folder = entry.kind == FileKind::Folder;
    vec![
        Action::new(OPEN, if folder { "Open Folder" } else { "Open File" }).with_shortcut("Enter"),
        Action::new(REVEAL, reveal_title()).with_shortcut("mod+shift+f"),
        Action::new(COPY_PATH, "Copy Path").with_shortcut("mod+shift+c"),
        Action::new(COPY_FILE, if folder { "Copy Folder" } else { "Copy File" })
            .with_shortcut("mod+alt+c"),
    ]
}

/// The file manager icon of an entry, which the bar loads through the `icon:` scheme.
pub(crate) fn icon(entry: &Entry) -> Icon {
    Icon::File {
        path: entry.key.clone(),
    }
}

fn item(entry: &Entry) -> Item {
    let mut item = Item::new(ItemId::new(PROVIDER, &entry.key), entry.name.clone())
        .with_kind(if entry.kind == FileKind::Folder {
            ItemKind::Folder
        } else {
            ItemKind::File
        })
        .with_icon(icon(entry))
        .with_subtitle(entry.folder.clone());
    item.actions = actions(entry);
    item
}

impl Provider for RecentFiles {
    fn id(&self) -> &'static str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Files
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&self.state().items)
    }

    fn min_score(&self) -> f64 {
        MIN_SCORE
    }

    fn min_query_chars(&self) -> usize {
        2
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let state = self.state();
        let entry = state
            .get(item.id.key())
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        Ok(self.act(entry, action_id)?.into())
    }
}

/// The "Recent Files" command.
pub fn commands(service: &Arc<RecentFiles>) -> CommandsProvider {
    let open = Arc::clone(service);
    let command = Command::new(
        "search",
        "Recent Files",
        move |_: &str, _: &ActionContext| {
            Ok(Outcome::Push(Box::new(RecentFilesView::new(Arc::clone(
                &open,
            )))))
        },
    )
    .with_subtitle("Files and folders you opened lately")
    .with_icon(Icon::Glyph {
        name: "history".into(),
    })
    .with_keywords(&[
        "recent",
        "recently",
        "files",
        "folders",
        "documents",
        "opened",
        "history",
    ])
    .with_action(Action::new("open", "Open Command").with_shortcut("Enter"));
    CommandsProvider::new("recent-files", SectionKind::Commands, vec![command])
}

#[cfg(test)]
mod tests;
