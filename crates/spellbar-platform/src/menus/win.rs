//! Windows: the window's Win32 menu, else the menu items and tool bar buttons UI Automation
//! exposes.
//!
//! Win32 menus are read with `GetMenuItemInfoW` after the window got `WM_INITMENU` and a
//! `WM_INITMENUPOPUP` for each submenu, as when the user opens them, so applications update
//! which items are enabled and checked. An item is chosen by posting its `WM_COMMAND`. IDs
//! are `w<command>`.
//!
//! Windows without a Win32 menu (WPF, `WinUI`, Office's ribbon) are read through UI
//! Automation's control view: menu items, and buttons, split buttons and check boxes inside a
//! menu bar, menu, tool bar or tab. Only what is in the automation tree is seen: submenus
//! that are open and the ribbon tab that is shown. IDs are `u` and the child indexes from the
//! window down, with the name after a colon (`u0/3/1:Paste`).

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationExpandCollapsePattern,
    IUIAutomationInvokePattern, IUIAutomationTogglePattern, IUIAutomationTreeWalker,
    ToggleState_On, UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID, UIA_CheckBoxControlTypeId,
    UIA_ExpandCollapsePatternId, UIA_GroupControlTypeId, UIA_InvokePatternId,
    UIA_MenuBarControlTypeId, UIA_MenuControlTypeId, UIA_MenuItemControlTypeId,
    UIA_SplitButtonControlTypeId, UIA_TabControlTypeId, UIA_TabItemControlTypeId,
    UIA_TogglePatternId, UIA_ToolBarControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMenu, GetMenuItemCount, GetMenuItemInfoW, HMENU, MENUITEMINFOW, MFS_CHECKED, MFS_DISABLED,
    MFT_OWNERDRAW, MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU,
    PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COMMAND, WM_INITMENU, WM_INITMENUPOPUP,
};
use windows::core::{BOOL, PWSTR};

use super::{MAX_DEPTH, MAX_ITEMS, MenuItem, MenuShortcut, strip_mnemonic};
use crate::apps::ComGuard;
use crate::window::WindowId;
use crate::window::win::hwnd;
use crate::{Error, Result};

/// How long an application gets to answer `WM_INITMENU` and `WM_INITMENUPOPUP`, in
/// milliseconds.
const INIT_TIMEOUT_MS: u32 = 250;
/// How many elements of the automation tree are looked at.
const MAX_ELEMENTS: usize = 5000;
/// How deep the automation tree is followed.
const MAX_TREE_DEPTH: usize = 16;

pub(super) fn menu_items(window: WindowId) -> Result<Vec<MenuItem>> {
    let hwnd = hwnd(window)?;
    // SAFETY: a valid window handle; a null menu means the window has none.
    let menu = unsafe { GetMenu(hwnd) };
    if !menu.is_invalid() {
        send(hwnd, WM_INITMENU, WPARAM(menu.0 as usize), LPARAM(0));
        let mut items = Vec::new();
        read_menu(hwnd, menu, &mut Vec::new(), &mut items);
        if !items.is_empty() {
            return Ok(items);
        }
    }
    automation_items(hwnd)
}

pub(super) fn press(window: WindowId, id: &str) -> Result<()> {
    let hwnd = hwnd(window)?;
    if let Some(command) = id.strip_prefix('w') {
        let command: usize = command.parse().map_err(|_| Error::WindowNotFound)?;
        // SAFETY: posting a message to a valid window.
        return unsafe { PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(command), LPARAM(0)) }
            .map_err(|error| Error::os("PostMessageW", error));
    }
    let rest = id.strip_prefix('u').ok_or(Error::WindowNotFound)?;
    let (indexes, name) = rest.split_once(':').ok_or(Error::WindowNotFound)?;
    let indexes: Vec<usize> = indexes
        .split('/')
        .filter(|index| !index.is_empty())
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| Error::WindowNotFound)?;
    let _com = ComGuard::new();
    let (automation, walker) = automation()?;
    // SAFETY: a valid window handle.
    let mut element = unsafe { automation.ElementFromHandle(hwnd) }
        .map_err(|error| Error::os("UI Automation", error))?;
    for index in indexes {
        element = children(&walker, &element)
            .into_iter()
            .nth(index)
            .ok_or(Error::WindowNotFound)?;
    }
    if self::name(&element) != name {
        return Err(Error::WindowNotFound);
    }
    invoke(&element)
}

