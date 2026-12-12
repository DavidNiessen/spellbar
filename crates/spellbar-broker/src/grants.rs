//! What the user approved for each plugin, kept in `plugins.lock` in the config folder
//! ([`crate::lock`]); before that file existed, in `plugin-grants.json` in the data folder.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use spellbar_plugin::{Capabilities, PluginId};

use crate::lock::{LockStore, PluginsLock};

/// Version of the old `plugin-grants.json` format.
const LEGACY_FORMAT: u32 = 1;

/// How a plugin's capabilities came to be approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GrantSource {
    /// The user approved them in the install or permission dialog.
    User,
    /// A development plugin from a folder the user listed in the settings: what its manifest
    /// declares is approved when it loads.
    Development,
}

/// The approval of one plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Grant {
    /// The approved capabilities.
    pub capabilities: Capabilities,
    /// Capability keys the user turned off afterwards (`clipboard`, `network`, ...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked: Vec<String>,
    /// How they were approved.
    pub source: GrantSource,
    /// When, in milliseconds since the Unix epoch.
    pub approved_at: u64,
}

/// A grant as `plugin-grants.json` spelled it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyGrant {
    capabilities: Capabilities,
    #[serde(default)]
    revoked: Vec<String>,
    source: GrantSource,
    approved_at: u64,
}

#[derive(Debug, Deserialize)]
struct LegacyFile {
    version: u32,
    #[serde(default)]
    plugins: BTreeMap<PluginId, LegacyGrant>,
}

/// The approvals of an old `plugin-grants.json`.
pub(crate) fn read_legacy(bytes: &[u8]) -> Result<BTreeMap<PluginId, Grant>, String> {
    let file: LegacyFile = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if file.version != LEGACY_FORMAT {
        return Err(format!("format {} is not known", file.version));
    }
    Ok(file
        .plugins
        .into_iter()
        .map(|(id, grant)| {
            (
                id,
                Grant {
                    capabilities: grant.capabilities,
                    revoked: grant.revoked,
                    source: grant.source,
                    approved_at: grant.approved_at,
                },
            )
        })
        .collect())
}

/// Approvals, read once and written through on every change, in the lock file that also
/// records the installed plugins.
#[derive(Debug)]
pub struct GrantStore {
    lock: LockStore,
}

impl GrantStore {
    /// Reads the approvals of the lock at `path`, carrying over those of an old
    /// `plugin-grants.json` at `legacy` once (see [`LockStore::open`]).
    pub fn open(path: &Path, legacy: Option<&Path>) -> io::Result<Self> {
        Ok(Self {
            lock: LockStore::open(path, legacy)?,
        })
    }

    /// The approval of `plugin`.
    pub fn get(&self, plugin: &PluginId) -> Option<&Grant> {
        self.lock.get().plugins.get(plugin)?.grant.as_ref()
    }

    /// Every approval.
    pub fn all(&self) -> impl Iterator<Item = (&PluginId, &Grant)> {
        self.lock
            .get()
            .plugins
            .iter()
            .filter_map(|(id, plugin)| plugin.grant.as_ref().map(|grant| (id, grant)))
    }

    /// The whole lock.
    pub fn lock(&self) -> &PluginsLock {
        self.lock.get()
    }

    /// Changes the lock (installs, marketplaces) and writes it.
    pub fn update_lock<T>(&mut self, change: impl FnOnce(&mut PluginsLock) -> T) -> io::Result<T> {
        self.lock.update(change)
    }

    fn set(&mut self, plugin: &PluginId, grant: Option<Grant>) -> io::Result<()> {
        self.lock.update(|lock| {
            lock.plugins.entry(plugin.clone()).or_default().grant = grant;
        })
    }

    /// Approves `capabilities` for `plugin`, replacing what was approved before and clearing
    /// revocations of capabilities approved again.
    pub fn approve(
        &mut self,
        plugin: &PluginId,
        capabilities: Capabilities,
        source: GrantSource,
        now_ms: u64,
    ) -> io::Result<()> {
        let revoked = self
            .get(plugin)
            .map(|grant| grant.revoked.clone())
            .unwrap_or_default();
        let approved_keys: Vec<&str> = capabilities
            .describe()
            .iter()
            .map(|info| info.key)
            .collect();
        let revoked = revoked
            .into_iter()
            .filter(|key| {
                !approved_keys.contains(&key.as_str()) || source == GrantSource::Development
            })
            .collect();
        self.set(
            plugin,
            Some(Grant {
                capabilities,
                revoked,
                source,
                approved_at: now_ms,
            }),
        )
    }

    /// Turns a capability of `plugin` off until it is approved again.
    pub fn revoke(&mut self, plugin: &PluginId, key: &str) -> io::Result<()> {
        let mut grant = self.get(plugin).cloned().unwrap_or_else(|| Grant {
            // Nothing approved yet: the user turned the capability off before its first use.
            capabilities: Capabilities::default(),
            revoked: Vec::new(),
            source: GrantSource::User,
            approved_at: 0,
        });
        if grant.revoked.iter().any(|revoked| revoked == key) {
            return Ok(());
        }
        grant.revoked.push(key.to_owned());
        self.set(plugin, Some(grant))
    }

    /// Turns a revoked capability back on.
    pub fn restore(&mut self, plugin: &PluginId, key: &str) -> io::Result<()> {
        if let Some(mut grant) = self.get(plugin).cloned() {
            let before = grant.revoked.len();
            grant.revoked.retain(|revoked| revoked != key);
            if grant.revoked.len() != before {
                return self.set(plugin, Some(grant));
            }
        }
        Ok(())
    }

    /// Forgets the approvals of `plugin`, for an uninstall.
    pub fn forget(&mut self, plugin: &PluginId) -> io::Result<()> {
        if self.get(plugin).is_some() {
            self.set(plugin, None)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn plugin() -> PluginId {
        PluginId::parse("acme.hello").expect("id")
    }

    fn clipboard_write() -> Capabilities {
        serde_json::from_value(json!({ "clipboard": ["write"] })).expect("caps")
    }

    #[test]
    fn approvals_persist() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("plugins.lock");
        let mut store = GrantStore::open(&path, None).expect("open");
        assert!(store.get(&plugin()).is_none());
        store
            .approve(&plugin(), clipboard_write(), GrantSource::User, 1000)
            .expect("approve");
        store.revoke(&plugin(), "clipboard").expect("revoke");
        let store = GrantStore::open(&path, None).expect("reopen");
        let grant = store.get(&plugin()).expect("grant");
        assert_eq!(grant.capabilities, clipboard_write());
        assert_eq!(grant.revoked, ["clipboard"]);
        assert_eq!(grant.approved_at, 1000);
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("[plugins.\"acme.hello\".grant]"), "{text}");
    }

    #[test]
    fn approving_again_lifts_a_revocation() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = GrantStore::open(&dir.path().join("plugins.lock"), None).expect("open");
        store
            .approve(&plugin(), clipboard_write(), GrantSource::User, 1)
            .expect("approve");
        store.revoke(&plugin(), "clipboard").expect("revoke");
        store.restore(&plugin(), "clipboard").expect("restore");
        assert!(store.get(&plugin()).expect("grant").revoked.is_empty());
        store.revoke(&plugin(), "clipboard").expect("revoke");
        store
            .approve(&plugin(), clipboard_write(), GrantSource::User, 2)
            .expect("approve");
        assert!(store.get(&plugin()).expect("grant").revoked.is_empty());
        store.forget(&plugin()).expect("forget");
        assert!(store.get(&plugin()).is_none());
    }
}
