//! Plugins in root search (EXT-2, EXT-3, EXT-4): commands of the plugins the app loaded,
//! run in the plugin host, with every host API call checked by the capability broker.
//!
//! For now plugins come from development folders the user lists in `settings.toml`
//! (`[plugins] dev-folders`): a folder holding `glinto.json` is one plugin, any other folder
//! is searched one level deep for plugins. What a development plugin's manifest declares is
//! approved when it loads; revocations the user made stay.
//!
//! `view` and `no-view` commands appear in root search. A `no-view` command closes the bar
//! when it finishes, with the HUD or toast it asked for. A `view` command returns a list
//! ([`view`]) that opens in the bar; its actions run in the plugin. A folder whose plugin
//! cannot load appears as an item that lists the problems, so a developer sees them.

pub mod view;

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use glinto_broker::{Broker, Decision, GrantSource, Request};
use glinto_core::protocol::{DetailView, DropdownOption};
use glinto_core::{
    Accessory, ActionContext, ActionError, ActionOutcome, ActionSpec, ArgumentKind, ArgumentSpec,
    Icon, Item, ItemKind, Outcome, Provider, SectionKind, ToastStyle, View, ViewController,
};
use glinto_plugin::ipc::{
    ApiError, ApiErrorCode, Launch, Limits, RunError, RunErrorKind, RunOutcome,
};
use glinto_plugin::manifest::{
    API_VERSION, ArgumentType, ClipboardAccess, CommandMode, MANIFEST_FILE, Platform, Preference,
    PreferenceType,
};
use glinto_plugin::{
    ApiHandler, HostConfig, HostError, Package, PackageError, PluginHost, PluginId,
};
use serde_json::{Map, Value, json};

use self::view::{PluginList, RowAction, parse_list};

/// Provider ID; item IDs are `plugins:<plugin ID>/<command>`.
pub const PROVIDER_ID: &str = "plugins";

/// What plugins need from the app beyond the broker's checks.
pub trait PluginUi: Send + Sync {
    /// Shows a HUD message outside the bar (for calls outside a command run).
    fn show_hud(&self, message: &str);
    /// Shows a failure in the HUD.
    fn show_failure(&self, message: &str);
    /// Puts text on the clipboard.
    fn copy_text(&self, text: &str) -> Result<(), String>;
    /// The clipboard's text, if it holds text.
    fn read_text(&self) -> Result<Option<String>, String>;
    /// Opens a web or mail link.
    fn open_url(&self, url: &str) -> Result<(), String>;
    /// The plugin commands changed: root search should search again.
    fn plugins_changed(&self);
}

/// A plugin folder that could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadProblem {
    /// The folder.
    pub folder: PathBuf,
    /// The plugin's name if the manifest could be read that far, else the folder's name.
    pub name: String,
    /// Every problem, as `path: message`.
    pub problems: Vec<String>,
}

/// What a folder held.
#[derive(Debug, Clone)]
enum Entry {
    Ready(Arc<Package>),
    Problem(LoadProblem),
}

/// What a command asked the app to do while it ran: the outcome of its run or action.
#[derive(Debug, Default)]
struct Effects {
    command: String,
    hud: Option<String>,
    toast: Option<(ToastStyle, String)>,
    close: bool,
}

