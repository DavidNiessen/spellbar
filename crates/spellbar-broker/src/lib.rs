//! The capability broker (EXT-3, architecture section 7).
//!
//! Every privileged request of a plugin goes through [`Broker::check`] in the main process,
//! with the plugin's ID (which the host cannot forge, since each plugin has a runtime of its
//! own) and what its manifest declares. A request is allowed only when the manifest declares
//! a capability covering it **and** the user approved that capability **and** did not
//! revoke it since. Every decision is appended to the [`AuditLog`].
//!
//! A declared but unapproved capability is denied with [`Denial::NotApproved`]; the app then
//! asks the user on first use and records the answer with [`Broker::approve_key`] (always),
//! by allowing the one request (once), or with [`Broker::revoke`] (deny).

#![warn(missing_docs)]

pub mod audit;
pub mod grants;
pub mod lock;
pub mod request;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use spellbar_plugin::{Capabilities, CapabilityInfo, PluginId};

pub use audit::{AuditEntry, AuditFilter, AuditLog, LastUse, LastUses};
pub use grants::{Grant, GrantSource, GrantStore};
pub use lock::{
    Install, LOCK_FILE, LockedMarketplace, LockedPlugin, LockedSource, PluginsLock, Resolved,
};
pub use request::{Request, covers};

/// File name of the approvals in the data folder before `plugins.lock` (read once, to carry
/// them over).
pub const LEGACY_GRANTS_FILE: &str = "plugin-grants.json";
/// File name of the audit log in the data folder.
pub const AUDIT_FILE: &str = "plugin-audit.log";

/// The broker's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Go ahead.
    Allowed,
    /// Refused; the plugin gets a `PermissionDenied` error.
    Denied(Denial),
}

/// Why a request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    /// The manifest does not declare a capability that covers it.
    NotDeclared,
    /// Declared, but the user has not approved it.
    NotApproved,
    /// The user revoked the capability.
    Revoked,
}

impl Denial {
    /// The message the plugin's developer sees, and the user when the plugin does not
    /// handle it: it says where to change the decision.
    pub fn message(self, request: &Request) -> String {
        let key = request.capability();
        let what = match request.detail() {
            detail if detail.is_empty() => key.to_owned(),
            detail => format!("{key} ({detail})"),
        };
        match self {
            Self::NotDeclared => {
                format!("{what} is not declared in the plugin's capabilities")
            }
            Self::NotApproved => format!(
                "{what} is not allowed yet: run one of the plugin's commands to be asked, or allow it in Settings › Extensions"
            ),
            Self::Revoked => {
                format!("{key} is turned off for this plugin in Settings › Extensions")
            }
        }
    }

    fn reason(self) -> &'static str {
        match self {
            Self::NotDeclared => "not declared",
            Self::NotApproved => "not approved",
            Self::Revoked => "revoked",
        }
    }
}

/// Approvals and the audit log, shared by every caller.
#[derive(Debug)]
pub struct Broker {
    home: PathBuf,
    grants: Mutex<GrantStore>,
    audit: Mutex<AuditLog>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

impl Broker {
    /// The broker with every file in `dir`; `home` expands `~` in file globs.
    pub fn open(dir: &Path, home: PathBuf) -> io::Result<Self> {
        Self::open_in(dir, dir, home)
    }

    /// The broker with `plugins.lock` in `config_dir` and the audit log in `data_dir`, where
    /// an old `plugin-grants.json` is carried over from; `home` expands `~` in file globs.
    pub fn open_in(config_dir: &Path, data_dir: &Path, home: PathBuf) -> io::Result<Self> {
        Ok(Self {
            home,
            grants: Mutex::new(GrantStore::open(
                &config_dir.join(LOCK_FILE),
                Some(&data_dir.join(LEGACY_GRANTS_FILE)),
            )?),
            audit: Mutex::new(AuditLog::new(data_dir.join(AUDIT_FILE))),
        })
    }

    /// The lock file as it is now: installed plugins, added marketplaces and approvals.
    pub fn plugins_lock(&self) -> PluginsLock {
        lock(&self.grants).lock().clone()
    }

