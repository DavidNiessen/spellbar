//! Sync, backups and packs in the running app (SET-4, SET-5, SET-11).
//!
//! The work is done by `spellbar-sync`; this module holds this computer's choices
//! (`sync.json` in the data folder: where the config folder is, git sync, backups), runs
//! the schedule on a thread of its own, and offers the settings window its commands
//! ([`ipc`]). Everything that replaces config files makes a backup first; the app's file
//! watchers then pick up the new files like any hand edit.

pub mod ipc;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use spellbar_market::git::GitClient;
use spellbar_market::source::Spec;
use spellbar_platform::secrets::Secrets;
use spellbar_sync::archive::{self, Manifest};
use spellbar_sync::backup::{BackupInfo, BackupReason, Backups, Retention};
use spellbar_sync::diff::{self, FileChange};
use spellbar_sync::git::{self as git_sync, Credentials, GitSync, SyncConflict, SyncOutcome};
use spellbar_sync::merge::Resolution;
use spellbar_sync::pack::{self, Folder, InstallPlan, ItemKey};
use spellbar_sync::{scope, tree};
use tauri::{AppHandle, Manager};
use tauri_specta::Event as _;

use crate::notifications::{self, Notice};
use crate::paths::{self, LOCAL_SETTINGS_FILE};

/// The folder of the data folder that holds backups.
pub const BACKUPS_FOLDER: &str = "backups";
/// Whether a git remote is reached over the network, where a token may be needed: not a
/// `file://` URL or a plain path on this computer.
fn needs_token(url: &str) -> bool {
    let url = url.trim();
    if url.starts_with("file://") {
        return false;
    }
    if url.contains("://") {
        return true;
    }
    // `git@host:owner/repo.git` is ssh; a Windows path (`C:\…`, `C:/…`) and any other path
    // is a folder.
    let windows_drive = url.len() > 2
        && url.as_bytes()[1] == b':'
        && url.as_bytes()[0].is_ascii_alphabetic()
        && matches!(url.as_bytes()[2], b'\\' | b'/');
    !windows_drive
        && url
            .split_once(':')
            .is_some_and(|(host, _)| !host.contains('/'))
}

/// The credential store entry of the git sync token.
const TOKEN_ENTRY: &str = "git-sync-token";
/// How often the schedule is looked at.
const TICK: Duration = Duration::from_mins(1);
/// How often packs are checked for updates.
const PACK_CHECK_MS: i64 = 24 * 60 * 60 * 1000;

/// Something about sync, backups or packs changed: the settings window asks again.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct SyncChanged;

/// Git sync on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct GitSettings {
    /// Whether to sync on a schedule (and at start).
    pub auto_sync: bool,
    /// Minutes between syncs, 5 to 1440.
    pub interval_minutes: u32,
    /// The user name for HTTPS; most hosts take any with a token.
    pub username: Option<String>,
}

impl Default for GitSettings {
    fn default() -> Self {
        Self {
            auto_sync: true,
            interval_minutes: 15,
            username: None,
        }
    }
}

/// Backups on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct BackupSettings {
    /// Whether to back up on a schedule.
    pub enabled: bool,
    /// Hours between scheduled backups, 1 to 168.
    pub interval_hours: u32,
    /// The newest this many are kept.
    pub keep_last: u32,
    /// The newest of each of this many days.
    pub days: u32,
    /// The newest of each of this many weeks.
    pub weeks: u32,
}

impl Default for BackupSettings {
    fn default() -> Self {
        let retention = Retention::default();
        Self {
            enabled: true,
            interval_hours: 24,
            keep_last: u32::try_from(retention.keep_last).unwrap_or(10),
            days: retention.days,
            weeks: retention.weeks,
        }
    }
}

/// This computer's choices, in `sync.json` of the data folder (never synced).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct LocalSettings {
    /// The config folder chosen in Settings › Sync; the OS's place when `None`.
    pub config_folder: Option<String>,
    /// Git sync.
    pub git: GitSettings,
    /// Backups.
    pub backups: BackupSettings,
}

