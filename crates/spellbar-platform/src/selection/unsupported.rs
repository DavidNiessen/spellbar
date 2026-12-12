//! Platforms without a way to read the selection.

use super::Fallback;
use crate::{Error, Result};

pub(super) fn selected_text(_: Fallback) -> Result<Option<String>> {
    Err(Error::unsupported(
        "reading the selected text on this platform",
    ))
}
