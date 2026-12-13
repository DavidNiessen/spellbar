//! macOS: the menu bar of an application through the Accessibility API.
//!
//! The application element's `AXMenuBar` holds an `AXMenuBarItem` per menu; each has one
//! child, its `AXMenu`, whose children are `AXMenuItem`s. An item with a child `AXMenu` opens a
//! submenu. Item IDs are the child indexes from the menu bar down, with the title after a
//! colon (`3/4/0:PDF`), so a menu that changed in between is noticed rather than the wrong
//! item pressed.

use objc2_application_services::AXUIElement;
use objc2_core_foundation::{CFArray, CFNumber, CFRetained};

use super::{MAX_DEPTH, MAX_ITEMS, MenuItem, MenuShortcut};
use crate::window::WindowId;
use crate::window::macos::{
    application, attribute, ax_error, bool_attribute, ensure_trusted, perform, split,
    string_attribute,
};
use crate::{Error, Result};

/// `AXMenuItemCmdModifiers` bits. Command is implied unless `NO_COMMAND` is set.
const SHIFT: i64 = 1 << 0;
const OPTION: i64 = 1 << 1;
const CONTROL: i64 = 1 << 2;
const NO_COMMAND: i64 = 1 << 3;

fn children(element: &AXUIElement) -> Vec<CFRetained<AXUIElement>> {
    let Ok(value) = attribute(element, "AXChildren") else {
        return Vec::new();
    };
    let Ok(array) = value.downcast::<CFArray>() else {
        return Vec::new();
    };
    // SAFETY: `AXChildren` is an array of elements.
    let array: &CFArray<AXUIElement> = unsafe { array.cast_unchecked() };
    array.iter().collect()
}

fn number(element: &AXUIElement, name: &str) -> Option<i64> {
    attribute(element, name)
        .ok()?
        .downcast::<CFNumber>()
        .ok()?
        .as_i64()
}

fn menu_bar(window: WindowId) -> Result<CFRetained<AXUIElement>> {
    ensure_trusted()?;
    let (pid, _) = split(window);
    let app = application(pid);
    attribute(&app, "AXMenuBar")
        .map_err(ax_error)?
        .downcast::<AXUIElement>()
        .map_err(|_| Error::os("AXMenuBar", "not an element"))
}

/// The key of a shortcut whose character the menu does not give, from its virtual key code.
fn virtual_key(code: i64) -> Option<&'static str> {
    Some(match code {
        0x7A => "F1",
        0x78 => "F2",
        0x63 => "F3",
        0x76 => "F4",
        0x60 => "F5",
        0x61 => "F6",
        0x62 => "F7",
        0x64 => "F8",
        0x65 => "F9",
        0x6D => "F10",
        0x67 => "F11",
        0x6F => "F12",
        0x33 => "⌫",
        0x75 => "⌦",
        0x24 => "↩",
        0x35 => "⎋",
        0x30 => "⇥",
        0x31 => "Space",
        0x7B => "←",
        0x7C => "→",
        0x7D => "↓",
        0x7E => "↑",
        _ => return None,
    })
}

fn shortcut(item: &AXUIElement) -> Option<MenuShortcut> {
    let key = string_attribute(item, "AXMenuItemCmdChar")
        .map(|key| key.trim().to_uppercase())
        .filter(|key| !key.is_empty())
        .or_else(|| {
            number(item, "AXMenuItemCmdVirtualKey")
                .and_then(virtual_key)
                .map(ToOwned::to_owned)
        })?;
    let modifiers = number(item, "AXMenuItemCmdModifiers").unwrap_or(0);
    Some(MenuShortcut {
        ctrl: modifiers & CONTROL != 0,
        alt: modifiers & OPTION != 0,
        shift: modifiers & SHIFT != 0,
        command: modifiers & NO_COMMAND == 0,
        key,
    })
}

/// Reads the items of `menu` (an `AXMenu`) below `path`.
fn walk(
    menu: &AXUIElement,
    path: &mut Vec<String>,
    indexes: &mut Vec<usize>,
    out: &mut Vec<MenuItem>,
) {
    for (index, item) in children(menu).iter().enumerate() {
        if out.len() >= MAX_ITEMS {
            return;
        }
        let title = string_attribute(item, "AXTitle").unwrap_or_default();
        let title = title.trim();
        // Separators have no title.
        if title.is_empty() {
            continue;
        }
        path.push(title.to_owned());
        indexes.push(index);
        if let Some(submenu) = children(item).into_iter().next() {
            if path.len() <= MAX_DEPTH {
                walk(&submenu, path, indexes, out);
            }
        } else {
            out.push(MenuItem {
                path: path.clone(),
                enabled: bool_attribute(item, "AXEnabled").unwrap_or(true),
                checked: string_attribute(item, "AXMenuItemMarkChar")
                    .is_some_and(|mark| !mark.trim().is_empty()),
                shortcut: shortcut(item),
                id: format!(
                    "{}:{title}",
                    indexes
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("/")
                ),
            });
        }
        indexes.pop();
        path.pop();
    }
}

pub(super) fn menu_items(window: WindowId) -> Result<Vec<MenuItem>> {
    let bar = menu_bar(window)?;
    let mut items = Vec::new();
    for (index, menu) in children(&bar).iter().enumerate() {
        // The Apple menu belongs to the system, not the application.
        if index == 0 {
            continue;
        }
        let title = string_attribute(menu, "AXTitle").unwrap_or_default();
        let Some(list) = children(menu).into_iter().next() else {
            continue;
        };
        walk(
            &list,
            &mut vec![title.trim().to_owned()],
            &mut vec![index],
            &mut items,
        );
    }
    Ok(items)
}

pub(super) fn press(window: WindowId, id: &str) -> Result<()> {
    let (indexes, title) = id.split_once(':').ok_or(Error::WindowNotFound)?;
    let indexes: Vec<usize> = indexes
        .split('/')
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| Error::WindowNotFound)?;
    let bar = menu_bar(window)?;
    let (&first, rest) = indexes.split_first().ok_or(Error::WindowNotFound)?;
    let mut element = children(&bar)
        .into_iter()
        .nth(first)
        .ok_or(Error::WindowNotFound)?;
    for &index in rest {
        // Into the menu of the menu bar item or of the submenu item, then to the item.
        let menu = children(&element)
            .into_iter()
            .next()
            .ok_or(Error::WindowNotFound)?;
        element = children(&menu)
            .into_iter()
            .nth(index)
            .ok_or(Error::WindowNotFound)?;
    }
    if string_attribute(&element, "AXTitle")
        .as_deref()
        .map(str::trim)
        != Some(title)
    {
        return Err(Error::WindowNotFound);
    }
    perform(&element, "AXPress").map_err(ax_error)
}