impl LocalSettings {
    fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(LOCAL_SETTINGS_FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<Self>(&text)
                .inspect_err(|error| log::warn!("{} is unreadable: {error}", path.display()))
                .unwrap_or_default()
                .clamped(),
            Err(_) => Self::default(),
        }
    }

    fn save(&self, data_dir: &Path) -> Result<(), String> {
        let mut text = serde_json::to_string_pretty(self).map_err(|error| error.to_string())?;
        text.push('\n');
        tree::write_atomic(&data_dir.join(LOCAL_SETTINGS_FILE), text.as_bytes(), false)
            .map_err(|error| format!("Could not save {LOCAL_SETTINGS_FILE}: {error}"))
    }

    fn clamped(mut self) -> Self {
        self.git.interval_minutes = self.git.interval_minutes.clamp(5, 1440);
        self.backups.interval_hours = self.backups.interval_hours.clamp(1, 168);
        self.backups.keep_last = self.backups.keep_last.clamp(1, 1000);
        self.backups.days = self.backups.days.min(365);
        self.backups.weeks = self.backups.weeks.min(520);
        self.git.username = self
            .git
            .username
            .take()
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty());
        self
    }

    fn retention(&self) -> Retention {
        Retention {
            keep_last: self.backups.keep_last as usize,
            days: self.backups.days,
            weeks: self.backups.weeks,
        }
    }
}

/// What the schedule and the last operations left.
#[derive(Debug, Default)]
struct Status {
    settings: LocalSettings,
    last_sync_ms: Option<i64>,
    last_sync_error: Option<String>,
    last_sync_summary: Option<String>,
    conflicts: Vec<SyncConflict>,
    /// Whether the user was told about the current conflicts.
    conflicts_notified: bool,
    last_pack_check_ms: Option<i64>,
    /// Packs with a newer commit than installed, by name.
    pack_updates: BTreeMap<String, String>,
    /// Packs that could not be checked, by name.
    pack_problems: BTreeMap<String, String>,
}

/// How the config folder moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum MoveChoice {
    /// Copy this computer's files there, replacing what is there.
    CopyMine,
    /// Use the files there; this computer's are kept in a backup.
    UseTheirs,
}

/// The sync runtime, kept in the app's state.
pub struct SyncRuntime {
    app: AppHandle,
    config_dir: PathBuf,
    data_dir: PathBuf,
    machine: String,
    secrets: Secrets,
    backups: Backups,
    git: GitSync,
    packs: GitClient,
    status: Mutex<Status>,
    /// Serialises the operations that replace config files.
    busy: Mutex<()>,
    plans: Mutex<Option<(u64, InstallPlan)>>,
    next_plan: AtomicU64,
}

impl std::fmt::Debug for SyncRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncRuntime")
            .field("config_dir", &self.config_dir)
            .finish_non_exhaustive()
    }
}

