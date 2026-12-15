//! Plugins in the desktop app (EXT-1 to EXT-4): the plugin host sidecar, the capability
//! broker, the plugins of the development folders in `settings.toml`, the questions they ask
//! in the bar, their tray icons and their part of Settings › Extensions.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use spellbar_broker::Broker;
use spellbar_builtins::general::{PluginSettings, expand_root};
use spellbar_builtins::plugins::{
    CapabilityState, HttpRequest, HttpResponse, PluginUi, Plugins, Question, SecretStore, Stores,
    TrayEntry, TrayMenu,
};
use spellbar_core::protocol::{FormErrors, FormValues, FormView};
use spellbar_core::{Icon, SearchEngine, ToastStyle};
use spellbar_platform::secrets::Secrets;
use spellbar_plugin::{HostConfig, PluginId};
use tauri::image::Image;
use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

use crate::error::CommandError;
use crate::ipc::ViewsClosed;
use crate::output::Output;
use crate::rebrand::{LegacySecrets, OsKeychain};
use crate::state::AppState;
use crate::{bar, hud};

/// Overrides where the plugin host executable is, for development and tests.
const HOST_ENV: &str = "SPELLBAR_PLUGIN_HOST";
/// How long a question waits for an answer before it counts as dismissed.
const QUESTION_TIMEOUT: Duration = Duration::from_mins(5);
/// The largest response body a plugin's web request reads.
const MAX_RESPONSE: u64 = 10 * 1024 * 1024;
/// Prefix of the IDs of tray menu items of plugins: `plugin-tray:<index>`.
const TRAY_ITEM: &str = "plugin-tray:";
/// Prefix of the IDs of plugins' tray icons.
const TRAY_ICON: &str = "plugin:";
/// The folder in the app's data folder where the store installs plugins.
pub const INSTALLED_FOLDER: &str = "plugins";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The plugin host's executable: next to the app's own, where the bundler puts sidecars and
/// where Cargo builds both.
fn host_program() -> PathBuf {
    if let Some(path) = std::env::var_os(HOST_ENV) {
        return PathBuf::from(path);
    }
    let name = format!("spellbar-plugin-host{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(&name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

/// The folder of plugins the store installed, loaded after the development folders.
static INSTALLED: OnceLock<PathBuf> = OnceLock::new();

/// Opens the broker, starts plugins (the host itself starts on the first command) and
/// registers their provider. Returns the broker too, for the store.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    output: Arc<Output>,
    settings: &PluginSettings,
) -> Result<(Plugins, Arc<Broker>), Box<dyn std::error::Error>> {
    let config_dir = crate::paths::config_dir()?;
    let data_dir = crate::paths::data_dir()?;
    let cache_dir = app.path().app_cache_dir()?;
    let home = app.path().home_dir().unwrap_or_default();
    let broker = Arc::new(Broker::open_in(&config_dir, &data_dir, home)?);
    let _ = INSTALLED.set(data_dir.join(INSTALLED_FOLDER));
    let program = host_program();
    log::info!("plugin host: {}", program.display());
    let secrets = Arc::new(DesktopSecrets::open(
        crate::secrets::app_secrets(app, &data_dir),
        &data_dir.join("plugin-secrets.json"),
        Some(LegacySecrets::new(Arc::new(OsKeychain))),
    ));
    let plugins = Plugins::new(
        HostConfig::new(program),
        Arc::clone(&broker),
        Arc::new(DesktopUi {
            app: app.clone(),
            output,
            agent: agent(),
        }),
        Stores {
            data: data_dir,
            cache: cache_dir,
            secrets,
        },
    );
    engine.register(Arc::new(plugins.provider()));
    app.on_menu_event(|app, event| {
        if let Some(index) = event.id().as_ref().strip_prefix(TRAY_ITEM) {
            tray_item_picked(app, index);
        }
    });
    apply(&plugins, settings);
    Ok((plugins, broker))
}

/// Loads the plugins of the development folders, then the ones the store installed, and
/// turns off the ones the user turned off, after a change of the settings too.
pub fn apply(plugins: &Plugins, settings: &PluginSettings) {
    plugins.set_disabled(&settings.disabled);
    let home = std::env::home_dir();
    let folders: Vec<PathBuf> = settings
        .dev_folders
        .iter()
        .map(|folder| expand_root(folder, home.as_deref()))
        .chain(INSTALLED.get().cloned())
        .collect();
    let plugins = plugins.clone();
    // Reading manifests touches the disk; keep it off the thread applying settings.
    std::thread::spawn(move || plugins.load(&folders));
}

#[expect(
    deprecated,
    reason = "ring is the TLS provider the app ships; it lacks only post-quantum key exchange"
)]
fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_mins(1)))
        // Plugins see every status, and redirects are not followed: the broker allowed this
        // host, not the one a redirect names.
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent(concat!("Spellbar/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}

/// Carries out plugins' UI requests in the app.
struct DesktopUi {
    app: AppHandle,
    output: Arc<Output>,
    agent: ureq::Agent,
}

impl PluginUi for DesktopUi {
    fn show_hud(&self, message: &str) {
        hud::show(&self.app, message);
    }

    fn show_failure(&self, message: &str) {
        hud::show_failure(&self.app, message);
    }

    fn copy_text(&self, text: &str) -> Result<(), String> {
        self.output.copy_text(text)
    }

    fn read_text(&self) -> Result<Option<String>, String> {
        self.output.read_text()
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        spellbar_platform::shell::open_url(url).map_err(|error| error.to_string())
    }

    fn ai_generate(
        &self,
        request: spellbar_ai::agent::Request,
        sink: spellbar_ai::Sink,
    ) -> Result<u64, String> {
        let state = self
            .app
            .try_state::<AppState>()
            .ok_or("Spellbar is still starting")?;
        let ai = state
            .ai
            .clone()
            .ok_or("AI is turned off in Settings › AI")?;
        ai.generate(request, sink)
    }

    fn ai_cancel(&self, call: u64) {
        if let Some(ai) = self
            .app
            .try_state::<AppState>()
            .and_then(|state| state.ai.clone())
        {
            ai.cancel(call);
        }
    }

    fn open_path(&self, path: &Path) -> Result<(), String> {
        spellbar_platform::shell::open_path(path).map_err(|error| error.to_string())
    }

    fn reveal_path(&self, path: &Path) -> Result<(), String> {
        spellbar_platform::shell::reveal(path).map_err(|error| error.to_string())
    }

    fn selected_text(&self) -> Result<Option<String>, String> {
        // The bar is in front while a command runs: only the accessibility layer can read
        // the selection of the application behind it.
        spellbar_platform::selection::selected_text(spellbar_platform::selection::Fallback::Never)
            .map_err(|error| error.to_string())
    }

    fn ask(&self, question: &Question) -> Option<String> {
        ask(&self.app, question)
    }

    fn fetch(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        let mut builder = ureq::http::Request::builder()
            .method(request.method.as_str())
            .uri(&request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        let result = match &request.body {
            Some(body) => builder
                .body(body.clone())
                .map_err(|error| error.to_string())
                .and_then(|request| self.agent.run(request).map_err(|e| e.to_string())),
            None => builder
                .body(())
                .map_err(|error| error.to_string())
                .and_then(|request| self.agent.run(request).map_err(|e| e.to_string())),
        };
        let mut response = result?;
        let status = response.status();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_owned())))
            .collect();
        let mut body = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(MAX_RESPONSE + 1)
            .read_to_end(&mut body)
            .map_err(|error| error.to_string())?;
        if body.len() as u64 > MAX_RESPONSE {
            return Err(format!(
                "the response is larger than {} MB",
                MAX_RESPONSE / 1024 / 1024
            ));
        }
        Ok(HttpResponse {
            url: request.url.clone(),
            status: status.as_u16(),
            status_text: status.canonical_reason().unwrap_or_default().to_owned(),
            headers,
            body,
        })
    }

    fn plugins_changed(&self) {
        bar::results_changed(&self.app);
    }

    fn close_views(&self, views: &[spellbar_core::ViewId], style: ToastStyle, message: &str) {
        let event = ViewsClosed {
            views: views.to_vec(),
            style,
            message: message.to_owned(),
        };
        if let Err(error) = event.emit_to(&self.app, bar::LABEL) {
            log::warn!("could not close the reloaded plugin's views: {error}");
        }
    }

    fn trays_changed(&self) {
        let app = self.app.clone();
        // Tray icons are made on the main thread.
        if let Err(error) = self.app.run_on_main_thread(move || update_trays(&app)) {
            log::warn!("could not update the plugins' tray icons: {error}");
        }
    }
}

