//! Plugins' own data: `LocalStorage` (kept in the data folder) and the cache (in the cache
//! folder, size-limited). Neither needs a capability; each plugin sees only its own keys.
//!
//! Each plugin's values are one JSON file, `<folder>/<plugin ID>.json`, read on first use
//! and written through (to a temporary file that is then renamed) after every change.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use spellbar_plugin::PluginId;

/// The most a plugin keeps in its `LocalStorage`, in bytes of JSON.
pub const STORAGE_LIMIT: usize = 5 * 1024 * 1024;
/// The most a plugin keeps in its cache; the oldest entries go first.
pub const CACHE_LIMIT: usize = 10 * 1024 * 1024;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Entry {
    value: Value,
    /// When it was last written, as a counter, for evicting the oldest cache entries.
    #[serde(default)]
    stamp: u64,
}

#[derive(Debug, Default)]
struct Values {
    entries: BTreeMap<String, Entry>,
    bytes: usize,
    clock: u64,
}

impl Values {
    fn size(key: &str, value: &Value) -> usize {
        key.len() + value.to_string().len() + 16
    }
}

/// One kind of per-plugin key-value data in one folder.
#[derive(Debug)]
pub struct KeyValues {
    folder: PathBuf,
    limit: usize,
    /// `true`: writing beyond the limit evicts the oldest entries; `false`: it fails.
    evict: bool,
    plugins: Mutex<HashMap<PluginId, Values>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl KeyValues {
    /// `LocalStorage`: in `folder`, refusing writes beyond [`STORAGE_LIMIT`].
    pub fn storage(folder: impl Into<PathBuf>) -> Self {
        Self::new(folder.into(), STORAGE_LIMIT, false)
    }

    /// The cache: in `folder`, evicting the oldest entries beyond [`CACHE_LIMIT`].
    pub fn cache(folder: impl Into<PathBuf>) -> Self {
        Self::new(folder.into(), CACHE_LIMIT, true)
    }

    fn new(folder: PathBuf, limit: usize, evict: bool) -> Self {
        Self {
            folder,
            limit,
            evict,
            plugins: Mutex::default(),
        }
    }

    fn path(&self, plugin: &PluginId) -> PathBuf {
        self.folder.join(format!("{plugin}.json"))
    }

    fn with<T>(&self, plugin: &PluginId, body: impl FnOnce(&mut Values) -> T) -> T {
        let mut plugins = lock(&self.plugins);
        let values = plugins
            .entry(plugin.clone())
            .or_insert_with(|| read(&self.path(plugin)));
        body(values)
    }

    /// The value of `key`.
    pub fn get(&self, plugin: &PluginId, key: &str) -> Option<Value> {
        self.with(plugin, |values| {
            values.entries.get(key).map(|entry| entry.value.clone())
        })
    }

    /// Every key and value.
    pub fn all(&self, plugin: &PluginId) -> BTreeMap<String, Value> {
        self.with(plugin, |values| {
            values
                .entries
                .iter()
                .map(|(key, entry)| (key.clone(), entry.value.clone()))
                .collect()
        })
    }

    /// Sets `key`; fails when the plugin's data would grow beyond the limit and old entries
    /// are not evicted.
    pub fn set(&self, plugin: &PluginId, key: &str, value: Value) -> io::Result<()> {
        let path = self.path(plugin);
        self.with(plugin, |values| {
            let added = Values::size(key, &value);
            let removed = values
                .entries
                .get(key)
                .map_or(0, |old| Values::size(key, &old.value));
            if values.bytes - removed + added > self.limit {
                if !self.evict || added > self.limit {
                    return Err(io::Error::new(
                        io::ErrorKind::StorageFull,
                        format!(
                            "the plugin's data would be larger than {} bytes",
                            self.limit
                        ),
                    ));
                }
                if let Some(old) = values.entries.remove(key) {
                    values.bytes -= Values::size(key, &old.value);
                }
                while values.bytes + added > self.limit {
                    let Some(oldest) = values
                        .entries
                        .iter()
                        .min_by_key(|(_, entry)| entry.stamp)
                        .map(|(key, _)| key.clone())
                    else {
                        break;
                    };
                    if let Some(entry) = values.entries.remove(&oldest) {
                        values.bytes -= Values::size(&oldest, &entry.value);
                    }
                }
            } else if removed > 0 {
                values.bytes -= removed;
            }
            values.clock += 1;
            values.bytes += added;
            values.entries.insert(
                key.to_owned(),
                Entry {
                    value,
                    stamp: values.clock,
                },
            );
            write(&path, values)
        })
    }

    /// Removes `key`.
    pub fn remove(&self, plugin: &PluginId, key: &str) -> io::Result<()> {
        let path = self.path(plugin);
        self.with(plugin, |values| match values.entries.remove(key) {
            Some(entry) => {
                values.bytes -= Values::size(key, &entry.value);
                write(&path, values)
            }
            None => Ok(()),
        })
    }

    /// The size of the plugin's file, in bytes; 0 when it has none.
    pub fn disk_size(&self, plugin: &PluginId) -> u64 {
        // Hold the lock so a write in progress is not measured half-way.
        let _plugins = lock(&self.plugins);
        fs::metadata(self.path(plugin)).map_or(0, |meta| meta.len())
    }

    /// Deletes everything the plugin keeps here, file included.
    pub fn forget(&self, plugin: &PluginId) -> io::Result<()> {
        let mut plugins = lock(&self.plugins);
        plugins.remove(plugin);
        match fs::remove_file(self.path(plugin)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Removes every key that starts with `prefix` (all of them for an empty prefix).
    pub fn clear(&self, plugin: &PluginId, prefix: &str) -> io::Result<()> {
        let path = self.path(plugin);
        self.with(plugin, |values| {
            values.entries.retain(|key, _| !key.starts_with(prefix));
            values.bytes = values
                .entries
                .iter()
                .map(|(key, entry)| Values::size(key, &entry.value))
                .sum();
            write(&path, values)
        })
    }
}

fn read(path: &Path) -> Values {
    let entries: BTreeMap<String, Entry> = match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            log::warn!("{}: {error}; starting empty", path.display());
            BTreeMap::new()
        }),
        Err(_) => BTreeMap::new(),
    };
    let bytes = entries
        .iter()
        .map(|(key, entry)| Values::size(key, &entry.value))
        .sum();
    let clock = entries.values().map(|entry| entry.stamp).max().unwrap_or(0);
    Values {
        entries,
        bytes,
        clock,
    }
}