impl Effects {
    fn outcome(self, otherwise: ActionOutcome) -> ActionOutcome {
        if let Some(message) = self.hud {
            ActionOutcome::Hud { message }
        } else if let Some((style, message)) = self.toast {
            ActionOutcome::Toast { style, message }
        } else if self.close {
            ActionOutcome::Close
        } else {
            otherwise
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Carries out plugins' host API calls; the [`PluginHost`] calls it.
struct Api {
    packages: RwLock<HashMap<PluginId, Arc<Package>>>,
    broker: Arc<Broker>,
    ui: Arc<dyn PluginUi>,
    /// Effects of the runs and actions in progress, by plugin.
    running: Mutex<HashMap<PluginId, Effects>>,
    /// Root search items must be built again (a plugin was disabled).
    stale: AtomicBool,
}

impl Api {
    fn package(&self, plugin: &PluginId) -> Option<Arc<Package>> {
        self.packages
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(plugin)
            .cloned()
    }

    fn begin(&self, plugin: &PluginId, command: &str) {
        lock(&self.running).insert(
            plugin.clone(),
            Effects {
                command: command.to_owned(),
                ..Effects::default()
            },
        );
    }

    fn end(&self, plugin: &PluginId) -> Effects {
        lock(&self.running).remove(plugin).unwrap_or_default()
    }

    /// Records an effect of the run in progress; `false` when nothing runs.
    fn record(&self, plugin: &PluginId, effect: impl FnOnce(&mut Effects)) -> bool {
        match lock(&self.running).get_mut(plugin) {
            Some(effects) => {
                effect(effects);
                true
            }
            None => false,
        }
    }

    fn check(
        &self,
        plugin: &PluginId,
        package: &Package,
        request: &Request,
    ) -> Result<(), ApiError> {
        match self
            .broker
            .check(plugin, &package.manifest.capabilities, request)
        {
            Decision::Allowed => Ok(()),
            Decision::Denied(denial) => Err(ApiError::new(
                ApiErrorCode::PermissionDenied,
                denial.message(request),
            )),
        }
    }

    fn preferences(package: &Package, command: &str) -> Value {
        let manifest = &package.manifest;
        let command_preferences = manifest
            .command(command)
            .map(|command| command.preferences.as_slice())
            .unwrap_or_default();
        let values: Map<String, Value> = manifest
            .preferences
            .iter()
            .chain(command_preferences)
            .map(|preference| {
                (
                    preference.name.clone(),
                    preference.default.clone().unwrap_or(Value::Null),
                )
            })
            .collect();
        Value::Object(values)
    }
}

fn text_param(params: &Value, name: &str) -> Result<String, ApiError> {
    params
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            ApiError::new(
                ApiErrorCode::InvalidArgument,
                format!("{name} must be a string"),
            )
        })
}

impl ApiHandler for Api {
    fn call(&self, plugin: &PluginId, method: &str, params: Value) -> Result<Value, ApiError> {
        let Some(package) = self.package(plugin) else {
            return Err(ApiError::new(
                ApiErrorCode::Failed,
                "the plugin is not loaded",
            ));
        };
        match method {
            "showHud" => {
                let title = text_param(&params, "title")?;
                if !self.record(plugin, |effects| effects.hud = Some(title.clone())) {
                    self.ui.show_hud(&title);
                }
                Ok(Value::Null)
            }
            "showToast" => {
                let title = text_param(&params, "title")?;
                let style = match params.get("style").and_then(Value::as_str) {
                    None | Some("success") => ToastStyle::Success,
                    Some("failure") => ToastStyle::Failure,
                    Some(other) => {
                        return Err(ApiError::new(
                            ApiErrorCode::InvalidArgument,
                            format!("style {other:?} must be \"success\" or \"failure\""),
                        ));
                    }
                };
                if !self.record(plugin, |effects| {
                    effects.toast = Some((style, title.clone()));
                }) {
                    match style {
                        ToastStyle::Success => self.ui.show_hud(&title),
                        ToastStyle::Failure => self.ui.show_failure(&title),
                    }
                }
                Ok(Value::Null)
            }
            "closeBar" => {
                self.record(plugin, |effects| effects.close = true);
                Ok(Value::Null)
            }
            "clipboard.copy" => {
                let text = text_param(&params, "text")?;
                self.check(
                    plugin,
                    &package,
                    &Request::Clipboard(ClipboardAccess::Write),
                )?;
                self.ui
                    .copy_text(&text)
                    .map(|()| Value::Null)
                    .map_err(|message| ApiError::new(ApiErrorCode::Failed, message))
            }
            "clipboard.readText" => {
                self.check(plugin, &package, &Request::Clipboard(ClipboardAccess::Read))?;
                self.ui
                    .read_text()
                    .map(|text| text.map_or(Value::Null, Value::String))
                    .map_err(|message| ApiError::new(ApiErrorCode::Failed, message))
            }
            "preferences" => {
                let command = lock(&self.running)
                    .get(plugin)
                    .map(|effects| effects.command.clone())
                    .unwrap_or_default();
                Ok(Self::preferences(&package, &command))
            }
            "environment" => Ok(json!({
                "pluginId": plugin.as_str(),
                "pluginName": package.manifest.name,
                "pluginVersion": package.manifest.version.to_string(),
                "apiVersion": API_VERSION.to_string(),
                "platform": match Platform::current() {
                    Platform::Macos => "macos",
                    Platform::Windows => "windows",
                    Platform::Linux => "linux",
                },
                "isDevelopment": true,
            })),
            _ => Err(ApiError::new(
                ApiErrorCode::Unsupported,
                format!("{method} is not a host API of this Glinto version"),
            )),
        }
    }