/// Sends a message and waits for the application, but not for one that hangs.
fn send(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) {
    // SAFETY: a valid window handle; the result is not needed.
    let _ = unsafe {
        SendMessageTimeoutW(
            hwnd,
            message,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG,
            INIT_TIMEOUT_MS,
            None,
        )
    };
}

/// The text of menu item `index` of `menu`, its type, state, command and submenu.
fn item_info(menu: HMENU, index: u32) -> Option<(String, MENUITEMINFOW)> {
    let mut info = MENUITEMINFOW {
        cbSize: u32::try_from(size_of::<MENUITEMINFOW>()).ok()?,
        fMask: MIIM_STRING | MIIM_SUBMENU | MIIM_STATE | MIIM_ID | MIIM_FTYPE,
        ..Default::default()
    };
    // SAFETY: `info` is set up to receive the length of the text first.
    unsafe { GetMenuItemInfoW(menu, index, true, &raw mut info) }.ok()?;
    let mut text = vec![0u16; info.cch as usize + 1];
    info.dwTypeData = PWSTR(text.as_mut_ptr());
    info.cch += 1;
    // SAFETY: `text` holds `cch` characters and outlives the call.
    unsafe { GetMenuItemInfoW(menu, index, true, &raw mut info) }.ok()?;
    let length = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    Some((String::from_utf16_lossy(&text[..length]), info))
}

fn read_menu(hwnd: HWND, menu: HMENU, path: &mut Vec<String>, out: &mut Vec<MenuItem>) {
    // SAFETY: a menu handle from the window or one of its items.
    let count = u32::try_from(unsafe { GetMenuItemCount(Some(menu)) }).unwrap_or(0);
    for index in 0..count {
        if out.len() >= MAX_ITEMS {
            return;
        }
        let Some((text, info)) = item_info(menu, index) else {
            continue;
        };
        if info.fType.contains(MFT_SEPARATOR) || info.fType.contains(MFT_OWNERDRAW) {
            continue;
        }
        // "&Save\tCtrl+S": the title, then the shortcut after a tab.
        let (title, shortcut) = text.split_once('\t').unwrap_or((&text, ""));
        let title = strip_mnemonic(title, '&');
        if title.is_empty() {
            continue;
        }
        path.push(title);
        if info.hSubMenu.is_invalid() {
            out.push(MenuItem {
                path: path.clone(),
                enabled: !info.fState.contains(MFS_DISABLED),
                checked: info.fState.contains(MFS_CHECKED),
                shortcut: MenuShortcut::parse(shortcut),
                id: format!("w{}", info.wID),
            });
        } else if path.len() <= MAX_DEPTH {
            send(
                hwnd,
                WM_INITMENUPOPUP,
                WPARAM(info.hSubMenu.0 as usize),
                LPARAM(isize::try_from(index).unwrap_or_default()),
            );
            read_menu(hwnd, info.hSubMenu, path, out);
        }
        path.pop();
    }
}

fn automation() -> Result<(IUIAutomation, IUIAutomationTreeWalker)> {
    // SAFETY: COM is initialized by the caller's guard.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(|error| Error::os("UI Automation", error))?;
    // SAFETY: a plain getter.
    let walker = unsafe { automation.ControlViewWalker() }
        .map_err(|error| Error::os("UI Automation", error))?;
    Ok((automation, walker))
}

fn children(
    walker: &IUIAutomationTreeWalker,
    element: &IUIAutomationElement,
) -> Vec<IUIAutomationElement> {
    let mut children = Vec::new();
    // SAFETY: plain tree walking; a missing child or sibling ends the list.
    let mut next = unsafe { walker.GetFirstChildElement(element) }.ok();
    while let Some(child) = next {
        next = unsafe { walker.GetNextSiblingElement(&child) }.ok();
        children.push(child);
    }
    children
}

fn name(element: &IUIAutomationElement) -> String {
    // SAFETY: a plain getter.
    unsafe { element.CurrentName() }
        .map(|name| name.to_string().trim().to_owned())
        .unwrap_or_default()
}