/// This computer's host name.
pub fn host_name() -> String {
    sysinfo::System::host_name()
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "this-computer".to_owned())
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// Seconds east of UTC here, for the days of backup retention.
fn utc_offset_seconds() -> i32 {
    jiff::tz::TimeZone::system()
        .to_offset(jiff::Timestamp::now())
        .seconds()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SyncRuntime {
    /// Starts the runtime and its schedule.
    ///
    /// # Errors
    ///
    /// Fails when the app's folders cannot be found.
    pub fn start(app: &AppHandle) -> Result<Arc<Self>, Box<dyn std::error::Error>> {
        let config_dir = paths::config_dir()?;
        let data_dir = paths::data_dir()?;
        let cache = app.path().app_cache_dir()?.join("packs");
        let machine = host_name();
        let version = app.package_info().version.to_string();
        let runtime = Arc::new(Self {
            app: app.clone(),
            backups: Backups::new(
                data_dir.join(BACKUPS_FOLDER),
                &config_dir,
                version,
                &machine,
            ),
            git: GitSync::new(&config_dir, &machine),
            packs: GitClient::new(cache),
            secrets: Secrets::new(app.config().identifier.clone()),
            status: Mutex::new(Status {
                settings: LocalSettings::load(&data_dir),
                ..Status::default()
            }),
            busy: Mutex::new(()),
            plans: Mutex::new(None),
            next_plan: AtomicU64::new(1),
            config_dir,
            data_dir,
            machine,
        });
        let weak = Arc::downgrade(&runtime);
        std::thread::Builder::new()
            .name("sync-schedule".into())
            .spawn(move || {
                // Let the app start first.
                std::thread::sleep(Duration::from_secs(10));
                while let Some(runtime) = weak.upgrade() {
                    runtime.tick();
                    drop(runtime);
                    std::thread::sleep(TICK);
                }
            })?;
        Ok(runtime)
    }

    fn changed(&self) {
        if let Err(error) = SyncChanged.emit(&self.app) {
            log::warn!("could not announce a sync change: {error}");
        }
    }

    fn settings(&self) -> LocalSettings {
        lock(&self.status).settings.clone()
    }

    /// One look at the schedule: backups, git sync, pack updates.
    fn tick(&self) {
        let now = now_ms();
        let settings = self.settings();
        if settings.backups.enabled {
            let interval = i64::from(settings.backups.interval_hours) * 60 * 60 * 1000;
            let due = self
                .backups
                .list()
                .first()
                .is_none_or(|newest| now - newest.created_ms >= interval);
            if due {
                match self.backup(BackupReason::Scheduled) {
                    Ok(Some(info)) => log::info!("backed up the config folder: {}", info.id),
                    Ok(None) => {}
                    Err(error) => log::warn!("scheduled backup failed: {error}"),
                }
                let deleted = self
                    .backups
                    .prune(settings.retention(), now, utc_offset_seconds());
                if !deleted.is_empty() {
                    log::info!("deleted {} old backups", deleted.len());
                }
                self.changed();
            }
        }
        let git_due = {
            let status = lock(&self.status);
            let interval = i64::from(settings.git.interval_minutes) * 60 * 1000;
            settings.git.auto_sync
                && status.conflicts.is_empty()
                && status
                    .last_sync_ms
                    .is_none_or(|last| now - last >= interval)
        };
        if git_due
            && self.git.status().remote.is_some()
            && let Err(error) = self.sync(None, true)
        {
            log::warn!("git sync failed: {error}");
        }
        let packs_due = lock(&self.status)
            .last_pack_check_ms
            .is_none_or(|last| now - last >= PACK_CHECK_MS);
        if packs_due {
            self.check_packs(true);
        }
    }

    /// Makes a backup now.
    fn backup(&self, reason: BackupReason) -> Result<Option<BackupInfo>, String> {
        self.backups
            .create(reason, now_ms())
            .map_err(|error| format!("Could not back up the config folder: {error}"))
    }

    /// The credentials for any remote: the token from the credential store, if there is one.
    fn credentials(&self) -> Credentials {
        self.credentials_for(None)
    }

    /// The credentials for `remote`; a remote on this computer gets no token.
    fn credentials_for(&self, remote: Option<&str>) -> Credentials {
        if remote.is_some_and(|url| !needs_token(url)) {
            // A folder on this computer needs no token: don't ask the credential store,
            // which may not exist (no secret service) and would warn on every sync.
            return Credentials {
                username: self.settings().git.username,
                token: None,
            };
        }
        let token = self
            .secrets
            .get(TOKEN_ENTRY)
            .inspect_err(|error| log::warn!("could not read the git token: {error}"))
            .ok()
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .filter(|token| !token.is_empty());
        Credentials {
            username: self.settings().git.username,
            token,
        }
    }

    /// Syncs with the git repository; `decisions` decide the conflicts of the last sync.
    fn sync(
        &self,
        decisions: Option<&BTreeMap<String, Resolution>>,
        scheduled: bool,
    ) -> Result<SyncOutcome, String> {
        let _busy = lock(&self.busy);
        let remote = self.git.status().remote;
        let credentials = self.credentials_for(remote.as_deref());
        let result = self.git.sync(&credentials, decisions, &mut || {
            self.backup(BackupReason::BeforeSync).map(|_| ())
        });
        let notify = {
            let mut status = lock(&self.status);
            status.last_sync_ms = Some(now_ms());
            match &result {
                Ok(SyncOutcome::Conflicts { conflicts }) => {
                    status.conflicts.clone_from(conflicts);
                    status.last_sync_error = None;
                    status.last_sync_summary = None;
                    let first = !status.conflicts_notified;
                    status.conflicts_notified = true;
                    scheduled && first
                }
                Ok(outcome) => {
                    status.conflicts.clear();
                    status.conflicts_notified = false;
                    status.last_sync_error = None;
                    status.last_sync_summary = Some(summary(outcome));
                    false
                }
                Err(error) => {
                    status.last_sync_error = Some(error.0.clone());
                    false
                }
            }
        };
        if notify {
            notifications::notify(
                &self.app,
                Notice {
                    // Short enough for the alert shown when there is no notification server.
                    title: "Sync conflict".into(),
                    body: "This computer and another changed the same settings. Choose in Settings › Sync."
                        .into(),
                    sound: false,
                    action: None,
                },
            );
        }
        self.changed();
        result.map_err(|error| error.0)
    }

    /// Checks the packs for updates; installs those set to update on their own when the
    /// update needs no decision.
    fn check_packs(&self, install_automatic: bool) {
        lock(&self.status).last_pack_check_ms = Some(now_ms());
        let records = match pack::records(&self.config_dir) {
            Ok(records) => records,
            Err(error) => {
                log::warn!("cannot read the packs: {error}");
                return;
            }
        };
        for record in records {
            let result = self.plan_for(&record.url, record.reference.clone());
            let mut status = lock(&self.status);
            match result {
                Err(error) => {
                    status.pack_problems.insert(record.name.clone(), error);
                }
                Ok(plan) => {
                    status.pack_problems.remove(&record.name);
                    let changed = plan.commit != record.commit
                        || plan.items.iter().any(|item| {
                            item.action != pack::PlanAction::Unchanged && item.conflict.is_none()
                        });
                    if !changed {
                        status.pack_updates.remove(&record.name);
                        continue;
                    }
                    let clean = plan.items.iter().all(|item| item.conflict.is_none());
                    if install_automatic && record.auto_update && clean {
                        drop(status);
                        match self.install_plan(&plan, &BTreeSet::new(), None) {
                            Ok(()) => log::info!("updated the pack {}", record.name),
                            Err(error) => {
                                log::warn!("could not update the pack {}: {error}", record.name);
                            }
                        }
                        lock(&self.status).pack_updates.remove(&record.name);
                    } else {
                        status
                            .pack_updates
                            .insert(record.name.clone(), plan.commit.clone());
                    }
                }
            }
        }
        self.changed();
    }

    /// Reads the pack at `source` and previews installing it.
    fn plan_for(&self, source: &str, reference: Option<String>) -> Result<InstallPlan, String> {
        let home = dirs::home_dir().unwrap_or_default();
        match Spec::parse(source, &home).map_err(|error| error.0)? {
            Spec::Git(mut git) => {
                if reference.is_some() {
                    git.reference = reference;
                }
                let snapshot = self.packs.fetch(&git).map_err(|error| error.0)?;
                let commit = snapshot.commit();
                pack::plan(
                    &self.config_dir,
                    &snapshot,
                    &git.url,
                    git.reference.clone(),
                    commit,
                )
                .map_err(|error| error.0)
            }
            Spec::Folder(folder) => pack::plan(
                &self.config_dir,
                &Folder(&folder),
                &folder.display().to_string(),
                None,
                String::new(),
            )
            .map_err(|error| error.0),
            Spec::Bundle(_) => Err("A pack is a git repository or a folder, not a package".into()),
        }
    }

    fn install_plan(
        &self,
        plan: &InstallPlan,
        replace: &BTreeSet<ItemKey>,
        auto_update: Option<bool>,
    ) -> Result<(), String> {
        let _busy = lock(&self.busy);
        self.backup(BackupReason::BeforePack)?;
        pack::install(&self.config_dir, plan, replace, auto_update, now_ms())
            .map(|_| ())
            .map_err(|error| error.0)
    }

    /// Keeps a plan for the install that follows its preview; returns its token.
    fn keep_plan(&self, plan: InstallPlan) -> u64 {
        let token = self.next_plan.fetch_add(1, Ordering::Relaxed);
        *lock(&self.plans) = Some((token, plan));
        token
    }

    fn take_plan(&self, token: u64) -> Result<InstallPlan, String> {
        match lock(&self.plans).take() {
            Some((kept, plan)) if kept == token => Ok(plan),
            _ => Err("The preview is out of date; look at the pack again".into()),
        }
    }

    /// What moving the config folder to `target` would do.
    fn move_preview(&self, target: &Path) -> Result<MovePreview, String> {
        let folders = paths::folders();
        if folders.config_source == paths::ConfigSource::Environment {
            return Err(format!(
                "{} sets the config folder; change or remove it to move the folder here",
                paths::CONFIG_DIR_VARIABLE
            ));
        }
        if !target.is_absolute() {
            return Err("Pick a folder".into());
        }
        if same(target, &self.config_dir) {
            return Err("This is the config folder already".into());
        }
        if target.starts_with(&self.config_dir) || self.config_dir.starts_with(target) {
            return Err(
                "Pick a folder that is neither inside the config folder nor holds it".into(),
            );
        }
        if target.starts_with(&self.data_dir) {
            return Err("The config folder cannot be inside the data folder".into());
        }
        let theirs = tree::collect(target, scope::is_synced).map_err(|error| error.to_string())?;
        let mine =
            tree::collect(&self.config_dir, scope::is_synced).map_err(|error| error.to_string())?;
        Ok(MovePreview {
            target: target.display().to_string(),
            has_settings: !theirs.is_empty(),
            is_repository: git_sync::is_repository(target),
            is_default: same(target, &folders.default_config),
            replaced: diff::changes(&theirs, &mine),
            their_files: u32::try_from(theirs.len()).unwrap_or(u32::MAX),
        })
    }

    /// Moves the config folder to `target` and restarts the app.
    fn move_to(&self, target: &Path, choice: MoveChoice) -> Result<(), String> {
        let preview = self.move_preview(target)?;
        {
            let _busy = lock(&self.busy);
            self.backup(BackupReason::BeforeMove)?;
            std::fs::create_dir_all(target).map_err(|error| error.to_string())?;
            let mine = tree::collect(&self.config_dir, scope::is_backed_up)
                .map_err(|error| error.to_string())?;
            if choice == MoveChoice::CopyMine && preview.has_settings {
                // What was there is kept with the backups too.
                Backups::new(
                    self.backups.dir(),
                    target,
                    self.app.package_info().version.to_string(),
                    &self.machine,
                )
                .create(BackupReason::BeforeMove, now_ms())
                .map_err(|error| error.to_string())?;
            }
            for (path, file) in &mine {
                let copy = match choice {
                    MoveChoice::CopyMine => true,
                    // This computer's own files (installed plugins) come along.
                    MoveChoice::UseTheirs => !scope::is_synced(path) && !target.join(path).exists(),
                };
                if copy {
                    tree::write_atomic(&target.join(path), &file.bytes, file.executable)
                        .map_err(|error| format!("{path}: {error}"))?;
                }
            }
            let mut settings = self.settings();
            settings.config_folder = (!preview.is_default).then(|| target.display().to_string());
            settings.save(&self.data_dir)?;
        }
        log::info!(
            "the config folder moves to {}; restarting",
            target.display()
        );
        crate::settings::remember_placement(&self.app);
        crate::hyper::stop(&self.app);
        self.app.restart();
    }

    fn export(&self, path: &Path) -> Result<u32, String> {
        let files =
            tree::collect(&self.config_dir, scope::is_synced).map_err(|error| error.to_string())?;
        let manifest = archive::write(
            path,
            &files,
            Manifest {
                format: archive::FORMAT,
                app_version: self.app.package_info().version.to_string(),
                created_ms: now_ms(),
                machine: self.machine.clone(),
                reason: "export".into(),
                hash: String::new(),
                files: 0,
                bytes: 0,
            },
        )
        .map_err(|error| error.to_string())?;
        Ok(u32::try_from(manifest.files).unwrap_or(u32::MAX))
    }

    fn import_preview(&self, path: &Path) -> Result<ImportPreview, String> {
        let (manifest, files) =
            archive::read(path, scope::is_synced).map_err(|error| error.to_string())?;
        let current =
            tree::collect(&self.config_dir, scope::is_synced).map_err(|error| error.to_string())?;
        // An import replaces and adds files; files it does not have stay.
        let current: tree::Tree = current
            .into_iter()
            .filter(|(path, _)| files.contains_key(path))
            .collect();
        Ok(ImportPreview {
            machine: manifest.machine,
            created_ms: ms(manifest.created_ms),
            app_version: manifest.app_version,
            files: u32::try_from(files.len()).unwrap_or(u32::MAX),
            changes: diff::changes(&current, &files),
        })
    }

    fn import(&self, path: &Path, only: Option<&[String]>) -> Result<Vec<String>, String> {
        let (_, files) =
            archive::read(path, scope::is_synced).map_err(|error| error.to_string())?;
        let _busy = lock(&self.busy);
        self.backup(BackupReason::BeforeImport)?;
        let mut changed = Vec::new();
        for (name, file) in &files {
            if only.is_some_and(|only| !only.iter().any(|wanted| wanted == name)) {
                continue;
            }
            let target = self.config_dir.join(name);
            if std::fs::read(&target).ok().as_deref() != Some(file.bytes.as_slice()) {
                tree::write_atomic(&target, &file.bytes, file.executable)
                    .map_err(|error| format!("{name}: {error}"))?;
                changed.push(name.clone());
            }
        }
        Ok(changed)
    }

    /// Copies sync services left after editing on two computers at once.
    fn conflict_copies(&self) -> Vec<ConflictCopy> {
        let Ok(files) = tree::collect(&self.config_dir, |_| true) else {
            return Vec::new();
        };
        files
            .iter()
            .filter_map(|(path, file)| {
                let original = scope::conflict_copy_of(path)?;
                let current = files.get(&original)?;
                if !scope::is_synced(&original) {
                    return None;
                }
                let from: tree::Tree = [(original.clone(), current.clone())].into();
                let to: tree::Tree = [(original.clone(), file.clone())].into();
                Some(ConflictCopy {
                    copy: path.clone(),
                    original,
                    change: diff::changes(&from, &to).into_iter().next(),
                })
            })
            .collect()
    }

    fn resolve_copy(&self, copy: &str, use_copy: bool) -> Result<(), String> {
        let Some(found) = self
            .conflict_copies()
            .into_iter()
            .find(|found| found.copy == copy)
        else {
            return Err(format!("{copy} is not a conflict copy"));
        };
        let _busy = lock(&self.busy);
        self.backup(BackupReason::BeforeSync)?;
        if use_copy {
            let bytes = std::fs::read(self.config_dir.join(&found.copy))
                .map_err(|error| error.to_string())?;
            tree::write_atomic(&self.config_dir.join(&found.original), &bytes, false)
                .map_err(|error| error.to_string())?;
        }
        tree::remove(&self.config_dir, &found.copy).map_err(|error| error.to_string())
    }

    fn set_token(&self, token: Option<&str>) -> Result<(), String> {
        match token.map(str::trim).filter(|token| !token.is_empty()) {
            Some(token) => self.secrets.set(TOKEN_ENTRY, token.as_bytes()),
            None => self.secrets.delete(TOKEN_ENTRY),
        }
        .map_err(|error| format!("Could not save the token in the credential store: {error}"))
    }

    fn has_token(&self) -> bool {
        self.secrets
            .get(TOKEN_ENTRY)
            .ok()
            .flatten()
            .is_some_and(|token| !token.is_empty())
    }
}

/// Milliseconds for the window, which counts in JavaScript numbers.
#[expect(
    clippy::cast_precision_loss,
    reason = "times in milliseconds fit in 53 bits"
)]
fn ms(value: i64) -> f64 {
    value as f64
}

