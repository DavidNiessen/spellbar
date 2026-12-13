//! The host APIs plugins call (`@spellbar/api`), carried out in the app. Every call that
//! reaches beyond the plugin goes through the capability broker; a capability the manifest
//! declares but the user has not decided on yet is asked about in the bar on first use.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use base64::Engine as _;
use serde_json::{Map, Value, json};
use spellbar_broker::{Broker, Decision, Denial, Request};
use spellbar_core::ToastStyle;
use spellbar_core::protocol::FormErrors;
use spellbar_plugin::ipc::{ApiError, ApiErrorCode};
use spellbar_plugin::manifest::{API_VERSION, ClipboardAccess, Platform};
use spellbar_plugin::{ApiHandler, Package, PluginId};

use super::controller::{ViewKind, ViewState};
use super::preferences::PreferenceStore;
use super::storage::KeyValues;
use super::{HttpRequest, PluginLog, PluginUi, Question, QuestionChoice, canonical, lock};

/// What a user-initiated run or action asked the app to do: its outcome.
#[derive(Debug, Default)]
pub(super) struct Effects {
    pub command: String,
    /// A scheduled run: no UI.
    pub background: bool,
    pub hud: Option<String>,
    pub toast: Option<(ToastStyle, String)>,
    pub close: bool,
    pub pop: bool,
    pub push: Option<u64>,
    pub reject: Option<FormErrors>,
    pub paste: Option<String>,
    pub launch: Option<(String, Map<String, Value>)>,
}

/// Carries out plugins' host API calls; the plugin host calls it.
pub(super) struct Api {
    pub packages: RwLock<HashMap<PluginId, Arc<Package>>>,
    pub broker: Arc<Broker>,
    pub ui: Arc<dyn PluginUi>,
    /// Effects of the runs and actions in progress, by plugin, the latest last.
    pub running: Mutex<HashMap<PluginId, Vec<Effects>>>,
    /// Root search items must be built again.
    pub stale: AtomicBool,
    /// Views the app shows, by plugin and view number.
    pub views: Mutex<HashMap<(PluginId, u64), Arc<ViewState>>>,
    pub storage: KeyValues,
    pub cache: KeyValues,
    pub preferences: Arc<PreferenceStore>,
    /// Subtitles commands set with `updateCommandMetadata`.
    pub subtitles: RwLock<HashMap<(PluginId, String), String>>,
    /// One permission question at a time.
    pub asking: Mutex<()>,
    /// Development sessions that receive what plugins log.
    pub listeners: Mutex<Vec<LogListener>>,
    /// Told when a plugin renders a mounted widget again.
    pub widget_rendered: RwLock<Option<WidgetRendered>>,
    /// Readings for `system.stats`.
    pub system: super::system::SystemStats,
    /// Open WebSocket connections.
    pub sockets: super::streams::Sockets,
    /// AI answers on their way.
    pub answers: super::ai::Answers,
    /// Sign-ins.
    pub oauth: super::oauth::OAuth,
}

/// Called with the plugin and view of a widget the plugin rendered again.
pub(super) type WidgetRendered = Box<dyn Fn(&PluginId, u64) + Send + Sync>;

/// Receives what the plugin in one folder logs.
pub(super) struct LogListener {
    pub id: u64,
    /// The plugin's folder, canonical.
    pub folder: PathBuf,
    pub sender: std::sync::mpsc::Sender<PluginLog>,
}

/// What the user answered to a permission question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// Allow this request only.
    Once,
    /// Allow the capability from now on.
    Always,
    /// Refuse, and keep refusing until the user changes it in the settings.
    Deny,
}

