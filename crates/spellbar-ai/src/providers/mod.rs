//! Optional external providers (AI-7): models behind an OpenAI-compatible or
//! Anthropic-compatible API, on another computer or on this one (Ollama, LM Studio).
//!
//! The user adds providers in Settings › AI and picks one per feature (chat, Quick AI, AI
//! commands, translation); a feature without a choice stays on the on-device model, so
//! nothing leaves the computer unless the user asks for it. API keys live in the operating
//! system's credential store, never in [`ProvidersConfig`].
//!
//! [`generate`] runs one request and streams its answer; [`Calls`] runs requests on threads
//! behind the same [`Sink`] the sidecar uses, so the features cannot tell the two apart.

pub mod anthropic;
pub mod openai;
pub mod sse;

use std::collections::{BTreeMap, HashMap};
use std::io::{BufReader, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::Request;
use crate::ipc::{FinishReason, Outcome, ToolCall, Usage};
use crate::{Sink, StreamEvent};

/// The features a provider can be chosen for, as [`Request::feature`] names them.
pub const FEATURES: [&str; 5] = ["chat", "quick-ai", "commands", "translate", "extensions"];

/// The longest error body read, in bytes.
const MAX_ERROR_BODY: u64 = 64 * 1024;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The API a provider speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum ProviderKind {
    /// An OpenAI-compatible chat completions API.
    Openai,
    /// An Anthropic-compatible messages API.
    Anthropic,
    /// Ollama on this computer, through its OpenAI-compatible API.
    Ollama,
    /// LM Studio on this computer, through its OpenAI-compatible API.
    LmStudio,
}

impl ProviderKind {
    /// Every kind, in the order Settings offers them.
    pub const ALL: [Self; 4] = [Self::Openai, Self::Anthropic, Self::Ollama, Self::LmStudio];

    /// Its name for the user.
    pub fn title(self) -> &'static str {
        match self {
            Self::Openai => "OpenAI-compatible",
            Self::Anthropic => "Anthropic-compatible",
            Self::Ollama => "Ollama",
            Self::LmStudio => "LM Studio",
        }
    }

    /// The base URL a new provider of this kind starts with.
    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::Openai => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com",
            Self::Ollama => "http://localhost:11434/v1",
            Self::LmStudio => "http://localhost:1234/v1",
        }
    }

    /// Whether it speaks the Anthropic-compatible API rather than the OpenAI-compatible one.
    fn anthropic(self) -> bool {
        self == Self::Anthropic
    }
}

/// A provider the user added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Provider {
    /// Its ID, unique among the providers; it names the API key in the credential store.
    pub id: String,
    /// Its name for the user.
    pub name: String,
    /// The API it speaks.
    pub kind: ProviderKind,
    /// Where the API is, such as `https://api.openai.com/v1`.
    pub base_url: String,
    /// The model that answers, as the provider names it.
    pub model: String,
}

impl Provider {
    /// Whether requests leave this computer: the URL's host is not this computer.
    pub fn leaves_device(&self) -> bool {
        !is_local(&self.base_url)
    }

    /// Why it cannot be used, or `None`.
    pub fn problem(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("Give the provider a name.".into());
        }
        if self.model.trim().is_empty() {
            return Some("Name the model that answers.".into());
        }
        let url = self.base_url.trim();
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return Some("The base URL starts with https:// or http://.".into());
        }
        if url.starts_with("http://") && self.leaves_device() {
            // A key sent over plain HTTP could be read on the way.
            return Some("A provider on another computer needs an https:// URL.".into());
        }
        None
    }

    fn base(&self) -> &str {
        self.base_url.trim().trim_end_matches('/')
    }

    /// The URL answers are requested from.
    pub fn endpoint(&self) -> String {
        let base = self.base();
        if self.kind.anthropic() {
            if base.ends_with("/v1") {
                format!("{base}/messages")
            } else {
                format!("{base}/v1/messages")
            }
        } else {
            format!("{base}/chat/completions")
        }
    }

    fn models_endpoint(&self) -> String {
        let base = self.base();
        if self.kind.anthropic() && !base.ends_with("/v1") {
            format!("{base}/v1/models")
        } else {
            format!("{base}/models")
        }
    }

    /// The longest answer asked for, in tokens: providers on this computer run models with
    /// small context windows; others think before they answer, within the same limit.
    pub fn max_tokens(&self) -> u32 {
        if self.leaves_device() { 16_000 } else { 4_096 }
    }
}

