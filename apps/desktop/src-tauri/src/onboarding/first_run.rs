//! Whether onboarding has run on this computer: `onboarding.json` in the data folder.
//!
//! The record lives in the data folder, not the config folder: users sync the config folder
//! between computers, and a new computer needs its own permissions and hotkey check even when
//! its settings came along. Everything here is pure file handling, tested without a window.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Name of the record in the data folder.
pub const FILE: &str = "onboarding.json";

/// The onboarding's version. Raise it only when a step is added that everyone who already
/// went through onboarding must see; they are then shown it once more.
pub const VERSION: u32 = 1;

/// How onboarding ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// The user went through to the last step.
    Finished,
    /// The user closed the window before the end. It is not shown again on its own; Run
    /// Setup Again in the settings brings it back.
    Dismissed,
    /// Spellbar had been used on this computer before onboarding existed, so it was not shown.
    ExistingInstall,
}

/// What `onboarding.json` holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Record {
    /// [`VERSION`] when it was written.
    pub version: u32,
    /// How it ended.
    pub outcome: Outcome,
    /// The app's version then, for finding problems.
    pub app_version: String,
}

/// Whether to show onboarding at start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Show it.
    Show,
    /// It ran before (or need not run).
    Skip,
}

/// Decides whether onboarding runs at this start. `existing` names a file only an earlier
/// run of the app creates (the database), so a computer that used Spellbar before onboarding
/// existed is not onboarded; that is recorded right away.
pub fn decide(data_dir: &Path, existing: &str, app_version: &str) -> Decision {
    match read(data_dir) {
        Ok(Some(record)) if record.version >= VERSION => Decision::Skip,
        Ok(None) if data_dir.join(existing).exists() => {
            if let Err(error) = write(data_dir, Outcome::ExistingInstall, app_version) {
                log::warn!("could not record that onboarding is not needed: {error}");
            }
            Decision::Skip
        }
        // An older version's record, or none on a new computer.
        Ok(Some(_) | None) => Decision::Show,
        // Something was recorded, so onboarding ran; never nag over a damaged file.
        Err(error) => {
            log::warn!("{FILE} cannot be read ({error}); not showing onboarding");
            Decision::Skip
        }
    }
}

/// Whether onboarding still has to be recorded as done, at this version.
pub fn pending(data_dir: &Path) -> bool {
    match read(data_dir) {
        Ok(Some(record)) => record.version < VERSION,
        Ok(None) => true,
        // A damaged file counts as done, like in `decide`.
        Err(_) => false,
    }
}

/// The record, `None` when there is none.
///
/// # Errors
///
/// When the file exists but cannot be read or is not a record.
pub fn read(data_dir: &Path) -> io::Result<Option<Record>> {
    match std::fs::read_to_string(data_dir.join(FILE)) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Records how onboarding ended, at the current [`VERSION`].
///
/// # Errors
///
/// When the data folder cannot be created or the file written.
pub fn write(data_dir: &Path, outcome: Outcome, app_version: &str) -> io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let record = Record {
        version: VERSION,
        outcome,
        app_version: app_version.to_owned(),
    };
    let text = serde_json::to_string_pretty(&record).map_err(io::Error::other)?;
    // Written whole and renamed, so a crash never leaves half a record.
    let temporary = data_dir.join(format!("{FILE}.tmp"));
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, data_dir.join(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: &str = "spellbar.db";

    #[test]
    fn a_new_computer_is_onboarded_until_it_is_recorded() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(decide(dir.path(), DB, "1.0.0"), Decision::Show);
        // Deciding writes nothing: quitting during onboarding shows it again.
        assert_eq!(decide(dir.path(), DB, "1.0.0"), Decision::Show);
        assert!(pending(dir.path()));

        write(dir.path(), Outcome::Finished, "1.0.0").expect("write");
        assert_eq!(decide(dir.path(), DB, "1.0.0"), Decision::Skip);
        assert!(!pending(dir.path()));
        assert_eq!(
            read(dir.path()).expect("read"),
            Some(Record {
                version: VERSION,
                outcome: Outcome::Finished,
                app_version: "1.0.0".into(),
            })
        );
    }

    #[test]
    fn closing_the_window_counts_as_done() {
        let dir = tempfile::tempdir().expect("temp dir");
        write(dir.path(), Outcome::Dismissed, "1.0.0").expect("write");
        assert_eq!(decide(dir.path(), DB, "1.0.0"), Decision::Skip);
    }

    #[test]
    fn an_earlier_install_is_not_onboarded_and_that_is_recorded() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join(DB), b"").expect("database");
        assert_eq!(decide(dir.path(), DB, "0.9.0"), Decision::Skip);
        let record = read(dir.path()).expect("read").expect("recorded");
        assert_eq!(record.outcome, Outcome::ExistingInstall);
        assert_eq!(record.app_version, "0.9.0");
    }

    #[test]
    fn an_older_version_is_onboarded_again() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join(DB), b"").expect("database");
        std::fs::write(
            dir.path().join(FILE),
            r#"{ "version": 0, "outcome": "finished", "app-version": "0.1.0" }"#,
        )
        .expect("record");
        assert_eq!(decide(dir.path(), DB, "1.0.0"), Decision::Show);
        assert!(pending(dir.path()));
    }

    #[test]
    fn a_damaged_record_never_nags() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join(FILE), "{ not json").expect("record");
        assert_eq!(decide(dir.path(), DB, "1.0.0"), Decision::Skip);
        assert!(!pending(dir.path()));
        // Finishing a run started from the settings repairs it.
        write(dir.path(), Outcome::Finished, "1.0.0").expect("write");
        assert_eq!(
            read(dir.path()).expect("read").map(|record| record.outcome),
            Some(Outcome::Finished)
        );
    }

    #[test]
    fn the_config_folder_plays_no_part() {
        // A synced config folder holds settings.toml, but the data folder is new: onboard.
        let data = tempfile::tempdir().expect("temp dir");
        let config = tempfile::tempdir().expect("temp dir");
        std::fs::write(config.path().join("settings.toml"), "[bar]\n").expect("settings");
        assert_eq!(decide(data.path(), DB, "1.0.0"), Decision::Show);
    }
}
