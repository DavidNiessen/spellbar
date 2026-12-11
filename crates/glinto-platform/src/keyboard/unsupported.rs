//! Platforms without a keyboard backend.

use std::sync::mpsc::Sender;

use super::KeyEvent;
use crate::{Error, Permission, Result};

pub(super) enum Monitor {}

impl Monitor {
    pub(super) fn start(_: Sender<KeyEvent>) -> Result<Self> {
        Err(Error::unsupported("watching the keyboard on this platform"))
    }
}

pub(super) enum Injector {}

impl Injector {
    pub(super) fn new() -> Result<Self> {
        Err(Error::unsupported("sending keystrokes on this platform"))
    }

    pub(super) fn send_backspaces(&self, _: usize) -> Result<()> {
        match *self {}
    }

    pub(super) fn send_left(&self, _: usize) -> Result<()> {
        match *self {}
    }

    pub(super) fn send_paste_shortcut(&self) -> Result<()> {
        match *self {}
    }

    pub(super) fn send_copy_shortcut(&self) -> Result<()> {
        match *self {}
    }
}

pub(super) fn permission_granted(_: Permission) -> bool {
    true
}

pub(super) fn request_permission(_: Permission) -> bool {
    true
}
