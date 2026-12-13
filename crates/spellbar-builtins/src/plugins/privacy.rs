//! What plugins did and keep, for the privacy dashboard (EXT-11): per plugin, what its
//! manifest declares beside what the user granted, when it last used each capability, the
//! data it stores, and when its background and tray commands ran; and the actions the
//! dashboard offers (clear a plugin's data, turn a plugin off).
//!
//! The audit log itself is the broker's; [`Plugins::audit`] reads pages of it, newest first.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::sync::PoisonError;
use std::time::Instant;

use spellbar_broker::{AuditEntry, AuditFilter, Grant, LastUse};
use spellbar_plugin::manifest::CommandMode;
use spellbar_plugin::{Capabilities, PluginId};

use super::scheduler::Job;
use super::{CapabilityState, Entry, Plugins, lock};

/// What came of the latest run of a background or tray command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    /// When it finished, in milliseconds since the Unix epoch.
    pub time: u64,
    /// How long it took, in milliseconds.
    pub duration_ms: u64,
    /// Why it failed, if it did.
    pub error: Option<String>,
}

/// One plugin as the privacy dashboard shows it.
#[derive(Debug, Clone)]
pub struct PluginPrivacy {
    /// Its ID.
    pub id: PluginId,
    /// Its name; the ID for a plugin that is no longer loaded.
    pub name: String,
    /// Its version, if it is loaded.
    pub version: Option<String>,
    /// Its icon, if it has one.
    pub icon: Option<PathBuf>,
    /// Where it was loaded from, if it is loaded.
    pub folder: Option<PathBuf>,
    /// Whether it is loaded now; the log and the approvals outlive a plugin.
    pub loaded: bool,
    /// Whether the user turned it off.
    pub user_disabled: bool,
    /// Why the plugin host turned it off, if it did.
    pub host_disabled: Option<String>,
    /// Every capability it declares or was granted, with its use.
    pub capabilities: Vec<CapabilityUse>,
    /// Bytes of its `LocalStorage`.
    pub storage_bytes: u64,
    /// Bytes of its cache.
    pub cache_bytes: u64,
    /// Its background and tray commands.
    pub scheduled: Vec<ScheduledCommand>,
}

/// A capability of a plugin: declared, granted and used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityUse {
    /// The manifest key.
    pub key: String,
    /// What the manifest declares, in words; `None` when it no longer declares it.
    pub declared: Option<String>,
    /// What the user granted, in words; `None` when nothing is granted.
    pub granted: Option<String>,
    /// Worth a warning.
    pub warning: bool,
    /// The user's decision.
    pub state: CapabilityState,
    /// When it was last asked for, allowed or not.
    pub last_used: Option<u64>,
    /// When it was last allowed.
    pub last_allowed: Option<u64>,
}

/// A command that runs on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledCommand {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// `background` or `tray`.
    pub mode: &'static str,
    /// How often it runs, in seconds; `None` for a tray menu that renders once.
    pub interval_secs: Option<u64>,
    /// Seconds until its next run, if it is on the timetable.
    pub next_run_secs: Option<u64>,
    /// Its latest run since the app started.
    pub last_run: Option<RunRecord>,
}

