//! macOS and Windows: the text is written to the system clipboard, which cannot tell when
//! an application reads it, so the clipboard is put back after [`PASTE_DELAY`].

use super::{Board, InsertOptions, PASTE_DELAY};
use crate::Result;
use crate::clipboard::{Snapshot, write_transient_text};
use crate::keyboard::{Injector, PasteChord, Shortcuts};

pub(super) fn insert_text(text: &str, options: &InsertOptions) -> Result<()> {
    let mut board = SystemBoard {
        injector: Injector::new()?,
        paste: Shortcuts::for_frontmost_app().paste,
    };
    super::insert(&mut board, text, options)
}

struct SystemBoard {
    injector: Injector,
    /// The paste chord of the application in front.
    paste: PasteChord,
}

impl Board for SystemBoard {
    type Saved = Snapshot;

    fn save(&mut self) -> Result<Snapshot> {
        Snapshot::take()
    }

    fn put_text(&mut self, text: &str) -> Result<()> {
        write_transient_text(text)
    }

    fn send_paste(&mut self) -> Result<()> {
        self.injector.send_paste(self.paste)
    }

    fn wait_for_paste(&mut self) {
        std::thread::sleep(PASTE_DELAY);
    }

    fn restore(&mut self, saved: &Snapshot) -> Result<()> {
        saved.restore()
    }

    fn send_left(&mut self, count: usize) -> Result<()> {
        self.injector.send_left(count)
    }
}