/// The question asked the first time a plugin uses a capability.
pub fn permission_question(plugin: &str, request: &Request) -> Question {
    let what = match request {
        Request::Clipboard(ClipboardAccess::Write) => "change the clipboard".to_owned(),
        Request::Clipboard(ClipboardAccess::Read) => "read the clipboard".to_owned(),
        Request::ClipboardHistory => "read your clipboard history".to_owned(),
        Request::Network { .. } => format!("connect to {}", request.detail()),
        Request::FsRead(path) => format!("read {}", path.display()),
        Request::FsWrite(path) => format!("change {}", path.display()),
        Request::Selection => "read the text you selected".to_owned(),
        Request::Shell { cmd, .. } => format!("run {cmd}"),
        Request::Apps => "list your applications".to_owned(),
        Request::Windows => "see and move your windows".to_owned(),
        Request::Notifications => "show notifications".to_owned(),
        Request::SystemStats => "see how busy your computer is".to_owned(),
        Request::Ai | Request::AiTools => "use the on-device model".to_owned(),
        Request::OAuth { provider } => format!("sign in with {provider}"),
    };
    Question {
        title: format!("Allow “{plugin}” to {what}?"),
        message: Some(format!(
            "The plugin declares the {} capability and uses it for the first time. You can \
             change your answer in Settings › Extensions.",
            request.capability()
        )),
        choices: vec![
            QuestionChoice::new("deny", "Don't Allow", true),
            QuestionChoice::new("always", "Always Allow", false),
            // The bar's default: allowing once is the least that lets the command go on.
            QuestionChoice::new("once", "Allow Once", false),
        ],
    }
}

/// Reads an answer; a dismissed question allows nothing but is not remembered.
pub fn permission_answer(choice: Option<&str>) -> Option<Permission> {
    match choice {
        Some("once") => Some(Permission::Once),
        Some("always") => Some(Permission::Always),
        Some("deny") => Some(Permission::Deny),
        _ => None,
    }
}

pub(super) fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ApiErrorCode::InvalidArgument, message)
}

pub(super) fn failed(message: impl Into<String>) -> ApiError {
    ApiError::new(ApiErrorCode::Failed, message)
}

pub(super) fn text_param(params: &Value, name: &str) -> Result<String, ApiError> {
    params
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| invalid(format!("{name} must be a string")))
}

/// What the plugin gets for a decision: nothing, or a `PermissionDenied` error.
pub(super) fn permission_result(decision: Decision, request: &Request) -> Result<(), ApiError> {
    match decision {
        Decision::Allowed => Ok(()),
        Decision::Denied(denial) => Err(ApiError::new(
            ApiErrorCode::PermissionDenied,
            denial.message(request),
        )),
    }
}

/// Web and mail links.
pub(super) fn is_web_link(target: &str) -> bool {
    let lower = target.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
}

impl Api {
    /// Hands a line a plugin logged to the development sessions of its folder.
    pub fn emit_log(&self, plugin: &PluginId, level: &str, message: &str) {
        let listeners = lock(&self.listeners);
        if listeners.is_empty() {
            return;
        }
        let Some(package) = self.package(plugin) else {
            return;
        };
        let folder = canonical(&package.root);
        for listener in listeners
            .iter()
            .filter(|listener| listener.folder == folder)
        {
            // A session that ended stops listening when it is dropped.
            let _ = listener.sender.send(PluginLog {
                plugin: plugin.to_string(),
                level: level.to_owned(),
                message: message.to_owned(),
            });
        }
    }

    pub fn package(&self, plugin: &PluginId) -> Option<Arc<Package>> {
        self.packages
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(plugin)
            .cloned()
    }

    pub fn begin(&self, plugin: &PluginId, command: &str, background: bool) {
        lock(&self.running)
            .entry(plugin.clone())
            .or_default()
            .push(Effects {
                command: command.to_owned(),
                background,
                ..Effects::default()
            });
    }

    pub fn end(&self, plugin: &PluginId) -> Effects {
        let mut running = lock(&self.running);
        let effects = running
            .get_mut(plugin)
            .and_then(Vec::pop)
            .unwrap_or_default();
        if running.get(plugin).is_some_and(Vec::is_empty) {
            running.remove(plugin);
        }
        effects
    }

    /// Records an effect of the latest run in progress; `false` when nothing runs.
    fn record(&self, plugin: &PluginId, effect: impl FnOnce(&mut Effects)) -> bool {
        match lock(&self.running)
            .get_mut(plugin)
            .and_then(|stack| stack.last_mut())
        {
            Some(effects) => {
                effect(effects);
                true
            }
            None => false,
        }
    }

