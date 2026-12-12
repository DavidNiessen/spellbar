//! Platforms without screen access.

use super::{Capture, Rgb};
use crate::{Error, Result};

pub(super) fn pick() -> Result<Option<Rgb>> {
    Err(Error::unsupported("picking colors on this platform"))
}

pub(super) fn capture(_x: i32, _y: i32, _width: u32, _height: u32) -> Result<Capture> {
    Err(Error::unsupported("reading the screen on this platform"))
}
