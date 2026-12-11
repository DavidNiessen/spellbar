//! Platforms without a clipboard watcher.

use super::{ChangeSource, SourceApp};
use crate::{Error, Result};

pub(super) fn change_source() -> Result<Box<dyn ChangeSource>> {
    Err(Error::unsupported(
        "watching the clipboard on this platform",
    ))
}

pub(super) fn frontmost_app() -> Option<SourceApp> {
    None
}
