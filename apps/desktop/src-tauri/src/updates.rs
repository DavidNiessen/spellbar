//! App updates: finds, downloads and installs new versions of the app from the project's
//! GitHub releases with the Tauri updater.
//!
//! Every release carries `latest.json`, the update manifest the release workflow writes: per
//! platform, the download address of the update package and its minisign signature. The
//! updater asks for `releases/latest/download/latest.json` (`plugins.updater` in
//! `tauri.conf.json`), compares the version with its own and, when it is newer, downloads the
//! package, checks the signature against the public key built into the app and installs it.
//! An unsigned or tampered package is refused.
//!
//! Settings › About shows where this stands ([`UpdateState`]) and offers Check for Updates,
//! Download and Install, and Restart. With `[general] check-for-updates` on (the default) the
//! app checks a minute after it starts and then once a day, and tells the user with a
//! notification when it finds a version it did not tell them about yet. It never installs
//! anything on its own.
//!
//! Some copies cannot update themselves ([`blocker`]): development builds, builds made
//! without the updater's public key, and copies a package manager installed, which mark
//! themselves with a `package-manager` file (see `docs/releasing.md`) or run in Flatpak. They
//! show why instead of the buttons.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};
use tauri_specta::Event as _;

use crate::alert;
use crate::error::CommandError;
use crate::notifications::{self, Notice};
use crate::state::AppState;

/// The first background check, this long after the app starts, so it does not compete with
/// the start itself.
const FIRST_CHECK: Duration = Duration::from_mins(1);
/// Background checks after the first, at most this often.
const CHECK_EVERY: Duration = Duration::from_hours(24);
/// How often the background thread wakes to see whether a check is due; also how soon
/// turning the setting on takes effect.
const WAKE_EVERY: Duration = Duration::from_mins(15);
/// Download progress is reported at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);

/// Where the app's updates stand.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UpdateState {
    /// This copy cannot update itself; `reason` says why and what to do instead.
    Unavailable {
        /// For the user.
        reason: String,
    },
    /// Nothing checked yet since the app started.
    Idle,
    /// Asking the release server.
    Checking,
    /// The app is the newest version.
    UpToDate {
        /// When the check ended, in milliseconds since 1970.
        checked_at: f64,
    },
    /// A newer version can be installed.
    Available {
        /// The new version, such as `0.4.0`.
        version: String,
        /// The release notes, Markdown.
        notes: Option<String>,
        /// When it was released, in milliseconds since 1970.
        released_at: Option<f64>,
        /// Bytes to download, when the release manifest says (its platform's `size`).
        size: Option<f64>,
    },
    /// Downloading the new version.
    Downloading {
        /// The new version.
        version: String,
        /// Bytes downloaded.
        downloaded: f64,
        /// Bytes of the whole package, when the server said.
        total: Option<f64>,
    },
    /// Downloaded, checked and installed; a restart starts the new version.
    Ready {
        /// The new version.
        version: String,
    },
    /// The last check or installation failed.
    Failed {
        /// What went wrong, for the user.
        message: String,
        /// The version that failed to install, when it was an installation.
        version: Option<String>,
    },
}

/// The update state changed. Settings windows show the new one.
#[derive(Debug, Clone, Serialize, specta::Type, tauri_specta::Event)]
pub struct UpdateChanged {
    /// The state now.
    pub state: UpdateState,
}

/// What the app keeps about updates while it runs.
struct Inner {
    state: UpdateState,
    /// The update the last check found, until it is installed.
    found: Option<Update>,
    /// When the last check ended, successfully or not.
    last_check: Option<Instant>,
    /// The newest version the user was told about by a notification.
    notified: Option<String>,
}

/// The app's updater state, kept in the app's state.
pub struct Updates {
    inner: Mutex<Inner>,
}

