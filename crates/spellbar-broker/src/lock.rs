//! `plugins.lock`: the installed plugins, the added marketplaces and what the user approved
//! for each plugin (extensions spec, section 7.3).
//!
//! The file is TOML in the config folder, so it syncs with the rest of the configuration: a
//! second machine with the same file installs the same plugins from the same sources, pinned
//! to the same commit or checksum, and asks only for capabilities never approved there.
//!
//! ```toml
//! version = 1
//!
//! [marketplaces.acme-tools]
//! url = "https://github.com/acme/spellbar-plugins.git"
//! commit = "3f9c2e1…"
//! fetched-at = 1765530000000
//!
//! [plugins."acme.issues".install]
//! version = "1.2.0"
//! installed-at = 1765530000000
//! marketplace = "acme-tools"
//! source = { type = "git", url = "https://github.com/acme/spellbar-plugins.git", path = "plugins/issues" }
//! resolved = { commit = "3f9c2e1…" }
//!
//! [plugins."acme.issues".grant]
//! capabilities = { network = ["api.example.com"], clipboard = ["write"] }
//! source = "user"
//! approved-at = 1765530000000
//!
//! [themes."acme.midnight"]
//! version = "1.0.0"
//! installed-at = 1765530000000
//! marketplace = "acme-tools"
//! source = { type = "git", url = "https://github.com/acme/spellbar-plugins.git", path = "themes/midnight" }
//! resolved = { commit = "3f9c2e1…", sha256 = "…" }
//! ```
//!
//! Until this file existed, approvals lived in `plugin-grants.json` in the data folder. The
//! first time the lock is opened next to such a file, its approvals are carried over and the
//! old file is renamed to `plugin-grants.json.migrated`, so it is read exactly once.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use spellbar_plugin::PluginId;

use crate::grants::Grant;

/// File name of the lock in the config folder.
pub const LOCK_FILE: &str = "plugins.lock";

/// Version of the file format.
pub const LOCK_FORMAT: u32 = 1;

/// The first lines of the file, so a reader knows where it comes from.
const HEADER: &str = "# Plugins installed in Spellbar, the marketplaces they come from and the \
                      permissions approved for them.\n# Written by Spellbar; safe to sync between \
                      computers. Edit with care.\n\n";

/// The whole file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PluginsLock {
    /// The format version, [`LOCK_FORMAT`].
    pub version: u32,
    /// Marketplaces the user added, by name. The official one is built in and not listed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub marketplaces: BTreeMap<String, LockedMarketplace>,
    /// Plugins by ID: installed ones, and ones that only have approvals (development
    /// plugins).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plugins: BTreeMap<PluginId, LockedPlugin>,
    /// Themes installed from marketplaces, by ID (EXT-10). Themes are data: they ask for
    /// nothing, so they have no approvals.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub themes: BTreeMap<PluginId, Install>,
}

impl Default for PluginsLock {
    fn default() -> Self {
        Self {
            version: LOCK_FORMAT,
            marketplaces: BTreeMap::new(),
            plugins: BTreeMap::new(),
            themes: BTreeMap::new(),
        }
    }
}

/// An added marketplace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct LockedMarketplace {
    /// Where it comes from: a git URL (`https://…`, `ssh://…`, `git@host:path`), or an
    /// absolute folder path.
    pub url: String,
    /// The branch or tag followed; the remote's default branch when left out.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// The commit its catalogue was last read from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// When it was last fetched, in milliseconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<u64>,
    /// Whether its plugins update without asking (updates that widen capabilities still
    /// wait for approval).
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto_update: bool,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_false(value: &bool) -> bool {
    !value
}

/// One plugin's entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct LockedPlugin {
    /// How it was installed; `None` for a plugin that is only approved (a development
    /// folder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<Install>,
    /// What the user approved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<Grant>,
}