impl Plugins {
    /// Every plugin that is loaded, has approvals or appears in the audit log, loaded ones
    /// first in folder order.
    pub fn privacy(&self) -> Vec<PluginPrivacy> {
        let api = &self.inner.api;
        let last_uses = api.broker.last_uses().unwrap_or_else(|error| {
            log::warn!("cannot read the plugin audit log: {error}");
            BTreeMap::new()
        });
        let grants: BTreeMap<PluginId, Grant> = api.broker.grants().into_iter().collect();
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for entry in self.entries().iter() {
            let Entry::Ready(package) = entry else {
                continue;
            };
            let manifest = &package.manifest;
            seen.insert(manifest.id.clone());
            out.push(PluginPrivacy {
                id: manifest.id.clone(),
                name: manifest.name.clone(),
                version: Some(manifest.version.to_string()),
                icon: manifest.icon.as_ref().map(|icon| package.asset(icon)),
                folder: Some(package.root.clone()),
                loaded: true,
                user_disabled: self.is_disabled(&manifest.id),
                host_disabled: self.inner.host.disabled_reason(&manifest.id),
                capabilities: capability_uses(
                    &manifest.id,
                    &manifest.capabilities,
                    &api.broker
                        .unapproved(&manifest.id, &manifest.capabilities)
                        .iter()
                        .map(|info| info.key)
                        .collect::<Vec<_>>(),
                    grants.get(&manifest.id),
                    &last_uses,
                ),
                storage_bytes: api.storage.disk_size(&manifest.id),
                cache_bytes: api.cache.disk_size(&manifest.id),
                scheduled: self.scheduled(&manifest.id),
            });
        }
        // Plugins no longer loaded that the log or the approvals still know.
        let others: BTreeSet<String> = last_uses
            .keys()
            .map(|(plugin, _)| plugin.clone())
            .chain(grants.keys().map(ToString::to_string))
            .collect();
        for id in others {
            let Ok(id) = PluginId::parse(&id) else {
                continue;
            };
            if seen.contains(&id) {
                continue;
            }
            out.push(PluginPrivacy {
                name: id.to_string(),
                version: None,
                icon: None,
                folder: None,
                loaded: false,
                user_disabled: self.is_disabled(&id),
                host_disabled: None,
                capabilities: capability_uses(
                    &id,
                    &Capabilities::default(),
                    &[],
                    grants.get(&id),
                    &last_uses,
                ),
                storage_bytes: api.storage.disk_size(&id),
                cache_bytes: api.cache.disk_size(&id),
                scheduled: Vec::new(),
                id,
            });
        }
        out
    }

    /// The background and tray commands of `plugin`, with their timetable and last runs.
    fn scheduled(&self, plugin: &PluginId) -> Vec<ScheduledCommand> {
        let Some(package) = self.package(plugin) else {
            return Vec::new();
        };
        let schedule = lock(&self.inner.timetable.schedule);
        let runs = lock(&self.inner.runs);
        let now = Instant::now();
        package
            .manifest
            .commands
            .iter()
            .filter(|command| matches!(command.mode, CommandMode::Background | CommandMode::Tray))
            .map(|command| {
                let job = Job {
                    plugin: plugin.clone(),
                    command: command.name.clone(),
                };
                let interval_secs = command
                    .interval
                    .map(|interval| interval.duration().as_secs());
                ScheduledCommand {
                    name: command.name.clone(),
                    title: command.title.clone(),
                    mode: command.mode.as_str(),
                    interval_secs,
                    // A tray menu without an interval is on the timetable a year ahead.
                    next_run_secs: schedule
                        .due(&job)
                        .filter(|_| interval_secs.is_some())
                        .map(|due| due.saturating_duration_since(now).as_secs()),
                    last_run: runs.get(&job).cloned(),
                }
            })
            .collect()
    }

    /// A page of the audit log, newest first.
    pub fn audit(&self, filter: &AuditFilter, limit: usize) -> io::Result<Vec<AuditEntry>> {
        self.inner.api.broker.audit_page(filter, limit)
    }

    /// Writes the audit entries `filter` accepts as a JSON array; returns how many.
    pub fn export_audit(
        &self,
        filter: &AuditFilter,
        out: &mut impl io::Write,
    ) -> io::Result<usize> {
        self.inner.api.broker.export_audit(filter, out)
    }

    /// Adds `entry` to the audit log: for what Spellbar itself sends away on the user's
    /// behalf, such as requests to an external AI provider.
    pub fn record_audit(&self, entry: &AuditEntry) {
        self.inner.api.broker.record(entry);
    }

    /// The size of the audit log, in bytes.
    pub fn audit_size(&self) -> u64 {
        self.inner.api.broker.audit_size()
    }

    /// Deletes what `plugin` keeps in its `LocalStorage` and cache, and its sign-ins. Its
    /// preferences and the user's approvals stay. A running plugin starts over with a fresh runtime, so nothing
    /// it read before lingers in memory.
    pub fn clear_data(&self, plugin: &PluginId) -> io::Result<()> {
        let api = &self.inner.api;
        api.storage.forget(plugin)?;
        api.cache.forget(plugin)?;
        if let Some(package) = api.package(plugin) {
            for provider in &package.manifest.capabilities.oauth {
                api.oauth
                    .sign_out(plugin, provider)
                    .map_err(io::Error::other)?;
            }
        }
        self.inner.host.unload(plugin);
        api.runtime_gone(plugin);
        Ok(())
    }

