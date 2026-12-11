//! Inserting text into the application in front: snippets pasted from the bar and expanded
//! while the user types their keyword (SNIP-1).
//!
//! [`insert_text`] pastes the text and leaves the clipboard as it was. Typing the text key by
//! key would be slow for long snippets, depends on the keyboard layout and breaks on
//! characters the layout cannot type; pasting works everywhere text can be pasted. The steps:
//!
//! 1. Save everything on the clipboard, exactly (see below).
//! 2. Put the text on the clipboard, marked so that clipboard histories skip it.
//! 3. Send the paste chord of the application in front (see [below](#paste-chords))
//!    through the [`Injector`](crate::keyboard::Injector), whose keystrokes a
//!    [`KeyMonitor`](crate::keyboard::KeyMonitor) does not report.
//! 4. Wait until the application has read the text, as far as the platform can tell.
//! 5. Put the saved clipboard back.
//! 6. Move the caret back with the left arrow key, for a `{cursor}` placeholder.
//!
//! | | Saved and put back | Temporary text marked with | Waiting for the paste |
//! | --- | --- | --- | --- |
//! | macOS | every pasteboard item with all its types | `org.nspasteboard.TransientType` | [`PASTE_DELAY`] |
//! | Windows | every format held as global memory | `CanIncludeInClipboardHistory` = 0, `ExcludeClipboardContentFromMonitorProcessing` | [`PASTE_DELAY`] |
//! | Linux (X11) | the data of every target the owner offers; PRIMARY too for terminals that paste it | `x-kde-passwordManagerHint` | the application's request for the text, at most [`PASTE_TIMEOUT`] |
//! | Wayland | not yet: [`Error::Unsupported`] | | |
//!
//! # Calling it
//!
//! The text goes to the application with the keyboard focus, so hide the bar first and wait
//! until the system has given the focus back to the application behind it. For snippet
//! expansion, remove the typed keyword with
//! [`Injector::send_backspaces`](crate::keyboard::Injector::send_backspaces) first. Call it
//! once the user has let go of the keys of the shortcut that started the command: keys still
//! held combine with the paste chord (macOS sets the modifiers of injected keys itself).
//! It blocks for about [`PASTE_DELAY`], or on X11 until the application has pasted, so call
//! it off the UI thread. Insertions from several threads take turns.
//!
//! # Paste chords
//!
//! The chord is chosen once the focus is back, by
//! [`Shortcuts::for_frontmost_app`](crate::keyboard::Shortcuts::for_frontmost_app): Command-V
//! on macOS, where terminals take it too; elsewhere Control-V, except in the terminals that
//! the [`keyboard`](crate::keyboard#paste-and-copy-chords) module knows, which take
//! Control-V as a control character for the program running in them. Most terminals on
//! Linux paste with Control-Shift-V, mintty and `PuTTY` on Windows with Shift-Insert.
//!
//! xterm and urxvt paste only with Shift-Insert, and from the PRIMARY selection rather than
//! the clipboard. For them the X11 insertion offers the text on PRIMARY as well, from the
//! same owner thread, and counts the application's request on whichever selection it asks.
//! PRIMARY is saved before and put back afterwards exactly like the clipboard; when its
//! owner does not hand out its data, PRIMARY is given up afterwards instead, since it holds
//! a selection rather than something the user copied, and the insertion goes ahead.
//! Taking PRIMARY clears the highlighted selection in the application that had it.
//!
//! # What the clipboard and other tools see
//!
//! [`clipboard::Watcher`](crate::clipboard::Watcher) reports neither the text nor the
//! restored copy: both are this process's own changes, see the [`clipboard`](crate::clipboard)
//! module. Other clipboard tools see the text for the moment it is on the clipboard, with the
//! marker each platform has for content that histories should not keep. The saved copy comes
//! back in the same formats, the markers of concealed copies (passwords) included. What
//! cannot be saved:
//!
//! - Windows: formats held as GDI handles, bitmaps and metafiles; the system derives
//!   `CF_BITMAP` from the `CF_DIB` copy again. The restored copy is written like a new copy,
//!   so the clipboard history of Windows may list it again.
//! - X11: targets that the owner refuses to convert. A clipboard larger than
//!   [`MAX_SAVED_BYTES`], or whose owner stops answering, cannot be saved; then nothing is
//!   inserted and the error is returned, since inserting would lose what the user copied.
//!   Call again with [`InsertOptions::restore_clipboard`] off to insert anyway.
//!
//! # Waiting for the paste
//!
//! Applications read the clipboard when they handle the paste shortcut, which can be a moment
//! after it was sent. Putting the old contents back too early pastes those instead.
//!
//! - X11 has no clipboard to write to: this process becomes the owner of the clipboard and
//!   answers the application's request for the text itself. So it knows when the application
//!   in front (the client of the active or focused window) has received the text, and puts
//!   the old contents back once that application has asked nothing more for a short moment,
//!   since some ask for several formats. Requests from other clients, such as clipboard
//!   managers, do not count. An application that is not recognised, or does not paste, is
//!   waited for until [`PASTE_TIMEOUT`]. A request that arrives later still gets the text when
//!   it carries the time of its paste, see the owner below.
//! - macOS and Windows copy the data into the system's clipboard, which tells nobody when it
//!   is read. Telling would need the text promised rather than written (a pasteboard data
//!   provider, delayed rendering), answered on a thread that runs the main event loop of the
//!   app; so a fixed [`PASTE_DELAY`] is waited instead. Applications read the clipboard while
//!   they handle the shortcut, within a few milliseconds; the delay covers busy ones.
//!
//! # The X11 owner
//!
//! On X11 the restored copy is served by this process too (and the restored PRIMARY
//! selection, when it was taken): it takes the clipboard again and
//! answers every target with the data the previous owner sent, byte for byte, until another
//! application takes the clipboard. One thread serves the whole process; it starts with the
//! first insertion and stays for the life of the process. It answers `TARGETS` and
//! `TIMESTAMP` itself, sends large data in parts (`INCR`) and stops serving when another
//! application, or this process's own [`Clipboard`](crate::clipboard::Clipboard), takes the
//! clipboard. If nobody owned the clipboard before, it gives the clipboard up again, which
//! leaves it empty. The clipboard watcher ignores every change made while an insertion runs,
//! from saving to restoring, and the changes made with the timestamps this process took the
//! clipboard with, even when it hears of them after the insertion.
//!
//! # The caret
//!
//! [`InsertOptions::caret`] places the caret inside the text by pressing the left arrow key
//! once for every grapheme cluster (user-perceived character) after it, since that is what
//! one press moves over in text fields on every platform: an emoji with a skin tone, a letter
//! with combining accents and a CR LF line break each take one press. Terminals and some
//! editors move by other units, so there the caret may land elsewhere.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use unicode_segmentation::UnicodeSegmentation;