impl Updates {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Sets up updates and starts the background checks; once, when the app starts.
pub fn init(app: &AppHandle) {
    let state = match blocker(app) {
        Some(reason) => {
            log::info!("updates are off: {reason}");
            UpdateState::Unavailable { reason }
        }
        None => UpdateState::Idle,
    };
    let available = !matches!(state, UpdateState::Unavailable { .. });
    app.manage(Arc::new(Updates {
        inner: Mutex::new(Inner {
            state,
            found: None,
            last_check: None,
            notified: None,
        }),
    }));
    if available {
        let handle = app.clone();
        let spawned = std::thread::Builder::new()
            .name("update-check".into())
            .spawn(move || background(&handle));
        if let Err(error) = spawned {
            log::error!("could not start the background update check: {error}");
        }
    }
}

fn updates(app: &AppHandle) -> Option<Arc<Updates>> {
    app.try_state::<Arc<Updates>>()
        .map(|state| Arc::clone(&state))
}

/// The state now.
fn current(app: &AppHandle) -> UpdateState {
    updates(app).map_or(UpdateState::Idle, |updates| updates.lock().state.clone())
}

/// Sets the state and tells the windows.
fn set(app: &AppHandle, state: UpdateState) {
    if let Some(updates) = updates(app) {
        updates.lock().state = state.clone();
    }
    if let Err(error) = (UpdateChanged { state }).emit(app) {
        log::debug!("could not send the update state: {error}");
    }
}

/// Why this copy of the app cannot update itself, or `None` when it can.
fn blocker(app: &AppHandle) -> Option<String> {
    if cfg!(debug_assertions) {
        return Some(
            "Development builds don't update themselves. Pull and build again to get the \
             newest version."
                .to_owned(),
        );
    }
    if public_key(app).is_none() {
        return Some(
            "This build was made without the key that checks updates, so it can't update \
             itself. New versions are published on the project page."
                .to_owned(),
        );
    }
    if let Some(manager) = package_manager() {
        return Some(format!(
            "Spellbar was installed with {manager}, which keeps it up to date."
        ));
    }
    #[cfg(target_os = "linux")]
    if tauri::utils::platform::bundle_type().is_none() {
        return Some(
            "This copy wasn't installed from a release package (AppImage, .deb or .rpm), so it \
             can't update itself."
                .to_owned(),
        );
    }
    None
}

/// The updater's public key from the app's configuration, if it has one.
fn public_key(app: &AppHandle) -> Option<String> {
    app.config()
        .plugins
        .0
        .get("updater")?
        .get("pubkey")?
        .as_str()
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_owned)
}

/// The package manager that installed this copy, if any: Flatpak, or the name in a
/// `package-manager` file that a package puts next to the executable or in its share folder
/// (`/usr/share/spellbar/package-manager` for the executable `/usr/bin/spellbar`).
fn package_manager() -> Option<String> {
    if cfg!(target_os = "linux") && Path::new("/.flatpak-info").exists() {
        return Some("Flatpak".to_owned());
    }
    let executable = std::env::current_exe().ok()?;
    marker_files(&executable)
        .iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
        .map(|text| text.trim().to_owned())
        .filter(|name| !name.is_empty())
}

/// Where a package may leave its `package-manager` file, for the executable at `executable`.
fn marker_files(executable: &Path) -> Vec<PathBuf> {
    const FILE: &str = "package-manager";
    let Some(folder) = executable.parent() else {
        return Vec::new();
    };
    let slug = spellbar_core::brand::CURRENT.slug;
    let mut files = vec![folder.join(FILE)];
    if let Some(prefix) = folder.parent() {
        files.push(prefix.join("share").join(slug).join(FILE));
        files.push(prefix.join("lib").join(slug).join(FILE));
    }
    files
}

