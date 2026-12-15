//! Tools the model may call (AI-5): where they come from, whether they need the user's
//! approval, and running them.
//!
//! A [`ToolHub`] gathers tools from its [`ToolProvider`]s: Spellbar's own ([`builtin`]),
//! plugins' and MCP servers'. Each tool has a stable key (`spellbar:search-files`,
//! `plugin:acme.issues/create-issue`, `mcp:files/read_file`) and a name the model sees
//! (`search_files`, `issues_create_issue`). Its [`Policy`] says whether a call runs at once,
//! asks the first time in a chat, asks every time, or whether the model is not offered the
//! tool at all; the user's choices live in `ai-tools.json` in the config folder.
//!
//! The hub answers for one chat as an [`agent::Toolbox`](spellbar_ai::agent::Toolbox): it
//! asks the [`Approver`] (the chat window's tool card) when the policy says so, runs the
//! tool and reports each decision and run to its [`ToolAudit`].

pub mod builtin;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use spellbar_ai::agent::{CancelToken, Decision, Toolbox};
use spellbar_ai::ipc::{ToolCall, ToolSpec};
use spellbar_ai::tools::is_valid_name;
use spellbar_config::UserFile;

/// Whether a tool's calls need the user's approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum Policy {
    /// Calls run without asking.
    Allow,
    /// The first call in each chat asks; later ones in that chat run.
    AskOnce,
    /// Every call asks.
    Ask,
    /// The model is not offered the tool.
    Off,
}

/// Where a tool comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum ToolSource {
    /// Spellbar itself.
    Spellbar,
    /// A plugin.
    Plugin {
        /// Its ID.
        id: String,
        /// Its name.
        name: String,
    },
    /// An MCP server the user added.
    Mcp {
        /// The server's name.
        server: String,
    },
}

impl ToolSource {
    /// The source's name for people.
    pub fn label(&self) -> String {
        match self {
            Self::Spellbar => "Spellbar".into(),
            Self::Plugin { name, .. } => name.clone(),
            Self::Mcp { server } => format!("MCP · {server}"),
        }
    }

    /// The identity the audit log records calls under: `spellbar`, the plugin's ID, or
    /// `mcp:<server>`.
    pub fn audit_id(&self) -> String {
        match self {
            Self::Spellbar => "spellbar".into(),
            Self::Plugin { id, .. } => id.clone(),
            Self::Mcp { server } => format!("mcp:{server}"),
        }
    }
}

/// Runs a tool.
pub trait ToolRunner: Send + Sync {
    /// Runs the tool with `arguments` (checked against its schema); answers its result as
    /// text for the model.
    ///
    /// # Errors
    ///
    /// What went wrong, which the model reads.
    fn run(&self, arguments: &Value, cancel: &CancelToken) -> Result<String, String>;
}

impl<F> ToolRunner for F
where
    F: Fn(&Value, &CancelToken) -> Result<String, String> + Send + Sync,
{
    fn run(&self, arguments: &Value, cancel: &CancelToken) -> Result<String, String> {
        self(arguments, cancel)
    }
}

/// A tool.
#[derive(Clone)]
pub struct Tool {
    /// Its stable key, for policies and the audit log.
    pub key: String,
    /// What the model sees; the hub may change the name to keep names unique.
    pub spec: ToolSpec,
    /// Its title for people.
    pub title: String,
    /// What it does, for people (Settings › AI), when it differs from what the model is told
    /// in `spec.description`, which speaks of "the user". `None` shows the model's text.
    pub summary: Option<String>,
    /// Where it comes from.
    pub source: ToolSource,
    /// Its policy until the user picks one.
    pub default_policy: Policy,
    /// What it may reach, for the approval card: "Read clipboard history"…
    pub capabilities: Vec<String>,
    /// Runs it.
    pub runner: Arc<dyn ToolRunner>,
    /// Approvals the tool still needs from its source (a plugin's capabilities), which the
    /// card asks for together with the call.
    pub consent: Option<Arc<dyn Consent>>,
}

/// Approvals a tool's source needs before the tool may run, such as a plugin's capabilities
/// the user has not decided on yet.
pub trait Consent: Send + Sync {
    /// What still needs approval, one line each for the card; empty when nothing does.
    fn pending(&self) -> Vec<String>;