/// Whether `url`'s host is this computer.
pub fn is_local(url: &str) -> bool {
    let rest = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let rest = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
    let host = if let Some(bracketed) = rest.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        rest.split(':').next().unwrap_or_default()
    };
    let host = host.to_ascii_lowercase();
    host == "localhost"
        || host.ends_with(".localhost")
        || host == "::1"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|address| address.is_loopback())
}

/// The providers the user added and which feature uses which: `ai-providers.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ProvidersConfig {
    /// The providers.
    #[serde(default)]
    pub providers: Vec<Provider>,
    /// The provider of each feature, by ID; a feature not listed uses the on-device model.
    #[serde(default)]
    pub features: BTreeMap<String, String>,
}

/// `ai-providers.json` kept in step with the disk by a
/// [`ConfigStore`](spellbar_config::ConfigStore).
impl spellbar_config::ConfigDocument for ProvidersConfig {
    type Entry = Provider;

    fn parse(text: &str) -> Result<Self, String> {
        crate::presets::parse_json(text)
    }

    fn to_text(&self) -> String {
        crate::presets::json_text(self)
    }

    fn entries(&self) -> &[Provider] {
        &self.providers
    }

    fn warnings(&self) -> Vec<String> {
        self.providers
            .iter()
            .filter_map(|provider| {
                provider
                    .problem()
                    .map(|problem| format!("provider “{}”: {problem}", provider.id))
            })
            .collect()
    }
}

impl ProvidersConfig {
    /// The provider with ID `id`.
    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|provider| provider.id == id)
    }

    /// The provider `feature` uses, or `None` for the on-device model.
    pub fn for_feature(&self, feature: &str) -> Option<&Provider> {
        self.features.get(feature).and_then(|id| self.provider(id))
    }

    /// Adds `provider` or replaces the one with its ID.
    pub fn save(&mut self, provider: Provider) {
        match self.providers.iter_mut().find(|old| old.id == provider.id) {
            Some(old) => *old = provider,
            None => self.providers.push(provider),
        }
    }

    /// Removes provider `id`; the features that used it go back to the on-device model.
    pub fn remove(&mut self, id: &str) {
        self.providers.retain(|provider| provider.id != id);
        self.features.retain(|_, provider| provider != id);
    }

    /// Makes `feature` use `provider`, or the on-device model for `None`.
    ///
    /// # Errors
    ///
    /// The feature or the provider is unknown.
    pub fn choose(&mut self, feature: &str, provider: Option<&str>) -> Result<(), String> {
        if !FEATURES.contains(&feature) {
            return Err(format!("No feature {feature}"));
        }
        match provider {
            None => {
                self.features.remove(feature);
            }
            Some(id) => {
                if self.provider(id).is_none() {
                    return Err(format!("No provider {id}"));
                }
                self.features.insert(feature.to_owned(), id.to_owned());
            }
        }
        Ok(())
    }

    /// A new provider ID based on `name`.
    pub fn new_id(&self, name: &str) -> String {
        let mut base: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        base = base.trim_matches('-').to_owned();
        if base.is_empty() {
            base = "provider".into();
        }
        let mut id = base.clone();
        let mut number = 2;
        while self.provider(&id).is_some() {
            id = format!("{base}-{number}");
            number += 1;
        }
        id
    }
}

/// How a streamed answer ended, as a wire format reads it.
#[derive(Debug)]
pub struct Ended {
    /// Why it ended.
    pub reason: FinishReason,
    /// The tools it calls.
    pub tool_calls: Vec<ToolCall>,
    /// Tokens of the prompt, as the provider counted them.
    pub prompt_tokens: u32,
    /// Tokens of the answer.
    pub completion_tokens: u32,
}

/// A wire format's reader of a streamed answer.
pub trait Wire {
    /// Reads one event, passing text to `emit`. Answers whether the stream ended.
    ///
    /// # Errors
    ///
    /// The provider reported an error, or sent something unreadable.
    fn on_event(
        &mut self,
        event: &sse::Event,
        emit: &mut dyn FnMut(String),
    ) -> Result<bool, String>;

    /// How the answer ended.
    fn finish(self: Box<Self>) -> Ended;
}

/// The message of an error object of either API.
fn error_text(error: &Value) -> String {
    let message = error["message"]
        .as_str()
        .or_else(|| error.as_str())
        .unwrap_or("unknown error");
    format!("The provider reported an error: {message}")
}

