//! The downloadable dictionary: Open English WordNet, fetched from its project's release on
//! first use, checked against a fixed SHA-256 and unpacked into the data folder.
//!
//! Open English WordNet is © the Open English WordNet team and contributors, released under
//! the Creative Commons Attribution 4.0 International licence (CC BY 4.0), derived from
//! Princeton WordNet 3.0 (© Princeton University, WordNet 3.0 licence). Spellbar does not ship
//! it; every definition from it names it and links its licence.

use std::fmt::Write as _;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Where the dictionary is downloaded from: the 2024 release of Open English WordNet in the
/// WordNet database format.
pub const URL: &str = "https://github.com/globalwordnet/english-wordnet/releases/download/2024-edition/english-wordnet-2024.zip";
/// The SHA-256 of that file, so a changed or damaged download is never used.
pub const SHA256: &str = "12ce54dd051b9420353f6c4ea74b34c736e23c8233d6d0bbd75407526f1fc732";
/// Its size, for the download button.
pub const SIZE: u64 = 11_457_906;
/// The name the dictionary is credited with.
pub const NAME: &str = "Open English WordNet 2024";
/// The folder the files are unpacked into, inside the dictionary folder.
pub const FOLDER: &str = "oewn2024";

/// The files Spellbar needs from the archive.
const NEEDED: &[&str] = &[
    "index.noun",
    "index.verb",
    "index.adj",
    "index.adv",
    "data.noun",
    "data.verb",
    "data.adj",
    "data.adv",
    "noun.exc",
    "verb.exc",
    "adj.exc",
    "adv.exc",
];

/// The folder of the unpacked dictionary below `dictionary_dir`.
pub fn location(dictionary_dir: &Path) -> PathBuf {
    dictionary_dir.join(FOLDER)
}

/// Checks the downloaded archive against [`SHA256`] and unpacks it into
/// `dictionary_dir`/[`FOLDER`], replacing what was there only once everything is unpacked.
///
/// # Errors
///
/// When the archive is not the expected one or cannot be unpacked, as a message for the
/// user.
pub fn install(archive: &[u8], dictionary_dir: &Path, expected_sha256: &str) -> Result<(), String> {
    let digest = Sha256::digest(archive);
    let hex = digest.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    if hex != expected_sha256 {
        return Err("The downloaded dictionary is not the expected file.".into());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(archive)).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(dictionary_dir).map_err(|error| error.to_string())?;
    let staging = dictionary_dir.join(format!("{FOLDER}.partial"));
    if staging.exists() {
        std::fs::remove_dir_all(&staging).map_err(|error| error.to_string())?;
    }
    std::fs::create_dir_all(&staging).map_err(|error| error.to_string())?;
    let mut unpacked = 0;
    for at in 0..zip.len() {
        let mut entry = zip.by_index(at).map_err(|error| error.to_string())?;
        let Some(name) = entry.enclosed_name().and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        }) else {
            continue;
        };
        if !NEEDED.contains(&name.as_str()) {
            continue;
        }
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        std::fs::write(staging.join(&name), bytes).map_err(|error| error.to_string())?;
        unpacked += 1;
    }
    if unpacked < NEEDED.len() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err("The downloaded dictionary is incomplete.".into());
    }
    let target = location(dictionary_dir);
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(|error| error.to_string())?;
    }
    std::fs::rename(&staging, &target).map_err(|error| error.to_string())
}