#[cfg(doc)]
use crate::Error;
use crate::Result;

#[cfg(any(target_os = "macos", windows))]
mod delay;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod unsupported;

#[cfg(any(target_os = "macos", windows))]
use delay as sys;
#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
use unsupported as sys;

/// How long macOS and Windows wait after the paste shortcut before putting the clipboard
/// back, since they cannot tell when the application has read it.
pub const PASTE_DELAY: Duration = Duration::from_millis(250);

/// How long X11 waits at most for the application in front to ask for the text.
pub const PASTE_TIMEOUT: Duration = Duration::from_millis(500);

/// How long X11 waits after the application has received the text, for its requests for
/// other formats.
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "only X11 can see the requests")
)]
const SETTLE: Duration = Duration::from_millis(50);

/// The most data a saved X11 clipboard holds.
pub const MAX_SAVED_BYTES: usize = 64 * 1024 * 1024;

/// How [`insert_text`] inserts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertOptions {
    /// Where the caret ends up, as a byte offset into the text: the position where a
    /// `{cursor}` placeholder was removed, as [`str::find`] returns it. An offset inside a
    /// character or grapheme cluster puts the caret before that cluster, one at or past the
    /// end leaves it after the text. `None`, the default, leaves it after the text.
    pub caret: Option<usize>,
    /// Put back what was on the clipboard before, which is the default. Without it the text
    /// stays on the clipboard, still marked as temporary for clipboard histories, and the
    /// clipboard is not saved first.
    pub restore_clipboard: bool,
}

impl Default for InsertOptions {
    fn default() -> Self {
        Self {
            caret: None,
            restore_clipboard: true,
        }
    }
}

