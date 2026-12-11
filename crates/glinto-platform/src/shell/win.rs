use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName};
use windows::core::HSTRING;

use crate::apps::ComGuard;
use crate::{Error, Result};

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