/// An installed plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Install {
    /// The installed version.
    pub version: String,
    /// When it was installed or last updated, in milliseconds since the Unix epoch.
    pub installed_at: u64,
    /// The marketplace it was installed from: `spellbar` for the official one, an added
    /// marketplace's name, or `None` for a direct install.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marketplace: Option<String>,
    /// Where the package came from.
    pub source: LockedSource,
    /// What exactly was installed.
    pub resolved: Resolved,
    /// Whether it updates without asking.
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto_update: bool,
}

/// Where a package came from, concrete enough to fetch it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum LockedSource {
    /// A folder in a git repository.
    Git {
        /// The repository: a git URL or an absolute local path.
        url: String,
        /// The branch or tag it follows.
        #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        /// The plugin's folder in the repository; its root when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    /// A `.spellbar` package file, from a URL or a local path.
    Bundle {
        /// `https://…` or an absolute path.
        url: String,
    },
    /// A plugin folder on this computer, copied when installed.
    Path {
        /// The absolute folder.
        path: String,
    },
}

/// The exact content an install used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Resolved {
    /// The git commit, for git sources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The SHA-256 of the `.spellbar` file, for bundles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// The SHA-256 over the installed files (`<sha256 of file>  <path>\n` lines, sorted by
    /// path), for every install.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree_sha256: Option<String>,
}

impl PluginsLock {
    /// Parses the file's text.
    pub fn parse(text: &str) -> Result<Self, String> {
        let lock: Self = toml_edit::de::from_str(text).map_err(|error| error.to_string())?;
        if lock.version != LOCK_FORMAT {
            return Err(format!(
                "version {} is not known (expected {LOCK_FORMAT})",
                lock.version
            ));
        }
        Ok(lock)
    }

    /// The file's text.
    pub fn to_text(&self) -> String {
        let body = toml_edit::ser::to_string_pretty(self).unwrap_or_else(|error| {
            // Every field is a string, a number, a boolean or a table of those.
            unreachable!("the lock always serialises: {error}")
        });
        format!("{HEADER}{body}")
    }

    /// The installed plugins.
    pub fn installed(&self) -> impl Iterator<Item = (&PluginId, &Install)> {
        self.plugins
            .iter()
            .filter_map(|(id, plugin)| plugin.install.as_ref().map(|install| (id, install)))
    }

    /// Drops entries that hold nothing.
    fn tidy(&mut self) {
        self.plugins
            .retain(|_, plugin| plugin.install.is_some() || plugin.grant.is_some());
    }
}

/// The lock on disk, read once and written through on every change.
#[derive(Debug)]
pub struct LockStore {
    path: PathBuf,
    lock: PluginsLock,
}

impl LockStore {
    /// Reads the lock at `path`. A missing file is empty. A file that does not parse is moved
    /// aside to `<name>.damaged` (approvals can be asked for again, and the plugins folder
    /// still holds the plugins) and the store starts empty.
    ///
    /// When `legacy_grants` (the old `plugin-grants.json`) exists, its approvals are added
    /// for plugins the lock has none for, the lock is written and the old file is renamed to
    /// `<name>.migrated`.
    pub fn open(path: impl Into<PathBuf>, legacy_grants: Option<&Path>) -> io::Result<Self> {
        let path = path.into();
        let lock = match fs::read_to_string(&path) {
            Ok(text) => PluginsLock::parse(&text).unwrap_or_else(|error| {
                log::warn!("{}: {error}; starting without it", path.display());
                if let Err(error) = set_aside(&path, "damaged") {
                    log::warn!("cannot move {} aside: {error}", path.display());
                }
                PluginsLock::default()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => PluginsLock::default(),
            Err(error) => return Err(error),
        };
        let mut store = Self { path, lock };
        if let Some(legacy) = legacy_grants {
            store.migrate(legacy)?;
        }
        Ok(store)
    }

    /// Carries the approvals of `plugin-grants.json` over, once.
    fn migrate(&mut self, legacy: &Path) -> io::Result<()> {
        let bytes = match fs::read(legacy) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        match crate::grants::read_legacy(&bytes) {
            Ok(grants) => {
                let count = grants.len();
                for (id, grant) in grants {
                    let entry = self.lock.plugins.entry(id).or_default();
                    if entry.grant.is_none() {
                        entry.grant = Some(grant);
                    }
                }
                self.save()?;
                set_aside(legacy, "migrated")?;
                log::info!(
                    "moved {count} plugin approvals from {} to {}",
                    legacy.display(),
                    self.path.display()
                );
            }
            Err(error) => {
                log::warn!(
                    "{}: {error}; its approvals are not carried over",
                    legacy.display()
                );
                set_aside(legacy, "damaged")?;
            }
        }
        Ok(())
    }

    /// The lock as it is.
    pub fn get(&self) -> &PluginsLock {
        &self.lock
    }

    /// Where the lock is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Changes the lock with `change` and writes it. When writing fails, the lock in memory
    /// goes back to what it was.
    pub fn update<T>(&mut self, change: impl FnOnce(&mut PluginsLock) -> T) -> io::Result<T> {
        let before = self.lock.clone();
        let out = change(&mut self.lock);
        self.lock.tidy();
        if self.lock == before {
            return Ok(out);
        }
        match self.save() {
            Ok(()) => Ok(out),
            Err(error) => {
                self.lock = before;
                Err(error)
            }
        }
    }

    /// Writes the file: to a temporary file next to it, synced, then renamed over it.
    fn save(&self) -> io::Result<()> {
        write_atomically(&self.path, self.lock.to_text().as_bytes())
    }
}

/// Writes `bytes` to `path` through a synced temporary file renamed over it.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    {
        let mut out = fs::File::create(&temporary)?;
        out.write_all(bytes)?;
        out.sync_all()?;
    }
    fs::rename(&temporary, path)
}

