//! Quicklinks in the desktop app: their file and what opening one needs from the app.

use std::sync::Arc;

use spellbar_builtins::placeholders::PlaceholderSources;
use spellbar_builtins::quicklinks::{
    QuicklinkHost, QuicklinkStore, Quicklinks, QuicklinksProvider,
};
use spellbar_config::{FileWatch, UserFile};
use spellbar_core::SearchEngine;
use spellbar_core::providers::ApplicationsProvider;
use spellbar_platform::selection::{Fallback, selected_text};
use tauri::AppHandle;

use crate::{bar, hud};

/// Name of the quicklinks file in the app's config folder.
const QUICKLINKS_FILE: &str = "quicklinks.toml";

/// Quicklinks as the app runs them. Dropping it stops following the file.
pub struct QuicklinksRuntime {
    /// The quicklinks, shared with features that create them, such as file actions.
    pub quicklinks: Arc<Quicklinks>,
    _file_watch: Option<FileWatch>,
}

/// Opens the quicklinks file and registers the quicklink providers.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    sources: PlaceholderSources,
    apps: Arc<ApplicationsProvider>,
) -> Result<QuicklinksRuntime, Box<dyn std::error::Error>> {
    let dir = crate::paths::config_dir()?;
    std::fs::create_dir_all(&dir)?;
    let store = Arc::new(QuicklinkStore::open(UserFile::new(
        dir.join(QUICKLINKS_FILE),
    )));
    // The settings window's editor and counts follow the file, hand edits included.
    let handle = app.clone();
    store.on_change(move || crate::settings::ipc::commands_changed(&handle));
    let file_watch = store
        .watch()
        .inspect_err(|error| log::warn!("not watching the quicklinks file: {error}"))
        .ok();
    let host = Arc::new(DesktopHost { app: app.clone() });
    let quicklinks = Quicklinks::new(store, host, sources, apps);
    engine.register(Arc::new(QuicklinksProvider::new(&quicklinks)));
    engine.register(Arc::new(spellbar_builtins::quicklinks::commands(
        &quicklinks,
    )));
    Ok(QuicklinksRuntime {
        quicklinks,
        _file_watch: file_watch,
    })
}

/// Carries out what quicklinks ask of the app. Opening uses the platform's default.
struct DesktopHost {
    app: AppHandle,
}

impl QuicklinkHost for DesktopHost {
    fn hide_bar(&self) {
        bar::hide(&self.app);
    }

    fn show_failure(&self, message: &str) {
        hud::show_failure(&self.app, message);
    }

    fn selection(&self) -> Option<String> {
        selected_text(Fallback::CopyShortcut)
            .inspect_err(|error| log::warn!("could not read the selected text: {error}"))
            .ok()
            .flatten()
    }
}
