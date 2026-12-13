//! The settings window's commands for Settings › Sync & Backup and the packs of
//! Settings › Store.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use spellbar_market::source::display_url;
use spellbar_sync::backup::{BackupInfo, BackupReason};
use spellbar_sync::diff::FileChange;
use spellbar_sync::git::{RepoStatus, SyncConflict, SyncOutcome};
use spellbar_sync::merge::Resolution;
use spellbar_sync::pack::{self, ItemKey, LocalItem, PackManifest, PlanItem, RemovalPlan};
use spellbar_sync::scope::{self, SyncRule};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt as _;

use super::{
    ConflictCopy, ImportPreview, LocalSettings, MoveChoice, MovePreview, SyncRuntime, lock, now_ms,
};
use crate::error::CommandError;
use crate::paths::{self, ConfigSource};
use crate::state::AppState;

/// The runtime, in the app's state.
#[derive(Debug, Clone)]
pub struct SyncHandle(pub Arc<SyncRuntime>);

fn runtime(app: &AppHandle) -> Result<Arc<SyncRuntime>, CommandError> {
    app.try_state::<SyncHandle>()
        .map(|handle| Arc::clone(&handle.0))
        .ok_or_else(|| CommandError::Unsupported("Sync is not available".into()))
}

async fn blocking<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce(&SyncRuntime) -> Result<T, String> + Send + 'static,
) -> Result<T, CommandError> {
    let runtime = runtime(app)?;
    tauri::async_runtime::spawn_blocking(move || work(&runtime))
        .await
        .map_err(|error| CommandError::Failed(error.to_string()))?
        .map_err(CommandError::Failed)
}

/// Git sync as the window shows it.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GitState {
    /// The repository.
    pub repo: RepoStatus,
    /// Whether a token is in the credential store.
    pub has_token: bool,
    /// When the last sync ran.
    pub last_sync_ms: Option<f64>,
    /// Why it failed.
    pub last_error: Option<String>,
    /// What it did.
    pub last_summary: Option<String>,
    /// Files to decide before the next sync.
    pub conflicts: Vec<SyncConflict>,
}

/// An installed pack.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PackInfo {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// Where it comes from, for people.
    pub source: String,
    /// The branch or tag it follows.
    pub reference: Option<String>,
    /// The commit installed, abbreviated.
    pub commit: String,
    /// When it was installed or updated.
    pub updated_ms: f64,
    /// Whether updates install on their own.
    pub auto_update: bool,
    /// How many items it owns.
    pub items: u32,
    /// Whether the repository has a newer commit.
    pub update_available: bool,
    /// Why it could not be checked.
    pub problem: Option<String>,
}

/// Everything Settings › Sync & Backup shows.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncState {
    /// The config folder in use.
    pub config_dir: String,
    /// The OS's place for it.
    pub default_config_dir: String,
    /// Where its location comes from.
    pub config_source: ConfigSource,
    /// The data folder.
    pub data_dir: String,
    /// Where backups go.
    pub backups_dir: String,
    /// This computer's host name.
    pub machine: String,
    /// Its name in `[machine.<name>]` tables of `settings.toml`.
    pub machine_key: Option<String>,
    /// The tables of `settings.toml`, which can be kept for this computer.
    pub tables: Vec<String>,
    /// This computer's choices.
    pub settings: LocalSettings,
    /// Which files sync.
    pub rules: Vec<SyncRule>,
    /// Git sync.
    pub git: GitState,
    /// Copies a sync service left.
    pub conflict_copies: Vec<ConflictCopy>,
    /// The backups, newest first.
    pub backups: Vec<BackupInfo>,
    /// The installed packs.
    pub packs: Vec<PackInfo>,
}

