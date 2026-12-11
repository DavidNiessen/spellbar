//! Long-lived application state shared by commands.

use std::sync::{Arc, Mutex};

use glinto_core::providers::{ApplicationsProvider, CalculatorProvider};
use glinto_core::{RankingSettings, SearchEngine};
use glinto_platform::apps::AppWatcher;
use glinto_store::Store;
use tauri::{AppHandle, Manager};

use crate::output::Output;

/// File name of the local database inside the app data folder.
const DATABASE_FILE: &str = "glinto.db";

/// State managed by Tauri and available to every command.
pub struct AppState {
    /// The root search engine.
    pub engine: SearchEngine,
    /// Installed applications; also used to resolve app icons.
    pub apps: Arc<ApplicationsProvider>,
    /// The clipboard and paste output, kept open for the app's lifetime.
    pub output: Output,
    /// Keeps the application folder watcher alive.
    watcher: Mutex<Option<AppWatcher>>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("apps", &self.apps.len())
            .finish_non_exhaustive()
    }
}

impl AppState {
    /// Opens the store, builds the engine and starts loading providers in the background.
    pub fn initialize(app: &AppHandle) -> Result<Self, Box<dyn std::error::Error>> {
        let data_dir = app.path().app_data_dir()?;
        std::fs::create_dir_all(&data_dir)?;
        let store = Store::open(data_dir.join(DATABASE_FILE))?;

        let engine = SearchEngine::new(store, RankingSettings::default());
        let apps = Arc::new(ApplicationsProvider::new());
        engine.register(apps.clone());
        engine.register(Arc::new(CalculatorProvider::new(
            glinto_calc::Settings::default(),
        )));
        engine.register(Arc::new(glinto_builtins::glinto_commands()));
        engine.register(Arc::new(glinto_builtins::system::commands()));
        engine.register(Arc::new(glinto_builtins::web::commands(
            glinto_builtins::web::WebSearchEngine::default_engine(),
        )));

        let state = Self {
            engine,
            apps,
            output: Output::default(),
            watcher: Mutex::new(None),
        };
        state.load_applications_in_background(app.clone());
        Ok(state)
    }

    /// Scans installed applications off the main thread, then watches for installs and
    /// uninstalls. Search works immediately and gains apps when the scan finishes.
    fn load_applications_in_background(&self, app: AppHandle) {
        let apps = self.apps.clone();
        std::thread::Builder::new()
            .name("apps-scan".into())
            .spawn(move || {
                let started = std::time::Instant::now();
                match apps.refresh() {
                    Ok(count) => {
                        log::info!("found {count} applications in {:?}", started.elapsed());
                    }
                    Err(error) => log::error!("application scan failed: {error}"),
                }
                match apps.watch() {
                    Ok(watcher) => {
                        let state = app.state::<AppState>();
                        *state
                            .watcher
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(watcher);
                    }
                    Err(error) => log::warn!("not watching application folders: {error}"),
                }
            })
            .expect("failed to spawn the application scan thread");
    }
}
