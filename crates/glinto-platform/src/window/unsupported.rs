//! Platforms without window management.

use super::{Display, Rect, WindowId, WindowInfo, WindowState};
use crate::{Error, Result};

fn unsupported<T>() -> Result<T> {
    Err(Error::unsupported(
        "window management is not available on this platform",
    ))
}

pub(super) fn front_window() -> Result<Option<WindowId>> {
    unsupported()
}

pub(super) fn windows() -> Result<Vec<WindowInfo>> {
    unsupported()
}

pub(super) fn state(_window: WindowId) -> Result<WindowState> {
    unsupported()
}

pub(super) fn set_frame(_window: WindowId, _frame: Rect) -> Result<()> {
    unsupported()
}

pub(super) fn displays() -> Result<Vec<Display>> {
    unsupported()
}

pub(super) fn minimize(_window: WindowId) -> Result<()> {
    unsupported()
}

pub(super) fn toggle_fullscreen(_window: WindowId) -> Result<()> {
    unsupported()
}

pub(super) fn close(_window: WindowId) -> Result<()> {
    unsupported()
}

pub(super) fn focus(_window: WindowId) -> Result<()> {
    unsupported()
}

pub(super) fn quit_app(_window: WindowId) -> Result<()> {
    unsupported()
}
