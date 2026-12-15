//! The privacy dashboard (EXT-11): what each plugin declares, was granted and used, the
//! audit log of its requests, the data it keeps and when it runs on its own; and the data
//! Spellbar keeps itself (clipboard history, file index, ranking, search history), each with
//! a way to clear it. The page lives in the settings window; "Privacy Dashboard" in root
//! search opens it.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use spellbar_broker::{AuditEntry, AuditFilter};
use spellbar_builtins::ai::tools::Policy;
use spellbar_builtins::general::SettingChange;
use spellbar_builtins::plugins::{CapabilityState, CapabilityUse, PluginPrivacy, Plugins};
use spellbar_core::providers::Command;
use spellbar_core::{ActionContext, ActionError, ActionOutcome, Icon, Outcome};
use spellbar_plugin::PluginId;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::error::CommandError;
use crate::plugins::CapabilityDecision;
use crate::state::AppState;

/// The settings page of the dashboard.
pub const PAGE: &str = "privacy";
/// Most audit entries one request returns.
const MAX_AUDIT_PAGE: usize = 500;

/// "Privacy Dashboard" in root search: opens the dashboard in the settings window.
pub fn dashboard_command(app: &AppHandle) -> Command {
    let app = app.clone();
    Command::new(
        "privacy-dashboard",
        "Privacy Dashboard",
        move |_: &str, _: &ActionContext| -> Result<Outcome, ActionError> {
            let app = app.clone();
            std::thread::spawn(move || crate::settings::open(&app, Some(PAGE)));
            Ok(ActionOutcome::Close.into())
        },
    )
    .with_subtitle("Spellbar")
    .with_icon(Icon::Glyph {
        name: "shield".into(),
    })
    .with_keywords(&[
        "privacy",
        "permissions",
        "capabilities",
        "audit",
        "log",
        "data",
        "plugins",
        "extensions",
    ])
}

/// Everything the dashboard shows but the audit log itself.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyOverview {
    /// Plugins can run on this system.
    pub plugins_available: bool,
    /// Every plugin that is loaded, has approvals or appears in the audit log.
    pub plugins: Vec<PluginPrivacyRow>,
    /// The audit log's size on disk, rotated files included, in bytes.
    pub audit_bytes: f64,
    /// The data Spellbar keeps itself.
    pub stores: Vec<DataStore>,
    /// The tools the on-device model may call, and when each was last called.
    pub ai_tools: Vec<AiToolRow>,
    /// The external AI providers the user added, and what they are used for.
    pub ai_providers: Vec<AiProviderRow>,
}

/// An external AI provider on the dashboard.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderRow {
    /// Its name.
    pub name: String,
    /// Its base URL.
    pub base_url: String,
    /// Whether requests to it leave this computer.
    pub leaves_device: bool,
    /// The features that answer with it: `chat`, `quick-ai`, `commands`, `translate`.
    pub features: Vec<String>,
    /// When a feature last sent it a request, in milliseconds since the Unix epoch.
    pub last_used: Option<f64>,
}

/// A tool the on-device model may call.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AiToolRow {
    /// Its stable key, for Settings › AI.
    pub key: String,
    /// Its title.
    pub title: String,
    /// Who offers it: Spellbar, a plugin's name or an MCP server.
    pub source: String,
    /// How its calls are approved.
    pub policy: Policy,
    /// What it may reach.
    pub capabilities: Vec<String>,
    /// When the model last called it, allowed or not, in milliseconds since the Unix epoch.
    pub last_used: Option<f64>,
}

/// A plugin on the dashboard.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PluginPrivacyRow {
    /// Its ID.
    pub id: String,
    /// Its name; the ID once it is no longer loaded.
    pub name: String,
    /// Its version, if it is loaded.
    pub version: Option<String>,
    /// Its icon.
    pub icon: Icon,
    /// Where it was loaded from, if it is loaded.
    pub folder: Option<String>,
    /// It is loaded now.
    pub loaded: bool,
    /// The user turned it off.
    pub user_disabled: bool,
    /// Why the plugin host turned it off, if it did.
    pub host_disabled: Option<String>,
    /// What it declares, was granted and used.
    pub capabilities: Vec<CapabilityUseRow>,
    /// Bytes of its `LocalStorage`.
    pub storage_bytes: f64,
    /// Bytes of its cache.
    pub cache_bytes: f64,
    /// Its background and tray commands.
    pub scheduled: Vec<ScheduledRow>,
}