/// Inserts `text` into the application in front by pasting it, then puts the clipboard back
/// and places the caret as `options` say. See the [module documentation](crate::insert) for
/// when to call it and what it does with the clipboard. Empty text inserts nothing.
///
/// Fails with [`Error::PermissionDenied`] on macOS without Accessibility, with
/// [`Error::Unsupported`] on Wayland and platforms without a backend, and with
/// [`Error::Os`] when the clipboard could not be saved (nothing is inserted then), written or
/// put back, or the keystrokes could not be sent. Whatever fails after the clipboard was
/// saved, it is put back.
pub fn insert_text(text: &str, options: &InsertOptions) -> Result<()> {
    static TURN: Mutex<()> = Mutex::new(());
    if text.is_empty() {
        return Ok(());
    }
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    sys::insert_text(text, options)
}

/// How many left arrow presses move the caret from the end of `text` to the byte offset
/// `caret`: the grapheme clusters that end after it.
fn presses_to(text: &str, caret: usize) -> usize {
    text.grapheme_indices(true)
        .filter(|(start, cluster)| start + cluster.len() > caret)
        .count()
}

/// What an insertion does with the clipboard and the keyboard, so that the steps can be
/// tested without either.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "no backend on this platform")
)]
trait Board {
    /// A saved copy of the clipboard.
    type Saved;
    fn save(&mut self) -> Result<Self::Saved>;
    /// Puts the text to insert on the clipboard.
    fn put_text(&mut self, text: &str) -> Result<()>;
    fn send_paste(&mut self) -> Result<()>;
    /// Returns once the application has read the clipboard, or should have.
    fn wait_for_paste(&mut self);
    fn restore(&mut self, saved: &Self::Saved) -> Result<()>;
    fn send_left(&mut self, count: usize) -> Result<()>;
}

