//! Automatic local backups of the config folder (SET-5).
//!
//! A backup is a settings archive ([`crate::archive`]) in the `backups` folder of the data
//! folder, named after when and why it was made. It holds the synced and the local files
//! of the config folder, never secrets. Backups are made on a schedule, by hand, and before
//! anything that replaces config files: an import, a restore, a sync that brings changes,
//! moving the config folder, installing or removing a pack. A backup identical to the
//! newest one is not made again.
//!
//! [`Retention`] decides which backups stay: the newest few, the newest of each recent
//! day and of each recent week. Backups made by hand stay until deleted.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::archive::{self, ArchiveError, Manifest};
use crate::diff::{self, FileChange};
use crate::scope;
use crate::tree::{self, Tree};

/// The extension of backup files.
const EXTENSION: &str = "zip";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Why a backup was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "kebab-case")]
pub enum BackupReason {
    /// On the schedule.
    Scheduled,
    /// By hand; kept until deleted.
    Manual,
    /// Before an import replaced files.
    BeforeImport,
    /// Before a restore replaced files.
    BeforeRestore,
    /// Before a sync brought changes from another computer.
    BeforeSync,
    /// Before the config folder moved.
    BeforeMove,
    /// Before a pack was installed, updated or removed.
    BeforePack,
}

impl BackupReason {
    /// The name used in file names and manifests.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scheduled => "scheduled",
            Self::Manual => "manual",
            Self::BeforeImport => "before-import",
            Self::BeforeRestore => "before-restore",
            Self::BeforeSync => "before-sync",
            Self::BeforeMove => "before-move",
            Self::BeforePack => "before-pack",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [
            Self::Scheduled,
            Self::Manual,
            Self::BeforeImport,
            Self::BeforeRestore,
            Self::BeforeSync,
            Self::BeforeMove,
            Self::BeforePack,
        ]
        .into_iter()
        .find(|reason| reason.as_str() == text)
    }
}

/// One backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    /// Its file name without the extension.
    pub id: String,
    /// When it was made, in milliseconds since the Unix epoch.
    #[cfg_attr(feature = "specta", specta(type = f64))]
    pub created_ms: i64,
    /// Why.
    pub reason: BackupReason,
    /// The computer it was made on.
    pub machine: String,
    /// How many files it holds.
    pub files: u32,
    /// The size of the backup file.
    #[cfg_attr(feature = "specta", specta(type = f64))]
    pub size: u64,
}

/// Which backups to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    /// The newest this many, whenever they were made.
    pub keep_last: usize,
    /// The newest of each of the last this many days (today included).
    pub days: u32,
    /// The newest of each of the last this many weeks (from Monday; this week included).
    pub weeks: u32,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            keep_last: 10,
            days: 14,
            weeks: 8,
        }
    }
}

/// Which of `backups` (when each was made, and whether it is kept regardless) `policy`
/// keeps at `now`; days start at local midnight, `offset_seconds` east of UTC.
pub fn retained(
    backups: &[(i64, bool)],
    policy: Retention,
    now_ms: i64,
    offset_seconds: i32,
) -> Vec<bool> {
    let offset = i64::from(offset_seconds) * 1000;
    let day = |ms: i64| (ms + offset).div_euclid(DAY_MS);
    // Day 0 (1970-01-01) was a Thursday: shifted by 3, weeks start on Monday.
    let week = |ms: i64| (day(ms) + 3).div_euclid(7);
    let mut order: Vec<usize> = (0..backups.len()).collect();
    order.sort_by_key(|&index| std::cmp::Reverse(backups[index].0));

    let mut keep = vec![false; backups.len()];
    let mut days_seen = BTreeSet::new();
    let mut weeks_seen = BTreeSet::new();
    for (rank, &index) in order.iter().enumerate() {
        let (created, protected) = backups[index];
        let d = day(created);
        let w = week(created);
        let recent_day = day(now_ms) - d < i64::from(policy.days);
        let recent_week = week(now_ms) - w < i64::from(policy.weeks);
        // The newest of a day or week comes first in this order.
        let newest_of_day = recent_day && days_seen.insert(d);
        let newest_of_week = recent_week && weeks_seen.insert(w);
        keep[index] = protected || rank < policy.keep_last || newest_of_day || newest_of_week;
    }
    keep
}

