//! The text selected in the application in front: the `{selection}` placeholder of snippets,
//! AI commands that work on the selection (AI-4) and context awareness (BAR-15).
//!
//! [`selected_text`] asks the application in front for its selection the way each platform
//! offers it, without touching the clipboard where it can:
//!
//! | | First | Fallback ([`Fallback::CopyShortcut`]) |
//! | --- | --- | --- |
//! | macOS | Accessibility: the focused element's `AXSelectedText` | Command-C, read the pasteboard, put it back |
//! | Windows | UI Automation: the focused element's text pattern selection | the application's copy chord (Control-C; Control-Insert in consoles), read the clipboard, put it back |
//! | Linux (X11) | the PRIMARY selection, when its owner is the application in front | none needed |
//! | Wayland | not yet: [`Error::Unsupported`] | |
//!
//! # Calling it
//!
//! The selection belongs to the application in front, so call this while that application
//! has the keyboard focus: hide the bar first and wait until the system has given the focus
//! back, then read. Called while the bar is in front, it reads the bar's own selection (or,
//! on X11, refuses the PRIMARY selection of the application behind it). Call it once the
//! user has let go of the keys of the shortcut that started the command: on Windows, keys
//! still held combine with the copy chord of the fallback into another shortcut (macOS sets
//! the modifiers of the injected keys itself). It blocks for up to [`COPY_TIMEOUT`]
//! (plus the time the application takes to answer), so call it off the UI thread.
//!
//! # The copy fallback
//!
//! Many applications, Electron-based ones among them, do not expose their selection to the
//! accessibility layer. The fallback runs only for those: when there is no focused element or
//! it does not offer a selection at all. An element that reports an empty selection is
//! believed. With [`Fallback::CopyShortcut`] the selection is copied instead:
//! everything on the clipboard is saved, in every format the platform can copy (see
//! below), the copy chord of the application in front is sent through the
//! [`Injector`](crate::keyboard::Injector), and once the clipboard's change count moves, its
//! text is read and the saved contents are put back. When the count does not move within [`COPY_TIMEOUT`], nothing was selected (or
//! the application has no copy command), the clipboard is left as it was and the result is
//! `None`.
//!
//! - The save keeps every pasteboard item with all its types on macOS, private types and the
//!   markers for concealed content included. On Windows it keeps every format held as global
//!   memory, which covers text, HTML, RTF, images (`CF_DIB`), file lists and registered
//!   formats; bitmaps and metafiles held only as GDI handles are lost.
//! - [`clipboard::Watcher`](crate::clipboard::Watcher) does not report the copy or the
//!   restore: both are marked as this process's own, see the [`clipboard`](crate::clipboard)
//!   module. Other clipboard tools, and the clipboard history that Windows keeps itself, do
//!   see both changes; the copy cannot be marked, since the application makes it.
//! - An application that copies only after [`COPY_TIMEOUT`] leaves the selection on the
//!   clipboard, and the watcher reports it as an ordinary copy.
//!
//! The copy chord comes from
//! [`Shortcuts::for_frontmost_app`](crate::keyboard::Shortcuts::for_frontmost_app). Control-C
//! is never sent to a terminal it knows, where it would interrupt the running program when
//! nothing is selected: consoles and mintty on Windows get Control-Insert, and terminals
//! without a copy chord (`PuTTY`) are sent nothing, so their selection reads as `None`.
//!
//! [`Fallback::Never`] skips all of this: nothing is sent to the application and the
//! clipboard is never touched, which suits reading context every time the bar opens.
//!
//! # X11 and stale selections
//!
//! Selecting text makes the application the owner of the PRIMARY selection, and it stays the
//! owner until another application selects something. So the PRIMARY selection may belong to
//! a window the user has long left. It is read only when its owner is the application in
//! front: the client that created the owning window (X resource ids carry their client) is
//! the client of `_NET_ACTIVE_WINDOW`, or of the input focus where the window manager does
//! not set it. Without either, the selection is read as it is. Some applications keep owning
//! the selection after the user deselected the text; then the last selection made in the
//! application in front is returned.
//!
//! # Permissions and privacy
//!
//! macOS needs the Accessibility permission for both ways; without it [`selected_text`]
//! returns [`Error::PermissionDenied`]. Windows skips password fields that UI Automation marks
//! as such; macOS secure text fields and Windows password boxes do not copy either. The text
//! is returned and never logged.