/// `password` preferences in the OS credential store; where there is none (a Linux session
/// without a secret service), in the encrypted secrets file (see [`Secrets::with_file`]).
struct DesktopSecrets {
    keychain: Secrets,
    /// Entries of earlier names of the app, copied over when first read.
    legacy: Option<LegacySecrets>,
}

impl DesktopSecrets {
    /// The secrets, after moving those of the private plain file earlier versions kept
    /// without a credential store, `plain_file`, to where secrets go now.
    fn open(keychain: Secrets, plain_file: &Path, legacy: Option<LegacySecrets>) -> Self {
        let secrets = Self { keychain, legacy };
        secrets.move_plain_file(plain_file);
        secrets
    }

    fn move_plain_file(&self, path: &Path) {
        let bytes = match fs::read(path) {
            Ok(bytes) => zeroize::Zeroizing::new(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => {
                log::warn!("could not read {}: {error}", path.display());
                return;
            }
        };
        let values: BTreeMap<String, String> = match serde_json::from_slice(&bytes) {
            Ok(values) => values,
            Err(error) => {
                log::warn!("{} cannot be read: {error}", path.display());
                return;
            }
        };
        let mut moved = true;
        for (name, value) in &values {
            if let Err(error) = self.keychain.set(name, value.as_bytes()) {
                log::warn!(
                    "could not move a plugin secret out of {}: {error}",
                    path.display()
                );
                moved = false;
            }
        }
        if moved {
            match fs::remove_file(path) {
                Ok(()) => log::info!("moved the plugin secrets of {}", path.display()),
                Err(error) => log::warn!("could not remove {}: {error}", path.display()),
            }
        }
    }
}

impl SecretStore for DesktopSecrets {
    fn get(&self, name: &str) -> Result<Option<String>, String> {
        match self.keychain.get(name) {
            Ok(Some(secret)) => return Ok(Some(String::from_utf8_lossy(&secret).into_owned())),
            Ok(None) => {}
            Err(error) => return Err(error.to_string()),
        }
        let Some(secret) = self.legacy.as_ref().and_then(|legacy| legacy.find(name)) else {
            return Ok(None);
        };
        let secret = String::from_utf8_lossy(&secret).into_owned();
        match self.set(name, &secret) {
            Ok(()) => log::info!("carried a plugin secret over from an earlier name of the app"),
            Err(error) => log::warn!("could not carry a plugin secret over: {error}"),
        }
        Ok(Some(secret))
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.keychain
            .set(name, value.as_bytes())
            .map_err(|error| error.to_string())
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        // Or it would come back from there.
        if let Some(legacy) = &self.legacy {
            legacy.delete(name);
        }
        self.keychain
            .delete(name)
            .map_err(|error| error.to_string())
    }
}

// --- Questions in the bar -------------------------------------------------------------

/// A plugin asks the user something in the bar, such as whether it may use a capability.
/// The bar answers with `answer_plugin_question`.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct PluginQuestion {
    /// Pass it back with the answer.
    pub id: u32,
    /// The question.
    pub title: String,
    /// More about it.
    pub message: Option<String>,
    /// The answers in button order; the last is the default.
    pub choices: Vec<PluginQuestionChoice>,
}

