//! Long-lived application state shared by commands.

use std::sync::{Arc, Mutex};

use spellbar_builtins::clipboard::ClipboardService;
use spellbar_builtins::files::FileServices;
use spellbar_builtins::keyboard::{KeyListener, KeyboardWatch};
use spellbar_builtins::placeholders::PlaceholderSources;
use spellbar_builtins::recent::RecentFiles;
use spellbar_core::providers::{ApplicationsProvider, CalculatorProvider};
use spellbar_core::{RankingSettings, SearchEngine};
use spellbar_platform::apps::AppWatcher;
use spellbar_platform::clipboard::Watcher as ClipboardWatcher;
use spellbar_platform::files::recent::RecentWatcher;
use spellbar_platform::secrets::Secrets;
use spellbar_store::Store;
use tauri::{AppHandle, Manager};
use tauri_specta::Event as _;

use crate::clipboard::{self, DesktopOutput};
use crate::customize::{CustomizeRuntime, Hotkeys};
use crate::files::FilesRuntime;
use crate::ipc::{ToastMessage, ViewChanged, ViewToast};
use crate::output::Output;
use crate::quicklinks::{self, QuicklinksRuntime};
use crate::scripts::{self, ScriptsRuntime};
use crate::settings::SettingsRuntime;
use crate::snippets::{self, SnippetsRuntime};
use crate::window_management;