    /// Changes the lock file (installs, marketplaces) and writes it.
    pub fn update_lock<T>(&self, change: impl FnOnce(&mut PluginsLock) -> T) -> io::Result<T> {
        lock(&self.grants).update_lock(change)
    }

    /// Decides a request of `plugin`, whose manifest declares `declared`, and records the
    /// decision.
    pub fn check(&self, plugin: &PluginId, declared: &Capabilities, request: &Request) -> Decision {
        let decision = self.decide(plugin, declared, request);
        self.record(&Self::entry(plugin, request, decision));
        decision
    }

    /// The audit entry for `decision` on `request`, timed now; callers add what they learn
    /// later (a web request's status) before they [`record`](Self::record) it.
    pub fn entry(plugin: &PluginId, request: &Request, decision: Decision) -> AuditEntry {
        AuditEntry {
            time: now_ms(),
            plugin: plugin.to_string(),
            capability: request.capability().to_owned(),
            detail: request.detail(),
            allowed: decision == Decision::Allowed,
            reason: match decision {
                Decision::Allowed => None,
                Decision::Denied(denial) => Some(denial.reason().to_owned()),
            },
            ..AuditEntry::default()
        }
    }

    /// Appends an entry to the audit log; a log that cannot be written is reported, not
    /// fatal.
    pub fn record(&self, entry: &AuditEntry) {
        if let Err(error) = lock(&self.audit).append(entry) {
            log::warn!("cannot write the plugin audit log: {error}");
        }
    }

    /// Decides a request without recording it, for callers that record the outcome
    /// themselves: after asking the user, or with a web request's answer.
    pub fn decide(
        &self,
        plugin: &PluginId,
        declared: &Capabilities,
        request: &Request,
    ) -> Decision {
        if !covers(declared, request, &self.home) {
            return Decision::Denied(Denial::NotDeclared);
        }
        let grants = lock(&self.grants);
        let Some(grant) = grants.get(plugin) else {
            return Decision::Denied(Denial::NotApproved);
        };
        if grant.revoked.iter().any(|key| key == request.capability()) {
            return Decision::Denied(Denial::Revoked);
        }
        if covers(&grant.capabilities, request, &self.home) {
            Decision::Allowed
        } else {
            Decision::Denied(Denial::NotApproved)
        }
    }

    /// Records that the user (or a development setup) approved `capabilities` for `plugin`.
    pub fn approve(
        &self,
        plugin: &PluginId,
        capabilities: Capabilities,
        source: GrantSource,
    ) -> io::Result<()> {
        lock(&self.grants).approve(plugin, capabilities, source, now_ms())
    }

    /// The user allowed a capability for good when it was first used: approves what
    /// `declared` lists under `key`, in addition to what was approved before, and turns the
    /// capability back on if it was off.
    pub fn approve_key(
        &self,
        plugin: &PluginId,
        declared: &Capabilities,
        key: &str,
    ) -> io::Result<()> {
        let mut grants = lock(&self.grants);
        let (mut capabilities, source) = grants.get(plugin).map_or_else(
            || (Capabilities::default(), GrantSource::User),
            |grant| (grant.capabilities.clone(), grant.source),
        );
        copy_key(&mut capabilities, declared, key);
        grants.approve(plugin, capabilities, source, now_ms())?;
        grants.restore(plugin, key)
    }

    /// The user wants to be asked again: forgets the approval of what `key` covers, so
    /// the next use asks, and turns the capability back on if it was off.
    pub fn unapprove_key(&self, plugin: &PluginId, key: &str) -> io::Result<()> {
        let mut grants = lock(&self.grants);
        let Some(grant) = grants.get(plugin).cloned() else {
            return Ok(());
        };
        let mut capabilities = grant.capabilities;
        copy_key(&mut capabilities, &Capabilities::default(), key);
        grants.approve(plugin, capabilities, grant.source, now_ms())?;
        grants.restore(plugin, key)
    }

