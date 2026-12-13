//! A set of files read from or written to a folder, by relative path.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

/// Files larger than this are left out: config files are small, and a large file in the
/// config folder is more likely something left there by mistake.
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// At most this many files are read from one folder.
pub const MAX_FILES: usize = 10_000;

/// One file's contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// The bytes.
    pub bytes: Vec<u8>,
    /// Whether it may be run (Unix execute permission), for script commands.
    pub executable: bool,
}

impl File {
    /// A file that is not executable.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            bytes: text.into().into_bytes(),
            executable: false,
        }
    }

    /// The contents as text, when they are UTF-8.
    pub fn as_text(&self) -> Option<&str> {
        std::str::from_utf8(&self.bytes).ok()
    }
}

/// Files by `/`-separated path relative to a folder, sorted.
pub type Tree = BTreeMap<String, File>;

/// Whether `path` is a safe relative path: no empty, `.` or `..` parts, no backslashes,
/// colons or leading slash, so it can never leave the folder it is joined to.
pub fn is_safe_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', ':', '\0'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Reads the files below `dir` whose relative paths `include` accepts. Hidden files and
/// folders (names starting with a dot) and links are skipped, and so are files larger than
/// [`MAX_FILE_BYTES`]. A missing folder is empty.
///
/// # Errors
///
/// Fails when a folder or file cannot be read, or the folder holds more than
/// [`MAX_FILES`] files.
pub fn collect(dir: &Path, include: impl Fn(&str) -> bool) -> io::Result<Tree> {
    let mut tree = Tree::new();
    if !dir.is_dir() {
        return Ok(tree);
    }
    let mut pending = vec![(dir.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = pending.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let relative = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push((entry.path(), relative));
            } else if kind.is_file() && include(&relative) {
                let metadata = entry.metadata()?;
                if metadata.len() > MAX_FILE_BYTES {
                    log::warn!("{relative} is larger than {MAX_FILE_BYTES} bytes; left out");
                    continue;
                }
                if tree.len() >= MAX_FILES {
                    return Err(io::Error::other(format!(
                        "{} holds more than {MAX_FILES} files",
                        dir.display()
                    )));
                }
                tree.insert(
                    relative,
                    File {
                        bytes: fs::read(entry.path())?,
                        executable: is_executable(&metadata),
                    },
                );
            }
        }
    }
    Ok(tree)
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_metadata: &fs::Metadata) -> bool {
    false
}

/// A hash of a tree's paths and contents, to tell whether two trees are the same.
pub fn hash(tree: &Tree) -> String {
    let mut hasher = Sha256::new();
    for (path, file) in tree {
        hasher.update(path.as_bytes());
        hasher.update([0, u8::from(file.executable)]);
        hasher.update((file.bytes.len() as u64).to_le_bytes());
        hasher.update(&file.bytes);
    }
    hasher
        .finalize()
        .iter()
        .fold(String::new(), |mut out, byte| {
            use std::fmt::Write as _;
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// Writes `bytes` to `path` atomically: to a temporary file next to it, flushed, then
/// renamed over it. Creates the folder; keeps the file's permissions on Unix, adding the
/// execute bits when `executable`.
///
/// # Errors
///
/// Fails when the file cannot be written; it is then unchanged.
pub fn write_atomic(path: &Path, bytes: &[u8], executable: bool) -> io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy().into_owned());
    let temp = dir.join(format!(".{name}.{}.sync.tmp", std::process::id()));
    let written = (|| {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(path).map_or(0o644, |metadata| metadata.permissions().mode());
            let mode = if executable { mode | 0o111 } else { mode };
            fs::set_permissions(&temp, fs::Permissions::from_mode(mode))?;
        }
        #[cfg(not(unix))]
        let _ = executable;
        fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

/// Makes the files of `dir` that `scope` accepts what `target` holds: writes files that
/// differ, deletes the ones `target` lacks. Files `scope` does not accept are left alone.
/// Returns the paths changed.
///
/// # Errors
///
/// Fails at the first file that cannot be written or deleted; the files before it are
/// changed already. Callers make a backup first.
pub fn apply(dir: &Path, target: &Tree, scope: impl Fn(&str) -> bool) -> io::Result<Vec<String>> {
    let current = collect(dir, &scope)?;
    let mut changed = Vec::new();
    for (path, file) in target {
        if !is_safe_path(path) || !scope(path) {
            continue;
        }
        if current.get(path) != Some(file) {
            write_atomic(&dir.join(path), &file.bytes, file.executable)?;
            changed.push(path.clone());
        }
    }
    for path in current.keys().filter(|path| !target.contains_key(*path)) {
        remove(dir, path)?;
        changed.push(path.clone());
    }
    changed.sort();
    Ok(changed)
}

/// Deletes the file at `path` below `dir` and the folders it leaves empty.
///
/// # Errors
///
/// Fails when the file exists but cannot be deleted.
pub fn remove(dir: &Path, path: &str) -> io::Result<()> {
    let full = dir.join(path);
    match fs::remove_file(&full) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut parent: Option<PathBuf> = full.parent().map(Path::to_path_buf);
    while let Some(folder) = parent {
        if folder == dir || !folder.starts_with(dir) || fs::remove_dir(&folder).is_err() {
            break;
        }
        parent = folder.parent().map(Path::to_path_buf);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_applies_and_cleans_up() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        fs::create_dir_all(root.join("workflows")).expect("folder");
        fs::write(root.join("settings.toml"), "a = 1\n").expect("written");
        fs::write(root.join("workflows/tidy.toml"), "x").expect("written");
        fs::write(root.join(".settings.toml.1.tmp"), "temp").expect("written");
        fs::write(root.join("plugins.lock"), "lock").expect("written");

        let tree = collect(root, crate::scope::is_synced).expect("collected");
        assert_eq!(
            tree.keys().collect::<Vec<_>>(),
            ["settings.toml", "workflows/tidy.toml"]
        );

        let mut target = tree.clone();
        target.remove("workflows/tidy.toml");
        target.insert("snippets.toml".into(), File::text("[[snippets]]\n"));
        let changed = apply(root, &target, crate::scope::is_synced).expect("applied");
        assert_eq!(changed, ["snippets.toml", "workflows/tidy.toml"]);
        // The emptied folder is gone, files out of scope are kept.
        assert!(!root.join("workflows").exists());
        assert!(root.join("plugins.lock").exists());
        assert_eq!(
            collect(root, crate::scope::is_synced).expect("collected"),
            target
        );
        assert_ne!(hash(&tree), hash(&target));
    }

    #[cfg(unix)]
    #[test]
    fn keeps_the_execute_bit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("scripts/run.sh");
        write_atomic(&path, b"#!/bin/sh\n", true).expect("written");
        let tree = collect(dir.path(), |_| true).expect("collected");
        assert!(tree["scripts/run.sh"].executable);
    }

    #[test]
    fn unsafe_paths_are_refused() {
        for path in ["../x", "a/../b", "/abs", "a//b", "C:/x", "a\\b", ""] {
            assert!(!is_safe_path(path), "{path}");
        }
        assert!(is_safe_path("themes/acme.midnight.json"));
    }
}
