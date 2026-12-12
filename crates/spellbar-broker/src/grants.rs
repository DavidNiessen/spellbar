//! What the user approved for each plugin, kept in `plugin-grants.json` in the data folder.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use spellbar_plugin::{Capabilities, PluginId};

/// Version of the file format.
const FORMAT: u32 = 1;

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
#[serde(rename_all = "camelCase")]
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

#[derive(Debug, Default, Serialize, Deserialize)]
struct GrantFile {
    version: u32,
    #[serde(default)]
    plugins: BTreeMap<PluginId, Grant>,
}

/// Approvals, read once and written through on every change.
#[derive(Debug)]
pub struct GrantStore {
    path: PathBuf,
    grants: BTreeMap<PluginId, Grant>,
}

impl GrantStore {
    /// Reads the store at `path`. A missing file is empty; a damaged one is moved aside to
    /// `<name>.damaged` (approvals can always be asked for again) and the store starts empty.
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        let grants = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<GrantFile>(&bytes) {
                Ok(file) if file.version == FORMAT => file.plugins,
                Ok(file) => {
                    log::warn!(
                        "{}: format {} is not known; starting without approvals",
                        path.display(),
                        file.version
                    );
                    set_aside(&path)?;
                    BTreeMap::new()
                }
                Err(error) => {
                    log::warn!("{}: {error}; starting without approvals", path.display());
                    set_aside(&path)?;
                    BTreeMap::new()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(error),
        };
        Ok(Self { path, grants })
    }

    /// The approval of `plugin`.
    pub fn get(&self, plugin: &PluginId) -> Option<&Grant> {
        self.grants.get(plugin)
    }

    /// Every approval.
    pub fn all(&self) -> impl Iterator<Item = (&PluginId, &Grant)> {
        self.grants.iter()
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
            .grants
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
        self.grants.insert(
            plugin.clone(),
            Grant {
                capabilities,
                revoked,
                source,
                approved_at: now_ms,
            },
        );
        self.save()
    }

    /// Turns a capability of `plugin` off until it is approved again.
    pub fn revoke(&mut self, plugin: &PluginId, key: &str) -> io::Result<()> {
        let grant = self.grants.entry(plugin.clone()).or_insert_with(|| Grant {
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
        self.save()
    }

    /// Turns a revoked capability back on.
    pub fn restore(&mut self, plugin: &PluginId, key: &str) -> io::Result<()> {
        if let Some(grant) = self.grants.get_mut(plugin) {
            let before = grant.revoked.len();
            grant.revoked.retain(|revoked| revoked != key);
            if grant.revoked.len() != before {
                return self.save();
            }
        }
        Ok(())
    }

    /// Forgets `plugin`, for an uninstall.
    pub fn forget(&mut self, plugin: &PluginId) -> io::Result<()> {
        if self.grants.remove(plugin).is_some() {
            self.save()?;
        }
        Ok(())
    }

    /// Writes the file: to a temporary file next to it, synced, then renamed over it.
    fn save(&self) -> io::Result<()> {
        let file = GrantFile {
            version: FORMAT,
            plugins: self.grants.clone(),
        };
        let json = serde_json::to_vec_pretty(&file).map_err(io::Error::other)?;
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = self.path.with_extension("json.tmp");
        {
            let mut out = fs::File::create(&temporary)?;
            out.write_all(&json)?;
            out.sync_all()?;
        }
        fs::rename(&temporary, &self.path)
    }
}

fn set_aside(path: &Path) -> io::Result<()> {
    let mut aside = path.as_os_str().to_owned();
    aside.push(".damaged");
    fs::rename(path, aside)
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
        let path = dir.path().join("plugin-grants.json");
        let mut store = GrantStore::open(&path).expect("open");
        assert!(store.get(&plugin()).is_none());
        store
            .approve(&plugin(), clipboard_write(), GrantSource::User, 1000)
            .expect("approve");
        store.revoke(&plugin(), "clipboard").expect("revoke");
        let store = GrantStore::open(&path).expect("reopen");
        let grant = store.get(&plugin()).expect("grant");
        assert_eq!(grant.capabilities, clipboard_write());
        assert_eq!(grant.revoked, ["clipboard"]);
        assert_eq!(grant.approved_at, 1000);
        let text = fs::read_to_string(&path).expect("read");
        assert!(text.contains("\"acme.hello\""), "{text}");
    }

    #[test]
    fn approving_again_lifts_a_revocation() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = GrantStore::open(dir.path().join("g.json")).expect("open");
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

    #[test]
    fn a_damaged_file_is_set_aside() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("g.json");
        fs::write(&path, "{ not json").expect("write");
        let store = GrantStore::open(&path).expect("open");
        assert_eq!(store.all().count(), 0);
        assert!(dir.path().join("g.json.damaged").exists());
        assert!(!path.exists());
    }
}