    /// Turns off one capability of `plugin` by its key.
    pub fn revoke(&self, plugin: &PluginId, key: &str) -> io::Result<()> {
        lock(&self.grants).revoke(plugin, key)
    }

    /// Turns a revoked capability back on.
    pub fn restore(&self, plugin: &PluginId, key: &str) -> io::Result<()> {
        lock(&self.grants).restore(plugin, key)
    }

    /// Forgets the approvals of an uninstalled plugin. The audit log keeps its entries.
    pub fn forget(&self, plugin: &PluginId) -> io::Result<()> {
        lock(&self.grants).forget(plugin)
    }

    /// The approval of `plugin`.
    pub fn grant(&self, plugin: &PluginId) -> Option<Grant> {
        lock(&self.grants).get(plugin).cloned()
    }

    /// What `declared` asks for beyond what was approved, for the dialog shown before an
    /// install or after an update that widens the capabilities. Empty when nothing new.
    pub fn unapproved(&self, plugin: &PluginId, declared: &Capabilities) -> Vec<CapabilityInfo> {
        let grants = lock(&self.grants);
        let granted = grants
            .get(plugin)
            .map(|grant| grant.capabilities.clone())
            .unwrap_or_default();
        declared
            .describe()
            .into_iter()
            .filter(|info| !key_covered(declared, &granted, info.key))
            .collect()
    }

    /// The audit log, oldest first, optionally of one plugin.
    pub fn audit(&self, plugin: Option<&PluginId>) -> io::Result<Vec<AuditEntry>> {
        lock(&self.audit).read(plugin)
    }

    /// At most `limit` audit entries that `filter` accepts, newest first.
    pub fn audit_page(&self, filter: &AuditFilter, limit: usize) -> io::Result<Vec<AuditEntry>> {
        lock(&self.audit).query(filter, limit)
    }

    /// When each plugin last used each capability, by plugin and capability key.
    pub fn last_uses(&self) -> io::Result<LastUses> {
        lock(&self.audit).last_uses().cloned()
    }

    /// Writes the audit entries `filter` accepts as a JSON array, oldest first; returns how
    /// many.
    pub fn export_audit(
        &self,
        filter: &AuditFilter,
        out: &mut impl io::Write,
    ) -> io::Result<usize> {
        lock(&self.audit).export(filter, out)
    }

    /// The size of the audit log with its rotated files, in bytes.
    pub fn audit_size(&self) -> u64 {
        lock(&self.audit).size()
    }