fn control_type(element: &IUIAutomationElement) -> UIA_CONTROLTYPE_ID {
    // SAFETY: a plain getter.
    unsafe { element.CurrentControlType() }.unwrap_or_default()
}

/// Reads the window's automation tree.
fn automation_items(hwnd: HWND) -> Result<Vec<MenuItem>> {
    let _com = ComGuard::new();
    let (automation, walker) = automation()?;
    // SAFETY: a valid window handle.
    let root = unsafe { automation.ElementFromHandle(hwnd) }
        .map_err(|error| Error::os("UI Automation", error))?;
    let mut walk = Walk {
        walker,
        visited: 0,
        out: Vec::new(),
    };
    walk.element(&root, &mut Vec::new(), &mut Vec::new(), false);
    Ok(walk.out)
}

struct Walk {
    walker: IUIAutomationTreeWalker,
    visited: usize,
    out: Vec<MenuItem>,
}

impl Walk {
    /// Looks at the children of `element`; `inside` when it is in a menu, tool bar or tab.
    fn element(
        &mut self,
        element: &IUIAutomationElement,
        path: &mut Vec<String>,
        indexes: &mut Vec<usize>,
        inside: bool,
    ) {
        if indexes.len() >= MAX_TREE_DEPTH {
            return;
        }
        for (index, child) in children(&self.walker, element).iter().enumerate() {
            self.visited += 1;
            if self.visited > MAX_ELEMENTS || self.out.len() >= MAX_ITEMS {
                return;
            }
            let kind = control_type(child);
            let name = name(child);
            indexes.push(index);
            let container = [
                UIA_MenuBarControlTypeId,
                UIA_MenuControlTypeId,
                UIA_ToolBarControlTypeId,
                UIA_TabControlTypeId,
            ]
            .contains(&kind);
            let named_level = [
                UIA_ToolBarControlTypeId,
                UIA_TabItemControlTypeId,
                UIA_GroupControlTypeId,
            ]
            .contains(&kind)
                && !name.is_empty();
            let command = [
                UIA_MenuItemControlTypeId,
                UIA_ButtonControlTypeId,
                UIA_SplitButtonControlTypeId,
                UIA_CheckBoxControlTypeId,
            ]
            .contains(&kind);
            let grand_children = !children(&self.walker, child).is_empty();
            if command && kind == UIA_MenuItemControlTypeId && grand_children {
                // An open submenu.
                path.push(name);
                self.element(child, path, indexes, true);
                path.pop();
            } else if command && (inside || kind == UIA_MenuItemControlTypeId) && !name.is_empty() {
                path.push(name.clone());
                self.out.push(MenuItem {
                    path: path.clone(),
                    // SAFETY: a plain getter.
                    enabled: unsafe { child.CurrentIsEnabled() }.is_ok_and(BOOL::as_bool),
                    checked: toggled(child),
                    // SAFETY: a plain getter.
                    shortcut: unsafe { child.CurrentAcceleratorKey() }
                        .ok()
                        .and_then(|key| MenuShortcut::parse(&key.to_string())),
                    id: format!(
                        "u{}:{name}",
                        indexes
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join("/")
                    ),
                });
                path.pop();
            } else if named_level {
                path.push(name);
                self.element(child, path, indexes, true);
                path.pop();
            } else {
                self.element(child, path, indexes, inside || container);
            }
            indexes.pop();
        }
    }
}

fn toggled(element: &IUIAutomationElement) -> bool {
    // SAFETY: plain pattern queries.
    unsafe {
        element
            .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            .and_then(|pattern| pattern.CurrentToggleState())
            .is_ok_and(|state| state == ToggleState_On)
    }
}

/// Invokes, toggles or expands the element, whichever it supports.
fn invoke(element: &IUIAutomationElement) -> Result<()> {
    let failed = |error: windows::core::Error| Error::os("UI Automation", error);
    // SAFETY: plain pattern calls on a live element.
    unsafe {
        if let Ok(pattern) =
            element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
        {
            return pattern.Invoke().map_err(failed);
        }
        if let Ok(pattern) =
            element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
        {
            return pattern.Toggle().map_err(failed);
        }
        if let Ok(pattern) = element
            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
        {
            return pattern.Expand().map_err(failed);
        }
    }
    Err(Error::unsupported("the item cannot be chosen"))
}
