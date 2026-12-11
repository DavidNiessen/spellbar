//! Putting results into other applications: clipboard and paste.

use std::time::Duration;

use enigo::{Direction, Enigo, Key, Keyboard, Settings};

/// How long to wait after hiding the bar before sending the paste shortcut, so the
/// previously focused application is active again.
const FOCUS_RETURN_DELAY: Duration = Duration::from_millis(80);

/// Puts plain text on the system clipboard.
pub fn copy_text(text: &str) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.set_text(text))
        .map_err(|error| format!("could not copy to the clipboard: {error}"))
}

/// Copies `text` and pastes it into the frontmost application by sending the platform's
/// paste shortcut. Call after the bar is hidden.
///
/// On macOS this needs the Accessibility permission; without it the text stays on the
/// clipboard, which is still useful.
pub fn paste_text(text: &str) -> Result<(), String> {
    copy_text(text)?;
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
