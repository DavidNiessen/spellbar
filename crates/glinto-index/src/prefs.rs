//! What the index covers: roots, exclusions and limits.

use std::path::{Path, PathBuf};

/// Folder and file names never indexed, wherever they are: package caches and build output
/// that hold many files nobody looks for by name. Matched case-insensitively.
///
/// Folders tagged as caches with a `CACHEDIR.TAG` file (such as Rust's `target`) are skipped
/// too, see [`crate::rules`].
pub const DEFAULT_EXCLUDED_NAMES: &[&str] = &[
    "$recycle.bin",
    "__pycache__",
    "bower_components",
    "node_modules",
    "system volume information",
];

/// Most entries the index holds by default. Crawling stops adding entries beyond it.
pub const DEFAULT_MAX_ENTRIES: usize = 2_000_000;

/// What the index covers. Until the settings window can change them, the app uses
/// [`IndexPreferences::default`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IndexPreferences {
    /// Folders to index, with everything below them. A root is indexed even when it is hidden
    /// or inside an exclusion.
    pub roots: Vec<PathBuf>,
    /// Folders never indexed, with everything below them. Absolute paths.
    pub excluded: Vec<PathBuf>,
    /// File and folder names never indexed, anywhere; compared case-insensitively.
    pub excluded_names: Vec<String>,
    /// Index hidden files and folders (names starting with a dot, and the hidden attribute
    /// on Windows). Off by default: they are mostly configuration and caches.
    pub include_hidden: bool,
    /// Most entries the index holds, so memory stays bounded on huge disks.
    pub max_entries: usize,
}

impl Default for IndexPreferences {
    /// The home folder, without caches, trash and application data. On macOS iCloud Drive is
    /// a root of its own, since it lives in the excluded `~/Library`.
    fn default() -> Self {
        std::env::home_dir().map_or_else(
            || Self {
                roots: Vec::new(),
                excluded: Vec::new(),
                excluded_names: default_names(),
                include_hidden: false,
                max_entries: DEFAULT_MAX_ENTRIES,
            },
            |home| Self::for_home(&home),
        )
    }
}

impl IndexPreferences {
    /// The defaults for a home folder at `home`.
    pub fn for_home(home: &Path) -> Self {
        let mut roots = vec![home.to_path_buf()];
        let excluded: Vec<PathBuf> = if cfg!(target_os = "macos") {
            let icloud = home.join("Library/Mobile Documents/com~apple~CloudDocs");
            if icloud.is_dir() {
                roots.push(icloud);
            }
            ["Library", ".Trash"]
                .iter()
                .map(|dir| home.join(dir))
                .collect()
        } else if cfg!(windows) {
            [r"AppData", r"AppData\Local\Temp", r"MicrosoftEdgeBackups"]
                .iter()
                .map(|dir| home.join(dir))
                .collect()
        } else {
            [".cache", ".local/share/Trash", "snap"]
                .iter()
                .map(|dir| home.join(dir))
                .collect()
        };
        Self {
            roots,
            excluded,
            excluded_names: default_names(),
            include_hidden: false,
            max_entries: DEFAULT_MAX_ENTRIES,
        }
    }

    /// A hash of everything that decides what is indexed, stored with the index on disk so
    /// that changed preferences lead to a new crawl. Stable across runs and builds.
    pub(crate) fn fingerprint(&self, ignore_file: &str) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(format!("{self:?}").as_bytes());
        hasher.update(b"\0");
        hasher.update(ignore_file.as_bytes());
        *hasher.finalize().as_bytes()
    }
}

fn default_names() -> Vec<String> {
    DEFAULT_EXCLUDED_NAMES
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_index_the_home_folder_without_caches() {
        let home = Path::new("/home/someone");
        let prefs = IndexPreferences::for_home(home);
        assert_eq!(prefs.roots[0], home);
        assert!(prefs.excluded.iter().all(|dir| dir.starts_with(home)));
        assert!(!prefs.excluded.is_empty());
        assert!(
            prefs
                .excluded_names
                .iter()
                .any(|name| name == "node_modules")
        );
        assert!(!prefs.include_hidden);
    }

    #[test]
    fn fingerprints_change_with_preferences_and_the_ignore_file() {
        let prefs = IndexPreferences::for_home(Path::new("/home/someone"));
        let base = prefs.fingerprint("");
        assert_eq!(base, prefs.clone().fingerprint(""));
        assert_ne!(base, prefs.fingerprint("*.log"));
        let hidden = IndexPreferences {
            include_hidden: true,
            ..prefs
        };
        assert_ne!(base, hidden.fingerprint(""));
    }
}