/// The steps of an insertion. The clipboard is put back whatever fails after it was saved,
/// and the caret moves only once the text was pasted, after the clipboard is back. A failure
/// to put the clipboard back is reported after the caret has moved, since the text is in.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "no backend on this platform")
)]
fn insert(board: &mut impl Board, text: &str, options: &InsertOptions) -> Result<()> {
    let presses = options.caret.map_or(0, |caret| presses_to(text, caret));
    let own = crate::clipboard::own::OwnChanges::begin();
    let saved = if options.restore_clipboard {
        Some(board.save()?)
    } else {
        None
    };
    let pasted = board.put_text(text).and_then(|()| board.send_paste());
    if pasted.is_ok() {
        board.wait_for_paste();
    }
    let restored = saved.as_ref().map_or(Ok(()), |saved| board.restore(saved));
    drop(own);
    if let Err(err) = pasted {
        if let Err(restore) = restored {
            log::warn!("could not put the clipboard back: {restore}");
        }
        return Err(err);
    }
    let moved = if presses > 0 {
        board.send_left(presses)
    } else {
        Ok(())
    };
    restored.and(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use crate::clipboard::own;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Step {
        Save,
        Put(String),
        Paste,
        Wait,
        Restore(String),
        Left(usize),
    }

    /// A clipboard holding text and a keyboard, either of which can fail at any step.
    struct Fake {
        clipboard: String,
        steps: Vec<Step>,
        fail: Option<&'static str>,
        /// Steps that ran while the changes did not count as own.
        unguarded: Vec<Step>,
    }

    impl Fake {
        fn new(fail: Option<&'static str>) -> Self {
            Self {
                clipboard: "earlier copy".into(),
                steps: Vec::new(),
                fail,
                unguarded: Vec::new(),
            }
        }

        fn step(&mut self, step: Step, name: &str) -> Result<()> {
            if matches!(step, Step::Put(_) | Step::Restore(_)) && !own::is_own(None) {
                self.unguarded.push(step.clone());
            }
            self.steps.push(step);
            if self.fail == Some(name) {
                return Err(Error::os("fake", name));
            }
            Ok(())
        }
    }

    impl Board for Fake {
        type Saved = String;

        fn save(&mut self) -> Result<String> {
            self.step(Step::Save, "save")?;
            Ok(self.clipboard.clone())
        }

        fn put_text(&mut self, text: &str) -> Result<()> {
            self.step(Step::Put(text.into()), "put")?;
            self.clipboard = text.into();
            Ok(())
        }

        fn send_paste(&mut self) -> Result<()> {
            self.step(Step::Paste, "paste")
        }

        fn wait_for_paste(&mut self) {
            self.steps.push(Step::Wait);
        }

        fn restore(&mut self, saved: &String) -> Result<()> {
            self.step(Step::Restore(saved.clone()), "restore")?;
            self.clipboard.clone_from(saved);
            Ok(())
        }

        fn send_left(&mut self, count: usize) -> Result<()> {
            self.step(Step::Left(count), "left")
        }
    }

    fn with_caret(caret: usize) -> InsertOptions {
        InsertOptions {
            caret: Some(caret),
            ..InsertOptions::default()
        }
    }

    #[test]
    fn the_text_is_pasted_the_clipboard_put_back_and_then_the_caret_moved() {
        let mut fake = Fake::new(None);
        insert(&mut fake, "Hello, world", &with_caret(5)).expect("inserted");
        assert_eq!(
            fake.steps,
            vec![
                Step::Save,
                Step::Put("Hello, world".into()),
                Step::Paste,
                Step::Wait,
                Step::Restore("earlier copy".into()),
                Step::Left(7),
            ]
        );
        assert_eq!(fake.clipboard, "earlier copy");
        assert!(fake.unguarded.is_empty(), "{:?}", fake.unguarded);
    }

    #[test]
    fn without_a_caret_no_arrow_is_pressed() {
        let mut fake = Fake::new(None);
        insert(&mut fake, "text", &InsertOptions::default()).expect("inserted");
        assert!(!fake.steps.iter().any(|step| matches!(step, Step::Left(_))));
        let mut fake = Fake::new(None);
        insert(&mut fake, "text", &with_caret(4)).expect("inserted");
        assert!(!fake.steps.iter().any(|step| matches!(step, Step::Left(_))));
    }

    #[test]
    fn the_clipboard_is_put_back_when_pasting_fails() {
        for fail in ["put", "paste"] {
            let mut fake = Fake::new(Some(fail));
            let err = insert(&mut fake, "text", &with_caret(0)).expect_err("fails");
            assert!(err.to_string().contains(fail), "{err}");
            assert_eq!(
                fake.steps.last(),
                Some(&Step::Restore("earlier copy".into())),
                "{fail}: {:?}",
                fake.steps
            );
            assert!(!fake.steps.contains(&Step::Wait), "{fail}");
            assert_eq!(fake.clipboard, "earlier copy");
        }
    }

    #[test]
    fn nothing_is_inserted_when_the_clipboard_cannot_be_saved() {
        let mut fake = Fake::new(Some("save"));
        insert(&mut fake, "text", &with_caret(0)).expect_err("fails");
        assert_eq!(fake.steps, vec![Step::Save]);
        assert_eq!(fake.clipboard, "earlier copy");
    }

    #[test]
    fn the_caret_moves_even_when_the_clipboard_cannot_be_put_back() {
        let mut fake = Fake::new(Some("restore"));
        let err = insert(&mut fake, "text", &with_caret(1)).expect_err("fails");
        assert!(err.to_string().contains("restore"), "{err}");
        assert_eq!(fake.steps.last(), Some(&Step::Left(3)));
    }

    #[test]
    fn without_restoring_the_text_stays_on_the_clipboard() {
        let mut fake = Fake::new(None);
        let options = InsertOptions {
            caret: Some(0),
            restore_clipboard: false,
        };
        insert(&mut fake, "text", &options).expect("inserted");
        assert_eq!(
            fake.steps,
            vec![
                Step::Put("text".into()),
                Step::Paste,
                Step::Wait,
                Step::Left(4)
            ]
        );
        assert_eq!(fake.clipboard, "text");
    }

    #[test]
    fn the_caret_moves_by_grapheme_clusters() {
        let text = "a👍🏽e\u{301}\r\nz";
        // a, thumbs up with skin tone, e with a combining accent, CR LF, z.
        assert_eq!(presses_to(text, 0), 5);
        assert_eq!(presses_to(text, 1), 4);
        // Inside the emoji: the caret goes before it.
        assert_eq!(presses_to(text, 3), 4);
        let before_break = text.find('\r').expect("a break");
        assert_eq!(presses_to(text, before_break), 2);
        assert_eq!(presses_to(text, text.len() - 1), 1);
        assert_eq!(presses_to(text, text.len()), 0);
        assert_eq!(presses_to(text, text.len() + 10), 0);
        assert_eq!(presses_to("", 0), 0);
    }
}