    fn disabled(&self, plugin: &PluginId, reason: &str) {
        self.stale.store(true, Ordering::Release);
        self.ui.show_failure(&format!("{plugin}: {reason}"));
        self.ui.plugins_changed();
    }
}

struct Inner {
    host: PluginHost,
    api: Arc<Api>,
    folders: RwLock<Vec<PathBuf>>,
    entries: RwLock<Arc<[Entry]>>,
    items: RwLock<Arc<[Item]>>,
    limits: Limits,
}

/// The loaded plugins, their host and their root search items. Cheap to clone.
#[derive(Clone)]
pub struct Plugins {
    inner: Arc<Inner>,
}

impl fmt::Debug for Plugins {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plugins")
            .field("host", &self.inner.host)
            .finish_non_exhaustive()
    }
}

impl Plugins {
    /// Plugins run by the host `config` starts, checked by `broker`.
    pub fn new(config: HostConfig, broker: Arc<Broker>, ui: Arc<dyn PluginUi>) -> Self {
        let api = Arc::new(Api {
            packages: RwLock::default(),
            broker,
            ui,
            running: Mutex::default(),
            stale: AtomicBool::new(false),
        });
        let host = PluginHost::new(config, Arc::clone(&api) as Arc<dyn ApiHandler>);
        Self {
            inner: Arc::new(Inner {
                host,
                api,
                folders: RwLock::default(),
                entries: RwLock::new(Arc::from([])),
                items: RwLock::new(Arc::from([])),
                limits: Limits::default(),
            }),
        }
    }

    /// The provider for root search.
    pub fn provider(&self) -> PluginsProvider {
        PluginsProvider {
            plugins: self.clone(),
        }
    }