/// One answer to a [`PluginQuestion`].
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginQuestionChoice {
    /// What the bar answers when it is picked.
    pub id: String,
    /// Its button's text.
    pub title: String,
    /// Shown as a destructive choice.
    pub destructive: bool,
}

/// Questions waiting for an answer.
static QUESTIONS: Mutex<Option<HashMap<u32, Sender<Option<String>>>>> = Mutex::new(None);
static NEXT_QUESTION: AtomicU32 = AtomicU32::new(1);

/// Shows `question` in the bar and waits for the answer.
fn ask(app: &AppHandle, question: &Question) -> Option<String> {
    let id = NEXT_QUESTION.fetch_add(1, Ordering::Relaxed);
    let (sender, receiver) = mpsc::channel();
    lock(&QUESTIONS)
        .get_or_insert_with(HashMap::new)
        .insert(id, sender);
    if !bar::is_visible(app) {
        bar::show(app);
    }
    let _open = bar::hold_open(app);
    let event = PluginQuestion {
        id,
        title: question.title.clone(),
        message: question.message.clone(),
        choices: question
            .choices
            .iter()
            .map(|choice| PluginQuestionChoice {
                id: choice.id.clone(),
                title: choice.title.clone(),
                destructive: choice.destructive,
            })
            .collect(),
    };
    if let Err(error) = event.emit_to(app, bar::LABEL) {
        log::warn!("could not ask in the bar: {error}");
        forget_question(id);
        return None;
    }
    let answer = receiver.recv_timeout(QUESTION_TIMEOUT).ok().flatten();
    forget_question(id);
    answer
}