use std::time::Duration;

#[cfg(doc)]
use crate::Error;
use crate::Result;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod unsupported;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
use unsupported as sys;
#[cfg(windows)]
use win as sys;

/// How long the copy fallback waits for the application to put its selection on the
/// clipboard. Applications answer the copy shortcut within a few milliseconds; the margin
/// covers busy and slower toolkits. It is also how long the fallback takes when nothing is
/// selected.
pub const COPY_TIMEOUT: Duration = Duration::from_millis(500);

/// How [`selected_text`] may read the selection of an application that does not expose it to
/// the accessibility layer. X11 needs no fallback and ignores this.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Fallback {
    /// Ask the accessibility layer only: nothing is sent to the application and the
    /// clipboard is never touched. For reading context without the user asking for it.
    #[default]
    Never,
    /// Send the copy chord of the application in front and read the clipboard, then put
    /// back what was on it. For commands the user runs on the selection, such as a snippet
    /// with `{selection}`.
    CopyShortcut,
}

/// The text selected in the application in front, `None` when nothing is selected or the
/// selection could not be read the ways `fallback` allows. See the
/// [module documentation](crate::selection) for when to call it and what the fallback does.
///
/// Fails with [`Error::PermissionDenied`] on macOS without Accessibility, with
/// [`Error::Unsupported`] on Wayland and platforms without a backend, and with [`Error::Os`]
/// when the copy fallback could not restore the clipboard.
pub fn selected_text(fallback: Fallback) -> Result<Option<String>> {
    sys::selected_text(fallback)
}

/// The copy fallback, written against the clipboard and keyboard it needs, so that the steps
/// can be tested without either.
#[cfg(any(target_os = "macos", windows, test))]
mod copy {
    use std::time::{Duration, Instant};

    use super::COPY_TIMEOUT;
    use crate::Result;
    use crate::clipboard::own::OwnChanges;

    /// How often the change count is checked while waiting for the copy.
    const POLL: Duration = Duration::from_millis(10);

    /// What the fallback does with the clipboard and the keyboard.
    pub(super) trait Board {
        /// A saved copy of the clipboard.
        type Saved;
        /// The clipboard's change count.
        fn change_count(&mut self) -> Option<u64>;
        fn save(&mut self) -> Result<Self::Saved>;
        fn restore(&mut self, saved: &Self::Saved) -> Result<()>;
        fn send_copy(&mut self) -> Result<()>;
        fn read_text(&mut self) -> Option<String>;
    }

