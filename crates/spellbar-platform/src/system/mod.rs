//! System commands: power, session, trash, appearance and removable disks (SYS-1).
//!
//! [`available`] lists the commands the current machine and session support, with the title,
//! keywords and icon to show for each. [`run`] performs one. Commands that end the session or
//! destroy data report [`SystemCommandInfo::needs_confirmation`]; asking is the caller's job,
//! this module never shows its own confirmation.
//!
//! | Command | macOS | Windows | Linux |
//! | --- | --- | --- | --- |
//! | Lock screen | `SACLockScreenImmediate`, else display sleep | `LockWorkStation` | Screen saver service, else logind `Session.Lock` |
//! | Sleep | `kAESleep` to loginwindow, else `pmset sleepnow` | `SetSuspendState`; display off on Modern Standby devices | logind `Suspend` |
//! | Restart, shut down | `kAERestart`, `kAEShutDown` to loginwindow | `InitiateShutdownW` | Session manager, else logind `Reboot`, `PowerOff` |
//! | Log out | `kAEReallyLogOut` to loginwindow | `ExitWindowsEx` | Session manager, else logind `Session.Terminate` |
//! | Empty trash | Finder `empty trash` | `SHEmptyRecycleBinW` | Freedesktop trash specification |
//! | Open trash | Finder | Explorer | File manager (`FileManager1`), else `xdg-open` |
//! | Move to trash ([`move_to_trash`]) | `NSFileManager` | `IFileOperation` | Freedesktop trash specification |
//! | Toggle appearance | System Events `dark mode` | `Personalize` registry values | GNOME `color-scheme`, KDE color scheme |
//! | Eject all disks | `NSWorkspace` | Volume eject `IOCTL`s for removable and optical drives | `UDisks2` |
//!
//! Commands a platform or session cannot perform are left out of [`available`] and fail with
//! [`Error::Unsupported`] in [`run`]. The platform modules document the details and trade-offs.
//!
//! Every function here may block: on D-Bus, on Apple Events, on helper programs, on the file
//! system or on the user answering an authentication prompt. Call them from a worker thread,
//! never from the UI thread. They are safe to call from any thread.

use std::fmt;
use std::str::FromStr;

use crate::Result;

pub mod automation;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix_fs;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod unsupported;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
use unsupported as sys;
#[cfg(windows)]
use win as sys;

/// A built-in system command.
///
/// The [`id`](Self::id) is stable across versions and platforms, so it can key aliases,
/// hotkeys and ranking data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SystemCommand {
    /// Locks the screen; the session keeps running.
    LockScreen,
    /// Suspends the computer to memory.
    Sleep,
    /// Restarts the computer. Applications may still cancel it, for example to save work.
    Restart,
    /// Turns the computer off. Applications may still cancel it.
    ShutDown,
    /// Ends the user session. Applications may still cancel it.
    LogOut,
    /// Permanently deletes everything in the trash (the Recycle Bin on Windows).
    EmptyTrash,
    /// Shows the trash in the file manager.
    OpenTrash,
    /// Switches the system between light and dark appearance.
    ToggleAppearance,
    /// Unmounts and ejects all removable disks, optical media and disk images.
    EjectAll,
}

impl SystemCommand {
    /// Every command, in display order.
    pub const ALL: [Self; 9] = [
        Self::LockScreen,
        Self::Sleep,
        Self::Restart,
        Self::ShutDown,
        Self::LogOut,
        Self::EmptyTrash,
        Self::OpenTrash,
        Self::ToggleAppearance,
        Self::EjectAll,
    ];

    /// The stable identifier, such as `lock-screen`.
    pub const fn id(self) -> &'static str {
        match self {
            Self::LockScreen => "lock-screen",
            Self::Sleep => "sleep",
            Self::Restart => "restart",
            Self::ShutDown => "shut-down",
            Self::LogOut => "log-out",
            Self::EmptyTrash => "empty-trash",
            Self::OpenTrash => "open-trash",
            Self::ToggleAppearance => "toggle-appearance",
            Self::EjectAll => "eject-all",
        }
    }

    /// Looks a command up by its [`id`](Self::id).
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.id() == id)
    }

    /// Whether the command ends the session, turns the computer off or destroys data, so the
    /// user should confirm it before it runs.
    pub const fn needs_confirmation(self) -> bool {
        matches!(
            self,
            Self::Restart | Self::ShutDown | Self::LogOut | Self::EmptyTrash
        )
    }

    /// Display information for the current platform. It does not check availability; use
    /// [`available`] for that.
    pub fn info(self) -> SystemCommandInfo {
        describe(self, Flavor::CURRENT)
    }
}