/// A capability of a plugin.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityUseRow {
    /// The manifest key.
    pub key: String,
    /// What the manifest declares; `null` when it no longer declares it.
    pub declared: Option<String>,
    /// What the user granted; `null` when nothing is.
    pub granted: Option<String>,
    /// Worth a warning.
    pub warning: bool,
    /// The user's decision.
    pub state: CapabilityDecision,
    /// When it was last asked for, in milliseconds since the Unix epoch.
    pub last_used: Option<f64>,
    /// When it was last allowed.
    pub last_allowed: Option<f64>,
}

/// A command that runs on its own.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledRow {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// `background` or `tray`.
    pub mode: String,
    /// How often it runs, in seconds.
    pub interval_secs: Option<f64>,
    /// Seconds until it runs next.
    pub next_run_secs: Option<f64>,
    /// Its latest run since the app started.
    pub last_run: Option<RunRow>,
}

/// A run of a background or tray command.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RunRow {
    /// When it finished, in milliseconds since the Unix epoch.
    pub time: f64,
    /// How long it took, in milliseconds.
    pub duration_ms: f64,
    /// Why it failed, if it did.
    pub error: Option<String>,
}

/// Data Spellbar keeps itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DataStoreKind {
    /// Copied text, images and files.
    Clipboard,
    /// The names and paths of indexed files.
    FileIndex,
    /// The text inside indexed files, and the text recognized in images.
    ContentIndex,
    /// What ranking learned from the results picked.
    Ranking,
    /// Searches typed in root search.
    SearchHistory,
    /// Values typed into commands' arguments.
    Arguments,
}

/// One kind of data and how much of it there is.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DataStore {
    /// Which.
    pub kind: DataStoreKind,
    /// The feature is on and its data can be read.
    pub available: bool,
    /// Entries: clips, files, learned picks, searches, values.
    pub entries: f64,
    /// Their size, in bytes.
    pub bytes: f64,
}

/// Which audit entries to read.
#[derive(Debug, Clone, Default, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AuditQuery {
    /// Only this plugin's.
    pub plugin: Option<String>,
    /// Only this capability's, by key.
    pub capability: Option<String>,
    /// Only entries at or after this time, in milliseconds since the Unix epoch.
    pub since: Option<f64>,
    /// Only entries before this time: the time of the last entry of the previous page.
    pub before: Option<f64>,
}

impl AuditQuery {
    fn filter(&self) -> AuditFilter {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "times are whole milliseconds well inside u64"
        )]
        let time = |ms: Option<f64>| ms.filter(|ms| ms.is_finite()).map(|ms| ms.max(0.0) as u64);
        AuditFilter {
            plugin: self.plugin.clone().filter(|plugin| !plugin.is_empty()),
            capability: self
                .capability
                .clone()
                .filter(|capability| !capability.is_empty()),
            since: time(self.since),
            before: time(self.before),
        }
    }
}

/// One decision of the broker. Web requests show their method, status and size; their
/// bodies are never kept.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AuditRow {
    /// When, in milliseconds since the Unix epoch.
    pub time: f64,
    /// The plugin.
    pub plugin: String,
    /// The capability key.
    pub capability: String,
    /// What exactly: a host, a path, `write`.
    pub detail: String,
    /// It was allowed.
    pub allowed: bool,
    /// Why it was denied.
    pub reason: Option<String>,
    /// A web request's method.
    pub method: Option<String>,
    /// A web request's status.
    pub status: Option<u16>,
    /// The size of a web request's answer, in bytes.
    pub bytes: Option<f64>,
    /// Why an allowed request failed.
    pub error: Option<String>,
    /// How many identical requests the row stands for: more than one when repeats within an
    /// hour were coalesced.
    pub count: u32,
    /// When the last of coalesced repeats came; `time` is the first.
    pub last_time: Option<f64>,
}

#[expect(
    clippy::cast_precision_loss,
    reason = "sizes and times stay far below 2^53"
)]
fn number(value: u64) -> f64 {
    value as f64
}

fn decision(state: CapabilityState) -> CapabilityDecision {
    match state {
        CapabilityState::Allowed => CapabilityDecision::Allow,
        CapabilityState::Ask => CapabilityDecision::Ask,
        CapabilityState::Denied => CapabilityDecision::Deny,
    }
}

fn capability_row(capability: CapabilityUse) -> CapabilityUseRow {
    CapabilityUseRow {
        key: capability.key,
        declared: capability.declared,
        granted: capability.granted,
        warning: capability.warning,
        state: decision(capability.state),
        last_used: capability.last_used.map(number),
        last_allowed: capability.last_allowed.map(number),
    }
}

