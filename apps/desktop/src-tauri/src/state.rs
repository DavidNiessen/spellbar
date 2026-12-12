//! Long-lived application state shared by commands.

use std::sync::{Arc, Mutex};

use glinto_builtins::clipboard::ClipboardService;
use glinto_builtins::files::FileServices;
use glinto_builtins::keyboard::{KeyListener, KeyboardWatch};
use glinto_builtins::placeholders::PlaceholderSources;
use glinto_builtins::recent::RecentFiles;
use glinto_builtins::window::WindowManager;
use glinto_core::providers::{ApplicationsProvider, CalculatorProvider};
use glinto_core::{RankingSettings, SearchEngine};
use glinto_platform::apps::AppWatcher;
use glinto_platform::clipboard::Watcher as ClipboardWatcher;
use glinto_platform::files::recent::RecentWatcher;
use glinto_platform::secrets::Secrets;
use glinto_store::Store;
use tauri::{AppHandle, Manager};
use tauri_specta::Event as _;

use crate::clipboard::{self, DesktopOutput};
use crate::customize::{CustomizeRuntime, Hotkeys};
use crate::files::FilesRuntime;
use crate::ipc::ViewChanged;
use crate::output::Output;
use crate::quicklinks::{self, QuicklinksRuntime};
use crate::scripts::{self, ScriptsRuntime};
use crate::snippets::{self, SnippetsRuntime};
use crate::window_management;

/// File name of the local database inside the app data folder.
const DATABASE_FILE: &str = "glinto.db";

