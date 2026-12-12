//! File search in the desktop app: the file index, its ignore file and the providers, and
//! the contents of files through the system's index (FILE-6).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use glinto_builtins::files::contents::{ContentHost, ContentSearch};
use glinto_builtins::files::{FileClipboard, FileSearch, FileServices};
use glinto_builtins::recent::RecentFiles;
use glinto_config::{FileWatch, UserFile};
use glinto_core::SearchEngine;
use glinto_index::{FileIndex, IndexPreferences};
use tauri::{AppHandle, Manager};
use tauri_specta::Event as _;

use crate::bar;
use crate::ipc::ResultsChanged;

/// The user's own ignore file in the config folder, in `.gitignore` syntax.
const IGNORE_FILE: &str = "file-index.ignore";
/// The saved index in the data folder.
const INDEX_FILE: &str = "file-index.bin";

/// What a new ignore file says, so that it explains itself.
const IGNORE_TEMPLATE: &str = "\
# Files and folders that file search leaves out, in .gitignore syntax.
#
# Patterns are matched relative to each indexed folder (your home folder by default), on
# top of the built-in exclusions (hidden files, caches, node_modules) and the .gitignore and
# .ignore files of your projects. A line starting with ! brings back what those files leave
# out. Changes apply when you save.
#
# *.log
# /Downloads/
# !keep-this.log
";

/// File search as the app runs it. Dropping it stops the index and following the ignore file.
pub struct FilesRuntime {
    /// The index, shared with the providers.
    pub index: Arc<FileIndex>,
    /// Search in file contents through the system's index.
    pub contents: Arc<ContentSearch>,
    /// The ignore file.
    ignore: UserFile,
    /// What the index is configured with: the preferences from the settings file and the
    /// ignore file's rules.
    config: Arc<Mutex<(IndexPreferences, String)>>,
    _ignore_watch: Option<FileWatch>,
}

impl FilesRuntime {
    /// Indexes other roots, or with hidden files or without.
    pub fn set_preferences(&self, prefs: IndexPreferences) {
        let mut config = self.config.lock().unwrap_or_else(PoisonError::into_inner);
        config.0 = prefs;
        self.index.reconfigure(&config.0, &config.1);
    }

    /// The ignore file's path.
    pub fn ignore_path(&self) -> &std::path::Path {
        self.ignore.path()
    }

    /// The ignore file's text.
    pub fn ignore_rules(&self) -> String {
        self.config
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .clone()
    }

    /// Saves the ignore file and indexes by its new rules.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn save_ignore_rules(&self, rules: &str) -> std::io::Result<()> {
        self.ignore.write(rules)?;
        let mut config = self.config.lock().unwrap_or_else(PoisonError::into_inner);
        rules.clone_into(&mut config.1);
        self.index.reconfigure(&config.0, &config.1);
        Ok(())
    }
}

/// Tells the bar when a lookup in file contents finished, so root search shows it.
struct DesktopContentHost {
    app: AppHandle,
}

impl ContentHost for DesktopContentHost {
    fn results_changed(&self) {
        if bar::is_visible(&self.app)
            && let Err(error) = ResultsChanged.emit_to(&self.app, bar::LABEL)
        {
            log::warn!("could not notify the bar: {error}");
        }
    }
}

/// The index preferences for the settings: the default roots and exclusions, or the user's
/// roots.
pub fn index_preferences(settings: &glinto_builtins::general::Files) -> IndexPreferences {
    let mut prefs = IndexPreferences::default();
    if !settings.roots.is_empty() {
        let home = std::env::home_dir();
        prefs.roots = settings
            .roots
            .iter()
            .map(|root| glinto_builtins::general::expand_root(root, home.as_deref()))
            .collect();
    }
    prefs.include_hidden = settings.include_hidden;
    prefs
}

impl std::fmt::Debug for FilesRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FilesRuntime")
            .field("index", &self.index.status())
            .finish_non_exhaustive()
    }
}

/// Opens the file index with `prefs`, starts its background worker and registers file
/// search, whose actions offer `services`, and content search, in root search when
/// `contents_in_root`.
pub fn start(
    app: &AppHandle,
    prefs: IndexPreferences,
    contents_in_root: bool,
    engine: &SearchEngine,
    recent: &Arc<RecentFiles>,
    clipboard: Arc<dyn FileClipboard>,
    services: FileServices,
) -> Result<FilesRuntime, Box<dyn std::error::Error>> {
    let data_dir = app.path().app_data_dir()?;
    let ignore = UserFile::new(ignore_path(app)?);
    let rules = match ignore.read() {
        Ok(Some(text)) => text,
        Ok(None) => {
            if let Err(error) = ignore.write(IGNORE_TEMPLATE) {
                log::warn!("cannot create {}: {error}", ignore.path().display());
            }
            IGNORE_TEMPLATE.to_owned()
        }
        Err(error) => {
            log::warn!("cannot read {}: {error}", ignore.path().display());
            String::new()
        }
    };
    let index = Arc::new(FileIndex::new(
        &prefs,
        &rules,
        Some(data_dir.join(INDEX_FILE)),
    ));
    index.start()?;
    let config = Arc::new(Mutex::new((prefs, rules)));

    let ignore_watch = {
        let index = Arc::clone(&index);
        let config = Arc::clone(&config);
        ignore
            .watch(move |text| {
                log::info!("the file index's ignore file changed");
                let mut config = config.lock().unwrap_or_else(PoisonError::into_inner);
                config.1 = text.unwrap_or_default();
                index.reconfigure(&config.0, &config.1);
            })
            .inspect_err(|error| log::warn!("not watching the ignore file: {error}"))
            .ok()
    };

    let search = FileSearch::new(Arc::clone(&index), Arc::clone(recent), clipboard, services);
    engine.register(search.clone());
    engine.register(Arc::new(glinto_builtins::files::commands(&search)));
    let contents = ContentSearch::new(
        glinto_platform::content_search::system(),
        search,
        Arc::new(DesktopContentHost { app: app.clone() }),
    );
    contents.set_in_root(contents_in_root);
    engine.register(contents.clone());
    engine.register(Arc::new(glinto_builtins::files::contents::commands(
        &contents,
    )));
    Ok(FilesRuntime {
        index,
        contents,
        ignore,
        config,
        _ignore_watch: ignore_watch,
    })
}

fn ignore_path(app: &AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = app.path().app_config_dir()?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(IGNORE_FILE))
}
