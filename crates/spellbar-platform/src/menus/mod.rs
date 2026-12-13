//! The menu bar of another application's window: reading its items and choosing one
//! (MENU-1).
//!
//! | | Where the menus come from | Choosing an item | Limits |
//! | --- | --- | --- | --- |
//! | macOS | The Accessibility API: `AXMenuBar` of the application, its `AXMenuBarItem`s, `AXMenu`s and `AXMenuItem`s with title, `AXEnabled`, `AXMenuItemMarkChar` and the `AXMenuItemCmd*` shortcut | `AXPress` | Needs the Accessibility permission. The Apple menu is left out. Reading a large menu bar takes a moment, since every attribute is a message to the application |
//! | Windows | The window's Win32 menu (`GetMenu`, `GetMenuItemInfoW`), after `WM_INITMENUPOPUP` so the application updates it; otherwise UI Automation: menu items, and buttons of tool bars and ribbon tabs, that are in the automation tree | `WM_COMMAND` for Win32 items, the Invoke, Toggle or Expand pattern otherwise | Owner-drawn Win32 items have no text and are left out. UI Automation only sees submenus that are open and the ribbon tab that is shown |
//! | Linux (X11) | A global menu over D-Bus (`com.canonical.dbusmenu`), found through the window's `_KDE_NET_WM_APPMENU_*` properties or the `com.canonical.AppMenu.Registrar` | The item's `clicked` event | Only applications that export their menus this way: Qt and KDE applications with the global menu on, GTK applications with the `appmenu-gtk-module`, `LibreOffice` with its GTK or KDE plugin. GTK's own menu export (`org.gtk.Menus`) and applications that draw their menus themselves cannot be read |
//! | Wayland | not possible: [`Error::Unsupported`] | | |
//!
//! Items are listed in menu order with their path (`File › Export › PDF`), whether they are
//! enabled and checked, and their keyboard shortcut. Separators and submenus are not items.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod win;

#[cfg(doc)]
use crate::Error;
use crate::Result;
use crate::window::WindowId;

/// The most items read from one menu bar: menus with more are cut short.
pub const MAX_ITEMS: usize = 3000;
/// How deep submenus are followed.
pub const MAX_DEPTH: usize = 8;

/// A keyboard shortcut of a menu item.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per modifier key, as menus describe them"
)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct MenuShortcut {
    /// Control.
    pub ctrl: bool,
    /// Alt (Option on macOS).
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// Command on macOS, the Windows or Super key elsewhere.
    pub command: bool,
    /// The key, as the system names it: `S`, `F5`, `Delete`, `,`.
    pub key: String,
}

impl MenuShortcut {
    /// How the system's menus show it: `⌃⌥⇧⌘S` on macOS, `Ctrl+Alt+Shift+S` elsewhere.
    pub fn label(&self) -> String {
        if cfg!(target_os = "macos") {
            let mut label = String::new();
            for (on, symbol) in [
                (self.ctrl, '⌃'),
                (self.alt, '⌥'),
                (self.shift, '⇧'),
                (self.command, '⌘'),
            ] {
                if on {
                    label.push(symbol);
                }
            }
            label.push_str(&self.key);
            label
        } else {
            let super_key = if cfg!(windows) { "Win" } else { "Super" };
            let mut parts: Vec<&str> = [
                (self.ctrl, "Ctrl"),
                (self.alt, "Alt"),
                (self.shift, "Shift"),
                (self.command, super_key),
            ]
            .into_iter()
            .filter_map(|(on, name)| on.then_some(name))
            .collect();
            parts.push(&self.key);
            parts.join("+")
        }
    }

    /// Reads a shortcut written as menus write it on Windows and Linux: `Ctrl+Shift+S`,
    /// `Alt+F4`, `Ctrl++`. `None` when there is no key.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let mut shortcut = Self::default();
        let mut rest = text;
        while let Some((modifier, after)) = rest.split_once('+') {
            // `Ctrl++`: the key is the plus sign.
            if after.is_empty() {
                break;
            }
            match modifier.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "strg" => shortcut.ctrl = true,
                "alt" | "option" => shortcut.alt = true,
                "shift" | "umschalt" => shortcut.shift = true,
                "win" | "super" | "meta" | "cmd" | "command" => shortcut.command = true,
                _ => break,
            }
            rest = after;
        }
        let key = rest.trim();
        // `Ctrl+` lacks its key; `+` alone is the plus key.
        if key.is_empty() || (key.len() > 1 && key.ends_with('+')) {
            return None;
        }
        shortcut.key = key_name(key);
        Some(shortcut)
    }
}

/// A key name as menus show it: single letters in upper case, `Control` names left as they
/// are, a few X keysym names spelled as characters.
pub(crate) fn key_name(key: &str) -> String {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return c.to_uppercase().collect();
    }
    match key {
        "plus" => "+".into(),
        "minus" => "-".into(),
        "equal" => "=".into(),
        "comma" => ",".into(),
        "period" => ".".into(),
        "slash" => "/".into(),
        "backslash" => "\\".into(),
        "semicolon" => ";".into(),
        "apostrophe" => "'".into(),
        "bracketleft" => "[".into(),
        "bracketright" => "]".into(),
        "grave" => "`".into(),
        "space" => "Space".into(),
        "Return" => "Enter".into(),
        "Prior" => "Page Up".into(),
        "Next" => "Page Down".into(),
        other => other.into(),
    }
}

