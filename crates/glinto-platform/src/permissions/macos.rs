use std::path::PathBuf;

use objc2_core_graphics::{
    CGPreflightListenEventAccess, CGPreflightPostEventAccess, CGRequestListenEventAccess,
    CGRequestPostEventAccess,
};

use crate::Permission;

pub(super) fn granted(permission: Permission) -> bool {
    match permission {
        Permission::InputMonitoring => CGPreflightListenEventAccess(),
        Permission::Accessibility => CGPreflightPostEventAccess(),
        Permission::FullDiskAccess => full_disk_access(),
        Permission::Contacts => crate::contacts::system().access().is_granted(),
        Permission::Calendars => crate::calendar::system().access().is_granted(),
    }
}

pub(super) fn request(permission: Permission) -> bool {
    match permission {
        Permission::InputMonitoring => CGRequestListenEventAccess(),
        Permission::Accessibility => CGRequestPostEventAccess(),
        // There is no prompt: the user adds the app in System Settings.
        Permission::FullDiskAccess => full_disk_access(),
        // The prompt shows once; the answer comes later and is read by `granted`.
        Permission::Contacts => crate::contacts::system().request_access().is_granted(),
        Permission::Calendars => crate::calendar::system().request_access().is_granted(),
    }
}

/// macOS has no call that tells whether an app has Full Disk Access. The user's privacy
/// database is readable only with it, on every version since the permission exists; when
/// that file is missing, the system's copy is tried.
fn full_disk_access() -> bool {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let candidates = home
        .map(|home| home.join("Library/Application Support/com.apple.TCC/TCC.db"))
        .into_iter()
        .chain([PathBuf::from(
            "/Library/Application Support/com.apple.TCC/TCC.db",
        )]);
    for path in candidates {
        match std::fs::File::open(&path) {
            Ok(_) => return true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return false,
        }
    }
    false
}