    /// Approves what is pending: the user allowed the call that needs it.
    ///
    /// # Errors
    ///
    /// When the approval cannot be saved.
    fn grant(&self) -> Result<(), String>;
}

impl Tool {
    /// The tool with `policy` until the user picks one.
    #[must_use]
    pub fn with_policy(mut self, policy: Policy) -> Self {
        self.default_policy = policy;
        self
    }

    /// The tool, with what it does said for people (Settings › AI) apart from what the
    /// model is told.
    #[must_use]
    pub fn with_summary(mut self, summary: &str) -> Self {
        self.summary = Some(summary.to_owned());
        self
    }

    /// The tool, showing what it may reach on its approval card.
    #[must_use]
    pub fn with_capabilities(mut self, capabilities: &[&str]) -> Self {
        self.capabilities = capabilities.iter().map(|&c| c.to_owned()).collect();
        self
    }
}

impl std::fmt::Debug for Tool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tool")
            .field("key", &self.key)
            .field("name", &self.spec.name)
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

/// Offers tools: Spellbar's, a plugin host's, an MCP client's.
pub trait ToolProvider: Send + Sync {
    /// The tools it offers now.
    fn tools(&self) -> Vec<Tool>;
}

/// A tool as Settings › AI lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ToolInfo {
    /// Its stable key.
    pub key: String,
    /// The name the model sees.
    pub name: String,
    /// Its title.
    pub title: String,
    /// What it does, for people: its summary, else what the model is told.
    pub description: String,
    /// Where it comes from.
    pub source: ToolSource,
    /// Its policy now.
    pub policy: Policy,
    /// Its policy until the user picks one.
    pub default_policy: Policy,
    /// What it may reach.
    pub capabilities: Vec<String>,
}

/// A call waiting for the user, as the chat window's card shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ToolCard {
    /// The call's ID.
    pub call_id: String,
    /// The tool's key.
    pub key: String,
    /// The name the model used.
    pub name: String,
    /// The tool's title.
    pub title: String,
    /// Where it comes from.
    pub source: String,
    /// The arguments, as pretty JSON.
    pub arguments: String,
    /// What it may reach.
    pub capabilities: Vec<String>,
}

/// What the user answered on a tool card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum Choice {
    /// Run this call.
    Allow,
    /// Run this call and never ask again for this tool.
    AlwaysAllow,
    /// Do not run it.
    Deny,
}

/// Asks the user about a call.
pub trait Approver: Send + Sync {
    /// Shows `card` and waits for the answer; answers [`Choice::Deny`] when `cancel` is set
    /// meanwhile.
    fn ask(&self, card: &ToolCard, cancel: &CancelToken) -> Choice;
}

/// Records tool calls for the privacy dashboard.
pub trait ToolAudit: Send + Sync {
    /// A call was decided (`allowed`) and, when allowed, ran (`ok`).
    fn record(&self, tool: &Tool, call: &ToolCall, allowed: bool, ok: Option<bool>);
}

/// The user's policies, as stored.
#[derive(Debug, Default, Serialize, Deserialize)]
struct PolicyFile {
    #[serde(default)]
    policies: HashMap<String, Policy>,
}

/// Every tool the model may call, with the user's policies.
pub struct ToolHub {
    providers: RwLock<Vec<Arc<dyn ToolProvider>>>,
    file: Option<UserFile>,
    policies: RwLock<HashMap<String, Policy>>,
    audit: RwLock<Option<Arc<dyn ToolAudit>>>,
    /// Tools allowed for the rest of a chat ("ask once"), by chat.
    sessions: Mutex<HashMap<i64, HashSet<String>>>,
}

impl std::fmt::Debug for ToolHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolHub")
            .field("file", &self.file.as_ref().map(UserFile::path))
            .finish_non_exhaustive()
    }
}

fn read<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

fn write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