fn plugin_row(plugin: PluginPrivacy) -> PluginPrivacyRow {
    PluginPrivacyRow {
        id: plugin.id.to_string(),
        name: plugin.name,
        version: plugin.version,
        icon: plugin.icon.map_or_else(
            || Icon::Glyph {
                name: "blocks".into(),
            },
            |path| Icon::Image {
                path: path.to_string_lossy().into_owned(),
            },
        ),
        folder: plugin.folder.map(|folder| folder.display().to_string()),
        loaded: plugin.loaded,
        user_disabled: plugin.user_disabled,
        host_disabled: plugin.host_disabled,
        capabilities: plugin
            .capabilities
            .into_iter()
            .map(capability_row)
            .collect(),
        storage_bytes: number(plugin.storage_bytes),
        cache_bytes: number(plugin.cache_bytes),
        scheduled: plugin
            .scheduled
            .into_iter()
            .map(|command| ScheduledRow {
                name: command.name,
                title: command.title,
                mode: command.mode.to_owned(),
                interval_secs: command.interval_secs.map(number),
                next_run_secs: command.next_run_secs.map(number),
                last_run: command.last_run.map(|run| RunRow {
                    time: number(run.time),
                    duration_ms: number(run.duration_ms),
                    error: run.error,
                }),
            })
            .collect(),
    }
}

fn audit_row(entry: AuditEntry) -> AuditRow {
    AuditRow {
        time: number(entry.time),
        plugin: entry.plugin,
        capability: entry.capability,
        detail: entry.detail,
        allowed: entry.allowed,
        reason: entry.reason,
        method: entry.method,
        status: entry.status,
        bytes: entry.bytes.map(number),
        error: entry.error,
        count: entry.count,
        last_time: entry.last_time.map(number),
    }
}

fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |metadata| metadata.len())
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

#[expect(
    clippy::needless_pass_by_value,
    reason = "called with whatever error a step returns"
)]
fn failed(message: impl ToString) -> CommandError {
    CommandError::Failed(message.to_string())
}

/// The data Spellbar keeps itself, by kind.
fn data_stores(state: &AppState, data_dir: Option<&Path>) -> Vec<DataStore> {
    let usage = state
        .engine
        .store()
        .data_usage()
        .inspect_err(|error| log::warn!("cannot measure the database: {error}"))
        .ok();
    let from_usage = |kind, pick: fn(&spellbar_store::DataUsage) -> spellbar_store::Usage| {
        let found = usage.as_ref().map(pick);
        DataStore {
            kind,
            available: found.is_some(),
            entries: number(found.map_or(0, |usage| usage.rows)),
            bytes: number(found.map_or(0, |usage| usage.bytes)),
        }
    };
    let mut clipboard = from_usage(DataStoreKind::Clipboard, |usage| usage.clipboard);
    clipboard.available = state.clipboard.is_some();
    let file_index = DataStore {
        kind: DataStoreKind::FileIndex,
        available: state.files.is_some(),
        entries: number(state.files.as_ref().map_or(0, |files| {
            u64::try_from(files.index.status().entries).unwrap_or(u64::MAX)
        })),
        bytes: number(
            data_dir
                .map(|dir| file_size(&dir.join(crate::files::INDEX_FILE)))
                .unwrap_or_default(),
        ),
    };
    let content_index = DataStore {
        kind: DataStoreKind::ContentIndex,
        available: state
            .files
            .as_ref()
            .is_some_and(|files| files.content_index.is_enabled()),
        entries: number(
            state
                .files
                .as_ref()
                .map_or(0, |files| files.content_index.status().indexed),
        ),
        bytes: number(
            state
                .files
                .as_ref()
                .map_or(0, |files| files.content_index.status().disk_bytes),
        ),
    };
    vec![
        clipboard,
        file_index,
        content_index,
        from_usage(DataStoreKind::Ranking, |usage| usage.frecency),
        from_usage(DataStoreKind::SearchHistory, |usage| usage.search_history),
        from_usage(DataStoreKind::Arguments, |usage| usage.arguments),
    ]
}

/// Entries of the audit log looked at for when each tool was last called.
const TOOL_AUDIT_PAGE: usize = 500;

