//! X11: this process owns the clipboard while the text is pasted and serves the saved copy
//! afterwards, see [`Owner`]. For applications that paste the PRIMARY selection (xterm and
//! urxvt with Shift-Insert) it owns PRIMARY as well, see [`Saved::primary`].

use std::sync::Arc;

use super::{Board, InsertOptions, PASTE_TIMEOUT, SETTLE};
use crate::clipboard::{Owner, PasteWatch, Selection, Snapshot, is_wayland};
use crate::keyboard::{Injector, PasteChord, Shortcuts};
use crate::{Error, Result};

pub(super) fn insert_text(text: &str, options: &InsertOptions) -> Result<()> {
    if is_wayland() {
        return Err(Error::unsupported(
            "inserting text on Wayland, which needs the input helper that is not available yet",
        ));
    }
    let paste = Shortcuts::for_frontmost_app().paste;
    let mut board = SystemBoard {
        injector: Injector::new()?,
        owner: Owner::get()?,
        paste,
        primary: paste.pastes_primary(),
        watch: None,
    };
    super::insert(&mut board, text, options)
}

struct SystemBoard {
    injector: Injector,
    owner: Arc<Owner>,
    /// The paste chord of the application in front.
    paste: PasteChord,
    /// Whether that chord pastes PRIMARY, which then holds the text too.
    primary: bool,
    /// Requests for the text, from putting it on the selections until the paste.
    watch: Option<PasteWatch>,
}

/// What was on the selections the text goes on.
struct Saved {
    clipboard: Snapshot,
    /// PRIMARY, when the text goes there too. It belongs to whatever text was selected last
    /// and is put back the same way as the clipboard; when its owner does not hand out its
    /// data, PRIMARY is given up afterwards instead of failing the insertion, since it holds
    /// a selection rather than something the user copied.
    primary: Option<Snapshot>,
}

impl Board for SystemBoard {
    type Saved = Saved;

    fn save(&mut self) -> Result<Saved> {
        let clipboard = Snapshot::take()?;
        let primary = self.primary.then(|| {
            Snapshot::take_selection(Selection::Primary).unwrap_or_else(|err| {
                log::debug!("the primary selection is given up afterwards: {err}");
                Snapshot::empty(Selection::Primary)
            })
        });
        Ok(Saved { clipboard, primary })
    }

    fn put_text(&mut self, text: &str) -> Result<()> {
        let selections: &[Selection] = if self.primary {
            &[Selection::Clipboard, Selection::Primary]
        } else {
            &[Selection::Clipboard]
        };
        self.watch = Some(self.owner.own_text(text, selections)?);
        Ok(())
    }

    fn send_paste(&mut self) -> Result<()> {
        self.injector.send_paste(self.paste)
    }

    fn wait_for_paste(&mut self) {
        if let Some(watch) = self.watch.take()
            && !watch.wait(PASTE_TIMEOUT, SETTLE)
        {
            log::debug!("the application in front did not ask for the text in time");
        }
    }

    fn restore(&mut self, saved: &Saved) -> Result<()> {
        let clipboard = saved.clipboard.restore();
        let primary = saved.primary.as_ref().map_or(Ok(()), Snapshot::restore);
        clipboard.and(primary)
    }

    fn send_left(&mut self, count: usize) -> Result<()> {
        self.injector.send_left(count)
    }
}
