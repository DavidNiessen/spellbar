//! Fallback for platforms without an application integration.

#![allow(clippy::unnecessary_wraps, reason = "same signature on every platform")]

use std::path::{Path, PathBuf};

use super::{AppEntry, Candidate, FileHandlers, IconRef, LaunchOptions, OpenTarget};
use crate::{Error, Result};

pub(crate) fn discover() -> Result<Vec<Candidate>> {
    Ok(Vec::new())
}

pub(crate) fn can_run_elevated(_app: &AppEntry) -> bool {
    false
}

pub(crate) fn launch(_app: &AppEntry, _options: &LaunchOptions) -> Result<()> {
    Err(Error::unsupported(
        "launching applications on this platform",
    ))
}

pub(crate) fn open_with(_app: &AppEntry, _target: OpenTarget<'_>) -> Result<()> {
    Err(Error::unsupported(
        "opening files with an application on this platform",
    ))
}

pub(crate) fn handlers_for(_path: &Path, _installed: &[AppEntry]) -> Result<FileHandlers> {
    Ok(FileHandlers::default())
}

pub(crate) fn load_icon(_icon: &IconRef, _size: u32) -> Result<Option<Vec<u8>>> {
    Ok(None)
}

pub(crate) fn app_dirs() -> Vec<PathBuf> {
    Vec::new()
}