    /// Loads the plugins in `folders` (absolute), replacing the ones loaded before.
    pub fn load(&self, folders: &[PathBuf]) {
        folders.clone_into(
            &mut self
                .inner
                .folders
                .write()
                .unwrap_or_else(PoisonError::into_inner),
        );
        let mut entries = Vec::new();
        for folder in folders {
            if folder.join(MANIFEST_FILE).is_file() {
                entries.push(load_folder(folder));
            } else {
                match std::fs::read_dir(folder) {
                    Ok(children) => {
                        let mut found: Vec<PathBuf> = children
                            .filter_map(Result::ok)
                            .map(|child| child.path())
                            .filter(|path| path.join(MANIFEST_FILE).is_file())
                            .collect();
                        found.sort();
                        entries.extend(found.iter().map(|path| load_folder(path)));
                    }
                    Err(error) => entries.push(Entry::Problem(LoadProblem {
                        folder: folder.clone(),
                        name: folder_name(folder),
                        problems: vec![format!("cannot read the folder: {error}")],
                    })),
                }
            }
        }
        let mut packages = HashMap::new();
        for entry in &mut entries {
            let Entry::Ready(package) = entry else {
                continue;
            };
            let id = package.manifest.id.clone();
            if let Some(first) = packages
                .get(&id)
                .map(|first: &Arc<Package>| first.root.clone())
            {
                *entry = Entry::Problem(LoadProblem {
                    folder: package.root.clone(),
                    name: package.manifest.name.clone(),
                    problems: vec![format!(
                        "id: {id} is already loaded from {}",
                        first.display()
                    )],
                });
                continue;
            }
            if let Err(error) = self.inner.api.broker.approve(
                &id,
                package.manifest.capabilities.clone(),
                GrantSource::Development,
            ) {
                log::warn!("cannot record the capabilities of {id}: {error}");
            }
            packages.insert(id, Arc::clone(package));
        }
        let previous = std::mem::replace(
            &mut *self
                .inner
                .api
                .packages
                .write()
                .unwrap_or_else(PoisonError::into_inner),
            packages,
        );
        // Runtimes start over with the new code and manifests.
        for id in previous.keys() {
            self.inner.host.unload(id);
        }
        let ready = entries
            .iter()
            .filter(|entry| matches!(entry, Entry::Ready(_)))
            .count();
        log::info!(
            "plugins: {ready} loaded, {} with problems",
            entries.len() - ready
        );
        *self
            .inner
            .entries
            .write()
            .unwrap_or_else(PoisonError::into_inner) = entries.into();
        self.rebuild_items();
        self.inner.api.ui.plugins_changed();
    }