/// Removes the mnemonic markers of a menu title: `_File` and `&File` become `File`, and a
/// doubled marker stands for itself (`Save && Close`).
#[cfg_attr(
    target_os = "macos",
    allow(dead_code, reason = "macOS menu titles have no mnemonics")
)]
pub(crate) fn strip_mnemonic(title: &str, marker: char) -> String {
    let mut out = String::with_capacity(title.len());
    let mut chars = title.chars().peekable();
    while let Some(c) = chars.next() {
        if c == marker {
            if chars.peek() == Some(&marker) {
                out.push(marker);
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out.trim().to_owned()
}

/// An item of a menu bar.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MenuItem {
    /// Titles from the menu bar to the item: `["File", "Export", "PDF"]`.
    pub path: Vec<String>,
    /// Whether it can be chosen now.
    pub enabled: bool,
    /// Whether it has a check mark or is the chosen one of a group.
    pub checked: bool,
    /// Its keyboard shortcut, where the menu shows one.
    pub shortcut: Option<MenuShortcut>,
    /// Identifies the item for [`press`] while the menus stay the same; its form is the
    /// platform's.
    pub id: String,
}

impl MenuItem {
    /// The item's own title.
    pub fn title(&self) -> &str {
        self.path.last().map_or("", String::as_str)
    }
}

/// Whether this platform can read menu bars at all; on Linux only on X11 (it says nothing
/// of whether an application exports its menus).
pub fn supported() -> bool {
    #[cfg(target_os = "linux")]
    return !crate::clipboard::is_wayland();
    #[cfg(any(target_os = "macos", windows))]
    return true;
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    return false;
}

/// The menu bar items of `window`'s application, in menu order. Empty when the application
/// has no menu bar, or does not show it to other programs. Blocks while the application
/// answers; call it from a worker thread.
///
/// # Errors
///
/// [`Error::PermissionDenied`] without the Accessibility permission on macOS,
/// [`Error::Unsupported`] on Wayland and other systems, [`Error::WindowNotFound`] for a
/// window that closed.
pub fn menu_items(window: WindowId) -> Result<Vec<MenuItem>> {
    #[cfg(target_os = "linux")]
    return linux::menu_items(window);
    #[cfg(target_os = "macos")]
    return macos::menu_items(window);
    #[cfg(windows)]
    return win::menu_items(window);
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = window;
        Err(crate::Error::unsupported(
            "menus of other applications cannot be read on this system",
        ))
    }
}

/// Chooses the item `id` of a [`MenuItem`] that [`menu_items`] returned for `window`, as a
/// click on it would. Call it with the application in front: most applications act on their
/// front window.
///
/// # Errors
///
/// [`Error::WindowNotFound`] when the window closed or the item is gone, and the errors of
/// [`menu_items`].
pub fn press(window: WindowId, id: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    return linux::press(window, id);
    #[cfg(target_os = "macos")]
    return macos::press(window, id);
    #[cfg(windows)]
    return win::press(window, id);
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (window, id);
        Err(crate::Error::unsupported(
            "menus of other applications cannot be used on this system",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mnemonics_are_removed() {
        assert_eq!(strip_mnemonic("_File", '_'), "File");
        assert_eq!(strip_mnemonic("Save __As", '_'), "Save _As");
        assert_eq!(strip_mnemonic("&Save && Close", '&'), "Save & Close");
        assert_eq!(strip_mnemonic(" E&xit ", '&'), "Exit");
    }

    #[test]
    fn shortcuts_parse_as_menus_write_them() {
        let save = MenuShortcut::parse("Ctrl+Shift+s").expect("parses");
        assert!(save.ctrl && save.shift && !save.alt && !save.command);
        assert_eq!(save.key, "S");
        assert_eq!(MenuShortcut::parse("Ctrl++").expect("parses").key, "+");
        assert_eq!(MenuShortcut::parse("Alt+F4").expect("parses").key, "F4");
        assert_eq!(MenuShortcut::parse("F5").expect("parses").key, "F5");
        assert!(MenuShortcut::parse("Ctrl+").is_none());
        assert!(MenuShortcut::parse("").is_none());
    }

    #[test]
    fn shortcuts_are_labelled_like_the_system_does() {
        let shortcut = MenuShortcut {
            ctrl: true,
            shift: true,
            command: false,
            alt: false,
            key: "E".into(),
        };
        let label = shortcut.label();
        if cfg!(target_os = "macos") {
            assert_eq!(label, "⌃⇧E");
        } else {
            assert_eq!(label, "Ctrl+Shift+E");
        }
    }

    #[test]
    fn keysym_names_become_characters() {
        assert_eq!(key_name("plus"), "+");
        assert_eq!(key_name("q"), "Q");
        assert_eq!(key_name("F11"), "F11");
        assert_eq!(key_name("Return"), "Enter");
    }
}
