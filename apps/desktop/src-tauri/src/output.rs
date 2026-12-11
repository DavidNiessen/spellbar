//! Putting results into other applications: clipboard and paste.

use std::sync::Mutex;
use std::time::Duration;

use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use glinto_platform::clipboard::{Clipboard, Contents};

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
    clipboard: Mutex<Option<Clipboard>>,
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

    /// Puts `contents` on the system clipboard.
    pub fn copy(&self, contents: &Contents) -> Result<(), String> {
        let mut slot = self
            .clipboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let clipboard = match slot.as_mut() {
            Some(clipboard) => clipboard,
            None => slot.insert(
                Clipboard::new()
                    .map_err(|error| format!("could not open the clipboard: {error}"))?,
            ),
        };
        clipboard.write(contents).map_err(|error| {
            // Reopen next time, in case the connection to the display server was lost.
            *slot = None;
            format!("could not copy to the clipboard: {error}")
        })
    }

    /// Copies `text` and pastes it into the frontmost application by sending the platform's
    /// paste shortcut. Call after the bar is hidden.
    ///
    /// On macOS this needs the Accessibility permission; without it the text stays on the
    /// clipboard, which is still useful.
    pub fn paste_text(&self, text: &str) -> Result<(), String> {
        self.paste(&Contents::text(text))
    }

    /// Copies `contents` and pastes them into the frontmost application, like
    /// [`paste_text`](Self::paste_text).
    pub fn paste(&self, contents: &Contents) -> Result<(), String> {
        self.copy(contents)?;
        std::thread::Builder::new()
            .name("paste".into())
            .spawn(|| {
                std::thread::sleep(FOCUS_RETURN_DELAY);
                if let Err(error) = send_paste_shortcut() {
                    log::warn!("could not send the paste shortcut: {error}");
                }
            })
            .map(|_| ())
            .map_err(|error| format!("could not start pasting: {error}"))
    }
}

fn send_paste_shortcut() -> Result<(), String> {
    let mut enigo = Enigo::new(&Settings::default()).map_err(|error| error.to_string())?;
    let modifier = if cfg!(target_os = "macos") {
        Key::Meta
    } else {
        Key::Control
    };
    enigo
        .key(modifier, Direction::Press)
        .map_err(|error| error.to_string())?;
    let clicked = enigo.key(Key::Unicode('v'), Direction::Click);
    // Always release the modifier, even if the click failed, so it never sticks.
    let released = enigo.key(modifier, Direction::Release);
    clicked.and(released).map_err(|error| error.to_string())
}