fn forget_question(id: u32) {
    if let Some(questions) = lock(&QUESTIONS).as_mut() {
        questions.remove(&id);
    }
}

/// The bar closed: open questions count as dismissed.
pub fn cancel_questions() {
    if let Some(questions) = lock(&QUESTIONS).as_mut() {
        for (_, sender) in questions.drain() {
            let _ = sender.send(None);
        }
    }
}

/// The user answered a plugin's question; `choice` is `null` when they dismissed it.
#[tauri::command]
pub fn answer_plugin_question(id: u32, choice: Option<String>) {
    let sender = lock(&QUESTIONS)
        .as_mut()
        .and_then(|questions| questions.remove(&id));
    if let Some(sender) = sender {
        let _ = sender.send(choice);
    }
}

// --- Tray icons of tray commands -------------------------------------------------------

/// What each tray menu item runs, by the index in its ID.
static TRAY_ACTIONS: Mutex<Vec<(PluginId, String, u64)>> = Mutex::new(Vec::new());
/// The tray icons shown, by ID.
static TRAY_ICONS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Shows one tray icon per tray command with the menu it rendered. Platforms differ: macOS
/// shows the title beside the icon and Linux indicators may too; Windows shows the tooltip.
/// Menus open on click; there is no other content than a menu.
fn update_trays(app: &AppHandle) {
    let Some(plugins) = app
        .try_state::<AppState>()
        .and_then(|state| state.plugins.clone())
    else {
        return;
    };
    let menus = plugins.trays();
    let mut actions = lock(&TRAY_ACTIONS);
    actions.clear();
    let mut shown = Vec::new();
    for menu in &menus {
        let id = format!("{TRAY_ICON}{}/{}", menu.plugin, menu.command);
        if let Err(error) = show_tray(app, &id, menu, &mut actions) {
            log::warn!("could not show the tray icon of {id}: {error}");
            continue;
        }
        shown.push(id);
    }
    drop(actions);
    let mut icons = lock(&TRAY_ICONS);
    for old in icons.iter().filter(|id| !shown.contains(id)) {
        let _ = app.remove_tray_by_id(old.as_str());
    }
    *icons = shown;
}

