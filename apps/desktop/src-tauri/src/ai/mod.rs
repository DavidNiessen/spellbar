//! On-device AI in the desktop app (AI-1 to AI-4): the model manager, the AI sidecar, the
//! bar's AI commands and the chat window.
//!
//! [`AiRuntime`] owns the model manifest, the models folder, downloads, the sidecar
//! ([`AiHost`]) and the chat history. It answers for the bar's AI features as their
//! [`Assistant`], picking the model and its limits from `[ai]` in `settings.toml`.

pub mod chat;
pub mod ipc;
pub mod mcp;
pub mod presets;
pub mod providers;
pub mod tools;
pub mod translator;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

use spellbar_ai::agent::{Backend, CancelToken};
use spellbar_ai::chats::ChatStore;
use spellbar_ai::ipc::{GenerateRequest, ModelSpec, Sampling};
use spellbar_ai::manifest::{self, Manifest, ModelEntry};
use spellbar_ai::models::{HttpSource, ModelStatus, ModelStore, Progress, Source};
use spellbar_ai::{AiHost, HostConfig, Sink, hardware};
use spellbar_builtins::ai::tools::{Choice, ToolCard, ToolHub};
use spellbar_builtins::ai::{Ai, AiCommandHost, AiCommandStore, Assistant, Request};
use spellbar_builtins::general::Ai as AiSettings;
use spellbar_builtins::placeholders::PlaceholderSources;
use spellbar_config::{FileWatch, UserFile};
use spellbar_core::{Icon, SearchEngine, ViewController};
use spellbar_platform::clipboard::Clipboard;
use spellbar_platform::selection::{Fallback, selected_text};
use tauri::{AppHandle, Manager};

use crate::ipc::PresentedView;
use crate::output::Output;
use crate::state::AppState;
use crate::{bar, hud};

/// Overrides where the AI sidecar's executable is, for development and tests.
const HOST_ENV: &str = "SPELLBAR_AI_HOST";
/// A manifest file used instead of the published one, for development: its files may be
/// local paths or `file://` URLs. Refreshing is off while it is set.
const MANIFEST_ENV: &str = "SPELLBAR_AI_MANIFEST";
/// The user's AI commands, in the config folder.
const COMMANDS_FILE: &str = "ai-commands.toml";
/// The user's tool policies, in the config folder.
const TOOLS_FILE: &str = "ai-tools.json";
/// Chat history, in the data folder.
const CHATS_FILE: &str = "ai-chats.sqlite";
/// The refreshed manifest, kept in the models folder.
const CACHED_MANIFEST: &str = "manifest.json";
/// Longest answer, in tokens; also never more than half the context window.
const MAX_ANSWER_TOKENS: u32 = 2048;
/// How often download progress reaches the windows, at most.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The sidecar's executable: next to the app's own, where the bundler puts sidecars and
/// where Cargo builds both.
fn host_program() -> PathBuf {
    if let Some(path) = std::env::var_os(HOST_ENV) {
        return PathBuf::from(path);
    }
    let name = format!("spellbar-ai-host{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(&name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

/// Where a request is answered.
enum Route {
    /// By an external provider.
    Provider(spellbar_ai::providers::Provider),
    /// By the sidecar, with the model of this ID when it is installed.
    Device(Option<String>),
}

/// A download in progress, or the last one's failure.
#[derive(Debug, Clone)]
struct DownloadState {
    progress: Option<Progress>,
    cancel: Arc<AtomicBool>,
    error: Option<String>,
}

/// On-device AI as the app runs it.
pub struct AiRuntime {
    app: AppHandle,
    settings: RwLock<AiSettings>,
    manifest: RwLock<Manifest>,
    /// Whether the manifest comes from [`MANIFEST_ENV`].
    custom_manifest: bool,
    models: ModelStore,
    host: AiHost,
    downloads: Mutex<HashMap<String, DownloadState>>,
    chats: RwLock<Arc<ChatStore>>,
    chats_path: PathBuf,
    /// Conversations being answered, with what stops the answer.
    chat_calls: Mutex<HashMap<i64, CancelToken>>,
    /// Tool cards waiting for the user, by conversation and call.
    approvals: Mutex<HashMap<(i64, String), std::sync::mpsc::Sender<Choice>>>,
    /// The card each conversation waits on, to show again when the window comes back to it.
    cards: Mutex<HashMap<i64, ToolCard>>,
    /// The translation the translator window waits for.
    translation: Mutex<translator::Running>,
    /// The tools the model may call.
    pub tools: Arc<ToolHub>,
    /// MCP servers and Spellbar's own server.
    pub mcp: Arc<mcp::McpRuntime>,
    /// External providers, which features may answer with instead of the on-device model.
    pub providers: Arc<providers::ProviderRuntime>,
    /// Named assistants: instructions, model or provider, temperature and tools.
    pub presets: presets::PresetStore,
    /// The bar's AI features, for the user's commands in Settings.
    pub ai: Arc<Ai>,
    _commands_watch: Option<FileWatch>,
}

impl std::fmt::Debug for AiRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiRuntime")
            .field("models", &self.models)
            .finish_non_exhaustive()
    }
}