/// An HTTP agent with the app's TLS set-up that hands every status back.
#[expect(
    deprecated,
    reason = "ring is the TLS provider the app ships; it lacks only post-quantum key exchange"
)]
fn agent(provider: &Provider, timeout: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let mut config = ureq::Agent::config_builder().tls_config(tls);
    if !provider.leaves_device() {
        config = config.proxy(None);
    }
    config
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_mins(3)))
        .timeout_global(Some(timeout))
        .user_agent(concat!("Spellbar/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}

fn with_key<B>(
    provider: &Provider,
    key: Option<&str>,
    mut request: ureq::RequestBuilder<B>,
) -> ureq::RequestBuilder<B> {
    let key = key.filter(|key| !key.is_empty());
    if provider.kind.anthropic() {
        request = request.header("anthropic-version", anthropic::VERSION);
        if let Some(key) = key {
            request = request.header("x-api-key", key);
        }
    } else if let Some(key) = key {
        request = request.header("Authorization", &format!("Bearer {key}"));
    }
    request
}

/// A failed response as a message for the user.
fn status_error(status: u16, body: &mut ureq::Body) -> String {
    let mut text = String::new();
    let _ = body
        .as_reader()
        .take(MAX_ERROR_BODY)
        .read_to_string(&mut text);
    let detail = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|value| {
            value["error"]["message"]
                .as_str()
                .or_else(|| value["error"].as_str())
                .or_else(|| value["message"].as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| text.trim().chars().take(300).collect());
    let hint = match status {
        401 | 403 => " Check the API key in Settings › AI.",
        404 => " Check the base URL and the model.",
        429 => " The provider limits requests; try again later.",
        _ => "",
    };
    if detail.is_empty() {
        format!("The provider answered {status}.{hint}")
    } else {
        format!("The provider answered {status}: {detail}.{hint}")
    }
}

/// Answers `request` with `provider`, passing the answer's text to `emit` as it streams.
/// Stops early, with [`FinishReason::Cancelled`], once `cancel` is set.
pub fn generate(
    provider: &Provider,
    key: Option<&str>,
    request: &Request,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(String),
) -> Outcome {
    match run(provider, key, request, cancel, emit) {
        Ok(outcome) => outcome,
        Err(error) => Outcome::Failed { error },
    }
}

fn run(
    provider: &Provider,
    key: Option<&str>,
    request: &Request,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(String),
) -> Result<Outcome, String> {
    if let Some(problem) = provider.problem() {
        return Err(problem);
    }
    let started = Instant::now();
    let max_tokens = provider.max_tokens();
    let (body, mut wire): (Value, Box<dyn Wire>) = if provider.kind.anthropic() {
        (
            anthropic::body(&provider.model, request, max_tokens),
            Box::<anthropic::Stream>::default(),
        )
    } else {
        let legacy = provider.kind != ProviderKind::Openai || !provider.leaves_device();
        (
            openai::body(&provider.model, request, max_tokens, legacy),
            Box::<openai::Stream>::default(),
        )
    };
    let agent = agent(provider, Duration::from_mins(10));
    let http = with_key(provider, key, agent.post(&provider.endpoint()))
        .header("Accept", "text/event-stream")
        .header("Content-Type", "application/json");
    let mut response = http
        .send(body.to_string())
        .map_err(|error| format!("Could not reach {}: {error}", provider.name))?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(status_error(status, response.body_mut()));
    }
    let mut events = sse::Events::new(BufReader::new(response.into_body().into_reader()));
    let mut first_token: Option<Instant> = None;
    let mut forward = |text: String| {
        first_token.get_or_insert_with(Instant::now);
        emit(text);
    };
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Outcome::Finished {
                reason: FinishReason::Cancelled,
                usage: Usage::default(),
                tool_calls: Vec::new(),
            });
        }
        let event = events
            .next_event()
            .map_err(|error| format!("The answer stopped: {error}"))?;
        let Some(event) = event else { break };
        if wire.on_event(&event, &mut forward)? {
            break;
        }
    }
    let ended = wire.finish();
    let elapsed = first_token.map_or(started, |first| first).elapsed();
    #[expect(clippy::cast_precision_loss, reason = "a speed for the user")]
    let tokens_per_second = if elapsed.as_secs_f32() > 0.0 {
        ended.completion_tokens as f32 / elapsed.as_secs_f32()
    } else {
        0.0
    };
    Ok(Outcome::Finished {
        reason: ended.reason,
        usage: Usage {
            prompt_tokens: ended.prompt_tokens,
            completion_tokens: ended.completion_tokens,
            dropped_messages: 0,
            load_ms: 0,
            tokens_per_second,
        },
        tool_calls: ended.tool_calls,
    })
}