/// Everything Settings › Sync & Backup shows.
#[tauri::command]
pub async fn sync_state(app: AppHandle) -> Result<SyncState, CommandError> {
    blocking(&app, |runtime| {
        let folders = paths::folders();
        let status = lock(&runtime.status);
        let settings = status.settings.clone();
        let git = GitState {
            repo: runtime.git.status(),
            has_token: false,
            last_sync_ms: status.last_sync_ms.map(super::ms),
            last_error: status.last_sync_error.clone(),
            last_summary: status.last_sync_summary.clone(),
            conflicts: status.conflicts.clone(),
        };
        let updates = status.pack_updates.clone();
        let problems = status.pack_problems.clone();
        drop(status);
        let packs = pack::records(&runtime.config_dir)
            .map_err(|error| error.0)?
            .into_iter()
            .map(|record| PackInfo {
                update_available: updates.contains_key(&record.name),
                problem: problems.get(&record.name).cloned(),
                source: display_url(&record.url),
                commit: record.commit.chars().take(7).collect(),
                updated_ms: super::ms(record.updated_ms),
                items: u32::try_from(record.items.len()).unwrap_or(u32::MAX),
                name: record.name,
                title: record.title,
                reference: record.reference,
                auto_update: record.auto_update,
            })
            .collect();
        Ok(SyncState {
            config_dir: runtime.config_dir.display().to_string(),
            default_config_dir: folders.default_config.display().to_string(),
            config_source: folders.config_source,
            data_dir: runtime.data_dir.display().to_string(),
            backups_dir: runtime.backups.dir().display().to_string(),
            machine: runtime.machine.clone(),
            machine_key: spellbar_builtins::general::machine().map(ToOwned::to_owned),
            tables: spellbar_builtins::general::tables()
                .into_iter()
                .map(ToOwned::to_owned)
                .collect(),
            settings,
            rules: scope::RULES.to_vec(),
            git: GitState {
                has_token: runtime.has_token(),
                ..git
            },
            conflict_copies: runtime.conflict_copies(),
            backups: runtime.backups.list(),
            packs,
        })
    })
    .await
}

/// Saves this computer's choices for git sync and backups (not the config folder, which
/// moves with [`sync_move`]).
#[tauri::command]
pub async fn sync_set_settings(
    app: AppHandle,
    settings: LocalSettings,
) -> Result<(), CommandError> {
    blocking(&app, move |runtime| {
        let mut status = lock(&runtime.status);
        let mut next = settings.clamped();
        next.config_folder
            .clone_from(&status.settings.config_folder);
        next.save(&runtime.data_dir)?;
        status.settings = next;
        drop(status);
        runtime.changed();
        Ok(())
    })
    .await
}

/// What moving the config folder to `folder` would do.
#[tauri::command]
pub async fn sync_move_preview(
    app: AppHandle,
    folder: String,
) -> Result<MovePreview, CommandError> {
    blocking(&app, move |runtime| {
        runtime.move_preview(&PathBuf::from(folder))
    })
    .await
}

/// Moves the config folder to `folder` and restarts the app.
#[tauri::command]
pub async fn sync_move(
    app: AppHandle,
    folder: String,
    choice: MoveChoice,
) -> Result<(), CommandError> {
    blocking(&app, move |runtime| {
        runtime.move_to(&PathBuf::from(folder), choice)
    })
    .await
}

/// Makes the config folder a git repository with `url` as its remote, keeps `token` (when
/// given) in the credential store, and syncs.
#[tauri::command]
pub async fn sync_git_connect(
    app: AppHandle,
    url: String,
    branch: String,
    token: Option<String>,
) -> Result<SyncOutcome, CommandError> {
    blocking(&app, move |runtime| {
        if let Some(token) = token.as_deref().filter(|token| !token.trim().is_empty()) {
            runtime.set_token(Some(token))?;
        }
        let branch = if branch.trim().is_empty() {
            spellbar_sync::git::DEFAULT_BRANCH.to_owned()
        } else {
            branch
        };
        runtime
            .git
            .connect(&url, &branch)
            .map_err(|error| error.0)?;
        runtime.sync(None, false)
    })
    .await
}

/// How the user decided one conflict.
#[derive(Debug, Clone, Deserialize, specta::Type)]
pub struct ConflictDecision {
    /// The file.
    pub path: String,
    /// The decision.
    pub resolution: Resolution,
}

/// Syncs now; `decisions` decide the conflicts the last sync found.
#[tauri::command]
pub async fn sync_git_now(
    app: AppHandle,
    decisions: Option<Vec<ConflictDecision>>,
) -> Result<SyncOutcome, CommandError> {
    blocking(&app, move |runtime| {
        let decisions: Option<BTreeMap<String, Resolution>> = decisions.map(|decisions| {
            decisions
                .into_iter()
                .map(|decision| (decision.path, decision.resolution))
                .collect()
        });
        runtime.sync(decisions.as_ref(), false)
    })
    .await
}