/// Starts on-device AI: reads the manifest, opens the chat history and registers the AI
/// commands. The sidecar starts on the first request.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    output: Arc<Output>,
    sources: PlaceholderSources,
    settings: &AiSettings,
) -> Result<Arc<AiRuntime>, Box<dyn std::error::Error>> {
    let data_dir = crate::paths::data_dir()?;
    let config_dir = crate::paths::config_dir()?;
    let models = ModelStore::new(data_dir.join("models"));
    let (manifest, custom_manifest) = load_manifest(models.dir());

    let commands = Arc::new(AiCommandStore::open(UserFile::new(
        config_dir.join(COMMANDS_FILE),
    )));
    let commands_watch = commands
        .watch()
        .inspect_err(|error| log::warn!("not watching the AI commands file: {error}"))
        .ok();
    let notify = app.clone();
    commands.on_change(move || ipc::changed(&notify));

    let mut config = HostConfig::new(host_program());
    config.idle_after = idle_after(settings);
    if std::env::var_os("SPELLBAR_AI_SCRIPTED").is_some() {
        config.env.push(("SPELLBAR_AI_SCRIPTED".into(), "1".into()));
    }
    let chats_path = data_dir.join(CHATS_FILE);
    let tools = Arc::new(ToolHub::new(Some(UserFile::new(
        config_dir.join(TOOLS_FILE),
    ))));
    tools::add_spellbar_tools(app, &tools);
    let mcp = mcp::start(app, &config_dir, &data_dir, &tools);
    let providers = Arc::new(providers::ProviderRuntime::open(
        &config_dir,
        spellbar_platform::secrets::Secrets::new(app.config().identifier.clone()),
    ));
    let chats = open_chats(&chats_path, settings.keep_chats);
    let presets = presets::PresetStore::open(&config_dir);

    let runtime = Arc::new_cyclic(|weak: &std::sync::Weak<AiRuntime>| {
        let assistant: Arc<dyn Assistant> = Arc::new(RuntimeAssistant(weak.clone()));
        let host: Arc<dyn AiCommandHost> = Arc::new(DesktopHost {
            app: app.clone(),
            output,
        });
        let ai = Ai::new(assistant, host, commands, sources);
        AiRuntime {
            app: app.clone(),
            settings: RwLock::new(settings.clone()),
            manifest: RwLock::new(manifest),
            custom_manifest,
            models,
            host: AiHost::new(config),
            downloads: Mutex::new(HashMap::new()),
            chats: RwLock::new(chats),
            chats_path,
            chat_calls: Mutex::new(HashMap::new()),
            approvals: Mutex::new(HashMap::new()),
            cards: Mutex::new(HashMap::new()),
            translation: Mutex::default(),
            tools,
            mcp,
            providers,
            presets,
            ai,
            _commands_watch: commands_watch,
        }
    });
    engine.register(Arc::new(spellbar_builtins::ai::commands(&runtime.ai)));
    engine.register(Arc::new(spellbar_builtins::ai::AiCommandsProvider::new(
        &runtime.ai,
    )));
    engine.register(Arc::new(spellbar_builtins::ai::TranslateProvider::new(
        &runtime.ai,
    )));
    engine.register(Arc::new(spellbar_builtins::ai::PresetsProvider::new(
        &runtime.ai,
    )));
    // The presets and providers follow their files: hand edits apply at once, and the bar
    // and the windows hear of every change.
    let weak = Arc::downgrade(&runtime);
    runtime.presets.on_change(move || {
        if let Some(runtime) = weak.upgrade() {
            runtime.publish_presets();
            ipc::changed(&runtime.app);
        }
    });
    let notify = app.clone();
    runtime.providers.on_change(move || ipc::changed(&notify));
    runtime.publish_presets();
    runtime.ai.set_translate_to(&settings.translate_to);
    runtime.download_if_wanted();
    Ok(runtime)
}

