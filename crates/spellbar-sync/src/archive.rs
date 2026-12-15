//! Settings archives: a zip file with the config files and a manifest, for export and
//! import (SET-4) and for backups (SET-5).
//!
//! The archive holds `spellbar-archive.json` (the [`Manifest`]) and the files under
//! `files/`, by their path in the config folder. Reading checks every path and limits the
//! number and size of the files, so an archive from elsewhere cannot write outside the
//! config folder or fill the disk.

use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::Path;

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;

use crate::tree::{self, File, MAX_FILE_BYTES, MAX_FILES, Tree};

/// The manifest's name in the archive.
pub const MANIFEST: &str = "spellbar-archive.json";
/// The folder the files are in.
const FILES: &str = "files/";
/// The archive format this version writes and reads.
pub const FORMAT: u32 = 1;
/// All files of an archive together may unpack to at most this many bytes.
const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
/// The extension of exported settings.
pub const EXTENSION: &str = "spellbar-settings";

/// What an archive is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    /// [`FORMAT`].
    pub format: u32,
    /// The app version that wrote it.
    pub app_version: String,
    /// When it was written, in milliseconds since the Unix epoch.
    pub created_ms: i64,
    /// The computer it was written on.
    pub machine: String,
    /// Why it was written: `export`, or a backup reason.
    pub reason: String,
    /// [`tree::hash`] of the files, to tell identical archives apart without reading them.
    pub hash: String,
    /// How many files it holds.
    pub files: usize,
    /// Their size together.
    pub bytes: u64,
}

/// Why an archive could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    /// Reading or writing the file failed.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// The file is not a settings archive, or a damaged one.
    #[error("This is not a Spellbar settings file: {0}")]
    Invalid(String),
}

impl From<zip::result::ZipError> for ArchiveError {
    fn from(error: zip::result::ZipError) -> Self {
        match error {
            zip::result::ZipError::Io(error) => Self::Io(error),
            other => Self::Invalid(other.to_string()),
        }
    }
}

/// Writes `files` to a new archive at `path`, atomically. `manifest`'s `hash`, `files` and
/// `bytes` are filled in. Returns the manifest written.
pub fn write(path: &Path, files: &Tree, mut manifest: Manifest) -> Result<Manifest, ArchiveError> {
    manifest.format = FORMAT;
    manifest.hash = tree::hash(files);
    manifest.files = files.len();
    manifest.bytes = files.values().map(|file| file.bytes.len() as u64).sum();
    let mut buffer = io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buffer);
        // Entries carry Unix permissions, so a script stays executable on every system,
        // also in an archive made on Windows (where the default is DOS attributes).
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .system(zip::System::Unix);
        zip.start_file(MANIFEST, options)?;
        zip.write_all(
            &serde_json::to_vec_pretty(&manifest)
                .map_err(|error| ArchiveError::Invalid(error.to_string()))?,
        )?;
        for (name, file) in files {
            let mode = if file.executable { 0o755 } else { 0o644 };
            zip.start_file(format!("{FILES}{name}"), options.unix_permissions(mode))?;
            zip.write_all(&file.bytes)?;
        }
        zip.finish()?;
    }
    tree::write_atomic(path, buffer.get_ref(), false)?;
    Ok(manifest)
}

/// Reads only the manifest of the archive at `path`.
pub fn read_manifest(path: &Path) -> Result<Manifest, ArchiveError> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path)?)?;
    manifest_of(&mut zip)
}

fn manifest_of<R: io::Read + io::Seek>(
    zip: &mut zip::ZipArchive<R>,
) -> Result<Manifest, ArchiveError> {
    let mut text = String::new();
    zip.by_name(MANIFEST)
        .map_err(|_| ArchiveError::Invalid(format!("{MANIFEST} is missing")))?
        .take(1024 * 1024)
        .read_to_string(&mut text)?;
    let manifest: Manifest =
        serde_json::from_str(&text).map_err(|error| ArchiveError::Invalid(error.to_string()))?;
    if manifest.format > FORMAT {
        return Err(ArchiveError::Invalid(format!(
            "it was written by a newer version of Spellbar ({})",
            manifest.app_version
        )));
    }
    Ok(manifest)
}

/// Reads the archive at `path`: its manifest and the files `include` accepts. Paths that
/// could leave the config folder are refused.
pub fn read(path: &Path, include: impl Fn(&str) -> bool) -> Result<(Manifest, Tree), ArchiveError> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path)?)?;
    let manifest = manifest_of(&mut zip)?;
    if zip.len() > MAX_FILES + 1 {
        return Err(ArchiveError::Invalid("it holds too many files".into()));
    }
    let mut files = Tree::new();
    let mut total = 0_u64;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = entry.name()?.strip_prefix(FILES).map(ToOwned::to_owned) else {
            continue;
        };
        if !tree::is_safe_path(&name) {
            return Err(ArchiveError::Invalid(format!("unsafe path {name}")));
        }
        if !include(&name) {
            continue;
        }
        if entry.size() > MAX_FILE_BYTES {
            return Err(ArchiveError::Invalid(format!("{name} is too large")));
        }
        let mut bytes = Vec::new();
        (&mut entry)
            .take(MAX_FILE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        total += bytes.len() as u64;
        if bytes.len() as u64 > MAX_FILE_BYTES || total > MAX_TOTAL_BYTES {
            return Err(ArchiveError::Invalid(format!("{name} is too large")));
        }
        let executable = entry.unix_mode().is_some_and(|mode| mode & 0o111 != 0);
        files.insert(name, File { bytes, executable });
    }
    Ok((manifest, files))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        Manifest {
            format: 0,
            app_version: "1.0.0".into(),
            created_ms: 1,
            machine: "laptop".into(),
            reason: "export".into(),
            hash: String::new(),
            files: 0,
            bytes: 0,
        }
    }

    #[test]
    fn archives_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("out.spellbar-settings");
        let mut files = Tree::new();
        files.insert("settings.toml".into(), File::text("a = 1\n"));
        files.insert(
            "scripts/run.sh".into(),
            File {
                bytes: b"#!/bin/sh\n".to_vec(),
                executable: true,
            },
        );
        let written = write(&path, &files, manifest()).expect("written");
        assert_eq!(written.files, 2);
        assert_eq!(written.hash, tree::hash(&files));
        assert_eq!(read_manifest(&path).expect("manifest"), written);
        let (read_back, tree) = read(&path, |_| true).expect("read");
        assert_eq!(read_back, written);
        assert_eq!(tree, files);
        let (_, only) = read(&path, |name| name == "settings.toml").expect("read");
        assert_eq!(only.len(), 1);
    }

    #[test]
    fn foreign_and_unsafe_archives_are_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("evil.zip");
        let mut buffer = io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buffer);
            let options = SimpleFileOptions::default();
            zip.start_file(MANIFEST, options).expect("start");
            zip.write_all(serde_json::to_string(&manifest()).expect("json").as_bytes())
                .expect("write");
            zip.start_file("files/../escape.toml", options)
                .expect("start");
            zip.write_all(b"x").expect("write");
            zip.finish().expect("finish");
        }
        fs::write(&path, buffer.get_ref()).expect("written");
        assert!(matches!(
            read(&path, |_| true),
            Err(ArchiveError::Invalid(message)) if message.contains("unsafe")
        ));
        fs::write(&path, b"not a zip").expect("written");
        assert!(matches!(
            read(&path, |_| true),
            Err(ArchiveError::Invalid(_))
        ));
    }
}