impl ToolHub {
    /// A hub whose policies live in `file` (`None`: in memory only, for tests).
    pub fn new(file: Option<UserFile>) -> Self {
        let policies = file
            .as_ref()
            .and_then(|file| file.read().ok().flatten())
            .and_then(|text| {
                serde_json::from_str::<PolicyFile>(&text)
                    .inspect_err(|error| log::warn!("ai-tools.json is not valid: {error}"))
                    .ok()
            })
            .unwrap_or_default()
            .policies;
        Self {
            providers: RwLock::default(),
            file,
            policies: RwLock::new(policies),
            audit: RwLock::default(),
            sessions: Mutex::default(),
        }
    }

    /// Adds a source of tools.
    pub fn add_provider(&self, provider: Arc<dyn ToolProvider>) {
        write(&self.providers).push(provider);
    }

    /// Sets where calls are recorded.
    pub fn set_audit(&self, audit: Arc<dyn ToolAudit>) {
        *write(&self.audit) = Some(audit);
    }

    /// Records a call made outside a chat, such as one from an MCP client.
    pub fn record(&self, tool: &Tool, call: &ToolCall, allowed: bool, ok: Option<bool>) {
        let audit = read(&self.audit).clone();
        if let Some(audit) = audit {
            audit.record(tool, call, allowed, ok);
        }
    }

    /// Every tool, with names unique and valid for the model.
    pub fn all(&self) -> Vec<Tool> {
        let providers = read(&self.providers).clone();
        let mut tools: Vec<Tool> = providers
            .iter()
            .flat_map(|provider| provider.tools())
            .collect();
        let mut taken = HashSet::new();
        for tool in &mut tools {
            let base = model_name(&tool.spec.name);
            let mut name = base.clone();
            let mut n = 2;
            while !taken.insert(name.clone()) {
                name = format!("{}_{n}", &base[..base.len().min(60)]);
                n += 1;
            }
            tool.spec.name = name;
        }
        tools
    }

    /// The policy of the tool `key` with `default`.
    pub fn policy(&self, key: &str, default: Policy) -> Policy {
        read(&self.policies).get(key).copied().unwrap_or(default)
    }

    /// Changes a tool's policy; `None` goes back to its default.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn set_policy(&self, key: &str, policy: Option<Policy>) -> Result<(), String> {
        let text = {
            let mut policies = write(&self.policies);
            match policy {
                Some(policy) => policies.insert(key.to_owned(), policy),
                None => policies.remove(key),
            };
            let file = PolicyFile {
                policies: policies.clone(),
            };
            serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?
        };
        if let Some(file) = &self.file {
            file.write(&text)
                .map_err(|error| format!("Could not save the tool settings: {error}"))?;
        }
        Ok(())
    }

    /// The tools for Settings › AI.
    pub fn infos(&self) -> Vec<ToolInfo> {
        self.all()
            .into_iter()
            .map(|tool| ToolInfo {
                policy: self.policy(&tool.key, tool.default_policy),
                key: tool.key,
                name: tool.spec.name,
                title: tool.title,
                description: tool.summary.unwrap_or(tool.spec.description),
                source: tool.source,
                default_policy: tool.default_policy,
                capabilities: tool.capabilities,
            })
            .collect()
    }

    /// The tools the model is offered, limited to `allowed` keys when given (a preset's
    /// list), with what runs them.
    pub fn offered(&self, allowed: Option<&[String]>) -> Vec<Tool> {
        self.all()
            .into_iter()
            .filter(|tool| self.policy(&tool.key, tool.default_policy) != Policy::Off)
            .filter(|tool| allowed.is_none_or(|keys| keys.contains(&tool.key)))
            .collect()
    }

    /// Forgets what was allowed for the rest of `chat`.
    pub fn end_session(&self, chat: i64) {
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&chat);
    }

    /// The toolbox for one answer in `chat`, over `tools` (from [`offered`](Self::offered)).
    pub fn toolbox<'a>(
        &'a self,
        chat: i64,
        tools: Vec<Tool>,
        approver: &'a dyn Approver,
    ) -> HubToolbox<'a> {
        HubToolbox {
            hub: self,
            chat,
            tools,
            approver,
        }
    }
}

/// The model-facing form of `name`: invalid characters become `_`, at most 64 of them.
pub fn model_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if out.is_empty() {
        out.push_str("tool");
    }
    debug_assert!(is_valid_name(&out));
    out
}