fn same(a: &Path, b: &Path) -> bool {
    let canonical =
        |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canonical(a) == canonical(b)
}

fn summary(outcome: &SyncOutcome) -> String {
    match outcome {
        SyncOutcome::UpToDate => "Up to date".into(),
        SyncOutcome::Synced { pulled, pushed } => match (pulled.len(), pushed) {
            (0, true) => "Sent this computer's changes".into(),
            (0, false) => "Up to date".into(),
            (1, sent) => format!(
                "Brought 1 changed file{}",
                if *sent {
                    " and sent this computer's changes"
                } else {
                    ""
                }
            ),
            (count, sent) => format!(
                "Brought {count} changed files{}",
                if *sent {
                    " and sent this computer's changes"
                } else {
                    ""
                }
            ),
        },
        SyncOutcome::Conflicts { conflicts } => {
            format!("{} files need a decision", conflicts.len())
        }
    }
}

/// What moving the config folder would do.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MovePreview {
    /// The folder.
    pub target: String,
    /// Whether it holds Spellbar settings already (from another computer, say).
    pub has_settings: bool,
    /// Whether it is a git repository.
    pub is_repository: bool,
    /// Whether it is the OS's place for the config folder.
    pub is_default: bool,
    /// How copying this computer's files there would change what is there.
    pub replaced: Vec<FileChange>,
    /// How many synced files are there.
    pub their_files: u32,
}

/// What importing a settings file would do.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    /// The computer it was exported on.
    pub machine: String,
    /// When, in milliseconds since the Unix epoch.
    pub created_ms: f64,
    /// The app version that exported it.
    pub app_version: String,
    /// How many files it holds.
    pub files: u32,
    /// How the config folder would change.
    pub changes: Vec<FileChange>,
}

/// A copy a sync service left.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConflictCopy {
    /// The copy's path in the config folder.
    pub copy: String,
    /// The file it is a copy of.
    pub original: String,
    /// How using the copy would change the file.
    pub change: Option<FileChange>,
}

#[cfg(test)]
mod token_tests {
    use super::needs_token;

    #[test]
    fn only_remotes_over_the_network_need_a_token() {
        assert!(needs_token("https://github.com/ada/settings.git"));
        assert!(needs_token("ssh://git@example.com/ada/settings.git"));
        assert!(needs_token("git@github.com:ada/settings.git"));
        assert!(!needs_token("file:///home/ada/settings.git"));
        assert!(!needs_token("/home/ada/settings.git"));
        assert!(!needs_token("../settings.git"));
        assert!(!needs_token("C:\\Users\\ada\\settings.git"));
        assert!(!needs_token("C:/Users/ada/settings.git"));
    }
}