/// The AI tools and when the model last called each, from the audit log.
fn ai_tools(state: &AppState) -> Vec<AiToolRow> {
    let Some(ai) = &state.ai else {
        return Vec::new();
    };
    let calls = state
        .plugins
        .as_ref()
        .and_then(|plugins| {
            let filter = AuditFilter {
                capability: Some(spellbar_builtins::plugins::tools::AI_TOOLS.into()),
                ..AuditFilter::default()
            };
            plugins
                .audit(&filter, TOOL_AUDIT_PAGE)
                .inspect_err(|error| log::warn!("cannot read the audit log: {error}"))
                .ok()
        })
        .unwrap_or_default();
    ai.tools
        .all()
        .into_iter()
        .map(|tool| {
            let owner = tool.source.audit_id();
            let last_used = calls
                .iter()
                .filter(|entry| entry.plugin == owner && entry.detail == tool.title)
                .map(AuditEntry::latest)
                .max()
                .map(number);
            AiToolRow {
                policy: ai.tools.policy(&tool.key, tool.default_policy),
                key: tool.key,
                title: tool.title,
                source: tool.source.label(),
                capabilities: tool.capabilities,
                last_used,
            }
        })
        .collect()
}

/// The external providers, which features use them and when each was last asked.
fn ai_providers(state: &AppState) -> Vec<AiProviderRow> {
    let Some(ai) = &state.ai else {
        return Vec::new();
    };
    let config = ai.providers.config();
    if config.providers.is_empty() {
        return Vec::new();
    }
    let requests = state
        .plugins
        .as_ref()
        .and_then(|plugins| {
            let filter = AuditFilter {
                capability: Some(crate::ai::providers::AI_PROVIDER.into()),
                ..AuditFilter::default()
            };
            plugins
                .audit(&filter, TOOL_AUDIT_PAGE)
                .inspect_err(|error| log::warn!("cannot read the audit log: {error}"))
                .ok()
        })
        .unwrap_or_default();
    config
        .providers
        .iter()
        .map(|provider| {
            let prefix = format!("{} · ", provider.name);
            AiProviderRow {
                name: provider.name.clone(),
                base_url: provider.base_url.clone(),
                leaves_device: provider.leaves_device(),
                features: config
                    .features
                    .iter()
                    .filter(|(_, id)| **id == provider.id)
                    .map(|(feature, _)| feature.clone())
                    .collect(),
                last_used: requests
                    .iter()
                    .filter(|entry| entry.detail.starts_with(&prefix))
                    .map(AuditEntry::latest)
                    .max()
                    .map(number),
            }
        })
        .collect()
}

/// Plugins, their capabilities, data and schedules, and Spellbar's own data.
#[tauri::command]
pub async fn privacy_overview(state: State<'_, AppState>) -> Result<PrivacyOverview, CommandError> {
    let data_dir: Option<PathBuf> = crate::paths::data_dir().ok();
    let stores = data_stores(&state, data_dir.as_deref());
    let ai_tools = ai_tools(&state);
    let ai_providers = ai_providers(&state);
    Ok(match &state.plugins {
        Some(plugins) => PrivacyOverview {
            plugins_available: true,
            plugins: plugins.privacy().into_iter().map(plugin_row).collect(),
            audit_bytes: number(plugins.audit_size()),
            stores,
            ai_tools,
            ai_providers,
        },
        None => PrivacyOverview {
            plugins_available: false,
            plugins: Vec::new(),
            audit_bytes: 0.0,
            stores,
            ai_tools,
            ai_providers,
        },
    })
}

/// A page of the audit log, newest first: at most `limit` entries (500 at most) that
/// `query` accepts. The next page asks for entries before the last one's time.
#[tauri::command]
pub async fn privacy_audit(
    state: State<'_, AppState>,
    query: AuditQuery,
    limit: u32,
) -> Result<Vec<AuditRow>, CommandError> {
    let limit = usize::try_from(limit)
        .unwrap_or(MAX_AUDIT_PAGE)
        .min(MAX_AUDIT_PAGE);
    Ok(plugins_of(&state)?
        .audit(&query.filter(), limit)
        .map_err(failed)?
        .into_iter()
        .map(audit_row)
        .collect())
}

/// Saves the audit entries `query` accepts as a JSON array, oldest first, where the user
/// picks in the save dialog. Returns how many were saved; `null` when they cancelled.
#[tauri::command]
pub async fn export_privacy_audit(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    query: AuditQuery,
) -> Result<Option<u32>, CommandError> {
    let plugins = plugins_of(&state)?;
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Export Audit Log")
        .set_parent(&window)
        .set_file_name("spellbar-audit-log.json")
        .add_filter("JSON", &["json"]);
    if let Ok(dir) = app.path().download_dir() {
        dialog = dialog.set_directory(dir);
    }
    let Some(path) = dialog
        .blocking_save_file()
        .and_then(|path| path.into_path().ok())
    else {
        return Ok(None);
    };
    let count = write_export(plugins, &query.filter(), &path).map_err(failed)?;
    Ok(Some(u32::try_from(count).unwrap_or(u32::MAX)))
}