/// A [`ToolHub`] answering for one answer of one chat.
pub struct HubToolbox<'a> {
    hub: &'a ToolHub,
    chat: i64,
    tools: Vec<Tool>,
    approver: &'a dyn Approver,
}

impl std::fmt::Debug for HubToolbox<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubToolbox")
            .field("chat", &self.chat)
            .field("tools", &self.tools)
            .finish_non_exhaustive()
    }
}

impl HubToolbox<'_> {
    /// What the model is offered.
    pub fn specs(&self) -> Vec<ToolSpec> {
        self.tools.iter().map(|tool| tool.spec.clone()).collect()
    }

    /// The tool the model calls `name`.
    pub fn tool(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().find(|tool| tool.spec.name == name)
    }

    fn audit(&self, tool: &Tool, call: &ToolCall, allowed: bool, ok: Option<bool>) {
        self.hub.record(tool, call, allowed, ok);
    }
}

/// The arguments of `call` as pretty JSON, for people.
pub fn pretty_arguments(arguments: &str) -> String {
    serde_json::from_str::<Value>(arguments)
        .ok()
        .and_then(|value| serde_json::to_string_pretty(&value).ok())
        .unwrap_or_else(|| arguments.to_owned())
}

impl Toolbox for HubToolbox<'_> {
    fn decide(&self, spec: &ToolSpec, call: &ToolCall, cancel: &CancelToken) -> Decision {
        let Some(tool) = self.tool(&spec.name) else {
            return Decision::Deny("The tool is no longer available.".into());
        };
        let policy = self.hub.policy(&tool.key, tool.default_policy);
        let allowed_in_chat = || {
            self.hub
                .sessions
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&self.chat)
                .is_some_and(|keys| keys.contains(&tool.key))
        };
        let pending = tool
            .consent
            .as_ref()
            .map(|consent| consent.pending())
            .unwrap_or_default();
        let ask = !pending.is_empty()
            || match policy {
                Policy::Allow => false,
                Policy::AskOnce => !allowed_in_chat(),
                Policy::Ask => true,
                Policy::Off => {
                    self.audit(tool, call, false, None);
                    return Decision::Deny("The user turned this tool off.".into());
                }
            };
        if ask {
            let card = ToolCard {
                call_id: call.id.clone(),
                key: tool.key.clone(),
                name: call.name.clone(),
                title: tool.title.clone(),
                source: tool.source.label(),
                arguments: pretty_arguments(&call.arguments),
                capabilities: tool
                    .capabilities
                    .iter()
                    .cloned()
                    .chain(pending.iter().map(|line| format!("Approves: {line}")))
                    .collect(),
            };
            match self.approver.ask(&card, cancel) {
                Choice::Allow => {}
                Choice::AlwaysAllow => {
                    if let Err(error) = self.hub.set_policy(&tool.key, Some(Policy::Allow)) {
                        log::warn!("{error}");
                    }
                }
                Choice::Deny => {
                    self.audit(tool, call, false, None);
                    return Decision::Deny(if cancel.is_cancelled() {
                        "The user stopped the answer.".into()
                    } else {
                        "The user denied this call.".into()
                    });
                }
            }
            if !pending.is_empty()
                && let Some(consent) = &tool.consent
                && let Err(error) = consent.grant()
            {
                self.audit(tool, call, false, None);
                return Decision::Deny(error);
            }
            if policy == Policy::AskOnce {
                self.hub
                    .sessions
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .entry(self.chat)
                    .or_default()
                    .insert(tool.key.clone());
            }
        }
        Decision::Allow
    }

    fn run(
        &self,
        spec: &ToolSpec,
        call: &ToolCall,
        cancel: &CancelToken,
    ) -> Result<String, String> {
        let tool = self
            .tool(&spec.name)
            .ok_or("The tool is no longer available.")?;
        let arguments: Value =
            serde_json::from_str(&call.arguments).map_err(|error| error.to_string())?;
        let result = tool.runner.run(&arguments, cancel);
        self.audit(tool, call, true, Some(result.is_ok()));
        result
    }
}

#[cfg(test)]
mod tests;
