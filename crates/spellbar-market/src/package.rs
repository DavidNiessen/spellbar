//! Built plugin packages (extensions spec, section 7.2): what the app unpacks into the
//! plugins folder, wherever the plugin comes from.
//!
//! A package holds `spellbar.json`, `dist/`, `assets/`, `metadata/` (store screenshots),
//! `README.md`, `CHANGELOG.md` and a licence file; nothing else is copied, so a repository's
//! sources, tests and dotfiles never reach the plugins folder. A `.spellbar` file is a zip of
//! that layout written by `spellbar-plugin pack`: entries sorted by name, deflated, dated
//! 1980-01-01 00:00, so the same build always has the same SHA-256.

use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

/// The largest package file the app reads.
pub const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;
/// The most files a package may hold.
pub const MAX_FILES: usize = 4096;
/// The largest single file in a package.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// The most bytes a package may unpack to.
pub const MAX_UNPACKED_BYTES: u64 = 128 * 1024 * 1024;

/// Top-level files a package carries.
const DOCUMENTS: &[&str] = &[
    spellbar_plugin::MANIFEST_FILE,
    "README.md",
    "CHANGELOG.md",
    "LICENSE",
    "LICENSE.md",
    "LICENSE.txt",
];
/// Top-level folders a package carries whole.
const FOLDERS: &[&str] = &["dist", "assets", "metadata"];

/// Why a package cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum PackageFileError {
    /// Reading or writing failed.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// Not a zip archive, or a broken one.
    #[error("not a valid package: {0}")]
    Archive(String),
    /// An entry that must not be in a package.
    #[error("{name}: {reason}")]
    Entry {
        /// The entry's name.
        name: String,
        /// What is wrong with it.
        reason: String,
    },
    /// Too large.
    #[error("{0}")]
    TooLarge(String),
}

fn entry_error(name: &str, reason: &str) -> PackageFileError {
    PackageFileError::Entry {
        name: name.to_owned(),
        reason: reason.to_owned(),
    }
}

/// The SHA-256 of `bytes` in lowercase hexadecimal.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// Whether `relative` (with `/` separators) belongs in a package: one of the documents, or
/// a file under one of the folders, without hidden parts and without source maps.
pub fn is_package_file(relative: &str) -> bool {
    let source_map = Path::new(relative)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("map"));
    if relative.split('/').any(|part| part.starts_with('.')) || source_map {
        return false;
    }
    match relative.split_once('/') {
        None => DOCUMENTS.contains(&relative),
        Some((folder, rest)) => FOLDERS.contains(&folder) && !rest.is_empty(),
    }
}

/// Checks an entry name and turns it into a path below the target.
fn safe_relative(name: &str) -> Result<PathBuf, PackageFileError> {
    if name.is_empty()
        || name.starts_with('/')
        || name.contains('\\')
        || name.contains(':')
        || name.contains('\0')
    {
        return Err(entry_error(name, "is not a relative path"));
    }
    let path = PathBuf::from(name);
    if path
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(entry_error(name, "leaves the package"));
    }
    Ok(path)
}

/// What [`inspect`] learned about a `.spellbar` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveInfo {
    /// The files, in archive order.
    pub files: Vec<String>,
    /// Whether the archive is laid out as `spellbar-plugin pack` writes it, so rebuilding
    /// the same sources gives the same bytes: entries sorted, no folders, every date
    /// 1980-01-01 00:00, only package files.
    pub reproducible: bool,
}

/// Lists a `.spellbar` file's entries and checks that it is reproducible.
pub fn inspect(bytes: &[u8]) -> Result<ArchiveInfo, PackageFileError> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(bytes))
        .map_err(|error| PackageFileError::Archive(error.to_string()))?;
    let mut files = Vec::new();
    let mut reproducible = true;
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|error| PackageFileError::Archive(error.to_string()))?;
        let name = entry
            .name()
            .map_err(|error| PackageFileError::Archive(error.to_string()))?
            .into_owned();
        let date = entry.last_modified();
        let dated_epoch = date.is_none_or(|date| {
            (
                date.year(),
                date.month(),
                date.day(),
                date.hour(),
                date.minute(),
            ) == (1980, 1, 1, 0, 0)
        });
        if entry.is_dir() || !dated_epoch || !is_package_file(&name) {
            reproducible = false;
        }
        if files.last().is_some_and(|last: &String| *last >= name) {
            reproducible = false;
        }
        files.push(name);
    }
    Ok(ArchiveInfo {
        files,
        reproducible,
    })
}