fn write_export(plugins: &Plugins, filter: &AuditFilter, path: &Path) -> std::io::Result<usize> {
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    let count = plugins.export_audit(filter, &mut out)?;
    out.flush()?;
    Ok(count)
}

/// Deletes a plugin's `LocalStorage` and cache. Its preferences and approvals stay.
#[tauri::command]
pub async fn clear_plugin_data(
    state: State<'_, AppState>,
    plugin: String,
) -> Result<(), CommandError> {
    plugins_of(&state)?
        .clear_data(&plugin_id(&plugin)?)
        .map_err(failed)
}

/// Forgets the approvals of a plugin that is no longer loaded.
#[tauri::command]
pub async fn forget_plugin_approvals(
    state: State<'_, AppState>,
    plugin: String,
) -> Result<(), CommandError> {
    plugins_of(&state)?
        .forget_approvals(&plugin_id(&plugin)?)
        .map_err(failed)
}

/// Turns a plugin off or back on, in `[plugins] disabled` of the settings file.
#[tauri::command]
pub async fn set_plugin_enabled(
    state: State<'_, AppState>,
    plugin: String,
    enabled: bool,
) -> Result<(), CommandError> {
    let id = plugin_id(&plugin)?.to_string();
    let runtime = state.settings_runtime();
    let mut disabled = runtime.settings().plugins.disabled;
    disabled.retain(|other| *other != id);
    if !enabled {
        disabled.push(id);
    }
    runtime
        .store
        .edit(|file| file.apply(&SettingChange::DisabledPlugins(disabled.clone())))
        .map_err(failed)?;
    // The settings file applies this too; turning off at once keeps a running background
    // command from starting in between.
    if let Some(plugins) = &state.plugins {
        plugins.set_disabled(&disabled);
    }
    Ok(())
}

/// Clears one kind of Spellbar's own data. The file index is read again from scratch.
#[tauri::command]
pub async fn clear_data_store(
    state: State<'_, AppState>,
    kind: DataStoreKind,
) -> Result<(), CommandError> {
    let store = state.engine.store();
    match kind {
        DataStoreKind::Clipboard => {
            state
                .clipboard
                .as_ref()
                .ok_or_else(|| failed("Clipboard history is not available"))?
                .clear(false)?;
        }
        DataStoreKind::FileIndex => {
            state
                .files
                .as_ref()
                .ok_or_else(|| failed("File search is not available"))?
                .index
                .rebuild();
        }
        DataStoreKind::ContentIndex => {
            state
                .files
                .as_ref()
                .ok_or_else(|| failed("File search is not available"))?
                .content_index
                .rebuild();
        }
        DataStoreKind::Ranking => state.engine.reset_all_ranking().map_err(failed)?,
        DataStoreKind::SearchHistory => store.clear_history().map_err(failed)?,
        DataStoreKind::Arguments => store.forget_all_arguments().map_err(failed)?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_queries_ignore_empty_filters_and_odd_times() {
        let query = AuditQuery {
            plugin: Some(String::new()),
            capability: Some("network".into()),
            since: Some(f64::NAN),
            before: Some(1_700_000_000_123.0),
        };
        assert_eq!(
            query.filter(),
            AuditFilter {
                plugin: None,
                capability: Some("network".into()),
                since: None,
                before: Some(1_700_000_000_123),
            }
        );
    }

    #[test]
    fn web_requests_keep_method_status_and_size() {
        let row = audit_row(AuditEntry {
            time: 5,
            plugin: "acme.hello".into(),
            capability: "network".into(),
            detail: "api.example.com".into(),
            allowed: true,
            method: Some("POST".into()),
            status: Some(201),
            bytes: Some(42),
            ..AuditEntry::default()
        });
        assert_eq!(row.method.as_deref(), Some("POST"));
        assert_eq!((row.status, row.bytes), (Some(201), Some(42.0)));
        assert_eq!((row.count, row.last_time), (1, None));
    }

    #[test]
    fn coalesced_repeats_keep_their_count_and_last_time() {
        let row = audit_row(AuditEntry {
            time: 5,
            plugin: "acme.monitor".into(),
            capability: "system.stats".into(),
            allowed: true,
            count: 240,
            last_time: Some(9),
            ..AuditEntry::default()
        });
        assert_eq!((row.time, row.count, row.last_time), (5.0, 240, Some(9.0)));
    }
}
