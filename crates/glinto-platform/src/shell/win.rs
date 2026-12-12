use std::ffi::OsStr;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName};
use windows::core::HSTRING;

use crate::apps::{ComGuard, shell_execute};
use crate::{Error, Result};

/// Opens a URL with the application registered for its scheme.
pub(super) fn open_url(url: &str) -> Result<()> {
    shell_execute(url, OsStr::new(url), Some("open"), "", None)
}

/// Opens a file or folder with its default application.
pub(super) fn open_path(path: &Path) -> Result<()> {
    let name = path.display().to_string();
    shell_execute(&name, path.as_os_str(), Some("open"), "", None)
}

/// Opens a file in an editor: its type's `edit` verb, else Notepad.
pub(super) fn edit_file(path: &Path) -> Result<()> {
    let name = path.display().to_string();
    shell_execute(&name, path.as_os_str(), Some("edit"), "", None).or_else(|err| {
        log::debug!("no edit verb for {name}, using Notepad: {err}");
        Command::new("notepad.exe")
            .arg(path)
            .spawn()
            .map(drop)
            .map_err(|err| Error::launch("notepad.exe", err))
    })
}

/// Opens an Explorer window on the parent folder with the item selected, reusing an open
/// window when there is one.
pub(super) fn reveal(path: &Path) -> Result<()> {
    match open_and_select(path) {
        Ok(()) => Ok(()),
        Err(err) => {
            log::debug!("SHOpenFolderAndSelectItems failed, using explorer /select: {err}");
            Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{}\"", path.display()))
                .spawn()
                .map(drop)
                .map_err(|err| Error::launch("explorer.exe", err))
        }
    }
}

fn open_and_select(path: &Path) -> windows::core::Result<()> {
    let _com = ComGuard::new();
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: `pidl` is a valid out pointer; it is freed with ILFree below.
    unsafe {
        SHParseDisplayName(
            &HSTRING::from(path.as_os_str()),
            None,
            &raw mut pidl,
            0,
            None,
        )?;
        // With no child items, the PIDL itself names the item to select.
        let result = SHOpenFolderAndSelectItems(pidl, None, 0);
        ILFree(Some(pidl));
        result
    }
}