/// The models `provider` offers, to check its URL and key.
///
/// # Errors
///
/// A message for the user.
pub fn models(provider: &Provider, key: Option<&str>) -> Result<Vec<String>, String> {
    let url = provider.base_url.trim();
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("The base URL starts with https:// or http://.".into());
    }
    if url.starts_with("http://") && provider.leaves_device() {
        return Err("A provider on another computer needs an https:// URL.".into());
    }
    let agent = agent(provider, Duration::from_secs(20));
    let mut response = with_key(provider, key, agent.get(&provider.models_endpoint()))
        .call()
        .map_err(|error| format!("Could not reach {}: {error}", provider.name))?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(status_error(status, response.body_mut()));
    }
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|error| format!("The provider's answer could not be read: {error}"))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("The provider sent something unreadable: {error}"))?;
    let mut models: Vec<String> = value["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| model["id"].as_str().map(str::to_owned))
        .collect();
    models.sort();
    Ok(models)
}

/// A call in progress: its sink until it ends, and what stops it.
struct Running {
    sink: Arc<Mutex<Option<Sink>>>,
    cancel: Arc<AtomicBool>,
}

/// Requests to providers, each on its own thread, with IDs apart from the sidecar's.
pub struct Calls {
    next: AtomicU64,
    running: Arc<Mutex<HashMap<u64, Running>>>,
}

impl std::fmt::Debug for Calls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Calls")
            .field("running", &lock(&self.running).len())
            .finish_non_exhaustive()
    }
}

impl Default for Calls {
    fn default() -> Self {
        Self::new()
    }
}

impl Calls {
    /// The first ID; the sidecar's calls count up from 1 and never reach it.
    pub const FIRST_ID: u64 = 1 << 48;

    /// No calls yet.
    pub fn new() -> Self {
        Self {
            next: AtomicU64::new(Self::FIRST_ID),
            running: Arc::default(),
        }
    }

    /// Starts answering `request` with `provider`; events go to `sink` as from the sidecar.
    ///
    /// # Errors
    ///
    /// The thread could not start.
    pub fn start(
        &self,
        provider: Provider,
        key: Option<String>,
        request: Request,
        sink: Sink,
    ) -> Result<u64, String> {
        let call = self.next.fetch_add(1, Ordering::Relaxed);
        let sink = Arc::new(Mutex::new(Some(sink)));
        let cancel = Arc::new(AtomicBool::new(false));
        lock(&self.running).insert(
            call,
            Running {
                sink: Arc::clone(&sink),
                cancel: Arc::clone(&cancel),
            },
        );
        let running = Arc::clone(&self.running);
        let spawned = std::thread::Builder::new()
            .name("ai-provider".into())
            .spawn(move || {
                let outcome = generate(&provider, key.as_deref(), &request, &cancel, &mut |text| {
                    if let Some(sink) = lock(&sink).as_mut() {
                        sink(StreamEvent::Token(text));
                    }
                });
                if let Outcome::Failed { error } = &outcome {
                    log::warn!("{} failed: {error}", provider.name);
                }
                lock(&running).remove(&call);
                if let Some(mut sink) = lock(&sink).take() {
                    sink(StreamEvent::Done(outcome));
                }
            });
        if let Err(error) = spawned {
            lock(&self.running).remove(&call);
            return Err(format!("Could not start the request: {error}"));
        }
        Ok(call)
    }

    /// Whether `call` is one of these.
    pub fn owns(call: u64) -> bool {
        call >= Self::FIRST_ID
    }

    /// Stops `call`: its sink hears the end now, and the request stops soon after.
    pub fn cancel(&self, call: u64) {
        let Some(running) = lock(&self.running).remove(&call) else {
            return;
        };
        running.cancel.store(true, Ordering::Relaxed);
        if let Some(mut sink) = lock(&running.sink).take() {
            sink(StreamEvent::Done(Outcome::Finished {
                reason: FinishReason::Cancelled,
                usage: Usage::default(),
                tool_calls: Vec::new(),
            }));
        }
    }
}

#[cfg(test)]
mod tests;
