//! Platforms without text insertion.

use super::InsertOptions;
use crate::{Error, Result};

pub(super) fn insert_text(_: &str, _: &InsertOptions) -> Result<()> {
    Err(Error::unsupported("inserting text on this platform"))
}
