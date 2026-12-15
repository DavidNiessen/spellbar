//! Plugins' AI tools (AI-5): each tool a loaded plugin declares, offered to the model and
//! run in the plugin host.
//!
//! A plugin's tools are offered while its `ai.tools` capability and the capabilities the
//! tool lists are not turned off. Capabilities the user has not decided on yet are asked
//! for on the tool's card with the call ([`Consent`]); once allowed they are approved like
//! from Settings › Extensions. A tool runs like a background command: it can never ask for
//! a capability itself, so one it did not list is refused.

use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;
use spellbar_ai::agent::CancelToken;
use spellbar_ai::ipc::ToolSpec;
use spellbar_plugin::ipc::{Launch, RunMode, RunOutcome};
use spellbar_plugin::manifest::{Tool as ManifestTool, ToolApproval};
use spellbar_plugin::{Package, PluginId};

use super::{Entry, Plugins, now_ms};
use spellbar_ai::ipc::ToolCall;
use spellbar_broker::AuditEntry;

use crate::ai::tools::{Consent, Policy, Tool, ToolAudit, ToolProvider, ToolRunner, ToolSource};

/// The run name of a tool: `tool:<name>`.
const RUN_PREFIX: &str = "tool:";

/// The capability every plugin tool needs.
pub const AI_TOOLS: &str = "ai.tools";

/// The capability keys a tool needs: `ai.tools` and those it lists.
fn needed(tool: &ManifestTool) -> Vec<String> {
    std::iter::once(AI_TOOLS.to_owned())
        .chain(tool.capabilities.iter().cloned())
        .collect()
}

/// Where the user stands on a tool's capabilities.
struct Standing {
    /// Summaries of the capabilities not decided on yet, with their keys.
    pending: Vec<(String, String)>,
    /// A capability is turned off.
    revoked: bool,
}