/// Unpacks a `.spellbar` file into `target` (which must not exist yet). Folder entries are
/// skipped; links, paths that leave the package, files that are not package files and
/// packages above the size limits are refused.
pub fn unpack(bytes: &[u8], target: &Path) -> Result<(), PackageFileError> {
    if bytes.len() as u64 > MAX_PACKAGE_BYTES {
        return Err(PackageFileError::TooLarge(format!(
            "the package is larger than {} MB",
            MAX_PACKAGE_BYTES / 1024 / 1024
        )));
    }
    let mut archive = zip::ZipArchive::new(io::Cursor::new(bytes))
        .map_err(|error| PackageFileError::Archive(error.to_string()))?;
    if archive.len() > MAX_FILES {
        return Err(PackageFileError::TooLarge(format!(
            "the package holds more than {MAX_FILES} files"
        )));
    }
    fs::create_dir(target)?;
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| PackageFileError::Archive(error.to_string()))?;
        let name = entry
            .name()
            .map_err(|error| PackageFileError::Archive(error.to_string()))?
            .into_owned();
        if entry.is_dir() {
            continue;
        }
        if entry.is_symlink() {
            return Err(entry_error(&name, "links are not allowed in packages"));
        }
        let relative = safe_relative(&name)?;
        if !is_package_file(&name) {
            return Err(entry_error(&name, "does not belong in a package"));
        }
        let mut data = Vec::new();
        (&mut entry)
            .take(MAX_FILE_BYTES + 1)
            .read_to_end(&mut data)
            .map_err(|error| PackageFileError::Archive(format!("{name}: {error}")))?;
        if data.len() as u64 > MAX_FILE_BYTES {
            return Err(entry_error(&name, "is too large"));
        }
        total += data.len() as u64;
        if total > MAX_UNPACKED_BYTES {
            return Err(PackageFileError::TooLarge(format!(
                "the package unpacks to more than {} MB",
                MAX_UNPACKED_BYTES / 1024 / 1024
            )));
        }
        let path = target.join(relative);
        if path.exists() {
            return Err(entry_error(&name, "is in the package twice"));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, data)?;
    }
    Ok(())
}