fn show_tray(
    app: &AppHandle,
    id: &str,
    menu: &TrayMenu,
    actions: &mut Vec<(PluginId, String, u64)>,
) -> tauri::Result<()> {
    let items = tray_items(app, menu, &menu.entries, actions)?;
    let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = items.iter().map(AsRef::as_ref).collect();
    let tray_menu = Menu::with_items(app, &refs)?;
    let tray = if let Some(tray) = app.tray_by_id(id) {
        tray
    } else {
        let icon = menu
            .icon
            .as_deref()
            .and_then(|path| Image::from_path(path).ok())
            .or_else(|| app.default_window_icon().cloned());
        let mut builder = TrayIconBuilder::with_id(id).show_menu_on_left_click(true);
        if let Some(icon) = icon {
            builder = builder.icon(icon);
        }
        builder.build(app)?
    };
    tray.set_menu(Some(tray_menu))?;
    tray.set_tooltip(Some(&menu.tooltip))?;
    tray.set_title(menu.title.as_deref())?;
    Ok(())
}

type MenuEntry = Box<dyn IsMenuItem<tauri::Wry>>;

fn tray_items(
    app: &AppHandle,
    menu: &TrayMenu,
    entries: &[TrayEntry],
    actions: &mut Vec<(PluginId, String, u64)>,
) -> tauri::Result<Vec<MenuEntry>> {
    let mut items: Vec<MenuEntry> = Vec::new();
    for entry in entries {
        match entry {
            TrayEntry::Item {
                title,
                enabled,
                handler,
            } => {
                let id = match handler {
                    Some(handler) => {
                        actions.push((menu.plugin.clone(), menu.command.clone(), *handler));
                        format!("{TRAY_ITEM}{}", actions.len() - 1)
                    }
                    None => format!("{TRAY_ITEM}none"),
                };
                let enabled = *enabled && handler.is_some();
                items.push(Box::new(MenuItem::with_id(
                    app,
                    id,
                    title,
                    enabled,
                    None::<&str>,
                )?));
            }
            TrayEntry::Heading(title) => {
                items.push(Box::new(MenuItem::with_id(
                    app,
                    format!("{TRAY_ITEM}none"),
                    title,
                    false,
                    None::<&str>,
                )?));
            }
            TrayEntry::Separator => {
                items.push(Box::new(PredefinedMenuItem::separator(app)?));
            }
            TrayEntry::Submenu { title, entries } => {
                let children = tray_items(app, menu, entries, actions)?;
                let refs: Vec<&dyn IsMenuItem<tauri::Wry>> =
                    children.iter().map(AsRef::as_ref).collect();
                items.push(Box::new(Submenu::with_items(app, title, true, &refs)?));
            }
        }
    }
    Ok(items)
}

fn tray_item_picked(app: &AppHandle, index: &str) {
    let Ok(index) = index.parse::<usize>() else {
        return;
    };
    let Some((plugin, command, handler)) = lock(&TRAY_ACTIONS).get(index).cloned() else {
        return;
    };
    let Some(plugins) = app
        .try_state::<AppState>()
        .and_then(|state| state.plugins.clone())
    else {
        return;
    };
    // The plugin may take a while; never on the main thread.
    std::thread::spawn(move || plugins.tray_action(&plugin, &command, handler));
}

// --- Settings › Extensions -------------------------------------------------------------

/// A loaded plugin with its settings.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionSettings {
    /// Its ID.
    pub id: String,
    /// Its name.
    pub name: String,
    /// What it does.
    pub description: String,
    /// Its version.
    pub version: String,
    /// Its folder.
    pub folder: String,
    /// Its icon.
    pub icon: Icon,
    /// Why it was turned off, if it was.
    pub disabled: Option<String>,
    /// What it may do.
    pub capabilities: Vec<ExtensionCapability>,
    /// Its own preferences.
    pub preferences: FormView,
    /// Its commands.
    pub commands: Vec<ExtensionCommand>,
    /// Whether `password` preferences are kept in an encrypted file because no keyring is
    /// available.
    pub secrets_in_file: bool,
}

