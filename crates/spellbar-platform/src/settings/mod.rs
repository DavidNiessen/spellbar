//! Operating system settings pages (SYS-2): every page of the system settings app as a
//! command that opens it directly.
//!
//! The pages are plain data in [`table`], one set of [`Catalog`]s per [`SettingsPlatform`],
//! compiled in on every host so that they can be tested anywhere. [`available`] picks the
//! catalogs for the running system and leaves out pages it cannot open; [`open`] opens one of
//! them by ID. Only pages from the tables can be opened: there is no way to pass an arbitrary
//! URL or command line through this module.
//!
//! | Platform | Settings app | How a page opens |
//! | --- | --- | --- |
//! | macOS 13 and later | System Settings | `x-apple.systempreferences:<extension>` with `NSWorkspace` |
//! | macOS 12 and older | System Preferences | `x-apple.systempreferences:<pane>` for the pages that existed |
//! | Windows | Settings | `ms-settings:<page>` with `ShellExecuteExW` |
//! | Windows | Control Panel, Windows Tools | `control.exe`, `.msc` snap-ins and `rundll32.exe` with fixed arguments |
//! | GNOME | GNOME Settings | `gnome-control-center <panel> [<subpage>]` |
//! | KDE Plasma | System Settings | `systemsettings <kcm>` (`systemsettings5` on Plasma 5) |
//! | Cinnamon | System Settings | `cinnamon-settings <module>` |
//! | Xfce | Xfce Settings | The desktop's own settings dialogs, such as `xfce4-display-settings` |
//!
//! On Linux the desktop comes from `XDG_CURRENT_DESKTOP`. A page is offered only when the
//! program that opens it is on `PATH` and, where the desktop installs them, the panel or
//! module it needs is installed: GNOME's `gnome-<panel>-panel.desktop` files, Plasma 6's KCM
//! plugins and Cinnamon's `cs_<module>.py` files. When these files are not where they are
//! expected, every page of the desktop is offered. Xfce and Cinnamon leave network, Bluetooth
//! and printer settings to separate tools, which are offered when they are installed.
//!
//! Other desktops (COSMIC, Pantheon, MATE, Budgie, `LXQt`) are not supported yet and have no
//! settings pages.

use std::fmt;

use crate::{Error, Result};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub mod table;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(windows)]
use win as sys;

/// An operating system, or a Linux desktop, with its own settings pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsPlatform {
    /// macOS System Settings (System Preferences before macOS 13).
    MacOs,
    /// The Windows Settings app, Control Panel and Windows Tools.
    Windows,
    /// GNOME Settings.
    Gnome,
    /// KDE Plasma System Settings.
    Kde,
    /// Cinnamon System Settings.
    Cinnamon,
    /// The Xfce settings dialogs.
    Xfce,
}

impl SettingsPlatform {
    /// Every platform.
    pub const ALL: [Self; 6] = [
        Self::MacOs,
        Self::Windows,
        Self::Gnome,
        Self::Kde,
        Self::Cinnamon,
        Self::Xfce,
    ];

    /// The platform Spellbar runs on, if it has settings pages.
    pub fn current() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else if cfg!(windows) {
            Some(Self::Windows)
        } else if cfg!(target_os = "linux") {
            let var = |key| std::env::var(key).unwrap_or_default();
            Self::from_linux_desktop(&var("XDG_CURRENT_DESKTOP"))
                .or_else(|| Self::from_linux_desktop(&var("DESKTOP_SESSION")))
        } else {
            None
        }
    }

    /// Interprets `XDG_CURRENT_DESKTOP`, a colon-separated list of desktop names such as
    /// `ubuntu:GNOME`, or `DESKTOP_SESSION`. The first name with known settings wins.
    pub fn from_linux_desktop(value: &str) -> Option<Self> {
        value
            .split(':')
            .find_map(|name| match name.trim().to_ascii_lowercase().as_str() {
                "kde" | "plasma" | "plasmawayland" | "plasmax11" => Some(Self::Kde),
                "x-cinnamon" | "cinnamon" | "cinnamon-wayland" => Some(Self::Cinnamon),
                "xfce" | "xfce4" => Some(Self::Xfce),
                "gnome" | "gnome-classic" | "gnome-xorg" | "gnome-wayland" => Some(Self::Gnome),
                _ => None,
            })
    }

    /// The catalogs of settings pages, in display order.
    pub fn catalogs(self) -> &'static [Catalog] {
        match self {
            Self::MacOs => table::macos::CATALOGS,
            Self::Windows => table::windows::CATALOGS,
            Self::Gnome => table::linux::GNOME_CATALOGS,
            Self::Kde => table::linux::KDE_CATALOGS,
            Self::Cinnamon => table::linux::CINNAMON_CATALOGS,
            Self::Xfce => table::linux::XFCE_CATALOGS,
        }
    }

    /// The page with this ID.
    pub fn page(self, id: &str) -> Option<(&'static Catalog, &'static SettingsPage)> {
        self.catalogs().iter().find_map(|catalog| {
            catalog
                .pages
                .iter()
                .find(|page| page.id == id)
                .map(|page| (catalog, page))
        })
    }
}

impl fmt::Display for SettingsPlatform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MacOs => "macOS",
            Self::Windows => "Windows",
            Self::Gnome => "GNOME",
            Self::Kde => "KDE Plasma",
            Self::Cinnamon => "Cinnamon",
            Self::Xfce => "Xfce",
        })
    }
}