impl fmt::Display for SystemCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

/// The error returned when parsing an unknown [`SystemCommand`] ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownCommand(pub String);

impl fmt::Display for UnknownCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown system command {:?}", self.0)
    }
}

impl std::error::Error for UnknownCommand {}

impl FromStr for SystemCommand {
    type Err = UnknownCommand;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        Self::from_id(id).ok_or_else(|| UnknownCommand(id.to_owned()))
    }
}

/// How to present a [`SystemCommand`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemCommandInfo {
    /// The command.
    pub command: SystemCommand,
    /// Its stable identifier, see [`SystemCommand::id`].
    pub id: &'static str,
    /// Title in the platform's own wording ("Sign Out" on Windows, "Log Out" elsewhere).
    pub title: &'static str,
    /// One-line description.
    pub subtitle: &'static str,
    /// Other words to match in search, including other platforms' wording.
    pub keywords: &'static [&'static str],
    /// See [`SystemCommand::needs_confirmation`].
    pub needs_confirmation: bool,
    /// A Lucide icon name, such as `lock` or `power`.
    pub icon: &'static str,
}

/// What the trash contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrashInfo {
    /// Number of top-level items (a trashed folder counts once).
    pub items: u64,
    /// Total size in bytes, when the platform can tell cheaply. On Linux and macOS this is the
    /// disk space used, as `du` reports it; on Windows the size the Recycle Bin reports.
    pub bytes: Option<u64>,
}

/// The system-wide light or dark appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Appearance {
    /// Light appearance (also reported when the system states no preference).
    Light,
    /// Dark appearance.
    Dark,
}

impl Appearance {
    /// The other appearance.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

/// Lists the commands this machine and session support, in display order.
///
/// Some platforms ask services for this (logind and the session manager on Linux, power
/// capabilities on Windows), so it blocks briefly. The result changes rarely; callers may
/// cache it for the session, but should refresh it when a command fails as unsupported.
pub fn available() -> Vec<SystemCommandInfo> {
    let mut commands = sys::available();
    commands.sort_unstable();
    commands.dedup();
    commands.into_iter().map(SystemCommand::info).collect()
}

/// Performs a command.
///
/// Returns once the operating system accepted the request: the screen may lock, or the session
/// may end, a moment later. Restart, shut down and log out let applications save their work
/// and possibly cancel; none of them forces applications to quit.
///
/// This blocks, possibly until the user answers an authentication prompt; call it from a
/// worker thread. It never asks for confirmation itself, see
/// [`SystemCommand::needs_confirmation`].
pub fn run(command: SystemCommand) -> Result<()> {
    log::info!("running system command {command}");
    sys::run(command)
}

/// Counts the items in the trash, on all volumes where the platform tracks them.
///
/// This reads the file system and may take a while for a large trash; call it from a worker
/// thread.
///
/// - Linux: the home trash and the trash folders of mounted local volumes.
/// - macOS: the home trash (`~/.Trash`), which needs Full Disk Access to read. Without it, the
///   count comes from Finder when Spellbar may already control Finder, without size. Otherwise
///   this fails with [`Error::Os`] rather than prompting for permission.
/// - Windows: all Recycle Bins, as `SHQueryRecycleBinW` reports them.
pub fn trash_info() -> Result<TrashInfo> {
    sys::trash_info()
}

/// Moves a file or folder to the trash (the Recycle Bin on Windows), from where the user can
/// put it back. A symbolic link is trashed itself, not what it points to. Ask the user first:
/// some locations have no trash, and the item is then left where it is.
///
/// - macOS: `NSFileManager trashItemAtURL:`, the trash of the item's volume.
/// - Windows: `IFileOperation` with `FOFX_RECYCLEONDELETE`. Where the item cannot be recycled
///   (network shares), Windows asks before deleting it for good.
/// - Linux: the freedesktop trash of the item's volume (the home trash for the home file
///   system), so the item is renamed, never copied.
pub fn move_to_trash(path: &std::path::Path) -> Result<()> {
    if std::fs::symlink_metadata(path).is_err() {
        return Err(crate::Error::io(path, std::io::ErrorKind::NotFound.into()));
    }
    let path = std::path::absolute(path).map_err(|err| crate::Error::io(path, err))?;
    log::info!("moving {} to the trash", path.display());
    sys::move_to_trash(&path)
}

/// Reads the current system appearance.
pub fn appearance() -> Result<Appearance> {
    sys::appearance()
}

/// Switches the system appearance. Applications follow on their own.
///
/// - macOS: through System Events, which asks the user once to allow Spellbar to control it.
/// - Windows: sets both the app and the system (taskbar, Start) appearance.
/// - Linux: GNOME's `color-scheme` setting, or the KDE Plasma color scheme. Other desktops
///   return [`Error::Unsupported`].
pub fn set_appearance(appearance: Appearance) -> Result<()> {
    log::info!("switching system appearance to {appearance:?}");
    sys::set_appearance(appearance)
}

/// Switches to the other appearance; the platforms run [`SystemCommand::ToggleAppearance`]
/// with this.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
fn toggle_appearance() -> Result<()> {
    set_appearance(appearance()?.toggled())
}

/// Which platform's wording to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "only the current platform's wording is used")
)]
enum Flavor {
    MacOs,
    Windows,
    Linux,
}