/// Checks a minute after the start and then once a day, while the setting is on.
fn background(app: &AppHandle) {
    std::thread::sleep(FIRST_CHECK);
    loop {
        let wanted = app
            .try_state::<AppState>()
            .is_some_and(|state| state.settings().general.check_for_updates);
        let due = updates(app).is_some_and(|updates| {
            let inner = updates.lock();
            let idle = matches!(
                inner.state,
                UpdateState::Idle
                    | UpdateState::UpToDate { .. }
                    | UpdateState::Available { .. }
                    | UpdateState::Failed { .. }
            );
            idle && inner
                .last_check
                .is_none_or(|last| last.elapsed() >= CHECK_EVERY)
        });
        if wanted && due {
            let state = tauri::async_runtime::block_on(check(app));
            if let UpdateState::Available { version, .. } = state {
                tell(app, &version);
            }
        }
        std::thread::sleep(WAKE_EVERY);
    }
}

/// Tells the user about `version` with a notification, once per version.
fn tell(app: &AppHandle, version: &str) {
    let Some(updates) = updates(app) else {
        return;
    };
    {
        let mut inner = updates.lock();
        if inner.notified.as_deref() == Some(version) {
            return;
        }
        inner.notified = Some(version.to_owned());
    }
    let handle = app.clone();
    notifications::notify(
        app,
        Notice {
            title: format!("Spellbar {version} is available"),
            body: "Install it in Settings › About.".to_owned(),
            sound: false,
            action: Some(alert::Action {
                label: "Show Update".to_owned(),
                run: Arc::new(move || crate::settings::open(&handle, Some("about"))),
            }),
        },
    );
}

/// The size of the update package for `target`, from the release manifest (`latest.json`):
/// `platforms.<target>.size`, written by the release workflow. Older manifests have none.
fn download_size(manifest: &serde_json::Value, target: &str) -> Option<f64> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "update packages stay far below 2^53 bytes"
    )]
    manifest
        .get("platforms")?
        .get(target)?
        .get("size")?
        .as_u64()
        .filter(|size| *size > 0)
        .map(|size| size as f64)
}

/// Asks the release server for a newer version, and returns the new state.
async fn check(app: &AppHandle) -> UpdateState {
    if let unavailable @ UpdateState::Unavailable { .. } = current(app) {
        return unavailable;
    }
    set(app, UpdateState::Checking);
    let result = match app.updater() {
        Ok(updater) => updater.check().await,
        Err(error) => Err(error),
    };
    let state = match result {
        Ok(Some(update)) => {
            let state = UpdateState::Available {
                version: update.version.clone(),
                notes: update
                    .body
                    .clone()
                    .map(|notes| notes.trim().to_owned())
                    .filter(|notes| !notes.is_empty()),
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "milliseconds since 1970 stay far below 2^53"
                )]
                released_at: update
                    .date
                    .map(|date| (date.unix_timestamp_nanos() / 1_000_000) as f64),
                size: download_size(&update.raw_json, &update.target),
            };
            if let Some(updates) = updates(app) {
                updates.lock().found = Some(update);
            }
            state
        }
        Ok(None) => UpdateState::UpToDate {
            checked_at: now_millis(),
        },
        Err(error) => {
            log::warn!("the update check failed: {error}");
            UpdateState::Failed {
                message: format!("Couldn't check for updates: {error}"),
                version: None,
            }
        }
    };
    if let Some(updates) = updates(app) {
        updates.lock().last_check = Some(Instant::now());
    }
    set(app, state.clone());
    state
}