/// The pages of one settings application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Catalog {
    /// The application's name, shown as the subtitle of its pages: "System Settings".
    pub app: &'static str,
    /// The pages, in display order.
    pub pages: &'static [SettingsPage],
}

/// One settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsPage {
    /// Stable identifier, unique among a platform's pages. The same page has the same ID on
    /// every platform where it exists (`bluetooth`, `display`), so aliases and ranking data
    /// carry over.
    pub id: &'static str,
    /// Title in the platform's own wording.
    pub title: &'static str,
    /// Other words to find the page by: synonyms, other platforms' wording and the settings
    /// the page contains. Grouped, so that tables can share common lists.
    pub keywords: &'static [&'static [&'static str]],
    /// A glyph name from Spellbar's icon set.
    pub icon: &'static str,
    /// How to open the page.
    pub target: Target,
}

impl SettingsPage {
    /// The keywords, without duplicates, in table order.
    pub fn keywords(&self) -> Vec<&'static str> {
        let mut keywords: Vec<&'static str> = Vec::new();
        for &keyword in self.keywords.iter().copied().flatten() {
            if !keywords.contains(&keyword) {
                keywords.push(keyword);
            }
        }
        keywords
    }
}

/// How a settings page opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A macOS settings pane, opened as `x-apple.systempreferences:<pane>`.
    MacPane {
        /// The System Settings extension of macOS 13 and later, with an optional `?anchor`.
        pane: &'static str,
        /// The System Preferences pane of macOS 12 and older, if the page existed there.
        legacy: Option<&'static str>,
    },
    /// A Windows Settings page, opened as `ms-settings:<page>`.
    MsSettings(&'static str),
    /// A Windows program, Control Panel item or `.msc` snap-in, started through the shell
    /// with fixed arguments, so that tools that need elevation can ask for it.
    WindowsTool {
        /// The program or file, found on `PATH` by the shell: `control.exe`, `devmgmt.msc`.
        program: &'static str,
        /// The arguments, joined with spaces. None of them contains a space.
        args: &'static [&'static str],
    },
    /// A GNOME Settings panel: `gnome-control-center <args>`.
    Gnome {
        /// The panel and optional subpage, for current GNOME versions.
        args: &'static [&'static str],
        /// The arguments to use when the panel in `args` is not installed, typically the
        /// panel's name before GNOME 46 moved it into a hub panel.
        fallback: Option<&'static [&'static str]>,
    },
    /// A KDE Plasma System Settings module (KCM): `systemsettings <module>`.
    Kde {
        /// The module's name in Plasma 6.
        module: &'static str,
        /// The module's name in Plasma 5, or `None` if Plasma 5 has no such module.
        plasma5: Option<&'static str>,
    },
    /// A Cinnamon System Settings module: `cinnamon-settings <module>`.
    Cinnamon(&'static str),
    /// A Linux program with fixed arguments, such as `xfce4-display-settings`.
    Program {
        /// The program, found on `PATH`.
        program: &'static str,
        /// Its arguments.
        args: &'static [&'static str],
    },
}

/// A settings page that can be opened on this system, as root search shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsPageInfo {
    /// See [`SettingsPage::id`]; pass it to [`open`].
    pub id: &'static str,
    /// Title.
    pub title: &'static str,
    /// The settings application: "System Settings", "Control Panel".
    pub subtitle: &'static str,
    /// Other words to match in search.
    pub keywords: Vec<&'static str>,
    /// A glyph name from Spellbar's icon set.
    pub icon: &'static str,
}

/// Lists the settings pages that can be opened on this system, in display order.
///
/// On Linux this looks for programs and files, so it may block briefly on a slow disk. The
/// result changes only when software is installed or removed.
pub fn available() -> Vec<SettingsPageInfo> {
    let Some(platform) = SettingsPlatform::current() else {
        return Vec::new();
    };
    available_impl(platform)
}

/// Opens the settings page with this ID, one of those [`available`] lists.
///
/// Returns once the settings application was asked to open; it may still fail to show the
/// page, for example when a newer system renamed it.
pub fn open(id: &str) -> Result<()> {
    let platform = SettingsPlatform::current()
        .ok_or_else(|| Error::unsupported("settings pages on this desktop"))?;
    let (_, page) = platform
        .page(id)
        .ok_or_else(|| Error::launch(id, format!("no {platform} settings page has this ID")))?;
    log::info!("opening {platform} settings page {id}");
    open_impl(page)
}

fn info(page: &'static SettingsPage, subtitle: &'static str) -> SettingsPageInfo {
    SettingsPageInfo {
        id: page.id,
        title: page.title,
        subtitle,
        keywords: page.keywords(),
        icon: page.icon,
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn available_impl(platform: SettingsPlatform) -> Vec<SettingsPageInfo> {
    sys::available(platform)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn open_impl(page: &'static SettingsPage) -> Result<()> {
    sys::open(page)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn available_impl(_platform: SettingsPlatform) -> Vec<SettingsPageInfo> {
    Vec::new()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn open_impl(_page: &'static SettingsPage) -> Result<()> {
    Err(Error::unsupported("settings pages on this platform"))
}

#[cfg(test)]
mod tests;