/// A command of a plugin with its settings.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionCommand {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// `view`, `no-view`, `background` or `tray`.
    pub mode: String,
    /// How often it runs, in seconds.
    pub interval_secs: Option<u32>,
    /// Its own preferences.
    pub preferences: FormView,
    /// Its alias, hotkey and whether root search shows it, as the commands table has them;
    /// `None` when search does not list it (a plugin that is turned off, say).
    pub command: Option<crate::settings::ipc::CommandRow>,
}

/// A declared capability and the user's decision.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionCapability {
    /// The manifest key.
    pub key: String,
    /// One sentence for the user.
    pub summary: String,
    /// Worth a warning.
    pub warning: bool,
    /// The decision.
    pub state: CapabilityDecision,
}

/// What a plugin may do with a declared capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CapabilityDecision {
    /// Allowed.
    Allow,
    /// Asked on first use.
    Ask,
    /// Refused.
    Deny,
}

fn plugins_of(state: &AppState) -> Result<&Plugins, CommandError> {
    state
        .plugins
        .as_ref()
        .ok_or_else(|| CommandError::Unsupported("Plugins are not available".into()))
}

fn plugin_id(id: &str) -> Result<PluginId, CommandError> {
    PluginId::parse(id).map_err(CommandError::InvalidArgument)
}

/// The loaded plugins, for Settings › Extensions.
#[tauri::command]
pub async fn extension_list(
    state: State<'_, AppState>,
) -> Result<Vec<ExtensionSettings>, CommandError> {
    let plugins = plugins_of(&state)?;
    let settings = crate::settings::ipc::command_settings(&state);
    let row = |plugin: &str, command: &str| {
        let id = spellbar_core::ItemId::new(
            spellbar_builtins::plugins::PROVIDER_ID,
            &format!("{plugin}/{command}"),
        );
        state
            .engine
            .item(&id)
            .map(|item| crate::settings::ipc::command_row(&state, &item, &settings))
    };
    Ok(plugins
        .extensions()
        .into_iter()
        .map(|extension| ExtensionSettings {
            id: extension.id.to_string(),
            name: extension.name,
            description: extension.description,
            version: extension.version,
            folder: extension.folder.display().to_string(),
            icon: extension.icon.map_or_else(
                || Icon::Glyph {
                    name: "blocks".into(),
                },
                |path| Icon::Image {
                    path: path.to_string_lossy().into_owned(),
                },
            ),
            disabled: extension.disabled,
            capabilities: extension
                .capabilities
                .into_iter()
                .map(|capability| ExtensionCapability {
                    key: capability.key,
                    summary: capability.summary,
                    warning: capability.warning,
                    state: match capability.state {
                        CapabilityState::Allowed => CapabilityDecision::Allow,
                        CapabilityState::Ask => CapabilityDecision::Ask,
                        CapabilityState::Denied => CapabilityDecision::Deny,
                    },
                })
                .collect(),
            preferences: extension.preferences,
            commands: extension
                .commands
                .into_iter()
                .map(|command| ExtensionCommand {
                    command: row(&extension.id.to_string(), &command.name),
                    name: command.name,
                    title: command.title,
                    mode: command.mode.to_owned(),
                    interval_secs: command
                        .interval_secs
                        .map(|secs| u32::try_from(secs).unwrap_or(u32::MAX)),
                    preferences: command.preferences,
                })
                .collect(),
            secrets_in_file: crate::secrets::in_file(),
        })
        .collect())
}

/// Saves a plugin's preferences (`command` `null`) or a command's. Returns the problems
/// per field when values were not accepted.
#[tauri::command]
pub async fn save_extension_preferences(
    state: State<'_, AppState>,
    plugin: String,
    command: Option<String>,
    values: FormValues,
) -> Result<Option<FormErrors>, CommandError> {
    let plugins = plugins_of(&state)?;
    let plugin = plugin_id(&plugin)?;
    Ok(plugins
        .save_preferences(&plugin, command.as_deref(), &values)
        .err())
}