/// The backups folder of one config folder.
#[derive(Debug, Clone)]
pub struct Backups {
    dir: PathBuf,
    config_dir: PathBuf,
    app_version: String,
    machine: String,
}

impl Backups {
    /// Backups of `config_dir` in `dir`, written by `app_version` on `machine`.
    pub fn new(
        dir: impl Into<PathBuf>,
        config_dir: impl Into<PathBuf>,
        app_version: impl Into<String>,
        machine: impl Into<String>,
    ) -> Self {
        Self {
            dir: dir.into(),
            config_dir: config_dir.into(),
            app_version: app_version.into(),
            machine: machine.into(),
        }
    }

    /// The backups folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path_of(&self, id: &str) -> Result<PathBuf, ArchiveError> {
        if !tree::is_safe_path(id) || id.contains('/') {
            return Err(ArchiveError::Invalid(format!("no backup named {id}")));
        }
        Ok(self.dir.join(format!("{id}.{EXTENSION}")))
    }

    /// The backups, newest first. Files that are not readable backups are left out.
    pub fn list(&self) -> Vec<BackupInfo> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out: Vec<BackupInfo> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                let id = path
                    .file_name()?
                    .to_str()?
                    .strip_suffix(&format!(".{EXTENSION}"))?
                    .to_owned();
                if id.starts_with('.') {
                    return None;
                }
                let manifest = archive::read_manifest(&path)
                    .inspect_err(|error| log::warn!("backup {id} is unreadable: {error}"))
                    .ok()?;
                Some(BackupInfo {
                    id,
                    created_ms: manifest.created_ms,
                    reason: BackupReason::parse(&manifest.reason)
                        .unwrap_or(BackupReason::Scheduled),
                    machine: manifest.machine,
                    files: u32::try_from(manifest.files).unwrap_or(u32::MAX),
                    size: entry.metadata().map_or(0, |metadata| metadata.len()),
                })
            })
            .collect();
        out.sort_by_key(|info| std::cmp::Reverse((info.created_ms, info.id.clone())));
        out
    }

    /// The files a backup takes: the synced and local files of the config folder.
    ///
    /// # Errors
    ///
    /// Fails when the config folder cannot be read.
    pub fn current(&self) -> io::Result<Tree> {
        tree::collect(&self.config_dir, scope::is_backed_up)
    }

    /// Makes a backup now, unless the newest one holds the same files. Returns the new
    /// backup.
    ///
    /// # Errors
    ///
    /// Fails when the config folder cannot be read or the backup cannot be written.
    pub fn create(
        &self,
        reason: BackupReason,
        now_ms: i64,
    ) -> Result<Option<BackupInfo>, ArchiveError> {
        let files = self.current()?;
        let hash = tree::hash(&files);
        if let Some(newest) = self.list().first()
            && let Ok(path) = self.path_of(&newest.id)
            && archive::read_manifest(&path).is_ok_and(|manifest| manifest.hash == hash)
            && reason != BackupReason::Manual
        {
            return Ok(None);
        }
        fs::create_dir_all(&self.dir)?;
        let stamp = jiff::Timestamp::from_millisecond(now_ms).map_or_else(
            |_| now_ms.to_string(),
            |at| at.strftime("%Y-%m-%d_%H-%M-%S").to_string(),
        );
        let mut id = format!("{stamp}-{}", reason.as_str());
        let mut n = 2;
        while self.path_of(&id)?.exists() {
            id = format!("{stamp}-{}-{n}", reason.as_str());
            n += 1;
        }
        let path = self.path_of(&id)?;
        let manifest = archive::write(
            &path,
            &files,
            Manifest {
                format: archive::FORMAT,
                app_version: self.app_version.clone(),
                created_ms: now_ms,
                machine: self.machine.clone(),
                reason: reason.as_str().to_owned(),
                hash: String::new(),
                files: 0,
                bytes: 0,
            },
        )?;
        Ok(Some(BackupInfo {
            id,
            created_ms: now_ms,
            reason,
            machine: self.machine.clone(),
            files: u32::try_from(manifest.files).unwrap_or(u32::MAX),
            size: fs::metadata(&path).map_or(0, |metadata| metadata.len()),
        }))
    }

    /// The synced files of backup `id`.
    ///
    /// # Errors
    ///
    /// Fails when there is no such backup or it cannot be read.
    pub fn files(&self, id: &str) -> Result<Tree, ArchiveError> {
        Ok(archive::read(&self.path_of(id)?, scope::is_synced)?.1)
    }

    /// What restoring backup `id` would change in the config folder: its synced files.
    ///
    /// # Errors
    ///
    /// Fails when the backup or the config folder cannot be read.
    pub fn preview(&self, id: &str) -> Result<Vec<FileChange>, ArchiveError> {
        let current = tree::collect(&self.config_dir, scope::is_synced)?;
        Ok(diff::changes(&current, &self.files(id)?))
    }

    /// Restores the synced files of backup `id` (only `paths` of them when given), after
    /// a backup of what is there now. Local files, such as the installed plugins, stay as
    /// they are. Returns the paths changed.
    ///
    /// # Errors
    ///
    /// Fails when the backup cannot be read or a file cannot be written.
    pub fn restore(
        &self,
        id: &str,
        paths: Option<&[String]>,
        now_ms: i64,
    ) -> Result<Vec<String>, ArchiveError> {
        let wanted = self.files(id)?;
        self.create(BackupReason::BeforeRestore, now_ms)?;
        let in_scope = |path: &str| {
            scope::is_synced(path) && paths.is_none_or(|paths| paths.iter().any(|p| p == path))
        };
        Ok(tree::apply(&self.config_dir, &wanted, in_scope)?)
    }

    /// Deletes backup `id`.
    ///
    /// # Errors
    ///
    /// Fails when it cannot be deleted.
    pub fn delete(&self, id: &str) -> Result<(), ArchiveError> {
        fs::remove_file(self.path_of(id)?)?;
        Ok(())
    }

    /// Deletes the backups `policy` does not keep; backups made by hand stay. Returns the
    /// IDs deleted.
    pub fn prune(&self, policy: Retention, now_ms: i64, offset_seconds: i32) -> Vec<String> {
        let list = self.list();
        let entries: Vec<(i64, bool)> = list
            .iter()
            .map(|info| (info.created_ms, info.reason == BackupReason::Manual))
            .collect();
        let keep = retained(&entries, policy, now_ms, offset_seconds);
        let mut deleted = Vec::new();
        for (info, keep) in list.iter().zip(keep) {
            if !keep {
                match self.delete(&info.id) {
                    Ok(()) => deleted.push(info.id.clone()),
                    Err(error) => log::warn!("could not delete backup {}: {error}", info.id),
                }
            }
        }
        deleted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 60 * 60 * 1000;
    /// 2026-12-14 12:00 UTC, a Monday.
    const NOW: i64 = 1_797_249_600_000;

    fn kept(backups: &[(i64, bool)], policy: Retention) -> Vec<usize> {
        retained(backups, policy, NOW, 0)
            .into_iter()
            .enumerate()
            .filter_map(|(index, keep)| keep.then_some(index))
            .collect()
    }

    #[test]
    fn the_newest_are_kept() {
        let backups: Vec<(i64, bool)> = (0..5).map(|n| (NOW - n * HOUR, false)).collect();
        let policy = Retention {
            keep_last: 2,
            days: 0,
            weeks: 0,
        };
        assert_eq!(kept(&backups, policy), [0, 1]);
    }

    #[test]
    fn the_newest_of_each_recent_day_is_kept() {
        // Hourly backups over four days.
        let backups: Vec<(i64, bool)> = (0..96).map(|n| (NOW - n * HOUR, false)).collect();
        let policy = Retention {
            keep_last: 1,
            days: 3,
            weeks: 0,
        };
        // Now (12:00, also the newest of today), 23:00 yesterday and the day before.
        assert_eq!(kept(&backups, policy), [0, 13, 37]);
    }

    #[test]
    fn the_newest_of_each_recent_week_is_kept() {
        // Daily backups over five weeks, at noon.
        let backups: Vec<(i64, bool)> = (0..35).map(|n| (NOW - n * DAY_MS, false)).collect();
        let policy = Retention {
            keep_last: 0,
            days: 0,
            weeks: 3,
        };
        // Monday is this week's newest, then the Sundays before.
        assert_eq!(kept(&backups, policy), [0, 1, 8]);
    }

    #[test]
    fn protected_backups_are_always_kept_and_days_follow_the_offset() {
        let backups = [(NOW - 400 * DAY_MS, true), (NOW - 400 * DAY_MS, false)];
        let policy = Retention {
            keep_last: 0,
            ..Retention::default()
        };
        assert_eq!(kept(&backups, policy), [0]);
        // 23:30 and 00:30 UTC are two days in UTC, and one day two hours west of it.
        let late = NOW + 11 * HOUR + 30 * 60 * 1000;
        let early = late + HOUR;
        let policy = Retention {
            keep_last: 0,
            days: 5,
            weeks: 0,
        };
        let both = [(late, false), (early, false)];
        assert_eq!(retained(&both, policy, early, 0), [true, true]);
        assert_eq!(retained(&both, policy, early, -2 * 3600), [false, true]);
    }

    #[test]
    fn backups_are_made_listed_restored_and_pruned() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = dir.path().join("config");
        fs::create_dir_all(&config).expect("folder");
        fs::write(config.join("settings.toml"), "a = 1\n").expect("written");
        fs::write(config.join("plugins.lock"), "lock\n").expect("written");
        fs::write(config.join("mcp-token"), "secret").expect("written");
        let backups = Backups::new(dir.path().join("backups"), &config, "1.0.0", "laptop");

        let first = backups
            .create(BackupReason::Scheduled, NOW)
            .expect("made")
            .expect("new");
        assert_eq!(first.files, 2, "the secret is left out");
        // Nothing changed: no second backup.
        assert_eq!(
            backups
                .create(BackupReason::Scheduled, NOW + HOUR)
                .expect("checked"),
            None
        );

        fs::write(config.join("settings.toml"), "a = 2\n").expect("edited");
        fs::write(config.join("snippets.toml"), "s\n").expect("written");
        fs::write(config.join("plugins.lock"), "lock 2\n").expect("written");
        let preview = backups.preview(&first.id).expect("preview");
        let paths: Vec<_> = preview.iter().map(|change| change.path.as_str()).collect();
        assert_eq!(paths, ["settings.toml", "snippets.toml"]);

        let changed = backups
            .restore(&first.id, None, NOW + 2 * HOUR)
            .expect("restored");
        assert_eq!(changed, ["settings.toml", "snippets.toml"]);
        assert_eq!(
            fs::read_to_string(config.join("settings.toml")).expect("read"),
            "a = 1\n"
        );
        // Local files stay as they are.
        assert_eq!(
            fs::read_to_string(config.join("plugins.lock")).expect("read"),
            "lock 2\n"
        );
        let list = backups.list();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].reason, BackupReason::BeforeRestore);

        let deleted = backups.prune(
            Retention {
                keep_last: 1,
                days: 0,
                weeks: 0,
            },
            NOW + 2 * HOUR,
            0,
        );
        assert_eq!(deleted, [first.id]);
        assert!(backups.delete("../escape").is_err());
    }
}