impl Flavor {
    #[cfg(target_os = "macos")]
    const CURRENT: Self = Self::MacOs;
    #[cfg(windows)]
    const CURRENT: Self = Self::Windows;
    #[cfg(not(any(target_os = "macos", windows)))]
    const CURRENT: Self = Self::Linux;
}

#[allow(clippy::too_many_lines, reason = "one arm per command")]
fn describe(command: SystemCommand, flavor: Flavor) -> SystemCommandInfo {
    let windows = flavor == Flavor::Windows;
    let (title, subtitle, keywords, icon): (_, _, &'static [&'static str], _) = match command {
        SystemCommand::LockScreen => (
            "Lock Screen",
            "Lock the screen without ending the session",
            &["lock", "screen saver", "away", "secure"],
            "lock",
        ),
        SystemCommand::Sleep => (
            "Sleep",
            "Put the computer to sleep",
            &["suspend", "standby", "nap"],
            "moon",
        ),
        SystemCommand::Restart => (
            "Restart",
            "Restart the computer",
            &["reboot", "reset"],
            "rotate-ccw",
        ),
        SystemCommand::ShutDown => (
            "Shut Down",
            "Turn the computer off",
            &["shutdown", "power off", "turn off", "halt"],
            "power",
        ),
        SystemCommand::LogOut => (
            if windows { "Sign Out" } else { "Log Out" },
            "End the session and quit all apps",
            &[
                "log out",
                "logout",
                "log off",
                "sign out",
                "signout",
                "end session",
            ],
            "log-out",
        ),
        SystemCommand::EmptyTrash => (
            if windows {
                "Empty Recycle Bin"
            } else {
                "Empty Trash"
            },
            "Permanently delete the items in the trash",
            &[
                "trash",
                "recycle bin",
                "bin",
                "wastebasket",
                "delete",
                "clean",
            ],
            "trash-2",
        ),
        SystemCommand::OpenTrash => (
            if windows {
                "Open Recycle Bin"
            } else {
                "Open Trash"
            },
            "Show the trash in the file manager",
            &[
                "trash",
                "recycle bin",
                "bin",
                "wastebasket",
                "deleted files",
            ],
            "trash",
        ),
        SystemCommand::ToggleAppearance => (
            "Toggle Dark Mode",
            "Switch the system between light and dark appearance",
            &[
                "dark mode",
                "light mode",
                "appearance",
                "theme",
                "night",
                "color scheme",
            ],
            "sun-moon",
        ),
        SystemCommand::EjectAll => (
            "Eject All Disks",
            "Safely remove all external disks, media and disk images",
            &[
                "eject",
                "unmount",
                "safely remove",
                "usb",
                "drive",
                "disk",
                "volume",
            ],
            "hard-drive",
        ),
    };
    SystemCommandInfo {
        command,
        id: command.id(),
        title,
        subtitle,
        keywords,
        needs_confirmation: command.needs_confirmation(),
        icon,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn ids_round_trip() {
        for command in SystemCommand::ALL {
            assert_eq!(SystemCommand::from_id(command.id()), Some(command));
            assert_eq!(command.id().parse::<SystemCommand>(), Ok(command));
            assert_eq!(command.to_string(), command.id());
        }
        assert_eq!(SystemCommand::from_id("format-disk"), None);
        let err = "Lock-Screen"
            .parse::<SystemCommand>()
            .expect_err("ids are exact");
        assert!(err.to_string().contains("Lock-Screen"), "{err}");
    }

    #[test]
    fn ids_are_unique_and_kebab_case() {
        let mut seen = HashSet::new();
        for command in SystemCommand::ALL {
            let id = command.id();
            assert!(seen.insert(id), "duplicate id {id}");
            assert!(
                id.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
                "{id}"
            );
        }
    }

    #[test]
    fn all_is_in_declaration_order() {
        assert!(SystemCommand::ALL.is_sorted());
    }

    #[test]
    fn confirmation_is_required_for_destructive_commands() {
        let confirmed: Vec<_> = SystemCommand::ALL
            .into_iter()
            .filter(|c| c.needs_confirmation())
            .collect();
        assert_eq!(
            confirmed,
            [
                SystemCommand::Restart,
                SystemCommand::ShutDown,
                SystemCommand::LogOut,
                SystemCommand::EmptyTrash
            ]
        );
    }

    #[test]
    fn every_flavor_describes_every_command() {
        for flavor in [Flavor::MacOs, Flavor::Windows, Flavor::Linux] {
            for command in SystemCommand::ALL {
                let info = describe(command, flavor);
                assert_eq!(info.command, command);
                assert_eq!(info.id, command.id());
                assert_eq!(info.needs_confirmation, command.needs_confirmation());
                assert!(!info.title.is_empty() && !info.subtitle.is_empty());
                assert!(!info.keywords.is_empty());
                assert!(
                    info.icon
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                    "{}",
                    info.icon
                );
                for keyword in info.keywords {
                    assert_eq!(keyword.trim(), *keyword);
                    assert_eq!(keyword.to_lowercase(), *keyword);
                }
            }
        }
    }

    #[test]
    fn uses_platform_wording() {
        assert_eq!(
            describe(SystemCommand::LogOut, Flavor::Windows).title,
            "Sign Out"
        );
        assert_eq!(
            describe(SystemCommand::LogOut, Flavor::MacOs).title,
            "Log Out"
        );
        assert_eq!(
            describe(SystemCommand::EmptyTrash, Flavor::Windows).title,
            "Empty Recycle Bin"
        );
        assert_eq!(
            describe(SystemCommand::EmptyTrash, Flavor::Linux).title,
            "Empty Trash"
        );
    }

    #[test]
    fn appearance_toggles() {
        assert_eq!(Appearance::Light.toggled(), Appearance::Dark);
        assert_eq!(Appearance::Dark.toggled(), Appearance::Light);
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn reads_the_trash_without_error() {
        // Read-only: counts the items, never empties anything.
        let info = trash_info().expect("trash info");
        if cfg!(target_os = "linux") {
            assert!(info.bytes.is_some(), "{info:?}");
        }
    }

    #[test]
    fn available_commands_are_sorted_and_unique() {
        // Only reads the system: availability probes never run a command.
        let commands: Vec<_> = available().into_iter().map(|info| info.command).collect();
        assert!(commands.is_sorted());
        let unique: HashSet<_> = commands.iter().collect();
        assert_eq!(unique.len(), commands.len());
    }
}