/// Keeps the HTTPS token for git sync in the credential store, or forgets it (`None`).
#[tauri::command]
pub async fn sync_git_set_token(app: AppHandle, token: Option<String>) -> Result<(), CommandError> {
    blocking(&app, move |runtime| {
        runtime.set_token(token.as_deref())?;
        runtime.changed();
        Ok(())
    })
    .await
}

/// Decides a copy a sync service left: use it in place of the file, or delete it.
#[tauri::command]
pub async fn sync_resolve_copy(
    app: AppHandle,
    copy: String,
    use_copy: bool,
) -> Result<(), CommandError> {
    blocking(&app, move |runtime| {
        runtime.resolve_copy(&copy, use_copy)?;
        runtime.changed();
        Ok(())
    })
    .await
}

/// Asks where to save exported settings; `None` when cancelled.
#[tauri::command]
pub async fn sync_pick_export(
    app: AppHandle,
    window: tauri::WebviewWindow,
) -> Result<Option<String>, CommandError> {
    let date = jiff::ZonedDateTime::now().date().to_string();
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Export Settings")
        .set_parent(&window)
        .set_file_name(format!(
            "Spellbar settings {date}.{}",
            spellbar_sync::archive::EXTENSION
        ))
        .add_filter("Spellbar settings", &[spellbar_sync::archive::EXTENSION]);
    if let Ok(home) = app.path().home_dir() {
        dialog = dialog.set_directory(home);
    }
    Ok(dialog
        .blocking_save_file()
        .and_then(|path| path.into_path().ok())
        .map(|path| path.display().to_string()))
}

/// Asks for a settings file to import; `None` when cancelled.
#[tauri::command]
pub async fn sync_pick_import(
    app: AppHandle,
    window: tauri::WebviewWindow,
) -> Result<Option<String>, CommandError> {
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Import Settings")
        .set_parent(&window)
        .add_filter(
            "Spellbar settings",
            &[spellbar_sync::archive::EXTENSION, "zip"],
        );
    if let Ok(home) = app.path().home_dir() {
        dialog = dialog.set_directory(home);
    }
    Ok(dialog
        .blocking_pick_file()
        .and_then(|path| path.into_path().ok())
        .map(|path| path.display().to_string()))
}

/// Exports the synced files of the config folder to `path`; returns how many.
#[tauri::command]
pub async fn sync_export(app: AppHandle, path: String) -> Result<u32, CommandError> {
    blocking(&app, move |runtime| runtime.export(&PathBuf::from(path))).await
}

/// What importing the settings file at `path` would change.
#[tauri::command]
pub async fn sync_import_preview(
    app: AppHandle,
    path: String,
) -> Result<ImportPreview, CommandError> {
    blocking(&app, move |runtime| {
        runtime.import_preview(&PathBuf::from(path))
    })
    .await
}

/// Imports the settings file at `path` (only `paths` of its files when given), after a
/// backup; returns the files changed.
#[tauri::command]
pub async fn sync_import(
    app: AppHandle,
    path: String,
    paths: Option<Vec<String>>,
) -> Result<Vec<String>, CommandError> {
    blocking(&app, move |runtime| {
        let changed = runtime.import(&PathBuf::from(path), paths.as_deref())?;
        runtime.changed();
        Ok(changed)
    })
    .await
}

/// Backs up the config folder now.
#[tauri::command]
pub async fn backup_now(app: AppHandle) -> Result<Option<BackupInfo>, CommandError> {
    blocking(&app, |runtime| {
        let made = runtime.backup(BackupReason::Manual)?;
        runtime.changed();
        Ok(made)
    })
    .await
}

/// What restoring backup `id` would change.
#[tauri::command]
pub async fn backup_preview(app: AppHandle, id: String) -> Result<Vec<FileChange>, CommandError> {
    blocking(&app, move |runtime| {
        runtime
            .backups
            .preview(&id)
            .map_err(|error| error.to_string())
    })
    .await
}