/// Copies the package files of the plugin folder `source` into `target` (which must not
/// exist yet). Links are skipped.
pub fn copy_folder(source: &Path, target: &Path) -> Result<(), PackageFileError> {
    fs::create_dir(target)?;
    let mut count = 0usize;
    let mut total = 0u64;
    let mut stack = vec![(source.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = stack.pop() {
        let mut children: Vec<_> = fs::read_dir(&folder)?.collect::<Result<_, _>>()?;
        children.sort_by_key(fs::DirEntry::file_name);
        for child in children {
            let name = child.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let kind = child.file_type()?;
            if kind.is_dir() {
                // Only descend into folders that can hold package files.
                let top = relative.split('/').next().unwrap_or_default();
                if FOLDERS.contains(&top) && !relative.split('/').any(|part| part.starts_with('.'))
                {
                    stack.push((child.path(), relative));
                }
            } else if kind.is_file() && is_package_file(&relative) {
                count += 1;
                let size = child.metadata()?.len();
                total += size;
                if count > MAX_FILES || size > MAX_FILE_BYTES || total > MAX_UNPACKED_BYTES {
                    return Err(PackageFileError::TooLarge(format!(
                        "{}: the plugin is too large to install",
                        source.display()
                    )));
                }
                let path = target.join(safe_relative(&relative)?);
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(child.path(), path)?;
            }
        }
    }
    Ok(())
}

/// The SHA-256 over the files of an installed package: one `<sha256 of the file>  <path>`
/// line per file, sorted by path, as `sha256sum` prints them. Two installs with the same
/// files have the same tree hash whatever they came from.
pub fn tree_sha256(root: &Path) -> io::Result<String> {
    let mut files = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = stack.pop() {
        for child in fs::read_dir(&folder)? {
            let child = child?;
            let name = child.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let kind = child.file_type()?;
            if kind.is_dir() {
                stack.push((child.path(), relative));
            } else if kind.is_file() {
                files.push((relative, child.path()));
            }
        }
    }
    files.sort();
    let mut listing = String::new();
    for (relative, path) in files {
        listing.push_str(&sha256_hex(&fs::read(path)?));
        listing.push_str("  ");
        listing.push_str(&relative);
        listing.push('\n');
    }
    Ok(sha256_hex(listing.as_bytes()))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use zip::write::SimpleFileOptions;

    use super::*;

    /// A zip of `entries`, written the way `spellbar-plugin pack` does when `canonical`.
    pub(crate) fn zip_of(entries: &[(&str, &[u8])], canonical: bool) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        let mut sorted = entries.to_vec();
        if canonical {
            sorted.sort_by_key(|(name, _)| *name);
        }
        let mut options = SimpleFileOptions::default();
        if canonical {
            options = options.last_modified_time(zip::DateTime::default());
        } else {
            options = options.last_modified_time(
                zip::DateTime::from_date_and_time(2024, 5, 1, 12, 0, 0).expect("date"),
            );
        }
        for (name, data) in sorted {
            out.start_file(name, options).expect("start");
            out.write_all(data).expect("write");
        }
        out.finish().expect("finish").into_inner()
    }

    #[test]
    fn package_files() {
        for name in [
            "spellbar.json",
            "README.md",
            "dist/search.js",
            "assets/icon.png",
            "metadata/1.png",
        ] {
            assert!(is_package_file(name), "{name}");
        }
        for name in [
            "src/index.ts",
            "package.json",
            "dist/search.js.map",
            ".env",
            "dist/.hidden.js",
            "dist",
        ] {
            assert!(!is_package_file(name), "{name}");
        }
    }

    #[test]
    fn unpacks_and_checks_reproducibility() {
        let entries: &[(&str, &[u8])] = &[
            ("spellbar.json", b"{}"),
            ("dist/run.js", b"export default () => {}"),
            ("assets/icon.png", b"png"),
        ];
        let canonical = zip_of(entries, true);
        let info = inspect(&canonical).expect("inspect");
        assert!(info.reproducible);
        assert_eq!(
            info.files,
            ["assets/icon.png", "dist/run.js", "spellbar.json"]
        );
        assert!(
            !inspect(&zip_of(entries, false))
                .expect("inspect")
                .reproducible
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("out");
        unpack(&canonical, &target).expect("unpack");
        assert_eq!(
            fs::read_to_string(target.join("dist/run.js")).expect("read"),
            "export default () => {}"
        );
        // The tree hash depends on the files, not on how they arrived.
        let copy = dir.path().join("copy");
        copy_folder(&target, &copy).expect("copy");
        assert_eq!(
            tree_sha256(&target).expect("hash"),
            tree_sha256(&copy).expect("hash")
        );
    }

    #[test]
    fn refuses_unsafe_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        for (name, expected) in [
            ("../evil.js", "leaves the package"),
            ("/etc/passwd", "not a relative path"),
            ("dist\\x.js", "not a relative path"),
            ("src/index.ts", "does not belong"),
            (".git/config", "does not belong"),
        ] {
            let bytes = zip_of(&[(name, b"x")], true);
            let target = dir.path().join(sha256_hex(name.as_bytes()));
            let error = unpack(&bytes, &target).expect_err(name).to_string();
            assert!(error.contains(expected), "{name}: {error}");
        }
        assert!(matches!(
            unpack(b"not a zip", &dir.path().join("broken")),
            Err(PackageFileError::Archive(_))
        ));
    }

    #[test]
    fn copies_only_package_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = dir.path().join("plugin");
        for (name, data) in [
            ("spellbar.json", "{}"),
            ("package.json", "{}"),
            ("src/index.ts", "x"),
            ("dist/run.js", "x"),
            ("dist/run.js.map", "x"),
            ("node_modules/a/index.js", "x"),
            ("assets/icon.png", "x"),
        ] {
            let path = source.join(name);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, data).expect("write");
        }
        let target = dir.path().join("copy");
        copy_folder(&source, &target).expect("copy");
        let mut found = Vec::new();
        for name in [
            "spellbar.json",
            "package.json",
            "src/index.ts",
            "dist/run.js",
            "dist/run.js.map",
            "node_modules",
            "assets/icon.png",
        ] {
            if target.join(name).exists() {
                found.push(name);
            }
        }
        assert_eq!(found, ["spellbar.json", "dist/run.js", "assets/icon.png"]);
    }
}
