//! The hyper key (BAR-14): starts and stops `spellbar_platform`'s hyper key as the settings
//! ask, and tells the settings window whether it works.
//!
//! While the key is taken over, what it was is saved to `hyper-key.json` in the data folder;
//! after a crash or `SIGKILL` left it taken over, the next start puts it back from there before
//! anything else (see [`spellbar_platform::keyboard::recover`]).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::Serialize;
use spellbar_builtins::general::{HyperKeySettings, HyperQuickPress, HyperTriggerKey};
use spellbar_platform::keyboard::{HyperKey, HyperOptions, HyperTrigger, QuickPress};
use spellbar_platform::permissions::{self, Session};
use spellbar_platform::{Error, Permission};
use tauri::{AppHandle, Manager, State};

use crate::error::CommandError;
use crate::onboarding::ipc::PermissionKind;
use crate::state::AppState;

/// File name of the journal in the data folder.
const JOURNAL_FILE: &str = "hyper-key.json";

/// The running hyper key and what went wrong starting it.
#[derive(Default)]
pub struct HyperRuntime {
    inner: Mutex<Inner>,
    /// Where the key's original mapping is saved while it is taken over.
    journal: Option<PathBuf>,
}

#[derive(Default)]
struct Inner {
    settings: HyperKeySettings,
    key: Option<HyperKey>,
    problem: Option<Problem>,
}

#[derive(Debug, Clone)]
struct Problem {
    message: String,
    /// The permission that is missing; starting again is worth trying once it is granted.
    permission: Option<Permission>,
}

impl std::fmt::Debug for HyperRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HyperRuntime").finish_non_exhaustive()
    }
}

impl HyperRuntime {
    /// The hyper key, saving its journal in `data_dir`, after putting back a key that an
    /// earlier run left taken over.
    pub fn new(data_dir: &Path) -> Self {
        let journal = data_dir.join(JOURNAL_FILE);
        match spellbar_platform::keyboard::recover(&journal) {
            Ok(true) => log::info!("gave back the key an earlier run left as the hyper key"),
            Ok(false) => {}
            Err(error) => {
                log::warn!("could not give back the hyper key of an earlier run: {error}");
            }
        }
        Self {
            inner: Mutex::default(),
            journal: Some(journal),
        }
    }

    /// Follows the settings: stops the hyper key, which gives the key back, and starts it
    /// again with the new settings when it is on.
    pub fn apply(&self, settings: HyperKeySettings) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.settings = settings;
        inner.key = None;
        inner.problem = None;
        if settings.enabled {
            start(&mut inner, self.journal.as_deref());
        }
    }

    /// Gives the key back, for quitting.
    pub fn stop(&self) {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .key
            .take();
    }

    /// Whether the hyper key works, trying again first when a permission was missing.
    fn status(&self) -> HyperKeyStatus {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let retry = inner.settings.enabled
            && inner.key.is_none()
            && inner
                .problem
                .as_ref()
                .is_some_and(|problem| problem.permission.is_some());
        if retry {
            start(&mut inner, self.journal.as_deref());
        }
        HyperKeyStatus {
            active: inner.key.is_some(),
            problem: inner
                .problem
                .as_ref()
                .map(|problem| problem.message.clone()),
            permission: inner
                .problem
                .as_ref()
                .and_then(|problem| problem.permission)
                .and_then(PermissionKind::from_platform),
        }
    }
}

fn start(inner: &mut Inner, journal: Option<&Path>) {
    let options = HyperOptions {
        trigger: match inner.settings.key {
            HyperTriggerKey::CapsLock => HyperTrigger::CapsLock,
            HyperTriggerKey::RightControl => HyperTrigger::RightControl,
            HyperTriggerKey::RightAlt => HyperTrigger::RightAlt,
            HyperTriggerKey::RightMeta => HyperTrigger::RightMeta,
        },
        quick_press: match inner.settings.quick_press {
            HyperQuickPress::None => QuickPress::Nothing,
            HyperQuickPress::Escape => QuickPress::Escape,
        },
    };
    let started = match journal {
        Some(journal) => HyperKey::start_saving(options, journal),
        None => HyperKey::start(options),
    };
    match started {
        Ok(key) => {
            log::info!("the hyper key is on");
            inner.key = Some(key);
            inner.problem = None;
        }
        Err(error) => {
            log::warn!("the hyper key is unavailable: {error}");
            inner.problem = Some(problem(&error));
        }
    }
}

/// What to tell the user about `error`.
fn problem(error: &Error) -> Problem {
    match error {
        Error::PermissionDenied(permission) => Problem {
            message: format!("Spellbar needs the {permission} permission for the hyper key."),
            permission: Some(*permission),
        },
        Error::Unsupported(_) if permissions::session() == Session::Wayland => Problem {
            message: "Wayland does not let apps change other apps' keys. Remap the key in your \
                      desktop's keyboard settings or with a tool such as keyd instead."
                .into(),
            permission: None,
        },
        other => Problem {
            message: format!("The hyper key could not start: {other}"),
            permission: None,
        },
    }
}

/// Whether the hyper key works, for the settings window.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HyperKeyStatus {
    /// It is on and works.
    pub active: bool,
    /// Why it does not work, for the user; `None` when it works or is off.
    pub problem: Option<String>,
    /// The permission it waits for, to offer granting it.
    pub permission: Option<PermissionKind>,
}

/// Whether the hyper key works (BAR-14). Asked again every few seconds while the setting is
/// shown, which also starts it once a missing permission was granted.
#[tauri::command]
pub async fn hyper_key_status(state: State<'_, AppState>) -> Result<HyperKeyStatus, CommandError> {
    Ok(state.hyper.status())
}

/// Gives the key back before the app quits or starts again.
pub fn stop(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        state.hyper.stop();
    }
}