/// Restores backup `id` (only `paths` of its files when given); returns the files changed.
#[tauri::command]
pub async fn backup_restore(
    app: AppHandle,
    id: String,
    paths: Option<Vec<String>>,
) -> Result<Vec<String>, CommandError> {
    blocking(&app, move |runtime| {
        let _busy = lock(&runtime.busy);
        let changed = runtime
            .backups
            .restore(&id, paths.as_deref(), now_ms())
            .map_err(|error| error.to_string())?;
        runtime.changed();
        Ok(changed)
    })
    .await
}

/// Deletes backup `id`.
#[tauri::command]
pub async fn backup_delete(app: AppHandle, id: String) -> Result<(), CommandError> {
    blocking(&app, move |runtime| {
        runtime
            .backups
            .delete(&id)
            .map_err(|error| error.to_string())?;
        runtime.changed();
        Ok(())
    })
    .await
}

/// Shows the backups folder in the file manager.
#[tauri::command]
pub async fn backup_reveal(app: AppHandle) -> Result<(), CommandError> {
    blocking(&app, |runtime| {
        std::fs::create_dir_all(runtime.backups.dir()).map_err(|error| error.to_string())?;
        spellbar_platform::shell::open_path(runtime.backups.dir())
            .map_err(|error| error.to_string())
    })
    .await
}

/// Keeps the settings of `table` in `settings.toml` for this computer, or shares them again.
#[tauri::command]
pub async fn settings_pin_table(
    state: State<'_, AppState>,
    table: String,
    pinned: bool,
) -> Result<(), CommandError> {
    state
        .settings_runtime()
        .store
        .edit(|file| file.pin(&table, pinned))
        .map_err(|error| CommandError::InvalidArgument(error.to_string()))
}

/// A preview of installing or updating a pack.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PackPreview {
    /// Hand back to [`pack_install`].
    pub token: f64,
    /// The pack's manifest.
    pub manifest: PackManifest,
    /// Where it comes from, for people.
    pub source: String,
    /// The commit, abbreviated; empty for a folder.
    pub commit: String,
    /// Whether it is installed already.
    pub update: bool,
    /// The items.
    pub items: Vec<PlanItem>,
    /// Items that could not be read.
    pub problems: Vec<String>,
}

fn preview_of(runtime: &SyncRuntime, plan: pack::InstallPlan) -> PackPreview {
    let preview = PackPreview {
        token: 0.0,
        manifest: plan.manifest.clone(),
        source: display_url(&plan.url),
        commit: plan.commit.chars().take(7).collect(),
        update: plan.update,
        items: plan.items.clone(),
        problems: plan.problems.clone(),
    };
    #[expect(clippy::cast_precision_loss, reason = "tokens stay small")]
    let token = runtime.keep_plan(plan) as f64;
    PackPreview { token, ..preview }
}

/// Reads the pack at `source` (a git repository or a folder) and previews installing it.
#[tauri::command]
pub async fn pack_preview(app: AppHandle, source: String) -> Result<PackPreview, CommandError> {
    blocking(&app, move |runtime| {
        let plan = runtime.plan_for(&source, None)?;
        Ok(preview_of(runtime, plan))
    })
    .await
}

/// Fetches the installed pack `name` again and previews the update.
#[tauri::command]
pub async fn pack_update_preview(
    app: AppHandle,
    name: String,
) -> Result<PackPreview, CommandError> {
    blocking(&app, move |runtime| {
        let records = pack::records(&runtime.config_dir).map_err(|error| error.0)?;
        let record = records
            .iter()
            .find(|record| record.name == name)
            .ok_or_else(|| format!("There is no pack named \"{name}\""))?;
        let plan = runtime.plan_for(&record.url, record.reference.clone())?;
        Ok(preview_of(runtime, plan))
    })
    .await
}

/// Installs the previewed pack; items with a conflict are replaced only when in `replace`.
#[tauri::command]
pub async fn pack_install(
    app: AppHandle,
    token: f64,
    replace: Vec<ItemKey>,
    auto_update: Option<bool>,
) -> Result<(), CommandError> {
    blocking(&app, move |runtime| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a token we made"
        )]
        let plan = runtime.take_plan(token as u64)?;
        let replace: BTreeSet<ItemKey> = replace.into_iter().collect();
        runtime.install_plan(&plan, &replace, auto_update)?;
        lock(&runtime.status)
            .pack_updates
            .remove(&plan.manifest.name);
        runtime.changed();
        Ok(())
    })
    .await
}