/// File name of the local database inside the app data folder.
pub const DATABASE_FILE: &str = "spellbar.db";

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
    /// Window commands, the switcher, custom commands and layouts.
    pub windows: window_management::WindowRuntime,
    /// The hyper key (BAR-14), started and stopped as the settings ask.
    pub hyper: crate::hyper::HyperRuntime,
    /// The file index and its ignore file; `None` when the index could not start.
    pub files: Option<FilesRuntime>,
    /// The snippets file, keyword expansion and its watcher; `None` when the snippets file
    /// could not be opened.
    pub snippets: Option<SnippetsRuntime>,
    /// The quicklinks file, followed; `None` when it could not be opened.
    pub quicklinks: Option<QuicklinksRuntime>,
    /// The script folders, followed, and inline scripts refreshing; `None` when script
    /// commands could not start.
    pub scripts: Option<ScriptsRuntime>,
    /// Shortcuts from the macOS Shortcuts app and the Automations page.
    pub automations: Arc<spellbar_builtins::automations::Automations>,
    /// Browser bookmarks, history and tabs.
    pub browsers: Arc<spellbar_builtins::browsers::Browsers>,
    /// Projects and SSH hosts, with the editor and terminal of the settings.
    pub developer: Arc<crate::developer::DeveloperRuntime>,
    /// Contacts and calendars.
    pub pim: crate::pim::PimRuntime,
    /// Plugins and their host; `None` when the broker's files could not be opened.
    pub plugins: Option<spellbar_builtins::plugins::Plugins>,
    /// The store; `None` without plugins or when its folders could not be made.
    pub store: Option<Arc<crate::store::StoreRuntime>>,
    /// On-device AI: models, the sidecar, AI commands and chats; `None` when its folders
    /// could not be opened.
    pub ai: Option<Arc<crate::ai::AiRuntime>>,
    /// Workflows and their folder; `None` when the workflows folder could not be made.
    pub workflows: Option<crate::workflows::WorkflowsRuntime>,
    /// Notes and their folder; `None` when the notes folder could not be made.
    pub notes: Option<crate::notes::NotesRuntime>,
    /// Focus sessions, ticking; `None` when they could not start.
    pub focus: Option<crate::focus::FocusRuntime>,
    /// Timers and stopwatches, ticking; `None` when they could not start.
    timers: Option<Arc<spellbar_builtins::timers::Timers>>,
    /// Widgets on the bar's row, the desktop and the dock; `None` when the config folder
    /// could not be opened.
    pub widgets: Option<spellbar_builtins::widgets::Widgets>,
    /// The settings file (SET-3).
    settings: SettingsRuntime,
    /// Feeds typing to text expansion and paste sequences; `None` when the platform cannot
    /// watch the keyboard.
    keyboard: Option<KeyboardWatch>,
    /// Favorites, aliases and item hotkeys; `None` when the config
    /// folder could not be opened.
    customize: Option<CustomizeRuntime>,
    /// Keeps the application folder watcher alive.
    watcher: Mutex<Option<AppWatcher>>,
    /// Keeps the recent files watcher alive.
    recent_watcher: Mutex<Option<RecentWatcher>>,
    /// The clipboard watcher while clipboard history is on; dropping it stops watching.
    clipboard_watcher: Mutex<Option<ClipboardWatcher>>,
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
    #[allow(clippy::too_many_lines)] // Every runtime, built once in the order they depend on.
    pub fn initialize(app: &AppHandle) -> Result<Self, Box<dyn std::error::Error>> {
        let data_dir = crate::paths::data_dir()?;
        std::fs::create_dir_all(&data_dir)?;
        let config_dir = crate::paths::config_dir()?;
        std::fs::create_dir_all(&config_dir)?;
        let settings = SettingsRuntime::open(&config_dir);
        let initial = settings.settings();
        let store = Store::open(data_dir.join(DATABASE_FILE))?;

        let engine = Arc::new(SearchEngine::new(store, RankingSettings::default()));
        let apps = Arc::new(ApplicationsProvider::new());
        engine.register(apps.clone());
        register_basics(app, &engine);

        let output = Arc::new(Output::default());
        let clipboard = start_clipboard(app, &engine, &output, &data_dir);

        let windows = window_management::start(app, &engine, Arc::clone(&apps));
        let (developer, browsers) = start_lookups(&engine, &apps, &initial, &data_dir);
        let pim = crate::pim::start(&engine, &initial.contacts, &initial.calendar);
        let timers = start_tools(app, &engine, &output);
        let notes = crate::notes::start(app, &engine, Arc::clone(&output), &initial.notes)
            .inspect_err(|error| log::error!("notes are unavailable: {error}"))
            .ok();
        let focus = crate::focus::start(app, &engine, &initial.focus)
            .inspect_err(|error| log::error!("focus sessions are unavailable: {error}"))
            .ok();

        let snippets = snippets::start(app, &engine, Arc::clone(&output), clipboard.clone())
            .inspect_err(|error| log::error!("snippets are unavailable: {error}"))
            .ok();
        let keyboard = watch_keyboard(snippets.as_ref(), clipboard.as_ref());

        let sources = PlaceholderSources::new(
            clipboard.clone(),
            snippets.as_ref().map(|runtime| Arc::clone(&runtime.store)),
        );
        let ai = start_ai(app, &engine, &output, &sources, &initial);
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
        engine.register(Arc::new(spellbar_builtins::recent::commands(&recent)));
        let files = crate::files::start(
            app,
            &initial.files,
            &engine,
            &recent,
            Arc::clone(&output) as _,
            file_services,
        )
        .inspect_err(|error| log::error!("file search is unavailable: {error}"))
        .ok();

        let (scripts, automations) = start_automations(app, &engine, &output, &initial);
        let (plugins, store) = start_plugins(app, &engine, &output, &initial);
        if let (Some(ai), Some(plugins)) = (&ai, &plugins) {
            ai.connect_plugins(plugins);
        }
        let widgets = crate::widgets::start(
            app,
            crate::widgets::Sources {
                timers: timers.clone(),
                clipboard: clipboard.clone(),
                calendars: Arc::clone(&pim.calendars),
                plugins: plugins.as_ref(),
            },
        );
        let workflows = crate::workflows::start(app, &engine, clipboard.as_ref())
            .inspect_err(|error| log::error!("workflows are unavailable: {error}"))
            .ok();
        notify_view_changes(app, &engine);
        let customize = crate::customize::start(app, &engine, &apps)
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
            hyper: crate::hyper::HyperRuntime::new(&data_dir),
            files,
            snippets,
            quicklinks,
            scripts,
            automations,
            developer,
            browsers,
            pim,
            plugins,
            store,
            ai,
            notes,
            workflows,
            focus,
            timers,
            widgets,
            keyboard,
            customize,
            settings,
            watcher: Mutex::new(None),
            recent_watcher: Mutex::new(None),
            clipboard_watcher: Mutex::new(None),
        };
        if let Some(workflows) = &state.workflows {
            workflows.sync_hotkeys(&state, false);
        }
        state.load_applications_in_background(app.clone());
        load_recent_files_in_background(app.clone(), recent);
        Ok(state)
    }

    /// The hotkeys that run items, once they could be set up.
    pub fn hotkeys(&self) -> Option<&Arc<Hotkeys>> {
        self.customize.as_ref().map(|runtime| &runtime.hotkeys)
    }

    /// Favorites, aliases and hotkeys of items, once they could be set up.
    pub fn items(&self) -> Option<&Arc<spellbar_builtins::customize::ItemSettings>> {
        self.customize.as_ref().map(|runtime| &runtime.items)
    }

    /// Timers and stopwatches, once they could start.
    pub fn timers(&self) -> Option<&Arc<spellbar_builtins::timers::Timers>> {
        self.timers.as_ref()
    }

    /// Whether typing is watched (text expansion, paste sequences). On macOS the monitor
    /// needs Input Monitoring when the app starts.
    pub fn watches_keyboard(&self) -> bool {
        self.keyboard.is_some()
    }

    /// The settings file.
    pub fn settings_runtime(&self) -> &SettingsRuntime {
        &self.settings
    }

    /// The settings, with defaults where the file has none or a wrong value.
    pub fn settings(&self) -> spellbar_builtins::general::Settings {
        self.settings.settings()
    }

    /// How long the bar may stay hidden and still open where the user left it (BAR-10).
    pub fn pop_to_root_after(&self) -> std::time::Duration {
        self.settings.settings().bar.pop_to_root_after()
    }

    /// Applies the clipboard settings: privacy, limits, and whether copies are recorded.
    pub fn apply_clipboard(&self, settings: &spellbar_builtins::general::Clipboard) {
        let Some(service) = &self.clipboard else {
            return;
        };
        service.set_privacy(&settings.exclude_apps, settings.ignore_passwords);
        service.set_recognizer(settings.recognize_text.then(|| {
            Arc::new(spellbar_builtins::clipboard::SystemTextRecognizer)
                as Arc<dyn spellbar_builtins::clipboard::TextRecognizer>
        }));
        service.set_limits(
            usize::try_from(settings.max_items).unwrap_or(usize::MAX),
            settings.retention(),
        );
        let mut watcher = self
            .clipboard_watcher
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match (settings.history, watcher.is_some()) {
            (true, false) => {
                *watcher = service
                    .watch()
                    .inspect_err(|error| log::warn!("not watching the clipboard: {error}"))
                    .ok();
            }
            (false, true) => {
                *watcher = None;
                service.stopped_watching();
                log::info!("clipboard history is off");
            }
            _ => {}
        }
        drop(watcher);
        // Clipboard triggers need copies even with history off.
        if let Some(workflows) = &self.workflows {
            workflows.sync_clipboard(service, settings.history);
        }
    }

    /// Applies the file search settings: the roots, hidden files and contents in root search.
    pub fn apply_files(&self, settings: &spellbar_builtins::general::Files) {
        if let Some(files) = &self.files {
            files.set_preferences(crate::files::index_preferences(settings));
            files.contents.set_in_root(settings.contents_in_root);
            files.apply_content(settings);
        }
    }

    /// Scans installed applications off the main thread, then watches for installs and
    /// uninstalls. Search works immediately and gains apps when the scan finishes.
    fn load_applications_in_background(&self, app: AppHandle) {
        let apps = self.apps.clone();
        let browsers = Arc::clone(&self.browsers);
        std::thread::Builder::new()
            .name("apps-scan".into())
            .spawn(move || {
                let started = std::time::Instant::now();
                match apps.refresh() {
                    Ok(count) => {
                        log::info!("found {count} applications in {:?}", started.elapsed());
                        crate::settings::ipc::commands_changed(&app);
                        // Bookmarks show their browser's icon, known now.
                        browsers.reload();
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
/// them. Until then, recent files list only what was opened through Spellbar.
fn load_recent_files_in_background(app: AppHandle, recent: Arc<RecentFiles>) {
    let spawned = std::thread::Builder::new()
        .name("recent-files".into())
        .spawn(move || {
            recent.refresh();
            let notify = app.clone();
            match recent.watch(move || crate::bar::results_changed(&notify)) {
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
                Err(spellbar_platform::Error::Unsupported(_)) => {}
                Err(error) => log::warn!("not watching recent files: {error}"),
            }
        });
    if let Err(error) = spawned {
        log::warn!("not reading recent files: {error}");
    }
}

/// Opens clipboard history and registers its commands; `None` when it could not be opened.
fn start_clipboard(
    app: &AppHandle,
    engine: &SearchEngine,
    output: &Arc<Output>,
    data_dir: &std::path::Path,
) -> Option<Arc<ClipboardService>> {
    let secrets = Secrets::new(app.config().identifier.clone());
    let clipboard = clipboard::open_history(engine.store(), &secrets, data_dir).map(|history| {
        ClipboardService::new(
            history,
            Arc::new(DesktopOutput::new(app.clone(), Arc::clone(output))),
        )
    });
    if let Some(service) = &clipboard {
        engine.register(Arc::new(spellbar_builtins::clipboard::commands(service)));
        clipboard::prune_periodically(service);
    }
    clipboard
}

/// Tells the bar when an open view changes on its own, such as a running script's output.
fn notify_view_changes(app: &AppHandle, engine: &SearchEngine) {
    let changes = app.clone();
    engine.views().set_change_listener(move |view_id| {
        if let Err(error) = (ViewChanged { view_id }).emit_to(&changes, crate::bar::LABEL) {
            log::warn!("could not notify the bar: {error}");
        }
    });
    let app = app.clone();
    engine.views().set_toast_listener(move |view_id, toast| {
        // A view the bar no longer shows, or a hidden bar: the caller shows a HUD instead.
        let open = app
            .try_state::<AppState>()
            .is_some_and(|state| state.engine.views().is_open(view_id));
        if !open || !crate::bar::is_visible(&app) {
            return false;
        }
        let event = ViewToast {
            view_id,
            toast: toast.map(|(style, message)| ToastMessage {
                style,
                message: message.to_owned(),
            }),
        };
        event
            .emit_to(&app, crate::bar::LABEL)
            .inspect_err(|error| log::warn!("could not show the toast in the bar: {error}"))
            .is_ok()
    });
}

/// Registers the tools that need nothing but the app: text tools, timers and the color
/// picker. Returns the timers, which must be kept for them to tick.
fn start_tools(
    app: &AppHandle,
    engine: &SearchEngine,
    output: &Arc<Output>,
) -> Option<Arc<spellbar_builtins::timers::Timers>> {
    crate::text::start(app, engine, Arc::clone(output));
    if let Err(error) = crate::color_picker::start(app, engine, Arc::clone(output)) {
        log::error!("the color picker is unavailable: {error}");
    }
    crate::timers::start(app, engine)
        .inspect_err(|error| log::error!("timers are unavailable: {error}"))
        .ok()
}

/// Registers the providers that need nothing but the engine: the calculator, Spellbar's own
/// commands, system commands, the system's settings pages and web search.
/// Script commands, then the shortcuts and the Automations page that lists both.
fn start_automations(
    app: &AppHandle,
    engine: &SearchEngine,
    output: &Arc<Output>,
    initial: &spellbar_builtins::general::Settings,
) -> (
    Option<ScriptsRuntime>,
    Arc<spellbar_builtins::automations::Automations>,
) {
    let scripts = scripts::start(app, engine)
        .inspect_err(|error| log::error!("script commands are unavailable: {error}"))
        .ok();
    let automations = crate::automations::start(
        app,
        engine,
        Arc::clone(output),
        scripts.as_ref(),
        initial.automations.shortcuts_in_root,
    );
    (scripts, automations)
}

/// Starts plugins and the store that installs them.
fn start_plugins(
    app: &AppHandle,
    engine: &SearchEngine,
    output: &Arc<Output>,
    initial: &spellbar_builtins::general::Settings,
) -> (
    Option<spellbar_builtins::plugins::Plugins>,
    Option<Arc<crate::store::StoreRuntime>>,
) {
    let (plugins, broker) =
        crate::plugins::start(app, engine, Arc::clone(output), &initial.plugins)
            .inspect_err(|error| log::error!("plugins are unavailable: {error}"))
            .ok()
            .unzip();
    let store = broker.and_then(|broker| {
        crate::store::start(app, broker)
            .inspect_err(|error| log::error!("the store is unavailable: {error}"))
            .ok()
    });
    if let (Some(store), Some(plugins)) = (&store, &plugins) {
        crate::store::watch(app, store, plugins);
    }
    (plugins, store)
}

fn register_basics(app: &AppHandle, engine: &SearchEngine) {
    engine.register(Arc::new(CalculatorProvider::new(
        spellbar_calc::Settings::default(),
    )));
    engine.register(Arc::new(spellbar_builtins::spellbar_commands_with([
        crate::settings::ipc::open_settings_command(app),
        crate::privacy::dashboard_command(app),
        crate::store::store_command(app),
        crate::widgets::customize_command(app),
        crate::widgets::unlock_command(app),
        crate::appearance::change_theme_command(app),
        crate::appearance::toggle_appearance_command(app),
    ])));
    engine.register(Arc::new(spellbar_builtins::system::commands()));
    engine.register(Arc::new(spellbar_builtins::settings::commands()));
    engine.register(Arc::new(spellbar_builtins::web::commands(
        spellbar_builtins::web::WebSearchEngine::default_engine(),
    )));
}

/// Registers the commands that look things up on this computer: processes, projects and
/// SSH hosts, browser bookmarks and history, definitions. Returns what applies changed
/// settings to them.
fn start_lookups(
    engine: &SearchEngine,
    apps: &Arc<ApplicationsProvider>,
    settings: &spellbar_builtins::general::Settings,
    data_dir: &std::path::Path,
) -> (
    Arc<crate::developer::DeveloperRuntime>,
    Arc<spellbar_builtins::browsers::Browsers>,
) {
    crate::processes::start(engine, Arc::clone(apps));
    let developer = Arc::new(crate::developer::start(
        engine,
        Arc::clone(apps),
        &settings.developer,
    ));
    crate::run::start(engine, Arc::clone(&developer), data_dir);
    let browsers = crate::browsers::start(engine, Arc::clone(apps), &settings.browsers);
    crate::dictionary::start(engine, data_dir);
    (developer, browsers)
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

/// On-device AI: the models, the sidecar, the AI commands and chats.
fn start_ai(
    app: &AppHandle,
    engine: &SearchEngine,
    output: &Arc<Output>,
    sources: &PlaceholderSources,
    initial: &spellbar_builtins::general::Settings,
) -> Option<Arc<crate::ai::AiRuntime>> {
    crate::ai::start(
        app,
        engine,
        Arc::clone(output),
        sources.clone(),
        &initial.ai,
    )
    .inspect_err(|error| log::error!("on-device AI is unavailable: {error}"))
    .ok()
}