fn write(path: &Path, values: &Values) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec(&values.entries).map_err(io::Error::other)?;
    let temporary = path.with_extension("json.tmp");
    {
        let mut out = fs::File::create(&temporary)?;
        out.write_all(&json)?;
        out.sync_all()?;
    }
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn plugin(name: &str) -> PluginId {
        PluginId::parse(name).expect("id")
    }

    #[test]
    fn values_persist_per_plugin() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = KeyValues::storage(dir.path());
        storage
            .set(&plugin("acme.a"), "count", json!(3))
            .expect("set");
        storage
            .set(&plugin("acme.a"), "name", json!("Ada"))
            .expect("set");
        storage
            .set(&plugin("acme.b"), "count", json!(9))
            .expect("set");
        storage.remove(&plugin("acme.a"), "name").expect("remove");
        let again = KeyValues::storage(dir.path());
        assert_eq!(again.get(&plugin("acme.a"), "count"), Some(json!(3)));
        assert_eq!(again.get(&plugin("acme.a"), "name"), None);
        assert_eq!(again.all(&plugin("acme.b")).len(), 1);
        again.clear(&plugin("acme.a"), "").expect("clear");
        assert!(again.all(&plugin("acme.a")).is_empty());
    }

    #[test]
    fn limits() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut storage = KeyValues::storage(dir.path());
        storage.limit = 100;
        let big = json!("x".repeat(60));
        storage
            .set(&plugin("acme.a"), "one", big.clone())
            .expect("fits");
        assert!(storage.set(&plugin("acme.a"), "two", big.clone()).is_err());
        // Replacing a value counts only the difference.
        storage
            .set(&plugin("acme.a"), "one", json!("y"))
            .expect("smaller");

        let mut cache = KeyValues::cache(dir.path().join("cache"));
        cache.limit = 100;
        cache
            .set(&plugin("acme.a"), "old", big.clone())
            .expect("set");
        cache.set(&plugin("acme.a"), "new", big).expect("evicts");
        assert_eq!(cache.get(&plugin("acme.a"), "old"), None);
        assert!(cache.get(&plugin("acme.a"), "new").is_some());
        cache
            .set(&plugin("acme.a"), "s/a", json!("1"))
            .expect("set");
        cache.clear(&plugin("acme.a"), "s/").expect("clear");
        assert_eq!(cache.get(&plugin("acme.a"), "s/a"), None);
    }
}