/// Downloads, checks and installs the update the last check found. On Windows the installer
/// takes over and the app quits; elsewhere the state becomes [`UpdateState::Ready`].
async fn install(app: AppHandle) {
    let Some(update) = updates(&app).and_then(|updates| updates.lock().found.clone()) else {
        return;
    };
    let version = update.version.clone();
    set(
        &app,
        UpdateState::Downloading {
            version: version.clone(),
            downloaded: 0.0,
            total: None,
        },
    );
    let mut downloaded: u64 = 0;
    let mut reported = Instant::now();
    let progress_app = app.clone();
    let progress_version = version.clone();
    let result = update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk as u64;
                if reported.elapsed() >= PROGRESS_EVERY {
                    reported = Instant::now();
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "a package is far smaller than 2^53 bytes"
                    )]
                    set(
                        &progress_app,
                        UpdateState::Downloading {
                            version: progress_version.clone(),
                            downloaded: downloaded as f64,
                            total: total.map(|total| total as f64),
                        },
                    );
                }
            },
            || log::info!("the update was downloaded and its signature checked"),
        )
        .await;
    match result {
        Ok(()) => {
            log::info!("installed Spellbar {version}; it starts with the next restart");
            if let Some(updates) = updates(&app) {
                updates.lock().found = None;
            }
            set(&app, UpdateState::Ready { version });
        }
        Err(error) => {
            log::warn!("installing Spellbar {version} failed: {error}");
            set(
                &app,
                UpdateState::Failed {
                    message: format!("Couldn't install the update: {error}"),
                    version: Some(version),
                },
            );
        }
    }
}

fn now_millis() -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "milliseconds since 1970 stay far below 2^53"
    )]
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_millis() as f64)
}

/// Where updates stand.
#[tauri::command]
pub async fn update_state(app: AppHandle) -> Result<UpdateState, CommandError> {
    Ok(current(&app))
}

/// Asks the release server for a newer version now.
#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<UpdateState, CommandError> {
    match current(&app) {
        UpdateState::Unavailable { reason } => Err(CommandError::Unsupported(reason)),
        busy @ (UpdateState::Checking
        | UpdateState::Downloading { .. }
        | UpdateState::Ready { .. }) => Ok(busy),
        _ => Ok(check(&app).await),
    }
}

/// Downloads and installs the version the last check found; [`UpdateChanged`] reports the
/// progress.
#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<(), CommandError> {
    let found = updates(&app).is_some_and(|updates| updates.lock().found.is_some());
    if !found {
        return Err(CommandError::NotFound(
            "There's no update to install. Check for updates first.".to_owned(),
        ));
    }
    if matches!(current(&app), UpdateState::Downloading { .. }) {
        return Ok(());
    }
    tauri::async_runtime::spawn(install(app));
    Ok(())
}

/// Restarts the app into the installed update.
#[tauri::command]
pub async fn update_restart(app: AppHandle) -> Result<(), CommandError> {
    if !matches!(current(&app), UpdateState::Ready { .. }) {
        return Err(CommandError::Failed(
            "No update is waiting for a restart.".to_owned(),
        ));
    }
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_files_sit_next_to_the_executable_and_in_its_share_folder() {
        let files = marker_files(Path::new("/usr/bin/spellbar"));
        assert_eq!(
            files,
            [
                PathBuf::from("/usr/bin/package-manager"),
                PathBuf::from("/usr/share/spellbar/package-manager"),
                PathBuf::from("/usr/lib/spellbar/package-manager"),
            ]
        );
    }

    #[test]
    fn the_download_size_comes_from_the_manifest_when_it_has_one() {
        let manifest = serde_json::json!({
            "version": "1.2.0",
            "platforms": {
                "linux-x86_64": { "url": "https://x", "signature": "s", "size": 18_500_000 },
                "darwin-aarch64": { "url": "https://y", "signature": "s" },
            },
        });
        assert_eq!(download_size(&manifest, "linux-x86_64"), Some(18_500_000.0));
        assert_eq!(download_size(&manifest, "darwin-aarch64"), None);
        assert_eq!(download_size(&manifest, "windows-x86_64"), None);
    }

    #[test]
    fn states_serialise_with_a_tag() {
        let state = UpdateState::Downloading {
            version: "1.2.0".to_owned(),
            downloaded: 10.0,
            total: Some(20.0),
        };
        assert_eq!(
            serde_json::to_value(&state).expect("serialise"),
            serde_json::json!({
                "state": "downloading",
                "version": "1.2.0",
                "downloaded": 10.0,
                "total": 20.0
            })
        );
    }
}
