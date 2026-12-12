//! Platforms without script support.

use std::ffi::OsString;
use std::path::Path;
use std::process::Child;

use super::{Launch, LaunchError};

#[derive(Debug)]
pub(super) struct Tree;

pub(super) fn spawn(_launch: &Launch<'_>) -> Result<(Child, Tree), LaunchError> {
    Err(LaunchError::Unsupported)
}

pub(super) fn terminate(_pid: u32, _tree: &Tree) {}

pub(super) fn kill(_pid: u32, _tree: &Tree) {}

pub(super) fn interpreter(_script: &Path) -> Result<Vec<OsString>, LaunchError> {
    Err(LaunchError::Unsupported)
}

pub(super) fn is_executable(_script: &Path) -> bool {
    false
}

pub(super) fn make_executable(_script: &Path) -> crate::Result<()> {
    Err(crate::Error::unsupported(
        "script commands on this platform",
    ))
}

pub(super) fn prepare_environment() {}
