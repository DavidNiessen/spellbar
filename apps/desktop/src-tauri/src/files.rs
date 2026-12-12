//! File search in the desktop app: the file index, its ignore file and the providers.

use std::path::PathBuf;
use std::sync::Arc;

use glinto_builtins::files::{FileClipboard, FileSearch, FileServices};
use glinto_builtins::recent::RecentFiles;
use glinto_config::{FileWatch, UserFile};
use glinto_core::SearchEngine;
use glinto_index::{FileIndex, IndexPreferences};
use tauri::{AppHandle, Manager};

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
    _ignore_watch: Option<FileWatch>,
}

impl std::fmt::Debug for FilesRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FilesRuntime")
            .field("index", &self.index.status())
            .finish_non_exhaustive()
    }
}

/// Opens the file index, starts its background worker and registers file search, whose
/// actions offer `services`.
pub fn start(
    app: &AppHandle,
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
    let prefs = IndexPreferences::default();
    let index = Arc::new(FileIndex::new(
        &prefs,
        &rules,
        Some(data_dir.join(INDEX_FILE)),
    ));
    index.start()?;

    let ignore_watch = {
        let index = Arc::clone(&index);
        ignore
            .watch(move |text| {
                log::info!("the file index's ignore file changed");
                index.reconfigure(&prefs, text.as_deref().unwrap_or_default());
            })
            .inspect_err(|error| log::warn!("not watching the ignore file: {error}"))
            .ok()
    };

    let search = FileSearch::new(Arc::clone(&index), Arc::clone(recent), clipboard, services);
    engine.register(search.clone());
    engine.register(Arc::new(glinto_builtins::files::commands(&search)));
    Ok(FilesRuntime {
        index,
        _ignore_watch: ignore_watch,
    })
}

fn ignore_path(app: &AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = app.path().app_config_dir()?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(IGNORE_FILE))
}