fn idle_after(settings: &AiSettings) -> Duration {
    // Zero: stop right after each answer (the watcher looks twice a second).
    Duration::from_mins(u64::from(settings.idle_minutes))
}

fn open_chats(path: &Path, keep: bool) -> Arc<ChatStore> {
    let store = if keep {
        ChatStore::open(path)
            .inspect_err(|error| log::error!("chat history is unavailable: {error}"))
            .ok()
    } else {
        None
    };
    Arc::new(store.unwrap_or_else(|| {
        #[expect(clippy::expect_used, reason = "an in-memory database always opens")]
        ChatStore::in_memory().expect("an in-memory chat store")
    }))
}

/// The manifest to use: the one of [`MANIFEST_ENV`], the refreshed one when it is valid, or
/// the one built in. Answers whether it is a custom one.
fn load_manifest(models_dir: &Path) -> (Manifest, bool) {
    if let Some(path) = std::env::var_os(MANIFEST_ENV) {
        let read = std::fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                Manifest::parse(&text, &["/", "file://", "https://"])
                    .map_err(|error| error.to_string())
            });
        match read {
            Ok(manifest) => return (manifest, true),
            Err(error) => log::error!("{MANIFEST_ENV}: {error}"),
        }
    }
    let pinned = Manifest::pinned();
    let cached = std::fs::read_to_string(models_dir.join(CACHED_MANIFEST))
        .ok()
        .and_then(|text| Manifest::parse(&text, &[manifest::RELEASES_PREFIX]).ok())
        // A cached copy older than the one built in is from before an app update.
        .filter(|cached| cached.release >= pinned.release);
    (cached.unwrap_or(pinned), false)
}