    /// Every approval, by plugin.
    pub fn grants(&self) -> Vec<(PluginId, Grant)> {
        lock(&self.grants)
            .all()
            .map(|(plugin, grant)| (plugin.clone(), grant.clone()))
            .collect()
    }
}

/// Sets what `target` lists under `key` to what `source` lists there.
fn copy_key(target: &mut Capabilities, source: &Capabilities, key: &str) {
    match key {
        "network" => target.network.clone_from(&source.network),
        "fs.read" => target.fs_read.clone_from(&source.fs_read),
        "fs.write" => target.fs_write.clone_from(&source.fs_write),
        "clipboard" => target.clipboard.clone_from(&source.clipboard),
        "clipboard.history" => target.clipboard_history = source.clipboard_history,
        "shell" => target.shell.clone_from(&source.shell),
        "selection" => target.selection = source.selection,
        "apps" => target.apps = source.apps,
        "windows" => target.windows = source.windows,
        "notifications" => target.notifications = source.notifications,
        "system.stats" => target.system_stats = source.system_stats,
        "ai" => target.ai = source.ai,
        "ai.tools" => target.ai_tools = source.ai_tools,
        "oauth" => target.oauth.clone_from(&source.oauth),
        _ => {}
    }
}

/// Whether everything `declared` lists under `key` is also in `granted`.
/// Whether `granted` covers everything `declared` lists under the capability `key`.
pub fn key_covered(declared: &Capabilities, granted: &Capabilities, key: &str) -> bool {
    fn subset<T: PartialEq>(declared: &[T], granted: &[T]) -> bool {
        declared.iter().all(|item| granted.contains(item))
    }
    match key {
        "network" => subset(&declared.network, &granted.network),
        "fs.read" => subset(&declared.fs_read, &granted.fs_read),
        "fs.write" => subset(&declared.fs_write, &granted.fs_write),
        "clipboard" => subset(&declared.clipboard, &granted.clipboard),
        "clipboard.history" => !declared.clipboard_history || granted.clipboard_history,
        "shell" => subset(&declared.shell, &granted.shell),
        "selection" => !declared.selection || granted.selection,
        "apps" => !declared.apps || granted.apps,
        "windows" => !declared.windows || granted.windows,
        "notifications" => !declared.notifications || granted.notifications,
        "system.stats" => !declared.system_stats || granted.system_stats,
        "ai" => !declared.ai || granted.ai,
        "ai.tools" => !declared.ai_tools || granted.ai_tools,
        "oauth" => subset(&declared.oauth, &granted.oauth),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use spellbar_plugin::manifest::ClipboardAccess;

    use super::*;

    fn caps(value: serde_json::Value) -> Capabilities {
        serde_json::from_value(value).expect("capabilities")
    }

    fn plugin() -> PluginId {
        PluginId::parse("acme.hello").expect("id")
    }

    const WRITE: Request = Request::Clipboard(ClipboardAccess::Write);

    #[test]
    fn decisions() {
        let dir = tempfile::tempdir().expect("tempdir");
        let broker = Broker::open(dir.path(), "/home/ada".into()).expect("open");
        let declared = caps(json!({ "clipboard": ["write"], "network": ["api.example.com"] }));
        let read = Request::Clipboard(ClipboardAccess::Read);
        let api = Request::Network {
            host: "api.example.com".into(),
            port: None,
        };

        // Nothing approved yet.
        assert_eq!(
            broker.check(&plugin(), &declared, &WRITE),
            Decision::Denied(Denial::NotApproved)
        );
        // Approve the clipboard only.
        broker
            .approve(
                &plugin(),
                caps(json!({ "clipboard": ["write"] })),
                GrantSource::User,
            )
            .expect("approve");
        assert_eq!(
            broker.check(&plugin(), &declared, &WRITE),
            Decision::Allowed
        );
        assert_eq!(
            broker.check(&plugin(), &declared, &api),
            Decision::Denied(Denial::NotApproved)
        );
        // Undeclared, even though nothing else stands in the way.
        assert_eq!(
            broker.check(&plugin(), &declared, &read),
            Decision::Denied(Denial::NotDeclared)
        );
        // An approval does not outlive the manifest: an update that drops a capability
        // loses it.
        assert_eq!(
            broker.check(&plugin(), &caps(json!({})), &WRITE),
            Decision::Denied(Denial::NotDeclared)
        );
        // Revoked.
        broker.revoke(&plugin(), "clipboard").expect("revoke");
        assert_eq!(
            broker.check(&plugin(), &declared, &WRITE),
            Decision::Denied(Denial::Revoked)
        );
        broker.restore(&plugin(), "clipboard").expect("restore");
        assert_eq!(
            broker.check(&plugin(), &declared, &WRITE),
            Decision::Allowed
        );

        // Every decision is in the audit log, in order; allowed repeats are coalesced.
        let log = broker.audit(Some(&plugin())).expect("audit");
        let summary: Vec<(String, String, bool, Option<String>)> = log
            .into_iter()
            .map(|entry| (entry.capability, entry.detail, entry.allowed, entry.reason))
            .collect();
        let clip = |allowed: bool, reason: Option<&str>| {
            (
                "clipboard".to_owned(),
                "write".to_owned(),
                allowed,
                reason.map(str::to_owned),
            )
        };
        assert_eq!(
            summary,
            [
                clip(false, Some("not approved")),
                clip(true, None),
                (
                    "network".to_owned(),
                    "api.example.com".to_owned(),
                    false,
                    Some("not approved".to_owned())
                ),
                (
                    "clipboard".to_owned(),
                    "read".to_owned(),
                    false,
                    Some("not declared".to_owned())
                ),
                clip(false, Some("not declared")),
                clip(false, Some("revoked")),
            ]
        );
        // The second allowed write repeats the first, so it is counted there.
        let counts: Vec<u32> = broker
            .audit(Some(&plugin()))
            .expect("audit")
            .iter()
            .map(|entry| entry.count)
            .collect();
        assert_eq!(counts, [1, 2, 1, 1, 1, 1]);
    }

    #[test]
    fn first_use_answers() {
        let dir = tempfile::tempdir().expect("tempdir");
        let broker = Broker::open(dir.path(), "/".into()).expect("open");
        let declared = caps(json!({
            "clipboard": ["write"],
            "network": ["a.example.com", "b.example.com"]
        }));
        let host = |name: &str| Request::Network {
            host: name.into(),
            port: None,
        };
        // "Always" for the network approves every declared host, and nothing else.
        broker
            .approve_key(&plugin(), &declared, "network")
            .expect("approve");
        assert_eq!(
            broker.check(&plugin(), &declared, &host("b.example.com")),
            Decision::Allowed
        );
        assert_eq!(
            broker.check(&plugin(), &declared, &WRITE),
            Decision::Denied(Denial::NotApproved)
        );
        // "Deny" turns the capability off, so the plugin is not asked about again.
        broker.revoke(&plugin(), "clipboard").expect("revoke");
        assert_eq!(
            broker.check(&plugin(), &declared, &WRITE),
            Decision::Denied(Denial::Revoked)
        );
        // Allowing it later turns it on and keeps the network.
        broker
            .approve_key(&plugin(), &declared, "clipboard")
            .expect("approve");
        assert_eq!(
            broker.check(&plugin(), &declared, &WRITE),
            Decision::Allowed
        );
        assert_eq!(
            broker.check(&plugin(), &declared, &host("a.example.com")),
            Decision::Allowed
        );
        // A plugin never approved can be denied too.
        let other = PluginId::parse("acme.other").expect("id");
        broker.revoke(&other, "clipboard").expect("revoke");
        assert_eq!(
            broker.check(&other, &declared, &WRITE),
            Decision::Denied(Denial::Revoked)
        );
    }

    #[test]
    fn development_approvals_keep_revocations() {
        let dir = tempfile::tempdir().expect("tempdir");
        let broker = Broker::open(dir.path(), "/".into()).expect("open");
        let declared = caps(json!({ "clipboard": ["write"] }));
        broker
            .approve(&plugin(), declared.clone(), GrantSource::Development)
            .expect("approve");
        broker.revoke(&plugin(), "clipboard").expect("revoke");
        // The plugin loads again.
        broker
            .approve(&plugin(), declared.clone(), GrantSource::Development)
            .expect("approve");
        assert_eq!(
            broker.check(&plugin(), &declared, &WRITE),
            Decision::Denied(Denial::Revoked)
        );
    }

    #[test]
    fn unapproved_lists_what_an_update_adds() {
        let dir = tempfile::tempdir().expect("tempdir");
        let broker = Broker::open(dir.path(), "/".into()).expect("open");
        broker
            .approve(
                &plugin(),
                caps(json!({ "network": ["a.example.com"], "clipboard": ["write"] })),
                GrantSource::User,
            )
            .expect("approve");
        let update = caps(json!({
            "network": ["a.example.com", "b.example.com"],
            "clipboard": ["write"],
            "notifications": true
        }));
        let keys: Vec<&str> = broker
            .unapproved(&plugin(), &update)
            .iter()
            .map(|info| info.key)
            .collect();
        assert_eq!(keys, ["network", "notifications"]);
        // Narrowing never asks.
        assert!(
            broker
                .unapproved(&plugin(), &caps(json!({ "clipboard": ["write"] })))
                .is_empty()
        );
    }

    #[test]
    fn denial_messages() {
        assert_eq!(
            Denial::NotDeclared.message(&WRITE),
            "clipboard (write) is not declared in the plugin's capabilities"
        );
        assert_eq!(
            Denial::Revoked.message(&Request::Selection),
            "selection is turned off for this plugin in Settings › Extensions"
        );
    }
}