    /// Forgets every approval of `plugin`, for a plugin that is no longer loaded. Its log
    /// entries stay.
    pub fn forget_approvals(&self, plugin: &PluginId) -> io::Result<()> {
        self.inner.api.broker.forget(plugin)
    }

    /// Turns plugins off (or back on) by ID, as `[plugins] disabled` in the settings lists
    /// them: their commands leave root search, stop running on their own and their tray
    /// icons go.
    pub fn set_disabled(&self, ids: &[String]) {
        let disabled: BTreeSet<PluginId> = ids
            .iter()
            .filter_map(|id| PluginId::parse(id).ok())
            .collect();
        let previous = std::mem::replace(
            &mut *self
                .inner
                .disabled
                .write()
                .unwrap_or_else(PoisonError::into_inner),
            disabled.clone(),
        );
        if previous == disabled {
            return;
        }
        for plugin in disabled.difference(&previous) {
            let trays: Vec<u64> = {
                let mut trays = lock(&self.inner.trays);
                let views = trays
                    .iter()
                    .filter(|((owner, _), _)| owner == plugin)
                    .map(|(_, view)| *view)
                    .collect();
                trays.retain(|(owner, _), _| owner != plugin);
                views
            };
            for view in trays {
                self.close_view(plugin, view);
            }
            self.inner.host.unload(plugin);
            self.inner.api.runtime_gone(plugin);
        }
        // Widgets of plugins turned off or on show it.
        let changed: BTreeSet<PluginId> =
            disabled.symmetric_difference(&previous).cloned().collect();
        self.reset_widgets(&|plugin| changed.contains(plugin));
        self.reschedule();
        self.rebuild_items();
        let ui = &self.inner.api.ui;
        ui.plugins_changed();
        ui.trays_changed();
    }

    /// Whether the user turned `plugin` off.
    pub fn is_disabled(&self, plugin: &PluginId) -> bool {
        self.inner
            .disabled
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(plugin)
    }

    /// Records the end of a run of a background or tray command that started at `started`.
    pub(super) fn record_run(
        &self,
        plugin: &PluginId,
        command: &str,
        started: Instant,
        error: Option<String>,
    ) {
        let record = RunRecord {
            time: super::now_ms(),
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            error,
        };
        lock(&self.inner.runs).insert(
            Job {
                plugin: plugin.clone(),
                command: command.to_owned(),
            },
            record,
        );
    }
}

/// The capabilities of a plugin: each one its manifest declares, then any it was granted
/// that the manifest no longer declares. `unapproved` are the declared keys the grant does
/// not cover.
fn capability_uses(
    plugin: &PluginId,
    declared: &Capabilities,
    unapproved: &[&str],
    grant: Option<&Grant>,
    last_uses: &BTreeMap<(String, String), LastUse>,
) -> Vec<CapabilityUse> {
    let granted = grant
        .map(|grant| grant.capabilities.describe())
        .unwrap_or_default();
    let revoked = |key: &str| grant.is_some_and(|grant| grant.revoked.iter().any(|k| k == key));
    let declared = declared.describe();
    let mut keys: Vec<&'static str> = declared.iter().map(|info| info.key).collect();
    for info in &granted {
        if !keys.contains(&info.key) {
            keys.push(info.key);
        }
    }
    keys.into_iter()
        .map(|key| {
            let declared_info = declared.iter().find(|info| info.key == key);
            let granted_info = granted.iter().find(|info| info.key == key);
            let last = last_uses.get(&(plugin.to_string(), key.to_owned()));
            let granted_text = granted_info.map(|info| info.summary.clone());
            let state = if revoked(key) {
                CapabilityState::Denied
            } else if declared_info.is_some() && unapproved.contains(&key) {
                CapabilityState::Ask
            } else if declared_info.is_some() || granted_info.is_some() {
                CapabilityState::Allowed
            } else {
                CapabilityState::Ask
            };
            CapabilityUse {
                key: key.to_owned(),
                declared: declared_info.map(|info| info.summary.clone()),
                granted: granted_text.filter(|_| !revoked(key)),
                warning: declared_info
                    .or(granted_info)
                    .is_some_and(|info| info.warning),
                state,
                last_used: last.map(|last| last.time),
                last_allowed: last.and_then(|last| last.allowed),
            }
        })
        .collect()
}
