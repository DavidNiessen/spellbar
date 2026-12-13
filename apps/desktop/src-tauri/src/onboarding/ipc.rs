//! The commands only the onboarding window uses. Settings it changes go through the settings
//! window's commands (`settings_state`, `update_setting`, `file_index_status`, `pick_folder`).

use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};
use spellbar_platform::Permission;
use spellbar_platform::permissions::{self, Session};
use tauri::{AppHandle, State};

use super::LISTENING;
use crate::error::CommandError;
use crate::state::AppState;

/// The kind of desktop session, which decides what the permissions step explains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SessionKind {
    /// macOS: permissions to grant in System Settings.
    Macos,
    /// Windows: nothing to grant.
    Windows,
    /// Linux on X11: nothing to grant.
    X11,
    /// Linux on Wayland: no permissions, but limits on what any app can do to others.
    Wayland,
}

/// A privacy permission the user grants in the system settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PermissionKind {
    /// Moving windows, typing and pasting for text expansion and snippets.
    Accessibility,
    /// Seeing what is typed, for text expansion and paste sequences.
    InputMonitoring,
    /// File search in folders the system protects. Optional.
    FullDiskAccess,
    /// Contacts in search. Optional.
    Contacts,
    /// My Schedule and Join Next Meeting. Optional.
    Calendars,
}

impl PermissionKind {
    fn platform(self) -> Permission {
        match self {
            Self::Accessibility => Permission::Accessibility,
            Self::InputMonitoring => Permission::InputMonitoring,
            Self::FullDiskAccess => Permission::FullDiskAccess,
            Self::Contacts => Permission::Contacts,
            Self::Calendars => Permission::Calendars,
        }
    }

    pub(crate) fn from_platform(permission: Permission) -> Option<Self> {
        match permission {
            Permission::Accessibility => Some(Self::Accessibility),
            Permission::InputMonitoring => Some(Self::InputMonitoring),
            Permission::FullDiskAccess => Some(Self::FullDiskAccess),
            Permission::Contacts => Some(Self::Contacts),
            Permission::Calendars => Some(Self::Calendars),
            _ => None,
        }
    }
}

/// Whether one permission is granted.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PermissionStatus {
    /// The permission.
    pub permission: PermissionKind,
    /// The user granted it.
    pub granted: bool,
    /// Granted, but Spellbar has to start again before it can use it: the keyboard monitor
    /// started without it.
    pub restart_needed: bool,
}

/// What the system lets Spellbar do, for the permissions step.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SystemAccess {
    /// The session.
    pub session: SessionKind,
    /// The permissions to grant, in order; empty where there are none.
    pub permissions: Vec<PermissionStatus>,
}

fn status(state: &AppState, permission: PermissionKind) -> PermissionStatus {
    let granted = permissions::granted(permission.platform());
    PermissionStatus {
        permission,
        granted,
        restart_needed: granted
            && permission == PermissionKind::InputMonitoring
            && !state.watches_keyboard(),
    }
}

/// The session and the permissions with whether each is granted. The window asks again
/// every second or so, so a grant in the system settings shows without a click.
#[tauri::command]
pub async fn system_access(state: State<'_, AppState>) -> Result<SystemAccess, CommandError> {
    let session = match permissions::session() {
        Session::MacOs => SessionKind::Macos,
        Session::Windows => SessionKind::Windows,
        Session::X11 => SessionKind::X11,
        Session::Wayland => SessionKind::Wayland,
    };
    let permissions = if permissions::exist() {
        permissions::ALL
            .into_iter()
            .filter_map(PermissionKind::from_platform)
            .map(|permission| status(&state, permission))
            .collect()
    } else {
        Vec::new()
    };
    Ok(SystemAccess {
        session,
        permissions,
    })
}

/// Asks for a permission: the system's prompt where there is one, then the page of the
/// system settings where the user grants it. Returns its status now.
#[tauri::command]
pub async fn request_permission(
    state: State<'_, AppState>,
    permission: PermissionKind,
) -> Result<PermissionStatus, CommandError> {
    if !permissions::request(permission.platform())
        && let Some(url) = permissions::settings_url(permission.platform())
    {
        spellbar_platform::shell::open_url(url)
            .map_err(|error| CommandError::Failed(error.to_string()))?;
    }
    // Read what the new permission lets Spellbar see.
    match permission {
        PermissionKind::Contacts => {
            state.pim.contacts.request_access();
        }
        PermissionKind::Calendars => {
            state.pim.calendars.request_access();
        }
        _ => {}
    }
    Ok(status(&state, permission))
}

/// Why `hotkey` cannot be the bar's hotkey (another item or application has it, or it is not
/// a hotkey); `None` when it can. The bar's current hotkey is always fine.
#[tauri::command]
pub async fn check_bar_hotkey(
    app: AppHandle,
    state: State<'_, AppState>,
    hotkey: String,
) -> Result<Option<String>, CommandError> {
    Ok(crate::settings::ipc::check_bar_hotkey(&app, &state, &hotkey).err())
}

/// While `listening`, a press of the bar's hotkey is sent to the onboarding window as
/// `BarHotkeyPressed` instead of opening the bar, so the user can try it.
#[tauri::command]
pub async fn listen_for_bar_hotkey(listening: bool) -> Result<(), CommandError> {
    LISTENING.store(listening, Ordering::SeqCst);
    Ok(())
}

/// Opens onboarding at its first step, or brings the open window to the front.
#[tauri::command]
pub async fn open_onboarding(app: AppHandle) -> Result<(), CommandError> {
    super::open(&app);
    Ok(())
}

/// What happens after the last step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FinishWith {
    /// Only close the window.
    Close,
    /// Open the bar.
    OpenBar,
    /// Start Spellbar again, for a permission that applies only at start.
    Restart,
}

/// Ends onboarding as finished: records it, closes the window, then does `then`.
#[tauri::command]
pub async fn finish_onboarding(app: AppHandle, then: FinishWith) -> Result<(), CommandError> {
    super::finish(&app, then == FinishWith::OpenBar);
    if then == FinishWith::Restart {
        crate::settings::remember_placement(&app);
        crate::hyper::stop(&app);
        app.restart();
    }
    Ok(())
}
