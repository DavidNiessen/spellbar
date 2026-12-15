//! Platforms without a keyboard backend.

use std::sync::mpsc::Sender;

use super::KeyEvent;
use super::shortcuts::Keys;
use crate::{Error, Result};

pub(super) enum Monitor {}

impl Monitor {
    pub(super) fn start(_: Sender<KeyEvent>) -> Result<Self> {
        Err(Error::unsupported("watching the keyboard on this platform"))
    }
}

pub(super) enum Hyper {}

impl Hyper {
    pub(super) fn start(_: super::HyperOptions, _: Option<&std::path::Path>) -> Result<Self> {
        Err(Error::unsupported("the hyper key on this platform"))
    }

    pub(super) fn recover(_: &serde_json::Value) -> Result<bool> {
        Ok(false)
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

    pub(super) fn send_chord(&self, _: Keys) -> Result<()> {
        match *self {}
    }
}