/// What removing the pack `name` would do.
#[tauri::command]
pub async fn pack_removal(app: AppHandle, name: String) -> Result<RemovalPlan, CommandError> {
    blocking(&app, move |runtime| {
        pack::removal(&runtime.config_dir, &name).map_err(|error| error.0)
    })
    .await
}

/// Removes the pack `name` and the items it owns (changed ones too with `remove_changed`).
#[tauri::command]
pub async fn pack_remove(
    app: AppHandle,
    name: String,
    remove_changed: bool,
) -> Result<(), CommandError> {
    blocking(&app, move |runtime| {
        let busy = lock(&runtime.busy);
        runtime.backup(BackupReason::BeforePack)?;
        pack::remove(&runtime.config_dir, &name, remove_changed).map_err(|error| error.0)?;
        drop(busy);
        runtime.changed();
        Ok(())
    })
    .await
}

/// Turns automatic updates of the pack `name` on or off.
#[tauri::command]
pub async fn pack_set_auto_update(
    app: AppHandle,
    name: String,
    on: bool,
) -> Result<(), CommandError> {
    blocking(&app, move |runtime| {
        pack::set_auto_update(&runtime.config_dir, &name, on).map_err(|error| error.0)?;
        runtime.changed();
        Ok(())
    })
    .await
}

/// Checks every pack for updates now (installing none).
#[tauri::command]
pub async fn pack_check(app: AppHandle) -> Result<(), CommandError> {
    blocking(&app, |runtime| {
        runtime.check_packs(false);
        Ok(())
    })
    .await
}

/// The items of the config folder that can go into a pack.
#[tauri::command]
pub async fn pack_local_items(app: AppHandle) -> Result<Vec<LocalItem>, CommandError> {
    blocking(&app, |runtime| {
        pack::local_items(&runtime.config_dir).map_err(|error| error.0)
    })
    .await
}

/// What to put in a new pack and where.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PackExport {
    /// The manifest.
    pub manifest: PackManifest,
    /// The items.
    pub items: Vec<ItemKey>,
    /// The folder to write the pack to: a git repository's, or one that becomes one.
    pub folder: String,
    /// The repository to publish to; the folder's `origin` stays when empty.
    pub remote: Option<String>,
    /// Whether to push to the remote.
    pub publish: bool,
}

/// What making a pack did.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PackExported {
    /// Files written or deleted in the folder.
    pub changed: Vec<String>,
    /// The commit made, abbreviated; `None` when nothing changed.
    pub commit: Option<String>,
    /// Whether it was pushed.
    pub published: bool,
}

/// Writes a pack of the chosen items into a folder, commits it and, when asked, pushes it.
#[tauri::command]
pub async fn pack_export(
    app: AppHandle,
    request: PackExport,
) -> Result<PackExported, CommandError> {
    blocking(&app, move |runtime| {
        let folder = PathBuf::from(request.folder.trim());
        if !folder.is_absolute() {
            return Err("Pick a folder for the pack".into());
        }
        if folder.starts_with(&runtime.config_dir) {
            return Err("The pack's folder cannot be inside the config folder".into());
        }
        let files = pack::build(&runtime.config_dir, &request.manifest, &request.items)
            .map_err(|error| error.0)?;
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let changed = pack::write(&folder, &files).map_err(|error| error.0)?;
        let message = format!("Update the {} pack", request.manifest.title);
        let commit = spellbar_sync::git::commit_folder(&folder, &message, &runtime.machine)
            .map_err(|error| error.0)?;
        if let Some(remote) = request
            .remote
            .as_deref()
            .map(str::trim)
            .filter(|remote| !remote.is_empty())
        {
            spellbar_sync::git::set_remote(&folder, remote, spellbar_sync::git::DEFAULT_BRANCH)
                .map_err(|error| error.0)?;
        }
        let published = if request.publish {
            spellbar_sync::git::publish(&folder, &runtime.credentials()).map_err(|error| error.0)?
        } else {
            false
        };
        Ok(PackExported {
            changed,
            commit: commit.map(|id| id.chars().take(7).collect()),
            published,
        })
    })
    .await
}