impl AiRuntime {
    /// The AI settings in use.
    pub fn settings(&self) -> AiSettings {
        self.settings
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Offers the plugins' tools to the model and records the tool calls and provider
    /// requests in their audit log.
    pub fn connect_plugins(&self, plugins: &spellbar_builtins::plugins::Plugins) {
        tools::add_plugin_tools(&self.tools, plugins);
        let audit = plugins.clone();
        self.providers
            .set_audit(move |entry| audit.record_audit(entry));
    }

    /// The manifest in use.
    pub fn manifest(&self) -> Manifest {
        self.manifest
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The chat history.
    pub fn chats(&self) -> Arc<ChatStore> {
        Arc::clone(&self.chats.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Applies changed `[ai]` settings.
    pub fn apply(self: &Arc<Self>, settings: &AiSettings) {
        let before = std::mem::replace(
            &mut *self
                .settings
                .write()
                .unwrap_or_else(PoisonError::into_inner),
            settings.clone(),
        );
        self.host.set_idle_after(idle_after(settings));
        self.ai.set_translate_to(&settings.translate_to);
        if before.keep_chats != settings.keep_chats {
            *self.chats.write().unwrap_or_else(PoisonError::into_inner) =
                open_chats(&self.chats_path, settings.keep_chats);
        }
        // A new model, context or GPU setting loads the model again.
        if before.model != settings.model
            || before.gpu != settings.gpu
            || before.context_length != settings.context_length
            || before.threads != settings.threads
        {
            self.host.stop();
        }
        if settings.download_model && !before.download_model {
            self.download_if_wanted();
        }
        ipc::changed(&self.app);
    }

    /// The chat models that are installed, best first.
    fn installed_chat_models(&self) -> Vec<ModelEntry> {
        let manifest = self.manifest();
        let mut installed: Vec<ModelEntry> = manifest
            .models
            .into_iter()
            .filter(ModelEntry::chats)
            .filter(|model| {
                matches!(
                    self.models.status(model),
                    ModelStatus::Installed | ModelStatus::UpdateAvailable
                )
            })
            .collect();
        installed.sort_by_key(|model| std::cmp::Reverse((model.min_ram_gb, model.size())));
        installed
    }

    /// The model answers come from: the chosen one when it is installed, else the best
    /// installed one that fits into memory.
    pub fn current_model(&self) -> Option<ModelEntry> {
        self.model_for(None)
    }

    /// The model a preset asks for (`wanted`) when it is installed, else the current one.
    fn model_for(&self, wanted: Option<&str>) -> Option<ModelEntry> {
        let settings = self.settings();
        let installed = self.installed_chat_models();
        let wanted = wanted.unwrap_or(&settings.model);
        if let Some(chosen) = installed.iter().find(|model| model.id == wanted) {
            return Some(chosen.clone());
        }
        if let Some(chosen) = installed.iter().find(|model| model.id == settings.model) {
            return Some(chosen.clone());
        }
        let ram = hardware::memory_gb().unwrap_or(8);
        installed
            .iter()
            .find(|model| model.min_ram_gb <= ram)
            .or_else(|| installed.last())
            .cloned()
    }

    fn memory_limit(settings: &AiSettings) -> Option<u64> {
        if settings.memory_limit_gb > 0 {
            return Some(u64::from(settings.memory_limit_gb) << 30);
        }
        hardware::total_memory().map(|total| total / 10 * 8)
    }

    /// Why no on-device model can answer: none is installed, or it is still downloading.
    fn no_model(&self) -> String {
        let downloading = lock(&self.downloads)
            .values()
            .any(|download| download.progress.is_some());
        if downloading {
            "The model is still downloading; see Settings › AI.".into()
        } else {
            "No on-device model is installed yet. Download one in Settings › AI.".into()
        }
    }

    /// Why the chat cannot answer with preset `preset`, before anything is sent: no provider
    /// takes it and no on-device model is installed. `None` when something can answer.
    pub fn chat_unavailable(&self, preset: Option<&str>) -> Option<String> {
        let preset = preset.and_then(|id| self.presets.get(id));
        match self.route(Some("chat"), preset.as_ref()) {
            Route::Provider(_) => None,
            Route::Device(wanted) => self
                .model_for(wanted.as_deref())
                .is_none()
                .then(|| self.no_model()),
        }
    }

    /// The model to load for a request (the one `wanted` names when it is installed), with
    /// the limits of the settings.
    fn choose(&self, wanted: Option<&str>) -> Result<ModelSpec, String> {
        let Some(entry) = self.model_for(wanted) else {
            return Err(self.no_model());
        };
        let settings = self.settings();
        let path = self.models.path(&entry).ok_or("The model has no files")?;
        let context_length = settings.context_length.min(entry.context_length);
        let needed = hardware::model_memory(entry.size(), context_length);
        if let Some(limit) = Self::memory_limit(&settings)
            && needed > limit
        {
            return Err(format!(
                "{} needs about {} of memory, more than the limit of {}. Pick a smaller model \
                 or lower the context length in Settings › AI.",
                entry.title,
                spellbar_ai::models::format_bytes(needed),
                spellbar_ai::models::format_bytes(limit)
            ));
        }
        Ok(ModelSpec {
            path,
            context_length,
            threads: settings.threads,
            gpu: settings.gpu,
        })
    }

    /// Starts an answer: with the provider the request's feature uses, or else the current
    /// on-device model.
    pub fn generate(&self, mut request: Request, sink: Sink) -> Result<u64, String> {
        let preset = request
            .preset
            .as_deref()
            .and_then(|id| self.presets.get(id));
        if request.temperature.is_none() {
            request.temperature = preset.as_ref().and_then(|preset| preset.temperature);
        }
        let model = match self.route(request.feature.as_deref(), preset.as_ref()) {
            Route::Provider(provider) => return self.providers.generate(provider, request, sink),
            Route::Device(model) => self.choose(model.as_deref())?,
        };
        let max_tokens = MAX_ANSWER_TOKENS.min(model.context_length / 2);
        let defaults = Sampling::default();
        self.host
            .generate(
                GenerateRequest {
                    model,
                    messages: request.messages,
                    max_tokens,
                    sampling: Sampling {
                        seed: request.seed,
                        temperature: request.temperature.unwrap_or(defaults.temperature),
                        ..defaults
                    },
                    tools: request.tools,
                    constraint: request.constraint,
                },
                sink,
            )
            .map_err(|error| error.to_string())
    }

    /// Stops an answer.
    pub fn cancel(&self, call: u64) {
        if !self.providers.cancel(call) {
            self.host.cancel(call);
        }
    }

    /// Who answers for `feature` or `preset`: the preset's provider, else the preset's
    /// on-device model, else the feature's provider, else the on-device model.
    fn route(&self, feature: Option<&str>, preset: Option<&spellbar_ai::presets::Preset>) -> Route {
        if let Some(preset) = preset {
            if let Some(provider) = preset
                .provider
                .as_deref()
                .and_then(|id| self.providers.provider(id))
            {
                return Route::Provider(provider);
            }
            if preset.model.is_some() {
                return Route::Device(preset.model.clone());
            }
        }
        match self.providers.for_feature(feature) {
            Some(provider) => Route::Provider(provider),
            None => Route::Device(None),
        }
    }

    /// The external provider the chat answers with, with preset `preset`.
    pub fn chat_provider(&self, preset: Option<&str>) -> Option<spellbar_ai::providers::Provider> {
        let preset = preset.and_then(|id| self.presets.get(id));
        match self.route(Some("chat"), preset.as_ref()) {
            Route::Provider(provider) => Some(provider),
            Route::Device(_) => None,
        }
    }

    /// The name of the model that answers for `feature` or `preset`, for the user.
    pub fn model_name(&self, feature: &str, preset: Option<&str>) -> Option<String> {
        let preset = preset.and_then(|id| self.presets.get(id));
        match self.route(Some(feature), preset.as_ref()) {
            Route::Provider(provider) => Some(format!("{} ({})", provider.model, provider.name)),
            Route::Device(wanted) => {
                let model = self.model_for(wanted.as_deref())?;
                Some(format!("{} ({})", model.family, model.quantization))
            }
        }
    }

    /// Stops the sidecar now, freeing the model's memory.
    pub fn stop(&self) {
        self.host.stop();
        ipc::changed(&self.app);
    }

    /// Whether the sidecar runs (and so holds a model in memory).
    pub fn is_running(&self) -> bool {
        self.host.is_running()
    }

    /// The inference backends the sidecar reported.
    pub fn backends(&self) -> Vec<String> {
        self.host.backends()
    }

    /// Where model `entry` stands.
    pub fn status(&self, entry: &ModelEntry) -> ModelStatus {
        self.models.status(entry)
    }

    /// The download of `id`: its progress while it runs, its failure after.
    fn download_state(&self, id: &str) -> (Option<Progress>, Option<String>) {
        lock(&self.downloads)
            .get(id)
            .map_or((None, None), |download| {
                (download.progress, download.error.clone())
            })
    }

    /// Bytes model `id` takes on disk.
    pub fn disk_usage(&self, id: &str) -> u64 {
        self.models.disk_usage(id)
    }

    /// The models folder.
    pub fn models_dir(&self) -> &Path {
        self.models.dir()
    }

    /// Downloads the recommended model when `[ai] download-model` asks for one and no chat
    /// model is installed or downloading.
    pub fn download_if_wanted(self: &Arc<Self>) {
        if !self.settings().download_model || !self.installed_chat_models().is_empty() {
            return;
        }
        if lock(&self.downloads)
            .values()
            .any(|download| download.progress.is_some())
        {
            return;
        }
        let ram = hardware::memory_gb().unwrap_or(8);
        if let Some(model) = self.manifest().recommend(ram) {
            log::info!("downloading the recommended model {}", model.id);
            if let Err(error) = self.download(&model.id) {
                log::warn!("could not start the model download: {error}");
            }
        }
    }

    /// Starts downloading model `id` in the background.
    pub fn download(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let entry = self
            .manifest()
            .model(id)
            .cloned()
            .ok_or_else(|| format!("No model {id} in the manifest"))?;
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut downloads = lock(&self.downloads);
            if downloads
                .get(id)
                .is_some_and(|download| download.progress.is_some())
            {
                return Ok(());
            }
            downloads.insert(
                id.to_owned(),
                DownloadState {
                    progress: Some(Progress {
                        downloaded: 0,
                        total: entry.size(),
                        verifying: false,
                    }),
                    cancel: Arc::clone(&cancel),
                    error: None,
                },
            );
        }
        ipc::changed(&self.app);
        let runtime = Arc::clone(self);
        std::thread::Builder::new()
            .name("model-download".into())
            .spawn(move || runtime.run_download(&entry, &cancel))
            .map_err(|error| format!("Could not start the download: {error}"))?;
        Ok(())
    }

    fn run_download(self: &Arc<Self>, entry: &ModelEntry, cancel: &AtomicBool) {
        let source = HttpSource::new(&format!("Spellbar/{}", env!("CARGO_PKG_VERSION")));
        let mut last = Instant::now();
        let id = entry.id.clone();
        let result = self.models.download(
            entry,
            &source,
            &hardware::free_space,
            &mut |progress| {
                if let Some(download) = lock(&self.downloads).get_mut(&id) {
                    download.progress = Some(progress);
                }
                if last.elapsed() >= PROGRESS_EVERY || progress.verifying {
                    last = Instant::now();
                    ipc::progress(&self.app, &id, progress);
                }
            },
            cancel,
        );
        let error = match result {
            Ok(()) => {
                log::info!("downloaded the model {id}");
                None
            }
            Err(spellbar_ai::models::DownloadError::Cancelled) => None,
            Err(error) => {
                log::warn!("the download of {id} failed: {error}");
                Some(error.to_string())
            }
        };
        if let Some(download) = lock(&self.downloads).get_mut(&id) {
            download.progress = None;
            download.error.clone_from(&error);
        }
        if error.is_none() && entry.chats() && self.settings().model.is_empty() {
            // The first model of a fresh install becomes the one in use without a choice.
            self.host.stop();
        }
        ipc::changed(&self.app);
    }

    /// Stops the download of `id`; what was downloaded is kept for the next try.
    pub fn cancel_download(&self, id: &str) {
        if let Some(download) = lock(&self.downloads).get(id) {
            download.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Deletes model `id`.
    pub fn delete(&self, id: &str) -> Result<(), String> {
        self.cancel_download(id);
        // The sidecar may have it mapped: stop it first (Windows refuses to delete it).
        if self.current_model().is_some_and(|model| model.id == id) {
            self.host.stop();
        }
        self.models
            .delete(id)
            .map_err(|error| format!("Could not delete the model: {error}"))?;
        lock(&self.downloads).remove(id);
        ipc::changed(&self.app);
        Ok(())
    }

    /// Fetches the manifest from the repository and uses it when it is valid.
    pub fn refresh_manifest(&self) -> Result<(), String> {
        if self.custom_manifest {
            return Err(format!(
                "{MANIFEST_ENV} is set: the manifest is not refreshed"
            ));
        }
        let source = HttpSource::new(&format!("Spellbar/{}", env!("CARGO_PKG_VERSION")));
        let text = source.fetch_text(manifest::REFRESH_URL, 1024 * 1024)?;
        let fresh = Manifest::parse(&text, &[manifest::RELEASES_PREFIX])
            .map_err(|error| error.to_string())?;
        if fresh.release < Manifest::pinned().release {
            return Err("The published manifest is older than this app's".into());
        }
        std::fs::create_dir_all(self.models.dir())
            .and_then(|()| std::fs::write(self.models.dir().join(CACHED_MANIFEST), &text))
            .map_err(|error| format!("Could not keep the manifest: {error}"))?;
        *self
            .manifest
            .write()
            .unwrap_or_else(PoisonError::into_inner) = fresh;
        ipc::changed(&self.app);
        Ok(())
    }
}

/// The runtime as the bar's [`Assistant`]; weak, so the bar's commands do not keep it alive.
struct RuntimeAssistant(std::sync::Weak<AiRuntime>);

impl Backend for RuntimeAssistant {
    fn generate(&self, request: Request, sink: Sink) -> Result<u64, String> {
        self.0
            .upgrade()
            .ok_or_else(|| "Spellbar is quitting".to_owned())?
            .generate(request, sink)
    }

    fn cancel(&self, call: u64) {
        if let Some(runtime) = self.0.upgrade() {
            runtime.cancel(call);
        }
    }
}

impl Assistant for RuntimeAssistant {
    fn model_name(&self, feature: &str, preset: Option<&str>) -> Option<String> {
        self.0.upgrade()?.model_name(feature, preset)
    }
}

/// Carries out what AI commands ask of the app.
struct DesktopHost {
    app: AppHandle,
    output: Arc<Output>,
}

impl AiCommandHost for DesktopHost {
    fn hide_bar(&self) {
        bar::hide(&self.app);
    }

    fn selection(&self) -> Option<String> {
        selected_text(Fallback::CopyShortcut)
            .inspect_err(|error| log::warn!("could not read the selected text: {error}"))
            .ok()
            .flatten()
    }

    fn clipboard_text(&self) -> Option<String> {
        Clipboard::new()
            .inspect_err(|error| log::warn!("could not open the clipboard: {error}"))
            .ok()?
            .read_text()
    }

    fn present(&self, view: Box<dyn ViewController>) {
        let state = self.app.state::<AppState>();
        let view = state.engine.views().open(view);
        bar::present(
            &self.app,
            PresentedView {
                view,
                icon: Icon::Glyph {
                    name: "sparkles".into(),
                },
            },
        );
    }

    fn paste(&self, text: &str) -> Result<(), String> {
        self.output.paste_text(text)
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        self.output.copy_text(text)
    }

    fn show_hud(&self, message: &str) {
        hud::show(&self.app, message);
    }

    fn show_failure(&self, message: &str) {
        hud::show_failure(&self.app, message);
    }

    fn open_chat(&self, messages: Vec<spellbar_ai::ipc::Message>, preset: Option<String>) {
        let app = self.app.clone();
        // Creating a window must not wait on the thread that runs the bar's action.
        std::thread::spawn(move || chat::open_with(&app, &messages, preset.as_deref()));
    }

    fn open_translator(&self, text: Option<String>, target: Option<String>) {
        let app = self.app.clone();
        // Reading the selection waits for the bar to hide: not on the bar action's thread.
        std::thread::spawn(move || translator::open_with(&app, text, target));
    }

    fn open_settings(&self) {
        let app = self.app.clone();
        std::thread::spawn(move || crate::settings::open(&app, Some("ai")));
    }
}

/// Sends `event` to every window.
fn emit_all<E: tauri_specta::Event + serde::Serialize + Clone>(app: &AppHandle, event: &E) {
    if let Err(error) = event.emit(app) {
        log::debug!("could not send an AI event: {error}");
    }
}

/// Sends `event` to the window `label`, if it is open.
fn emit_to<E: tauri_specta::Event + serde::Serialize + Clone>(
    app: &AppHandle,
    label: &str,
    event: &E,
) {
    if app.get_webview_window(label).is_some()
        && let Err(error) = event.emit_to(app, label)
    {
        log::debug!("could not send an AI event: {error}");
    }
}