    /// Folders that could not be loaded.
    pub fn problems(&self) -> Vec<LoadProblem> {
        self.entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Problem(problem) => Some(problem.clone()),
                Entry::Ready(_) => None,
            })
            .collect()
    }

    /// The IDs of the loaded plugins.
    pub fn loaded(&self) -> Vec<PluginId> {
        self.entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Ready(package) => Some(package.manifest.id.clone()),
                Entry::Problem(_) => None,
            })
            .collect()
    }

    fn entries(&self) -> Arc<[Entry]> {
        Arc::clone(
            &self
                .inner
                .entries
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// Loads the same folders again, for a developer who changed a plugin.
    pub fn reload(&self) {
        let folders = self
            .inner
            .folders
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        self.load(&folders);
    }

    fn rebuild_items(&self) {
        let mut items: Vec<Item> = self
            .entries()
            .iter()
            .flat_map(|entry| match entry {
                Entry::Ready(package) => self.command_items(package),
                Entry::Problem(problem) => vec![problem_item(problem)],
            })
            .collect();
        let developing = !self
            .inner
            .folders
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty();
        if developing {
            items.push(
                Item::new(
                    glinto_core::ItemId::new(PROVIDER_ID, RELOAD),
                    "Reload Plugins",
                )
                .with_kind(ItemKind::Command)
                .with_icon(Icon::Glyph {
                    name: "blocks".into(),
                })
                .with_subtitle("Load the plugins in the development folders again")
                .with_keywords(["plugins", "development", "refresh"])
                .with_action(ActionSpec::new(RELOAD, "Reload Plugins")),
            );
        }
        *self
            .inner
            .items
            .write()
            .unwrap_or_else(PoisonError::into_inner) = items.into();
    }

    fn command_items(&self, package: &Package) -> Vec<Item> {
        let manifest = &package.manifest;
        let disabled = self.inner.host.disabled_reason(&manifest.id);
        manifest
            .commands
            .iter()
            .filter(|command| matches!(command.mode, CommandMode::View | CommandMode::NoView))
            .map(|command| {
                let icon = command
                    .icon
                    .as_ref()
                    .or(manifest.icon.as_ref())
                    .map_or_else(
                        || Icon::Glyph {
                            name: "blocks".into(),
                        },
                        |icon| Icon::Image {
                            path: package.asset(icon).to_string_lossy().into_owned(),
                        },
                    );
                let mut item = Item::new(
                    glinto_core::ItemId::new(
                        PROVIDER_ID,
                        &format!("{}/{}", manifest.id, command.name),
                    ),
                    command.title.clone(),
                )
                .with_kind(ItemKind::Command)
                .with_icon(icon)
                .with_subtitle(
                    disabled
                        .clone()
                        .or_else(|| command.subtitle.clone())
                        .unwrap_or_else(|| manifest.name.clone()),
                )
                .with_keywords(
                    command
                        .keywords
                        .iter()
                        .cloned()
                        .chain(std::iter::once(manifest.name.clone())),
                )
                .with_action(ActionSpec::new(
                    RUN,
                    if command.mode == CommandMode::View {
                        "Open Command"
                    } else {
                        "Run Command"
                    },
                ));
                item.arguments = command
                    .arguments
                    .iter()
                    .map(|argument| ArgumentSpec {
                        name: argument.name.clone(),
                        placeholder: if argument.placeholder.is_empty() {
                            argument.name.clone()
                        } else {
                            argument.placeholder.clone()
                        },
                        kind: match argument.kind {
                            ArgumentType::Text => ArgumentKind::Text,
                            ArgumentType::Password => ArgumentKind::Password,
                            ArgumentType::Dropdown => ArgumentKind::Dropdown {
                                options: argument
                                    .options
                                    .iter()
                                    .map(|option| DropdownOption::new(&option.value, &option.title))
                                    .collect(),
                            },
                        },
                        required: argument.required,
                    })
                    .collect();
                if disabled.is_some() {
                    item.accessories.push(Accessory::Tag {
                        text: "Disabled".into(),
                    });
                }
                item
            })
            .collect()
    }

    fn package(&self, plugin: &PluginId) -> Option<Arc<Package>> {
        self.inner.api.package(plugin)
    }

    fn run(&self, item: &Item, context: &ActionContext) -> Result<Outcome, ActionError> {
        let (plugin, command_name) = item
            .id
            .key()
            .split_once('/')
            .and_then(|(plugin, command)| Some((PluginId::parse(plugin).ok()?, command)))
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        let package = self
            .package(&plugin)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        let command = package
            .manifest
            .command(command_name)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        let name = &package.manifest.name;
        if let Some(missing) = package
            .manifest
            .preferences
            .iter()
            .chain(&command.preferences)
            .find(|preference| needs_value(preference))
        {
            return Ok(failure(format!(
                "{name} needs “{}” before it can run",
                missing.title
            )));
        }
        let source = match package.read_command(&command.name) {
            Ok(source) => source,
            Err(error) => return Ok(failure(format!("{name}: {error}"))),
        };
        let mut arguments = Map::new();
        for (spec, value) in command.arguments.iter().zip(&context.arguments) {
            if !value.is_empty() {
                arguments.insert(spec.name.clone(), Value::String(value.clone()));
            }
        }
        let api = &self.inner.api;
        api.begin(&plugin, &command.name);
        let result = self.inner.host.run(
            &plugin,
            &command.name,
            command.mode,
            source,
            self.inner.limits,
            Launch { arguments },
        );
        let effects = api.end(&plugin);
        match result {
            Ok(RunOutcome::Done) => Ok(effects.outcome(ActionOutcome::Close).into()),
            Ok(RunOutcome::View { view, content }) => match parse_list(&content, &package.root) {
                Ok(list) => Ok(Outcome::Push(Box::new(PluginListView {
                    plugins: self.clone(),
                    plugin,
                    command: command.name.clone(),
                    title: command.title.clone(),
                    view,
                    list,
                }))),
                Err(error) => {
                    self.inner.host.release(&plugin, view);
                    log::warn!("plugin {plugin} returned a view with a problem: {error}");
                    Ok(failure(format!(
                        "{name} returned a view with a problem: {error}"
                    )))
                }
            },
            Ok(RunOutcome::Failed { error }) => Ok(self.failed(&plugin, name, &error)),
            Err(error) => Ok(self.host_failed(name, &error)),
        }
    }

    fn failed(&self, plugin: &PluginId, name: &str, error: &RunError) -> Outcome {
        log::warn!(
            "plugin {plugin} failed ({:?}): {}",
            error.kind,
            error.message
        );
        let first_line = error.message.lines().next().unwrap_or_default();
        let message = match error.kind {
            RunErrorKind::Interrupted | RunErrorKind::TimedOut => {
                format!("{name} took too long and was stopped")
            }
            RunErrorKind::OutOfMemory => format!("{name} used too much memory and was stopped"),
            RunErrorKind::StackOverflow
            | RunErrorKind::Exception
            | RunErrorKind::InvalidModule
            | RunErrorKind::Unknown => format!("{name} failed: {first_line}"),
        };
        // A disabled plugin shows its reason in root search.
        if self.inner.api.stale.swap(false, Ordering::AcqRel) {
            self.rebuild_items();
        }
        failure(message)
    }

    fn host_failed(&self, name: &str, error: &HostError) -> Outcome {
        log::warn!("plugin {name}: {error}");
        if self.inner.api.stale.swap(false, Ordering::AcqRel) {
            self.rebuild_items();
        }
        failure(match error {
            HostError::Disabled(reason) => format!("{name}: {reason}"),
            HostError::Crashed => format!("{name} stopped the plugin host; it restarts on its own"),
            HostError::Unresponsive => format!("{name} stopped responding and was stopped"),
            HostError::Unavailable(reason) => format!("Plugins are not available: {reason}"),
        })
    }
}

/// A required preference without a value. Values set by the user come with the extensions
/// settings; until then only defaults count.
fn needs_value(preference: &Preference) -> bool {
    preference.required
        && preference.default.is_none()
        && preference.kind != PreferenceType::Checkbox
}

fn failure(message: String) -> Outcome {
    ActionOutcome::Toast {
        style: ToastStyle::Failure,
        message,
    }
    .into()
}

fn folder_name(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || folder.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn load_folder(folder: &Path) -> Entry {
    let problem = |problems: Vec<String>| {
        Entry::Problem(LoadProblem {
            folder: folder.to_path_buf(),
            name: folder_name(folder),
            problems,
        })
    };
    match Package::load(folder) {
        Ok(package) => {
            let manifest = &package.manifest;
            if !manifest.supports_api() {
                return problem(vec![format!(
                    "engine: needs plugin API {}, this Glinto provides {API_VERSION}",
                    manifest.engine
                )]);
            }
            if !manifest.supports_current_platform() {
                return problem(vec![
                    "platforms: does not support this operating system".into(),
                ]);
            }
            Entry::Ready(Arc::new(package))
        }
        Err(PackageError::Manifest(errors)) => {
            problem(errors.0.iter().map(ToString::to_string).collect())
        }
        Err(error @ PackageError::Io { .. }) => problem(vec![error.to_string()]),
    }
}

const RUN: &str = "run";
const SHOW_PROBLEMS: &str = "problems";
const RELOAD: &str = "reload";

fn problem_item(problem: &LoadProblem) -> Item {
    let key = format!("problem/{}", problem.folder.display());
    let mut item = Item::new(
        glinto_core::ItemId::new(PROVIDER_ID, &key),
        problem.name.clone(),
    )
    .with_kind(ItemKind::Command)
    .with_icon(Icon::Glyph {
        name: "blocks".into(),
    })
    .with_subtitle(format!(
        "Plugin cannot load: {}",
        problem.problems.first().map_or("", String::as_str)
    ))
    .with_keywords(["plugin"])
    .with_action(ActionSpec::new(SHOW_PROBLEMS, "Show Problems"));
    item.accessories.push(Accessory::Tag {
        text: "Invalid".into(),
    });
    item.payload = Some(Arc::from(problem.folder.to_string_lossy().as_ref()));
    item
}

/// Root search items of plugin commands and plugin folders with problems.
#[derive(Debug)]
pub struct PluginsProvider {
    plugins: Plugins,
}

impl Provider for PluginsProvider {
    fn id(&self) -> &str {
        PROVIDER_ID
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        let inner = &self.plugins.inner;
        if inner.api.stale.swap(false, Ordering::AcqRel) {
            self.plugins.rebuild_items();
        }
        Arc::clone(&inner.items.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        match action_id {
            RUN => self.plugins.run(item, context),
            RELOAD => {
                self.plugins.reload();
                let loaded = self.plugins.loaded().len();
                let problems = self.plugins.problems().len();
                let mut message = match loaded {
                    1 => "1 plugin loaded".to_owned(),
                    count => format!("{count} plugins loaded"),
                };
                if problems > 0 {
                    message = format!("{message}, {problems} with problems");
                }
                Ok(ActionOutcome::Hud { message }.into())
            }
            SHOW_PROBLEMS => {
                let folder = item.payload.as_deref().unwrap_or_default();
                let problem = self
                    .plugins
                    .problems()
                    .into_iter()
                    .find(|problem| problem.folder.to_string_lossy() == folder)
                    .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
                Ok(Outcome::Push(Box::new(ProblemsView { problem })))
            }
            _ => Err(ActionError::Unsupported {
                item: item.id.to_string(),
                action: action_id.to_owned(),
            }),
        }
    }
}

/// The list a `view` command returned. Closing it lets the plugin forget its handlers.
struct PluginListView {
    plugins: Plugins,
    plugin: PluginId,
    command: String,
    title: String,
    view: u64,
    list: PluginList,
}

impl ViewController for PluginListView {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn render(&mut self, _query: &str) -> View {
        self.list.view.clone().into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let target = self
            .list
            .actions
            .get(&(item_id.to_owned(), action_id.to_owned()))
            .cloned()
            .ok_or_else(|| ActionError::Unsupported {
                item: item_id.to_owned(),
                action: action_id.to_owned(),
            })?;
        match target {
            RowAction::Copy(text) => Ok(ActionOutcome::CopyText { text }.into()),
            RowAction::Open(url) => match self.plugins.inner.api.ui.open_url(&url) {
                Ok(()) => Ok(ActionOutcome::Close.into()),
                Err(message) => Ok(failure(message)),
            },
            RowAction::Handler(handler) => {
                let inner = &self.plugins.inner;
                let name = self.plugins.package(&self.plugin).map_or_else(
                    || self.plugin.to_string(),
                    |package| package.manifest.name.clone(),
                );
                inner.api.begin(&self.plugin, &self.command);
                let result = inner.host.action(
                    &self.plugin,
                    self.view,
                    handler,
                    Vec::new(),
                    inner.limits.timeout_ms,
                );
                let effects = inner.api.end(&self.plugin);
                match result {
                    Ok(RunOutcome::Failed { error }) => {
                        Ok(self.plugins.failed(&self.plugin, &name, &error))
                    }
                    Ok(_) => Ok(effects.outcome(ActionOutcome::KeepOpen).into()),
                    Err(error) => Ok(self.plugins.host_failed(&name, &error)),
                }
            }
        }
    }
}

impl Drop for PluginListView {
    fn drop(&mut self) {
        self.plugins.inner.host.release(&self.plugin, self.view);
    }
}

/// Why a plugin folder could not be loaded.
struct ProblemsView {
    problem: LoadProblem,
}

impl ViewController for ProblemsView {
    fn title(&self) -> String {
        format!("{} Problems", self.problem.name)
    }

    fn render(&mut self, _query: &str) -> View {
        let mut markdown = format!(
            "# {} cannot load\n\n`{}`\n\n",
            self.problem.name,
            self.problem.folder.display()
        );
        for problem in &self.problem.problems {
            markdown.push_str("- ");
            markdown.push_str(&problem.replace('\n', " "));
            markdown.push('\n');
        }
        markdown.push_str("\nFix the folder's `");
        markdown.push_str(MANIFEST_FILE);
        markdown.push_str("`, then run Reload Plugins.");
        DetailView {
            markdown,
            ..DetailView::default()
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        Err(ActionError::Unsupported {
            item: item_id.to_owned(),
            action: action_id.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests;