/// State managed by Tauri and available to every command.
pub struct AppState {
    /// The root search engine.
    pub engine: Arc<SearchEngine>,
    /// Installed applications; also used to resolve app icons.
    pub apps: Arc<ApplicationsProvider>,
    /// The clipboard and paste output, kept open for the app's lifetime.
    pub output: Arc<Output>,
    /// Clipboard history; `None` when it could not be opened.
    pub clipboard: Option<Arc<ClipboardService>>,
    /// Window commands and the switcher; told about the window in front when the bar opens.
    pub windows: Arc<WindowManager>,
    /// The file index and its ignore file watcher; `None` when the index could not start.
    #[expect(
        dead_code,
        reason = "only held, so the file index runs as long as the app"
    )]
    files: Option<FilesRuntime>,
    /// Keeps the snippets file watcher and text expansion running; `None` when the
    /// snippets file could not be opened.
    #[expect(
        dead_code,
        reason = "only held, so snippets stay live as long as the app"
    )]
    snippets: Option<SnippetsRuntime>,
    /// Keeps the quicklinks file followed; `None` when it could not be opened.
    #[expect(
        dead_code,
        reason = "only held, so quicklinks stay live as long as the app"
    )]
    quicklinks: Option<QuicklinksRuntime>,
    /// Keeps the script folders followed and inline scripts refreshing; `None` when script
    /// commands could not start.
    #[expect(
        dead_code,
        reason = "only held, so script commands stay live as long as the app"
    )]
    scripts: Option<ScriptsRuntime>,
    /// Feeds typing to text expansion and paste sequences; `None` when the platform cannot
    /// watch the keyboard.
    #[expect(
        dead_code,
        reason = "only held, so the keyboard is watched as long as the app runs"
    )]
    keyboard: Option<KeyboardWatch>,
    /// Favorites, aliases, item hotkeys and the general settings; `None` when the config
    /// folder could not be opened.
    customize: Option<CustomizeRuntime>,
    /// Keeps the application folder watcher alive.
    watcher: Mutex<Option<AppWatcher>>,
    /// Keeps the recent files watcher alive.
    recent_watcher: Mutex<Option<RecentWatcher>>,
    /// Keeps the clipboard watcher alive; dropping it stops watching.
    #[expect(
        dead_code,
        reason = "only held, so the watcher runs as long as the app"
    )]
    clipboard_watcher: Option<ClipboardWatcher>,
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

        let engine = Arc::new(SearchEngine::new(store, RankingSettings::default()));
        let apps = Arc::new(ApplicationsProvider::new());
        engine.register(apps.clone());
        engine.register(Arc::new(CalculatorProvider::new(
            glinto_calc::Settings::default(),
        )));
        engine.register(Arc::new(glinto_builtins::glinto_commands()));
        engine.register(Arc::new(glinto_builtins::system::commands()));
        engine.register(Arc::new(glinto_builtins::settings::commands()));
        engine.register(Arc::new(glinto_builtins::web::commands(
            glinto_builtins::web::WebSearchEngine::default_engine(),
        )));

        let output = Arc::new(Output::default());
        let secrets = Secrets::new(app.config().identifier.clone());
        let clipboard =
            clipboard::open_history(engine.store(), &secrets, &data_dir).map(|history| {
                ClipboardService::new(
                    history,
                    Arc::new(DesktopOutput::new(app.clone(), Arc::clone(&output))),
                )
            });
        let clipboard_watcher = clipboard.as_ref().and_then(|service| {
            engine.register(Arc::new(glinto_builtins::clipboard::commands(service)));
            clipboard::prune_periodically(service);
            service
                .watch()
                .inspect_err(|error| log::warn!("not watching the clipboard: {error}"))
                .ok()
        });

        let windows = window_management::start(app, &engine, Arc::clone(&apps));

        let snippets = snippets::start(app, &engine, Arc::clone(&output), clipboard.clone())
            .inspect_err(|error| log::error!("snippets are unavailable: {error}"))
            .ok();
        let keyboard = watch_keyboard(snippets.as_ref(), clipboard.as_ref());

        let sources = PlaceholderSources::new(
            clipboard.clone(),
            snippets.as_ref().map(|runtime| Arc::clone(&runtime.store)),
        );
        let quicklinks = quicklinks::start(app, &engine, sources, Arc::clone(&apps))
            .inspect_err(|error| log::error!("quicklinks are unavailable: {error}"))
            .ok();

        // File actions open files with other applications and save them as quicklinks, so
        // recent files and file search come after both.
        let mut file_services = FileServices::default().with_apps(Arc::clone(&apps));
        if let Some(runtime) = &quicklinks {
            file_services = file_services.with_quicklinks(Arc::clone(&runtime.quicklinks));
        }
        let recent = RecentFiles::new(
            engine.store().clone(),
            Arc::clone(&output) as _,
            file_services.clone(),
        );
        engine.register(recent.clone());
        engine.register(Arc::new(glinto_builtins::recent::commands(&recent)));
        let files = crate::files::start(
            app,
            &engine,
            &recent,
            Arc::clone(&output) as _,
            file_services,
        )
        .inspect_err(|error| log::error!("file search is unavailable: {error}"))
        .ok();

        let scripts = scripts::start(app, &engine)
            .inspect_err(|error| log::error!("script commands are unavailable: {error}"))
            .ok();
        notify_view_changes(app, &engine);
        let customize = crate::customize::start(app, &engine)
            .inspect_err(|error| {
                log::error!("favorites, aliases and hotkeys are unavailable: {error}");
            })
            .ok();

        let state = Self {
            engine,
            apps,
            output,
            clipboard,
            windows,
            files,
            snippets,
            quicklinks,
            scripts,
            keyboard,
            customize,
            watcher: Mutex::new(None),
            recent_watcher: Mutex::new(None),
            clipboard_watcher,
        };
        state.load_applications_in_background(app.clone());
        load_recent_files_in_background(app.clone(), recent);
        Ok(state)
    }

    /// The hotkeys that run items, once they could be set up.
    pub fn hotkeys(&self) -> Option<&Arc<Hotkeys>> {
        self.customize.as_ref().map(|runtime| &runtime.hotkeys)
    }

    /// How long the bar may stay hidden and still open where the user left it (BAR-10).
    pub fn pop_to_root_after(&self) -> std::time::Duration {
        self.customize.as_ref().map_or(
            glinto_builtins::general::DEFAULT_POP_TO_ROOT_AFTER,
            |runtime| runtime.general().pop_to_root_after,
        )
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

/// Reads the operating system's recent files off the main thread, then follows changes to
/// them. Until then, recent files list only what was opened through Glinto.
fn load_recent_files_in_background(app: AppHandle, recent: Arc<RecentFiles>) {
    let spawned = std::thread::Builder::new()
        .name("recent-files".into())
        .spawn(move || {
            recent.refresh();
            match recent.watch() {
                Ok(watcher) => {
                    // Reading can be quicker than the app's start, which manages the state.
                    let state = loop {
                        if let Some(state) = app.try_state::<AppState>() {
                            break state;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    };
                    *state
                        .recent_watcher
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(watcher);
                }
                Err(glinto_platform::Error::Unsupported(_)) => {}
                Err(error) => log::warn!("not watching recent files: {error}"),
            }
        });
    if let Err(error) = spawned {
        log::warn!("not reading recent files: {error}");
    }
}

/// Tells the bar when an open view changes on its own, such as a running script's output.
fn notify_view_changes(app: &AppHandle, engine: &SearchEngine) {
    let app = app.clone();
    engine.views().set_change_listener(move |view_id| {
        if let Err(error) = (ViewChanged { view_id }).emit_to(&app, crate::bar::LABEL) {
            log::warn!("could not notify the bar: {error}");
        }
    });
}

/// Starts the one keyboard monitor that text expansion and paste sequences share.
fn watch_keyboard(
    snippets: Option<&SnippetsRuntime>,
    clipboard: Option<&Arc<ClipboardService>>,
) -> Option<KeyboardWatch> {
    let mut listeners: Vec<KeyListener> = Vec::new();
    if let Some(snippets) = snippets {
        let expander = Arc::clone(&snippets.expander);
        listeners.push(Box::new(move |event| expander.handle(event)));
    }
    if let Some(service) = clipboard {
        let service = Arc::clone(service);
        listeners.push(Box::new(move |event| service.handle_key(event)));
    }
    KeyboardWatch::start(listeners)
        .inspect_err(|error| {
            log::warn!("not watching typing; keywords will not expand: {error}");
        })
        .ok()
}
