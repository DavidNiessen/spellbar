//! X11: this process owns the clipboard while the text is pasted and serves the saved copy
//! afterwards, see [`Owner`].

use std::sync::Arc;

use super::{Board, InsertOptions, PASTE_TIMEOUT, SETTLE};
use crate::clipboard::{Owner, PasteWatch, Snapshot, is_wayland};
use crate::keyboard::{Injector, PasteChord, Shortcuts};
use crate::{Error, Result};

pub(super) fn insert_text(text: &str, options: &InsertOptions) -> Result<()> {
    if is_wayland() {
        return Err(Error::unsupported(
            "inserting text on Wayland, which needs the input helper that is not available yet",
        ));
    }
    let mut board = SystemBoard {
        injector: Injector::new()?,
        owner: Owner::get()?,
        chord: Shortcuts::for_frontmost_app().paste,
        paste: None,
    };
    super::insert(&mut board, text, options)
}

struct SystemBoard {
    injector: Injector,
    owner: Arc<Owner>,
    /// The paste chord of the application in front.
    chord: PasteChord,
    /// Requests for the text, from putting it on the clipboard until the paste.
    paste: Option<PasteWatch>,
}

impl Board for SystemBoard {
    type Saved = Snapshot;

    fn save(&mut self) -> Result<Snapshot> {
        Snapshot::take()
    }

    fn put_text(&mut self, text: &str) -> Result<()> {
        self.paste = Some(self.owner.own_text(text)?);
        Ok(())
    }

    fn send_paste(&mut self) -> Result<()> {
        self.injector.send_paste(self.chord)
    }

    fn wait_for_paste(&mut self) {
        if let Some(paste) = self.paste.take()
            && !paste.wait(PASTE_TIMEOUT, SETTLE)
        {
            log::debug!("the application in front did not ask for the text in time");
        }
    }

    fn restore(&mut self, saved: &Snapshot) -> Result<()> {
        saved.restore()
    }

    fn send_left(&mut self, count: usize) -> Result<()> {
        self.injector.send_left(count)
    }
}
