//! Privacy permissions the user grants in the system settings, and the kind of desktop
//! session Spellbar runs in, for onboarding and for features that need a permission (SET-2).
//!
//! Only macOS has permissions an app must be granted:
//!
//! | Permission | Needed for | Check |
//! | --- | --- | --- |
//! | [`Permission::Accessibility`] | moving windows, sending keys (text expansion, pasting), reading the selection | `CGPreflightPostEventAccess` |
//! | [`Permission::InputMonitoring`] | watching typing for text expansion and paste sequences | `CGPreflightListenEventAccess` |
//! | [`Permission::FullDiskAccess`] | file search in protected folders (Mail, Messages, Safari, other apps' containers); optional | reading the user's privacy database, which only apps with the permission can |
//! | [`Permission::Contacts`] | contacts in search (CONTACT-1); optional | `CNContactStore authorizationStatusForEntityType:` |
//! | [`Permission::Calendars`] | the schedule and joining meetings (CAL-1); optional | `EKEventStore authorizationStatusForEntityType:`, full access |
//!
//! Everywhere else every permission counts as granted. Linux has no permissions, but a
//! Wayland session limits what any application can do to others ([`session`]).
//!
//! Requests are lazy: [`request`] shows the system's prompt where there is one, and
//! [`settings_url`] is the page in System Settings where the user grants the permission.
//! A grant of Input Monitoring only takes effect for a monitor started after it, which
//! usually means the next start of the app.

#[cfg(target_os = "macos")]
mod macos;

pub use crate::Permission;

/// Every permission, in the order onboarding asks for them.
pub const ALL: [Permission; 5] = [
    Permission::Accessibility,
    Permission::InputMonitoring,
    Permission::FullDiskAccess,
    Permission::Contacts,
    Permission::Calendars,
];

/// Whether this platform has permissions to grant at all.
pub const fn exist() -> bool {
    cfg!(target_os = "macos")
}

/// Whether the user has granted `permission`. Always true outside macOS.
pub fn granted(permission: Permission) -> bool {
    #[cfg(target_os = "macos")]
    return macos::granted(permission);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = permission;
        true
    }
}

/// Asks the user for `permission` and tells whether it is granted now. On macOS the system
/// shows its prompt once (Accessibility, Input Monitoring, Contacts, Calendars) and does
/// nothing later; Full Disk Access has no prompt. Open [`settings_url`] for the user to grant it there.
pub fn request(permission: Permission) -> bool {
    #[cfg(target_os = "macos")]
    return macos::request(permission);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = permission;
        true
    }
}

/// The page of the system settings where the user grants `permission`, where there is one.
pub fn settings_url(permission: Permission) -> Option<&'static str> {
    exist().then(|| permission.settings_url())
}

/// The kind of desktop session, which decides what Spellbar can do to other applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Session {
    /// macOS.
    MacOs,
    /// Windows.
    Windows,
    /// Linux or another Unix desktop on X11: everything works without asking.
    X11,
    /// A Wayland session. Global hotkeys go through the desktop portal (or a shortcut the
    /// user binds to `spellbar toggle`), the clipboard is read through Xwayland, and other
    /// applications' windows and keyboard input are out of reach.
    Wayland,
}

/// The session Spellbar runs in.
pub fn session() -> Session {
    if cfg!(target_os = "macos") {
        Session::MacOs
    } else if cfg!(windows) {
        Session::Windows
    } else if is_wayland(std::env::var_os("WAYLAND_DISPLAY").as_deref()) {
        Session::Wayland
    } else {
        Session::X11
    }
}

/// Whether the value of `WAYLAND_DISPLAY` names a Wayland display.
fn is_wayland(display: Option<&std::ffi::OsStr>) -> bool {
    display.is_some_and(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn wayland_needs_a_display_name() {
        assert!(!is_wayland(None));
        assert!(!is_wayland(Some(OsStr::new(""))));
        assert!(is_wayland(Some(OsStr::new("wayland-0"))));
    }

    #[test]
    fn permissions_exist_only_on_macos() {
        assert_eq!(exist(), cfg!(target_os = "macos"));
        if !exist() {
            for permission in ALL {
                assert!(granted(permission));
                assert!(request(permission));
                assert_eq!(settings_url(permission), None);
            }
        }
    }

    #[test]
    fn every_permission_has_a_settings_page() {
        for permission in ALL {
            assert!(
                permission.settings_url().starts_with(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_"
                )
            );
        }
    }
}
