//! Putting results into other applications: clipboard and paste.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use spellbar_builtins::recent::FileClipboard;
use spellbar_platform::clipboard::{Clipboard, Contents};
use spellbar_platform::keyboard::{Injector, Shortcuts};

/// How long to wait after hiding the bar before sending the paste shortcut, so the
/// previously focused application is active again.
const FOCUS_RETURN_DELAY: Duration = Duration::from_millis(80);

/// Puts results on the clipboard and into other applications.
///
/// The clipboard stays open for the app's lifetime: on X11 its owner must stay alive to hand
/// the contents to other applications, so a clipboard closed right after writing loses what
/// was copied unless a clipboard manager took it over in time.
#[derive(Default)]
pub struct Output {
    clipboard: Arc<Mutex<Option<Clipboard>>>,
}

impl std::fmt::Debug for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Output").finish_non_exhaustive()
    }
}

impl Output {
    /// Puts plain text on the system clipboard.
    pub fn copy_text(&self, text: &str) -> Result<(), String> {
        self.copy(&Contents::text(text))
    }

    /// The clipboard's plain text, `None` when it holds none.
    pub fn read_text(&self) -> Result<Option<String>, String> {
        let mut text = None;
        with_clipboard(&self.clipboard, |clipboard| {
            text = clipboard.read_text();
            Ok(())
        })?;
        Ok(text)
    }

    /// Puts `contents` on the system clipboard.
    pub fn copy(&self, contents: &Contents) -> Result<(), String> {
        with_clipboard(&self.clipboard, |clipboard| {
            clipboard
                .write(contents)
                .map_err(|error| format!("could not copy to the clipboard: {error}"))
        })
    }

    /// Copies `text` and pastes it into the frontmost application by sending its paste
    /// shortcut. Call after the bar is hidden.
    ///
    /// On macOS this needs the Accessibility permission; without it the text stays on the
    /// clipboard, which is still useful.
    pub fn paste_text(&self, text: &str) -> Result<(), String> {
        self.paste(&Contents::text(text))
    }

    /// Copies `contents` and pastes them into the frontmost application, like
    /// [`paste_text`](Self::paste_text).
    ///
    /// The paste shortcut is the one of the application in front once the bar is gone, see
    /// [`Shortcuts`]: terminals paste with other chords than Control-V. Terminals on X11 that
    /// paste the PRIMARY selection (xterm, urxvt) get the text there too, where it stays like
    /// a selection.
    pub fn paste(&self, contents: &Contents) -> Result<(), String> {
        self.copy(contents)?;
        let text = contents.text.clone();
        let clipboard = Arc::clone(&self.clipboard);
        std::thread::Builder::new()
            .name("paste".into())
            .spawn(move || {
                std::thread::sleep(FOCUS_RETURN_DELAY);
                if let Err(error) = paste_into_front(&clipboard, text.as_deref()) {
                    log::warn!("could not paste: {error}");
                }
            })
            .map(|_| ())
            .map_err(|error| format!("could not start pasting: {error}"))
    }
}

impl FileClipboard for Output {
    fn copy_files(&self, paths: &[PathBuf]) -> Result<(), String> {
        self.copy(&Contents {
            files: paths.to_vec(),
            ..Contents::default()
        })
    }
}

/// Sends the paste shortcut of the application in front, after putting `text` on the
/// PRIMARY selection where that shortcut pastes it.
fn paste_into_front(
    clipboard: &Mutex<Option<Clipboard>>,
    text: Option<&str>,
) -> Result<(), String> {
    let paste = Shortcuts::for_frontmost_app().paste;
    if paste.pastes_primary()
        && let Some(text) = text
    {
        with_clipboard(clipboard, |clipboard| {
            clipboard
                .write_primary_text(text)
                .map_err(|error| format!("could not set the primary selection: {error}"))
        })?;
    }
    let injector = Injector::new().map_err(|error| error.to_string())?;
    injector
        .send_paste(paste)
        .map_err(|error| format!("could not send the paste shortcut: {error}"))
}

/// Runs `write` with the app's clipboard, opening it on first use.
fn with_clipboard(
    slot: &Mutex<Option<Clipboard>>,
    write: impl FnOnce(&mut Clipboard) -> Result<(), String>,
) -> Result<(), String> {
    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
    let clipboard = match slot.as_mut() {
        Some(clipboard) => clipboard,
        None => slot.insert(
            Clipboard::new().map_err(|error| format!("could not open the clipboard: {error}"))?,
        ),
    };
    write(clipboard).inspect_err(|_| {
        // Reopen next time, in case the connection to the display server was lost.
        *slot = None;
    })
}