    /// The command running for `plugin`, and whether the user started it.
    pub(super) fn current(&self, plugin: &PluginId) -> Option<(String, bool)> {
        lock(&self.running)
            .get(plugin)
            .and_then(|stack| stack.last())
            .map(|effects| (effects.command.clone(), !effects.background))
    }

    /// Whether `plugin` shows a view in the bar, which the user opened.
    pub(super) fn shows_bar_view(&self, plugin: &PluginId) -> bool {
        lock(&self.views)
            .iter()
            .any(|((owner, _), state)| owner == plugin && state.kind == ViewKind::Bar)
    }

    /// Checks a request, asking the user the first time a declared capability is used, and
    /// records the decision in the audit log.
    pub fn check(
        &self,
        plugin: &PluginId,
        package: &Package,
        request: &Request,
    ) -> Result<(), ApiError> {
        let decision = self.authorize(plugin, package, request);
        self.broker
            .record(&Broker::entry(plugin, request, decision));
        permission_result(decision, request)
    }

    /// Decides a request like [`check`](Self::check), asking the user if needed, without
    /// recording it: the caller records what came of it.
    pub(super) fn authorize(
        &self,
        plugin: &PluginId,
        package: &Package,
        request: &Request,
    ) -> Decision {
        let declared = &package.manifest.capabilities;
        match self.broker.decide(plugin, declared, request) {
            Decision::Denied(Denial::NotApproved) => {}
            decided => return decided,
        }
        // Only a command the user started, or a view of it in the bar, may ask: scheduled
        // runs and widgets are refused.
        let user = match self.current(plugin) {
            Some((_, user)) => user,
            None => self.shows_bar_view(plugin),
        };
        if !user {
            return Decision::Denied(Denial::NotApproved);
        }
        let _one_at_a_time = lock(&self.asking);
        // Another call may have asked meanwhile.
        match self.broker.decide(plugin, declared, request) {
            Decision::Denied(Denial::NotApproved) => {}
            decided => return decided,
        }
        let question = permission_question(&package.manifest.name, request);
        let answer = permission_answer(self.ui.ask(&question).as_deref());
        let key = request.capability();
        let stored = match answer {
            Some(Permission::Always) => self.broker.approve_key(plugin, declared, key),
            Some(Permission::Deny) => self.broker.revoke(plugin, key),
            Some(Permission::Once) | None => Ok(()),
        };
        if let Err(error) = stored {
            log::warn!("cannot record the answer for {plugin}: {error}");
        }
        match answer {
            Some(Permission::Once | Permission::Always) => Decision::Allowed,
            Some(Permission::Deny) => Decision::Denied(Denial::Revoked),
            None => Decision::Denied(Denial::NotApproved),
        }
    }

    fn toast(&self, plugin: &PluginId, params: &Value) -> Result<Value, ApiError> {
        let title = text_param(params, "title")?;
        let message = params.get("message").and_then(Value::as_str);
        let text = match message {
            Some(message) if !message.is_empty() => format!("{title}: {message}"),
            _ => title,
        };
        let style = match params.get("style").and_then(Value::as_str) {
            // An animated toast shows its text until it is updated.
            None | Some("success" | "animated") => ToastStyle::Success,
            Some("failure") => ToastStyle::Failure,
            Some(other) => {
                return Err(invalid(format!(
                    "style {other:?} must be \"animated\", \"success\" or \"failure\""
                )));
            }
        };
        let in_call = self.record(plugin, |effects| {
            if !effects.background {
                effects.toast = Some((style, text.clone()));
            }
        });
        if !in_call && !self.toast_in_view(plugin, Some((style, &text))) {
            self.ui.show_toast(style, &text);
        }
        Ok(Value::Null)
    }