impl Plugins {
    /// The tools of the loaded plugins that are turned on, with their packages.
    pub fn tools(&self) -> Vec<(Arc<Package>, ManifestTool)> {
        self.entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Ready(package) => Some(package),
                Entry::Problem(_) => None,
            })
            .filter(|package| !self.is_disabled(&package.manifest.id))
            .flat_map(|package| {
                package
                    .manifest
                    .tools
                    .iter()
                    .map(|tool| (Arc::clone(package), tool.clone()))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn standing(&self, package: &Package, tool: &ManifestTool) -> Standing {
        let manifest = &package.manifest;
        let broker = &self.inner.api.broker;
        let unapproved = broker.unapproved(&manifest.id, &manifest.capabilities);
        let revoked = broker
            .grant(&manifest.id)
            .map(|grant| grant.revoked)
            .unwrap_or_default();
        let keys = needed(tool);
        Standing {
            pending: unapproved
                .into_iter()
                .filter(|info| keys.iter().any(|key| key == info.key))
                .map(|info| (info.key.to_owned(), info.summary))
                .collect(),
            revoked: keys.iter().any(|key| revoked.contains(key)),
        }
    }

    /// Approves the capabilities `keys` of `plugin`, as the user allowed a tool's call.
    fn approve_keys(&self, plugin: &PluginId, keys: &[String]) -> Result<(), String> {
        let package = self
            .package(plugin)
            .ok_or_else(|| format!("{plugin} is not loaded"))?;
        let declared = &package.manifest.capabilities;
        for key in keys {
            self.inner
                .api
                .broker
                .approve_key(plugin, declared, key)
                .map_err(|error| format!("Could not save the approval: {error}"))?;
        }
        Ok(())
    }

    /// Runs tool `name` of `plugin` with `input`; answers what it returned.
    ///
    /// # Errors
    ///
    /// A message for the model: the plugin is gone or off, a capability is missing, or the
    /// tool failed.
    pub fn run_tool(&self, plugin: &PluginId, name: &str, input: &Value) -> Result<Value, String> {
        let package = self
            .package(plugin)
            .ok_or_else(|| format!("{plugin} is not loaded"))?;
        let plugin_name = &package.manifest.name;
        if self.is_disabled(plugin) {
            return Err(format!("{plugin_name} is turned off"));
        }
        if let Some(reason) = self.inner.host.disabled_reason(plugin) {
            return Err(format!("{plugin_name}: {reason}"));
        }
        let tool = package
            .manifest
            .tools
            .iter()
            .find(|tool| tool.name == name)
            .ok_or_else(|| format!("{plugin_name} has no tool “{name}” any more"))?;
        let standing = self.standing(&package, tool);
        if standing.revoked {
            return Err(format!("The user turned off what {} needs", tool.title));
        }
        if !standing.pending.is_empty() {
            return Err(format!("{} is not approved yet", tool.title));
        }
        let source = package
            .read_tool(name)
            .map_err(|error| format!("{plugin_name}: {error}"))?;
        let run_name = format!("{RUN_PREFIX}{name}");
        let api = &self.inner.api;
        let started = Instant::now();
        api.begin(plugin, &run_name, true);
        let result = self.inner.host.run(
            plugin,
            &run_name,
            RunMode::Tool,
            source,
            self.inner.limits,
            Launch {
                arguments: input.as_object().cloned().unwrap_or_default(),
            },
        );
        api.end(plugin);
        let (value, error) = match result {
            Ok(RunOutcome::Value { value }) => (Ok(value), None),
            Ok(RunOutcome::Done | RunOutcome::View { .. }) => {
                let message = format!("{plugin_name}: {} returned nothing", tool.title);
                (Err(message.clone()), Some(message))
            }
            Ok(RunOutcome::Failed { error }) => {
                let message = self.failure_message(plugin, plugin_name, &error);
                (Err(message.clone()), Some(message))
            }
            Err(error) => {
                let message = self.host_failure_message(plugin, plugin_name, &error);
                (Err(message.clone()), Some(message))
            }
        };
        self.record_run(plugin, &run_name, started, error);
        value
    }
}

/// The plugins' tools, for the [`ToolHub`](crate::ai::tools::ToolHub).
#[derive(Debug, Clone)]
pub struct PluginTools(pub Plugins);

/// The model-facing name of a plugin's tool: the last part of the plugin's ID and the tool's
/// name, with `_` for `-` and `.`.
fn model_name(plugin: &PluginId, tool: &str) -> String {
    let short = plugin
        .as_str()
        .rsplit('.')
        .next()
        .unwrap_or(plugin.as_str());
    format!("{short}_{tool}").replace(['-', '.'], "_")
}

impl ToolProvider for PluginTools {
    fn tools(&self) -> Vec<Tool> {
        self.0
            .tools()
            .into_iter()
            .filter_map(|(package, tool)| {
                let standing = self.0.standing(&package, &tool);
                if standing.revoked {
                    return None;
                }
                let manifest = &package.manifest;
                let summaries = manifest.capabilities.describe();
                let capabilities = tool
                    .capabilities
                    .iter()
                    .filter_map(|key| {
                        summaries
                            .iter()
                            .find(|info| info.key == key)
                            .map(|info| info.summary.clone())
                    })
                    .collect();
                let plugin = manifest.id.clone();
                Some(Tool {
                    key: format!("plugin:{}/{}", manifest.id, tool.name),
                    spec: ToolSpec {
                        name: model_name(&manifest.id, &tool.name),
                        description: tool.description.clone().unwrap_or_default(),
                        input_schema: tool.input.clone().unwrap_or_else(
                            || serde_json::json!({ "type": "object", "properties": {} }),
                        ),
                    },
                    title: tool.title.clone(),
                    summary: None,
                    source: ToolSource::Plugin {
                        id: manifest.id.to_string(),
                        name: manifest.name.clone(),
                    },
                    default_policy: match tool.approval() {
                        ToolApproval::Ask => Policy::Ask,
                        ToolApproval::AskOnce => Policy::AskOnce,
                        ToolApproval::Allow => Policy::Allow,
                    },
                    capabilities,
                    runner: Arc::new(PluginRunner {
                        plugins: self.0.clone(),
                        plugin: plugin.clone(),
                        tool: tool.name.clone(),
                    }),
                    consent: Some(Arc::new(PluginConsent {
                        plugins: self.0.clone(),
                        package,
                        tool,
                    })),
                })
            })
            .collect()
    }
}

struct PluginRunner {
    plugins: Plugins,
    plugin: PluginId,
    tool: String,
}

impl ToolRunner for PluginRunner {
    fn run(&self, arguments: &Value, _cancel: &CancelToken) -> Result<String, String> {
        let value = self.plugins.run_tool(&self.plugin, &self.tool, arguments)?;
        Ok(match value {
            Value::String(text) => text,
            Value::Null => "Done.".into(),
            other => other.to_string(),
        })
    }
}

struct PluginConsent {
    plugins: Plugins,
    package: Arc<Package>,
    tool: ManifestTool,
}

impl Consent for PluginConsent {
    fn pending(&self) -> Vec<String> {
        let name = &self.package.manifest.name;
        self.plugins
            .standing(&self.package, &self.tool)
            .pending
            .into_iter()
            .map(|(_, summary)| format!("{name} may {}", lowercase_first(&summary)))
            .collect()
    }

    fn grant(&self) -> Result<(), String> {
        let keys: Vec<String> = self
            .plugins
            .standing(&self.package, &self.tool)
            .pending
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        self.plugins.approve_keys(&self.package.manifest.id, &keys)
    }
}

fn lowercase_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

/// Every tool call the model makes goes into the plugins' audit log, under capability
/// `ai.tools` with the tool's title, whoever the tool belongs to: Spellbar (`spellbar`), a
/// plugin (its ID) or an MCP server (`mcp:<name>`).
impl ToolAudit for Plugins {
    fn record(&self, tool: &Tool, _call: &ToolCall, allowed: bool, ok: Option<bool>) {
        self.inner.api.broker.record(&AuditEntry {
            time: now_ms(),
            plugin: tool.source.audit_id(),
            capability: AI_TOOLS.into(),
            detail: tool.title.clone(),
            allowed,
            reason: (!allowed).then(|| "The user did not allow the call".into()),
            method: None,
            status: None,
            bytes: None,
            error: (ok == Some(false)).then(|| "The tool failed".into()),
            ..AuditEntry::default()
        });
    }
}