/// Changes what a plugin may do with a capability its manifest declares.
#[tauri::command]
pub async fn set_extension_capability(
    state: State<'_, AppState>,
    plugin: String,
    key: String,
    decision: CapabilityDecision,
) -> Result<(), CommandError> {
    let plugins = plugins_of(&state)?;
    let plugin = plugin_id(&plugin)?;
    let state = match decision {
        CapabilityDecision::Allow => CapabilityState::Allowed,
        CapabilityDecision::Ask => CapabilityState::Ask,
        CapabilityDecision::Deny => CapabilityState::Denied,
    };
    plugins
        .set_capability(&plugin, &key, state)
        .map_err(CommandError::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Secrets as the tests see them: no credential store answers for a service nothing
    /// uses, so they go to the encrypted file in `dir`.
    fn test_secrets(dir: &Path) -> Secrets {
        Secrets::with_file("spellbar-test-unused", dir)
    }

    #[test]
    fn secrets_fall_back_to_an_encrypted_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let secrets = DesktopSecrets::open(
            test_secrets(dir.path()),
            &dir.path().join("plugin-secrets.json"),
            None,
        );
        secrets.set("plugin/a.b//token", "s3cret").expect("set");
        assert_eq!(
            secrets.get("plugin/a.b//token").expect("get").as_deref(),
            Some("s3cret")
        );
        secrets.delete("plugin/a.b//token").expect("delete");
        assert_eq!(secrets.get("plugin/a.b//token").expect("get"), None);
    }

    #[test]
    fn secrets_of_the_plain_file_move_to_where_secrets_go_now() {
        let dir = tempfile::tempdir().expect("tempdir");
        let plain = dir.path().join("plugin-secrets.json");
        fs::write(&plain, r#"{"plugin/a.b//token":"s3cret"}"#).expect("write");
        let secrets = DesktopSecrets::open(test_secrets(dir.path()), &plain, None);
        assert!(!plain.exists());
        assert_eq!(
            secrets.get("plugin/a.b//token").expect("get").as_deref(),
            Some("s3cret")
        );
    }

    #[test]
    fn secrets_of_an_earlier_name_are_carried_over_when_read() {
        let dir = tempfile::tempdir().expect("tempdir");
        let old = crate::rebrand::tests::FakeKeychain::with(&[(
            "io.example.old",
            "plugin/a.b//token",
            b"s3cret",
        )]);
        let old = Arc::new(old);
        let secrets = DesktopSecrets::open(
            test_secrets(dir.path()),
            &dir.path().join("plugin-secrets.json"),
            Some(LegacySecrets::with_services(
                old.clone(),
                vec!["io.example.old"],
            )),
        );
        assert_eq!(
            secrets.get("plugin/a.b//token").expect("get").as_deref(),
            Some("s3cret")
        );
        assert_eq!(secrets.get("plugin/a.b//other").expect("get"), None);
        // Now the current name has it, and deleting it deletes the old one too.
        secrets.delete("plugin/a.b//token").expect("delete");
        assert_eq!(old.entry("io.example.old", "plugin/a.b//token"), None);
        assert_eq!(secrets.get("plugin/a.b//token").expect("get"), None);
    }

    #[test]
    fn questions_are_answered_once() {
        let (sender, receiver) = mpsc::channel();
        lock(&QUESTIONS)
            .get_or_insert_with(HashMap::new)
            .insert(9999, sender);
        answer_plugin_question(9999, Some("always".into()));
        answer_plugin_question(9999, Some("deny".into()));
        assert_eq!(receiver.recv().ok().flatten().as_deref(), Some("always"));
        assert!(receiver.try_recv().is_err());
    }
}