    /// Shows a toast that comes after the action that showed it returned (a toast updated
    /// when work finishes) with the plugin's view, the newest first, while the bar shows it.
    /// `false` when no view of the plugin could show it.
    fn toast_in_view(&self, plugin: &PluginId, toast: Option<(ToastStyle, &str)>) -> bool {
        let mut views: Vec<(u64, Arc<ViewState>)> = lock(&self.views)
            .iter()
            .filter(|((owner, _), state)| owner == plugin && state.kind == ViewKind::Bar)
            .map(|((_, view), state)| (*view, Arc::clone(state)))
            .collect();
        views.sort_by_key(|(view, _)| std::cmp::Reverse(*view));
        views.iter().any(|(_, state)| state.toast(toast))
    }

    pub fn open(
        &self,
        plugin: &PluginId,
        package: &Package,
        target: &str,
        reveal: bool,
    ) -> Result<Value, ApiError> {
        if !reveal && is_web_link(target) {
            return self
                .ui
                .open_url(target)
                .map(|()| Value::Null)
                .map_err(failed);
        }
        let path = expand(target)
            .ok_or_else(|| invalid(format!("{target:?} must be a link or an absolute path")))?;
        self.check(plugin, package, &Request::FsRead(path.clone()))?;
        let result = if reveal {
            self.ui.reveal_path(&path)
        } else {
            self.ui.open_path(&path)
        };
        result.map(|()| Value::Null).map_err(failed)
    }