fn set_aside(path: &Path, suffix: &str) -> io::Result<()> {
    let mut aside = path.as_os_str().to_owned();
    aside.push(".");
    aside.push(suffix);
    fs::rename(path, aside)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use spellbar_plugin::Capabilities;

    use super::*;
    use crate::grants::GrantSource;

    fn id(text: &str) -> PluginId {
        PluginId::parse(text).expect("id")
    }

    fn caps(value: serde_json::Value) -> Capabilities {
        serde_json::from_value(value).expect("capabilities")
    }

    fn sample() -> PluginsLock {
        let mut lock = PluginsLock::default();
        lock.marketplaces.insert(
            "acme-tools".into(),
            LockedMarketplace {
                url: "https://github.com/acme/spellbar-plugins.git".into(),
                reference: Some("main".into()),
                commit: Some("3f9c2e1".into()),
                fetched_at: Some(5),
                auto_update: false,
            },
        );
        lock.plugins.insert(
            id("acme.issues"),
            LockedPlugin {
                install: Some(Install {
                    version: "1.2.0".into(),
                    installed_at: 7,
                    marketplace: Some("acme-tools".into()),
                    source: LockedSource::Git {
                        url: "https://github.com/acme/spellbar-plugins.git".into(),
                        reference: None,
                        path: Some("plugins/issues".into()),
                    },
                    resolved: Resolved {
                        commit: Some("3f9c2e1".into()),
                        sha256: None,
                        tree_sha256: Some("ab".into()),
                    },
                    auto_update: false,
                }),
                grant: Some(Grant {
                    capabilities: caps(json!({
                        "network": ["api.example.com"],
                        "shell": [{ "cmd": "git", "args": "^status$" }],
                    })),
                    revoked: vec!["network".into()],
                    source: GrantSource::User,
                    approved_at: 9,
                }),
            },
        );
        lock.plugins.insert(
            id("dev.only"),
            LockedPlugin {
                install: None,
                grant: Some(Grant {
                    capabilities: caps(json!({ "clipboard": ["write"] })),
                    revoked: Vec::new(),
                    source: GrantSource::User,
                    approved_at: 1,
                }),
            },
        );
        lock
    }

    #[test]
    fn round_trips_through_toml() {
        let lock = sample();
        let text = lock.to_text();
        assert!(text.starts_with("# Plugins installed"), "{text}");
        assert!(text.contains("[plugins.\"acme.issues\".install]"), "{text}");
        assert!(text.contains("installed-at = 7"), "{text}");
        assert!(text.contains("type = \"git\""), "{text}");
        assert_eq!(PluginsLock::parse(&text).expect("parse"), lock);
    }

    #[test]
    fn reads_a_hand_written_lock() {
        let text = r#"
version = 1

[plugins."acme.timer".install]
version = "1.0.0"
installed-at = 1
source = { type = "bundle", url = "https://example.com/acme.timer-1.0.0.spellbar" }
resolved = { sha256 = "00ff" }

[plugins."acme.timer".grant]
capabilities = { notifications = true }
source = "user"
approved-at = 2
"#;
        let lock = PluginsLock::parse(text).expect("parse");
        let entry = &lock.plugins[&id("acme.timer")];
        let install = entry.install.as_ref().expect("install");
        assert_eq!(
            install.source,
            LockedSource::Bundle {
                url: "https://example.com/acme.timer-1.0.0.spellbar".into()
            }
        );
        assert_eq!(install.resolved.sha256.as_deref(), Some("00ff"));
        assert!(
            entry
                .grant
                .as_ref()
                .expect("grant")
                .capabilities
                .notifications
        );
    }

    #[test]
    fn refuses_unknown_versions_and_keys() {
        assert!(
            PluginsLock::parse("version = 2")
                .expect_err("version")
                .contains("version 2")
        );
        assert!(PluginsLock::parse("version = 1\nextra = true").is_err());
    }

    #[test]
    fn migrates_the_old_grants_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let legacy = dir.path().join("plugin-grants.json");
        fs::write(
            &legacy,
            serde_json::to_vec(&json!({
                "version": 1,
                "plugins": {
                    "acme.hello": {
                        "capabilities": { "clipboard": ["write"] },
                        "revoked": ["clipboard"],
                        "source": "user",
                        "approvedAt": 1000
                    },
                    "acme.issues": {
                        "capabilities": { "network": ["old.example.com"] },
                        "source": "user",
                        "approvedAt": 1
                    }
                }
            }))
            .expect("json"),
        )
        .expect("write");
        // The lock already approves acme.issues: its own approval wins.
        let lock_path = dir.path().join("config").join(LOCK_FILE);
        fs::create_dir_all(lock_path.parent().expect("parent")).expect("mkdir");
        fs::write(&lock_path, sample().to_text()).expect("write lock");

        let store = LockStore::open(&lock_path, Some(&legacy)).expect("open");
        let hello = store.get().plugins[&id("acme.hello")]
            .grant
            .clone()
            .expect("migrated");
        assert_eq!(hello.capabilities, caps(json!({ "clipboard": ["write"] })));
        assert_eq!(hello.revoked, ["clipboard"]);
        assert_eq!(hello.approved_at, 1000);
        let issues = store.get().plugins[&id("acme.issues")]
            .grant
            .clone()
            .expect("kept");
        assert_eq!(issues.approved_at, 9);
        assert!(!legacy.exists());
        assert!(dir.path().join("plugin-grants.json.migrated").exists());

        // Read once: opening again changes nothing, and the lock on disk has the approval.
        let again = LockStore::open(&lock_path, Some(&legacy)).expect("reopen");
        assert_eq!(again.get(), store.get());
    }

    #[test]
    fn a_damaged_lock_is_set_aside() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(LOCK_FILE);
        fs::write(&path, "version = [").expect("write");
        let store = LockStore::open(&path, None).expect("open");
        assert!(store.get().plugins.is_empty());
        assert!(dir.path().join("plugins.lock.damaged").exists());
    }

    #[test]
    fn updates_write_through_and_drop_empty_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(LOCK_FILE);
        let mut store = LockStore::open(&path, None).expect("open");
        store
            .update(|lock| {
                lock.plugins
                    .insert(id("acme.empty"), LockedPlugin::default());
                lock.marketplaces = sample().marketplaces;
            })
            .expect("update");
        let reread = LockStore::open(&path, None).expect("reopen");
        assert!(reread.get().plugins.is_empty());
        assert_eq!(reread.get().marketplaces.len(), 1);
    }
}
