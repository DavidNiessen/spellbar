//! Opening System Settings panes on macOS.

use std::ffi::CStr;

use super::table::macos::LEGACY_APP;
use super::{SettingsPage, SettingsPageInfo, SettingsPlatform, Target, info};
use crate::{Error, Result};

/// The first macOS version with System Settings instead of System Preferences.
const SYSTEM_SETTINGS_VERSION: u32 = 13;

pub(super) fn available(platform: SettingsPlatform) -> Vec<SettingsPageInfo> {
    let legacy = is_legacy();
    platform
        .catalogs()
        .iter()
        .flat_map(|catalog| {
            catalog.pages.iter().filter_map(move |page| {
                let app = if legacy { LEGACY_APP } else { catalog.app };
                pane(page, legacy).map(|_| info(page, app))
            })
        })
        .collect()
}

pub(super) fn open(page: &SettingsPage) -> Result<()> {
    let identifier = pane(page, is_legacy())
        .ok_or_else(|| Error::unsupported(format!("{} on this macOS version", page.title)))?;
    crate::shell::open_url(&format!("x-apple.systempreferences:{identifier}"))
}

/// The pane to open for the page on this macOS version.
fn pane(page: &SettingsPage, legacy: bool) -> Option<&'static str> {
    match page.target {
        Target::MacPane { pane, legacy: old } => {
            if legacy {
                old
            } else {
                Some(pane)
            }
        }
        _ => None,
    }
}

/// Whether this is macOS 12 or older, with System Preferences.
fn is_legacy() -> bool {
    major_version().is_some_and(|major| major < SYSTEM_SETTINGS_VERSION)
}

/// The macOS major version, from the `kern.osproductversion` sysctl ("14.5").
fn major_version() -> Option<u32> {
    let mut buffer = [0u8; 32];
    let mut len = buffer.len();
    // SAFETY: the name is a NUL-terminated string; `buffer` and `len` describe a writable
    // buffer that the call fills with at most `len` bytes.
    let status = unsafe {
        libc::sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            buffer.as_mut_ptr().cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    let version = CStr::from_bytes_until_nul(&buffer).ok()?.to_str().ok()?;
    version.split('.').next()?.parse().ok()
}