    /// A web request: checked like any other, and recorded with its method, status and the
    /// size of the answer once it is known. Never the bodies.
    fn fetch(
        &self,
        plugin: &PluginId,
        package: &Package,
        params: &Value,
    ) -> Result<Value, ApiError> {
        let url = text_param(params, "url")?;
        let (host, port) = url_host(&url)
            .ok_or_else(|| invalid(format!("{url:?} must be an http or https URL")))?;
        let method = params
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("GET")
            .to_ascii_uppercase();
        if method.is_empty() || method.len() > 16 || !method.bytes().all(|b| b.is_ascii_uppercase())
        {
            return Err(invalid(format!("{method:?} is not an HTTP method")));
        }
        let headers = params
            .get("headers")
            .and_then(Value::as_array)
            .map(|pairs| {
                pairs
                    .iter()
                    .filter_map(|pair| {
                        Some((
                            pair.get(0)?.as_str()?.to_owned(),
                            pair.get(1)?.as_str()?.to_owned(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let body = match params.get("body").and_then(Value::as_str) {
            Some(body) => Some(
                base64::engine::general_purpose::STANDARD
                    .decode(body)
                    .map_err(|_| invalid("body must be base64"))?,
            ),
            None => None,
        };
        let request = Request::Network { host, port };
        let decision = self.authorize(plugin, package, &request);
        let mut entry = Broker::entry(plugin, &request, decision);
        entry.method = Some(method.clone());
        if decision != Decision::Allowed {
            self.broker.record(&entry);
            return permission_result(decision, &request).map(|()| Value::Null);
        }
        let result = self.ui.fetch(&HttpRequest {
            url,
            method,
            headers,
            body,
        });
        match &result {
            Ok(response) => {
                entry.status = Some(response.status);
                entry.bytes = Some(response.body.len() as u64);
            }
            Err(error) => entry.error = Some(error.chars().take(200).collect()),
        }
        self.broker.record(&entry);
        let response = result.map_err(failed)?;
        Ok(json!({
            "url": response.url,
            "status": response.status,
            "statusText": response.status_text,
            "headers": response.headers.iter().map(|(name, value)| [name, value]).collect::<Vec<_>>(),
            "body": base64::engine::general_purpose::STANDARD.encode(&response.body),
        }))
    }

    fn storage_call(
        &self,
        plugin: &PluginId,
        method: &str,
        params: &Value,
    ) -> Result<Value, ApiError> {
        let key = || text_param(params, "key");
        let io = |error: std::io::Error| failed(error.to_string());
        match method {
            "storage.get" => Ok(self.storage.get(plugin, &key()?).unwrap_or(Value::Null)),
            "storage.set" => {
                let value = params.get("value").cloned().unwrap_or(Value::Null);
                if !matches!(value, Value::String(_) | Value::Number(_) | Value::Bool(_)) {
                    return Err(invalid("value must be a string, number or boolean"));
                }
                self.storage
                    .set(plugin, &key()?, value)
                    .map(|()| Value::Null)
                    .map_err(io)
            }
            "storage.remove" => self
                .storage
                .remove(plugin, &key()?)
                .map(|()| Value::Null)
                .map_err(io),
            "storage.all" => Ok(Value::Object(
                self.storage.all(plugin).into_iter().collect(),
            )),
            "storage.clear" => self
                .storage
                .clear(plugin, "")
                .map(|()| Value::Null)
                .map_err(io),
            "cache.get" => Ok(self.cache.get(plugin, &key()?).unwrap_or(Value::Null)),
            "cache.set" => self
                .cache
                .set(plugin, &key()?, Value::String(text_param(params, "value")?))
                .map(|()| Value::Null)
                .map_err(io),
            "cache.remove" => self
                .cache
                .remove(plugin, &key()?)
                .map(|()| Value::Null)
                .map_err(io),
            _ => self
                .cache
                .clear(
                    plugin,
                    params.get("prefix").and_then(Value::as_str).unwrap_or(""),
                )
                .map(|()| Value::Null)
                .map_err(io),
        }
    }

    fn push(
        &self,
        plugin: &PluginId,
        package: &Package,
        params: &Value,
    ) -> Result<Value, ApiError> {
        let view = params
            .get("view")
            .and_then(Value::as_u64)
            .ok_or_else(|| invalid("view must be a number"))?;
        let content: Value = serde_json::from_str(&text_param(params, "content")?)
            .map_err(|error| invalid(format!("content is not a view: {error}")))?;
        let mut pushed = false;
        self.record(plugin, |effects| {
            if !effects.background && effects.push.is_none() {
                effects.push = Some(view);
                pushed = true;
            }
        });
        if !pushed {
            return Err(failed(
                "views can only be pushed while an action of the plugin runs",
            ));
        }
        lock(&self.views).insert(
            (plugin.clone(), view),
            Arc::new(ViewState::new(content, ViewKind::Bar, package.root.clone())),
        );
        Ok(Value::Null)
    }
}

/// `~/…` and absolute paths; anything else is refused.
fn expand(target: &str) -> Option<PathBuf> {
    let target = target.strip_prefix("file://").unwrap_or(target);
    let path = match target.strip_prefix("~/") {
        Some(rest) => std::env::home_dir()?.join(rest),
        None => PathBuf::from(target),
    };
    (path.is_absolute()
        && !path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir)))
    .then_some(path)
}

/// The host and port of an http(s) URL.
pub(super) fn url_host(url: &str) -> Option<(String, Option<u16>)> {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !host.ends_with(']') || authority.starts_with('[') => {
            (host, Some(port.parse().ok()?))
        }
        _ => (authority, None),
    };
    (!host.is_empty()).then(|| (host.to_owned(), port))
}

impl ApiHandler for Api {
    #[expect(clippy::too_many_lines, reason = "one match arm per host API")]
    fn call(&self, plugin: &PluginId, method: &str, params: Value) -> Result<Value, ApiError> {
        let Some(package) = self.package(plugin) else {
            return Err(failed("the plugin is not loaded"));
        };
        match method {
            "showHud" => {
                let title = text_param(&params, "title")?;
                if !self.record(plugin, |effects| {
                    if !effects.background {
                        effects.hud = Some(title.clone());
                    }
                }) {
                    self.ui.show_hud(&title);
                }
                Ok(Value::Null)
            }
            "showToast" => self.toast(plugin, &params),
            "hideToast" => {
                // Inside a call the toast is not shown yet; outside, the bar may show it.
                if !self.record(plugin, |effects| effects.toast = None) {
                    self.toast_in_view(plugin, None);
                }
                Ok(Value::Null)
            }
            "closeBar" | "popToRoot" => {
                self.record(plugin, |effects| effects.close = true);
                Ok(Value::Null)
            }
            "confirmAlert" => {
                if !self.current(plugin).is_some_and(|(_, user)| user) {
                    return Ok(Value::Bool(false));
                }
                let destructive = params
                    .get("destructive")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let question = Question {
                    title: text_param(&params, "title")?,
                    message: params
                        .get("message")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    choices: vec![
                        QuestionChoice::new("cancel", "Cancel", false),
                        QuestionChoice::new(
                            "confirm",
                            params
                                .get("confirmTitle")
                                .and_then(Value::as_str)
                                .unwrap_or("OK"),
                            destructive,
                        ),
                    ],
                };
                Ok(Value::Bool(
                    self.ui.ask(&question).as_deref() == Some("confirm"),
                ))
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
                    .map_err(failed)
            }
            "clipboard.paste" => {
                let text = text_param(&params, "text")?;
                self.check(
                    plugin,
                    &package,
                    &Request::Clipboard(ClipboardAccess::Write),
                )?;
                let mut pasted = false;
                self.record(plugin, |effects| {
                    if !effects.background {
                        effects.paste = Some(text.clone());
                        pasted = true;
                    }
                });
                if pasted {
                    Ok(Value::Null)
                } else {
                    Err(ApiError::new(
                        ApiErrorCode::Unsupported,
                        "paste only works while an action runs",
                    ))
                }
            }
            "clipboard.readText" => {
                self.check(plugin, &package, &Request::Clipboard(ClipboardAccess::Read))?;
                self.ui
                    .read_text()
                    .map(|text| text.map_or(Value::Null, Value::String))
                    .map_err(failed)
            }
            "selection.text" => {
                self.check(plugin, &package, &Request::Selection)?;
                self.ui
                    .selected_text()
                    .map(|text| text.map_or(Value::Null, Value::String))
                    .map_err(failed)
            }
            "system.stats" => {
                self.check(plugin, &package, &Request::SystemStats)?;
                self.system.sample().map_err(failed)
            }
            "open" => self.open(plugin, &package, &text_param(&params, "target")?, false),
            "reveal" => self.open(plugin, &package, &text_param(&params, "path")?, true),
            "fetch" => self.fetch(plugin, &package, &params),
            _ if method.starts_with("websocket.") => {
                self.websocket(plugin, &package, method, &params)
            }
            _ if method.starts_with("oauth.") => self.oauth_call(plugin, &package, method, &params),
            _ if method.starts_with("ai.") => self.ai_call(plugin, &package, method, &params),
            "launchCommand" => {
                let name = text_param(&params, "name")?;
                if package.manifest.command(&name).is_none() {
                    return Err(invalid(format!("{name:?} is not a command of this plugin")));
                }
                let arguments = params
                    .get("arguments")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                if self.record(plugin, |effects| {
                    effects.launch = Some((name.clone(), arguments.clone()));
                }) {
                    Ok(Value::Null)
                } else {
                    Err(failed(
                        "commands can only be launched while the plugin runs",
                    ))
                }
            }
            "updateCommandMetadata" => {
                let Some((command, _)) = self.current(plugin) else {
                    return Err(failed("no command of the plugin is running"));
                };
                let mut subtitles = self
                    .subtitles
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                match params.get("subtitle").and_then(Value::as_str) {
                    Some(subtitle) => subtitles.insert(
                        (plugin.clone(), command),
                        subtitle.chars().take(200).collect(),
                    ),
                    None => subtitles.remove(&(plugin.clone(), command)),
                };
                drop(subtitles);
                self.stale.store(true, Ordering::Release);
                self.ui.plugins_changed();
                Ok(Value::Null)
            }
            "preferences" => {
                let command = self.current(plugin).map(|(command, _)| command);
                Ok(self.preferences.values(&package, command.as_deref()))
            }
            "environment" => {
                let (command, user) = self.current(plugin).unwrap_or_default();
                let mode = if command.starts_with(super::widgets::RUN_PREFIX) {
                    "widget"
                } else {
                    package
                        .manifest
                        .command(&command)
                        .map_or("", |command| command.mode.as_str())
                };
                Ok(json!({
                    "pluginId": plugin.as_str(),
                    "pluginName": package.manifest.name,
                    "pluginVersion": package.manifest.version.to_string(),
                    "commandName": command,
                    "commandMode": mode,
                    "launchType": if user { "userInitiated" } else { "background" },
                    "apiVersion": API_VERSION.to_string(),
                    "platform": match Platform::current() {
                        Platform::Macos => "macos",
                        Platform::Windows => "windows",
                        Platform::Linux => "linux",
                    },
                    "isDevelopment": true,
                }))
            }
            "navigation.push" => self.push(plugin, &package, &params),
            "navigation.pop" => {
                self.record(plugin, |effects| effects.pop = true);
                Ok(Value::Null)
            }
            "form.reject" => {
                let mut errors = FormErrors::new();
                if let Some(message) = params.get("message").and_then(Value::as_str) {
                    errors = errors.with_message(message);
                }
                if let Some(fields) = params.get("errors").and_then(Value::as_object) {
                    for (field, message) in fields {
                        errors =
                            errors.with_field(field, message.as_str().unwrap_or("Invalid value"));
                    }
                }
                self.record(plugin, |effects| effects.reject = Some(errors.clone()));
                Ok(Value::Null)
            }
            method if method.starts_with("storage.") || method.starts_with("cache.") => {
                self.storage_call(plugin, method, &params)
            }
            _ => Err(ApiError::new(
                ApiErrorCode::Unsupported,
                format!("{method} is not a host API of this Spellbar version"),
            )),
        }
    }

    fn update(&self, plugin: &PluginId, view: u64, content: Value) {
        let state = lock(&self.views).get(&(plugin.clone(), view)).cloned();
        match state {
            Some(state) => {
                state.set(content);
                match state.kind {
                    ViewKind::Tray => self.ui.trays_changed(),
                    ViewKind::Widget => {
                        if let Some(rendered) = self
                            .widget_rendered
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .as_ref()
                        {
                            rendered(plugin, view);
                        }
                    }
                    ViewKind::Bar => {}
                }
            }
            None => log::debug!("plugin {plugin} updated view {view}, which is closed"),
        }
    }

    fn log(&self, plugin: &PluginId, level: &str, message: &str) {
        match level {
            "error" => log::error!(target: "plugins", "{plugin}: {message}"),
            "warn" => log::warn!(target: "plugins", "{plugin}: {message}"),
            "debug" => log::debug!(target: "plugins", "{plugin}: {message}"),
            _ => log::info!(target: "plugins", "{plugin}: {message}"),
        }
        self.emit_log(plugin, level, message);
    }

    fn disabled(&self, plugin: &PluginId, reason: &str) {
        self.stale.store(true, Ordering::Release);
        self.emit_log(plugin, "error", reason);
        self.ui.show_failure(&format!("{plugin}: {reason}"));
        self.ui.plugins_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_of_urls() {
        assert_eq!(
            url_host("https://API.example.com/x?y"),
            Some(("api.example.com".into(), None))
        );
        assert_eq!(
            url_host("http://user@host:8080/"),
            Some(("host".into(), Some(8080)))
        );
        assert_eq!(url_host("ftp://host/"), None);
        assert_eq!(url_host("https:///path"), None);
    }

    #[test]
    fn permission_questions_and_answers() {
        let question = permission_question("Hello", &Request::Clipboard(ClipboardAccess::Write));
        assert_eq!(question.title, "Allow “Hello” to change the clipboard?");
        let ids: Vec<&str> = question.choices.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["deny", "always", "once"]);
        assert_eq!(permission_answer(Some("always")), Some(Permission::Always));
        assert_eq!(permission_answer(Some("deny")), Some(Permission::Deny));
        assert_eq!(permission_answer(None), None);
        let network = permission_question(
            "Issues",
            &Request::Network {
                host: "api.example.com".into(),
                port: None,
            },
        );
        assert_eq!(
            network.title,
            "Allow “Issues” to connect to api.example.com?"
        );
    }
}