    /// Copies the selection with the copy shortcut and puts the clipboard back. `None` when
    /// the clipboard did not change in time, or the copy holds no text.
    pub(super) fn copy_selection(board: &mut impl Board) -> Result<Option<String>> {
        let _own = OwnChanges::begin();
        let before = board.change_count();
        let saved = board.save()?;
        board.send_copy()?;
        let deadline = Instant::now() + COPY_TIMEOUT;
        let mut changed = false;
        let text = loop {
            if board.change_count() != before {
                changed = true;
                // Some applications empty the clipboard first and write it a moment later.
                if let Some(text) = board.read_text().filter(|text| !text.is_empty()) {
                    break Some(text);
                }
            }
            if Instant::now() >= deadline {
                break None;
            }
            std::thread::sleep(POLL);
        };
        if changed {
            board.restore(&saved)?;
        }
        Ok(text)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::clipboard::own;

        /// A clipboard and an application that answers the copy shortcut as told.
        struct Fake {
            count: u64,
            contents: Option<String>,
            /// What the application copies, and after how many checks of the count (the
            /// first check is the one before the copy shortcut).
            copies: Option<(Option<String>, u32)>,
            checks: u32,
            restored: Vec<Option<String>>,
            own_while_copying: bool,
        }

        impl Fake {
            fn new(copies: Option<(Option<&str>, u32)>) -> Self {
                Self {
                    count: 1,
                    contents: Some("earlier copy".into()),
                    copies: copies.map(|(text, after)| (text.map(String::from), after)),
                    checks: 0,
                    restored: Vec::new(),
                    own_while_copying: false,
                }
            }
        }

        impl Board for Fake {
            type Saved = Option<String>;

            fn change_count(&mut self) -> Option<u64> {
                self.checks += 1;
                if let Some((text, after)) = &self.copies
                    && self.checks > *after
                {
                    self.contents.clone_from(text);
                    self.count += 1;
                    self.copies = None;
                }
                Some(self.count)
            }

            fn save(&mut self) -> Result<Self::Saved> {
                Ok(self.contents.clone())
            }

            fn restore(&mut self, saved: &Self::Saved) -> Result<()> {
                self.contents.clone_from(saved);
                self.count += 1;
                self.restored.push(saved.clone());
                Ok(())
            }

            fn send_copy(&mut self) -> Result<()> {
                self.own_while_copying = own::is_own(None);
                Ok(())
            }

            fn read_text(&mut self) -> Option<String> {
                self.contents.clone()
            }
        }

        #[test]
        fn the_copy_is_read_and_the_clipboard_put_back() {
            let mut fake = Fake::new(Some((Some("selected"), 2)));
            let text = copy_selection(&mut fake).expect("copied");
            assert_eq!(text.as_deref(), Some("selected"));
            assert_eq!(fake.restored, vec![Some("earlier copy".to_owned())]);
            assert_eq!(fake.contents.as_deref(), Some("earlier copy"));
            assert!(fake.own_while_copying);
        }

        #[test]
        fn nothing_selected_leaves_the_clipboard_alone() {
            let mut fake = Fake::new(None);
            assert_eq!(copy_selection(&mut fake).expect("no copy"), None);
            assert!(fake.restored.is_empty());
            assert!(fake.checks > 2, "waited for the copy");
        }

        #[test]
        fn a_copy_without_text_is_no_selection_but_is_put_back() {
            let mut fake = Fake::new(Some((None, 1)));
            assert_eq!(copy_selection(&mut fake).expect("copied"), None);
            assert_eq!(fake.restored, vec![Some("earlier copy".to_owned())]);
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
use copy::{Board, copy_selection};

/// The system clipboard and keyboard, as the copy fallback uses them.
#[cfg(any(target_os = "macos", windows))]
struct SystemBoard {
    clipboard: crate::clipboard::Clipboard,
    injector: crate::keyboard::Injector,
    /// The copy chord of the application in front.
    copy: crate::keyboard::CopyChord,
}

#[cfg(any(target_os = "macos", windows))]
impl SystemBoard {
    fn new(copy: crate::keyboard::CopyChord) -> Result<Self> {
        Ok(Self {
            clipboard: crate::clipboard::Clipboard::new()?,
            injector: crate::keyboard::Injector::new()?,
            copy,
        })
    }
}

#[cfg(any(target_os = "macos", windows))]
impl Board for SystemBoard {
    type Saved = crate::clipboard::Snapshot;

    fn change_count(&mut self) -> Option<u64> {
        crate::clipboard::change_count()
    }

    fn save(&mut self) -> Result<Self::Saved> {
        crate::clipboard::Snapshot::take()
    }

    fn restore(&mut self, saved: &Self::Saved) -> Result<()> {
        saved.restore()
    }

    fn send_copy(&mut self) -> Result<()> {
        self.injector.send_copy(self.copy)
    }

    fn read_text(&mut self) -> Option<String> {
        self.clipboard.read_text()
    }
}

/// Reads the selection with the copy chord of the application in front, as
/// [`Fallback::CopyShortcut`] allows. An application without a copy chord is not sent
/// anything: its selection is not read.
#[cfg(any(target_os = "macos", windows))]
fn copy_fallback() -> Result<Option<String>> {
    let Some(copy) = crate::keyboard::Shortcuts::for_frontmost_app().copy else {
        log::debug!("the application in front has no copy shortcut to read its selection");
        return Ok(None);
    };
    copy_selection(&mut SystemBoard::new(copy)?)
}
