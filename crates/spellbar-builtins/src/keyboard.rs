//! One system-wide keyboard monitor shared by the features that watch typing: snippet
//! keywords ([`crate::snippets::Expander`]) and paste sequences
//! ([`crate::clipboard::ClipboardService::handle_key`]).

use spellbar_platform::keyboard::{KeyEvent, KeyMonitor};

/// Something that takes every key event, in order, on the monitor's thread. Keep it quick:
/// slow work belongs on a thread of its own.
pub type KeyListener = Box<dyn FnMut(&KeyEvent) + Send>;

/// Hands key events to listeners until dropped.
pub struct KeyboardWatch {
    _monitor: KeyMonitor,
}

impl std::fmt::Debug for KeyboardWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyboardWatch").finish_non_exhaustive()
    }
}

impl KeyboardWatch {
    /// Starts watching the keyboard for `listeners`.
    ///
    /// # Errors
    ///
    /// Fails when the platform cannot watch the keyboard (Wayland, a missing permission).
    pub fn start(mut listeners: Vec<KeyListener>) -> spellbar_platform::Result<Self> {
        let monitor = KeyMonitor::start(move |event| {
            for listener in &mut listeners {
                listener(&event);
            }
        })?;
        Ok(Self { _monitor: monitor })
    }
}
