//! What the user types in any application, and keystrokes sent back to it: the OS layer of
//! snippet expansion (SNIP-1) and paste sequentially (CLIP-1).
//!
//! The [`hyper`] module turns a key into a hyper key (BAR-14) with the same means.
//!
//! [`KeyMonitor`] watches the keyboard system-wide and reports [`KeyEvent`]s: the text that
//! key presses produce after the active layout, Shift, AltGr and dead keys, a few editing keys,
//! and [`KeyEvent::Reset`] whenever the caret may have moved or the context changed. A keyword
//! matcher can work on these alone, without knowing about key codes or layouts. [`Injector`]
//! sends the keystrokes an expansion needs: backspaces to remove the keyword, a paste chord,
//! and left arrows to place the caret; and the copy chord that reading the selection falls
//! back to. [`Shortcuts`] tells which paste and copy chords the application in front takes.
//!
//! Events do not say which application they went to; looking that up for every key press
//! would cost more than typing does. A switch to another window is reported as
//! [`ResetCause::Focus`] before the next key, and [`frontmost_app`] tells, once a keyword
//! matched, whether the application in front is excluded from expansion.
//!
//! | | Monitoring | Translation | Injection | Own events |
//! | --- | --- | --- | --- | --- |
//! | macOS | listen-only `CGEventTap` on a run loop thread | the event's own Unicode string; dead keys arrive as accent and letter | `CGEventPost` | `kCGEventSourceUserData` on our event source |
//! | Windows | `WH_KEYBOARD_LL` and `WH_MOUSE_LL` hooks on a message loop thread | `ToUnicodeEx` without touching the keyboard state; dead keys combined by the hook | `SendInput` | `LLKHF_INJECTED` with our `dwExtraInfo` |
//! | Linux (X11) | XRecord on a second connection | the server's XKB keymap, compose sequences from the locale | XTest | expected key presses, see below |
//! | Wayland | not yet: [`Error::Unsupported`] | | | |
//!
//! # Own events
//!
//! Keystrokes sent through [`Injector`] never come back as [`KeyEvent`]s. Windows and macOS
//! label synthetic events, and the monitor skips the ones that carry this crate's label while
//! still reporting input that other tools synthesise, such as on-screen keyboards.
//!
//! X11 has no such label: XRecord reports XTest input exactly like real key presses. Before
//! the injector sends a key press it registers the key code as expected, and the monitor
//! swallows the first matching press it sees within [`SUPPRESSION_WINDOW`]. Matching keeps the
//! order in which keys were sent, so real typing in between is still reported. The trade-off:
//! when the user presses the very key the injector is about to send while it is sending, the
//! press that is swallowed may be the user's and the injected one is reported instead, which
//! leaves the count of reported presses right. Expected presses that never show up expire
//! after the window, so a lost event cannot swallow real input later.
//!
//! # Paste shortcuts
//!
//! Paste sequentially needs to know when the user pastes, so the paste shortcut is reported
//! as [`ResetCause::Paste`] rather than [`ResetCause::Shortcut`]. The V key is found the way
//! each system matches the shortcut to a key:
//!
//! - macOS: Command-V, with or without Shift and Option (paste and match style), but not with
//!   Control. V is the key that types "v" in the current input source, looked up the same way
//!   as for [`Injector::send_paste`], so Dvorak and other layouts work.
//! - Windows: Control-V and Control-Shift-V by virtual key `V`, which is what applications
//!   match their shortcuts against, and Shift-Insert. Control with Alt is AltGr and does not
//!   count.
//! - X11: Control-V, Control-Shift-V and Shift-Insert. V is the key whose first-level symbol in
//!   the active group is `v`; when that group types no Latin letters there (Cyrillic, Greek),
//!   the first group that does decides, as toolkits match shortcuts across groups.
//!
//! Pastes that applications offer elsewhere (menus, the middle mouse button on X11, custom
//! shortcuts) are not reported. The injector's own paste never is, like all its keystrokes:
//! whichever chord it sends, its presses carry the label on macOS and Windows and are
//! announced to the X11 monitor key by key, modifiers included.
//!
//! # Paste and copy chords
//!
//! Applications paste with Control-V and copy with Control-C on Windows and Linux, and with
//! Command-V and Command-C on macOS, but terminals on Windows and Linux cannot: Control-V and
//! Control-C are control characters for the program running in them, and Control-C
//! interrupts it. [`Shortcuts::for_app`] looks the application up in one table of known
//! terminals, by the identifier and name of its [`SourceApp`] and, for a Windows executable
//! path, the file name without its extension, ignoring case:
//!
//! | | Paste | Copy |
//! | --- | --- | --- |
//! | X11: GNOME Terminal, Konsole, xfce4-terminal, Tilix, Terminator, kitty, Alacritty, `WezTerm`, foot, st, Ptyxis, Ghostty and others | Control-Shift-V | Control-Shift-C |
//! | X11: xterm, urxvt | Shift-Insert, which pastes PRIMARY ([`PasteChord::pastes_primary`]) | none |
//! | Windows: Windows Terminal, the console host | Control-V | Control-Insert |
//! | Windows: mintty | Shift-Insert | Control-Insert |
//! | Windows: `PuTTY` | Shift-Insert | none |
//! | Windows: Alacritty, `WezTerm`, Hyper, Tabby | Control-Shift-V | Control-Shift-C |
//! | everything else, and every application on macOS | Control-V (Command-V) | Control-C (Command-C) |
//!
//! A terminal with no copy chord copies by selecting; nothing is sent to read its selection.
//! Terminals embedded in other applications (editors, IDEs) cannot be told apart from their
//! host and get its chords.
//!
//! # Privacy
//!
//! Key events hold what the user typed, passwords included. This module never logs them, and
//! the `Debug` output of a [`KeyEvent`] shows only how many characters it holds. Password
//! fields are skipped where the platform can tell:
//!
//! - macOS: while an application has secure event input enabled (password fields, terminals
//!   with "Secure Keyboard Entry"), the system does not deliver keys to the monitor at all.
//!   The monitor notices the switch and reports [`ResetCause::SecureInput`].
//! - Windows: keys typed into standard edit controls with the `ES_PASSWORD` style are not
//!   reported; the monitor reports [`ResetCause::SecureInput`] instead. Password fields drawn
//!   by browsers or other toolkits cannot be detected from a keyboard hook. Input on the
//!   secure desktop (sign-in, elevation prompts) never reaches the hook.
//! - X11: the protocol has no notion of secure input, so the monitor cannot tell a password
//!   field from any other. Callers should keep typed text in memory only, as briefly as
//!   matching needs, and let users exclude applications such as password managers through
//!   [`frontmost_app`].
//!
//! # Permissions
//!
//! On macOS the monitor needs the Input Monitoring permission and the injector needs
//! Accessibility. Check them with [`permission_granted`], ask with [`request_permission`];
//! without them [`KeyMonitor::start`] and the injector return [`Error::PermissionDenied`].
//! Windows needs no permission, but neither hooks nor `SendInput` reach windows of elevated
//! applications unless Spellbar runs elevated too. X11 needs none.

use std::fmt;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::{Error, Permission, Result};

pub use crate::clipboard::{SourceApp, frontmost_app};
pub use hyper::{HyperKey, HyperOptions, HyperTrigger, QUICK_PRESS_LIMIT, QuickPress, recover};
pub use shortcuts::{CopyChord, PasteChord, Shortcuts};

#[cfg(any(windows, test))]
mod dead_key;
pub mod hyper;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod shortcuts;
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

/// How long an injected key press stays expected on X11, where the monitor cannot tell
/// injected input from real input by itself. The X server reports XTest input within
/// milliseconds; the margin covers a busy system. Windows and macOS label injected input
/// instead and need no window.
pub const SUPPRESSION_WINDOW: Duration = Duration::from_secs(2);

/// Something the user typed, as a keyword matcher needs it.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyEvent {
    /// Text that a key press produced, after the keyboard layout, Shift, AltGr and dead keys
    /// or compose sequences. Usually one character.
    Text(String),
    /// Backspace, which removes the character before the caret.
    Backspace,
    /// Enter or Return, including the one on the keypad.
    Enter,
    /// Tab, with or without Shift.
    Tab,
    /// Escape.
    Escape,
    /// The caret may have moved or the context changed: whatever was typed before no longer
    /// ends at the caret.
    Reset(ResetCause),
}

/// Typed text may hold passwords, so it is never printed: only its length in characters.
impl fmt::Debug for KeyEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => f
                .debug_struct("Text")
                .field("chars", &text.chars().count())
                .finish(),
            Self::Backspace => f.write_str("Backspace"),
            Self::Enter => f.write_str("Enter"),
            Self::Tab => f.write_str("Tab"),
            Self::Escape => f.write_str("Escape"),
            Self::Reset(cause) => f.debug_tuple("Reset").field(cause).finish(),
        }
    }
}

/// Why a [`KeyEvent::Reset`] was reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ResetCause {
    /// A key that produces no text: arrows, Home and End, Page Up and Down, Delete, function
    /// keys, or a dead key sequence that produced nothing.
    Key,
    /// A key pressed while Control, Command, Alt (not AltGr) or Super was held, other than
    /// the paste shortcut.
    Shortcut,
    /// The platform's paste shortcut, which puts the clipboard at the caret: Command-V on
    /// macOS; Control-V, Control-Shift-V (terminals) and Shift-Insert on Windows and Linux.
    /// Reported instead of [`ResetCause::Shortcut`], so that paste sequentially can put the
    /// next clip on the clipboard. See [paste shortcuts](crate::keyboard#paste-shortcuts)
    /// for how the V key is found.
    Paste,
    /// A mouse button was pressed.
    Click,
    /// Another window or application came to the front.
    Focus,
    /// Typing went into a password field, whose keys are not reported.
    SecureInput,
}

/// What a pressed key is, before held modifiers are taken into account. Each backend maps its
/// native events to this and [`classify`] turns it into a [`KeyEvent`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "no backend on this platform")
)]
enum Key {
    /// The key produced this text.
    Text(String),
    Backspace,
    Enter,
    Tab,
    Escape,
    /// Any other key that does something. Backends leave out modifier and lock keys, which
    /// do nothing on their own.
    Other,
}

/// What the modifiers held with a key press make of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "no backend on this platform")
)]
enum Chord {
    /// No modifier that turns keys into shortcuts: the key types or edits.
    Plain,
    /// A shortcut other than paste. AltGr and Option, which select characters, do not make
    /// shortcuts.
    Shortcut,
    /// The paste shortcut.
    Paste,
}

/// The event a key press becomes.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "no backend on this platform")
)]
fn classify(key: Key, chord: Chord) -> KeyEvent {
    match key {
        _ if chord == Chord::Paste => KeyEvent::Reset(ResetCause::Paste),
        _ if chord == Chord::Shortcut => KeyEvent::Reset(ResetCause::Shortcut),
        Key::Text(text) if !text.is_empty() && !text.chars().any(char::is_control) => {
            KeyEvent::Text(text)
        }
        Key::Text(_) | Key::Other => KeyEvent::Reset(ResetCause::Key),
        Key::Backspace => KeyEvent::Backspace,
        Key::Enter => KeyEvent::Enter,
        Key::Tab => KeyEvent::Tab,
        Key::Escape => KeyEvent::Escape,
    }
}

/// The modifiers held with a key press on Windows and Linux, as far as shortcuts go.
#[cfg(any(windows, target_os = "linux", test))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Modifiers {
    /// Control, without Alt: Control and Alt together are AltGr on Windows.
    control: bool,
    shift: bool,
    /// Alt (not AltGr), Super or the Windows key, Meta or Hyper.
    other: bool,
}

/// The keys that take part in the paste shortcuts of Windows and Linux.
#[cfg(any(windows, target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PasteKey {
    V,
    Insert,
    /// Any other key.
    Other,
}

/// What `modifiers` make of `key` on Windows and Linux. Paste is Control-V, Control-Shift-V,
/// which terminals use because Control-V reaches the program running in them, and
/// Shift-Insert.
#[cfg(any(windows, target_os = "linux", test))]
fn pc_chord(key: PasteKey, modifiers: Modifiers) -> Chord {
    let Modifiers {
        control,
        shift,
        other,
    } = modifiers;
    let paste = match key {
        PasteKey::V => control && !other,
        PasteKey::Insert => shift && !control && !other,
        PasteKey::Other => false,
    };
    if paste {
        Chord::Paste
    } else if control || other {
        Chord::Shortcut
    } else {
        Chord::Plain
    }
}

/// Watches the keyboard and mouse system-wide until dropped.
pub struct KeyMonitor {
    backend: Option<sys::Monitor>,
    dispatcher: Option<JoinHandle<()>>,
}

impl fmt::Debug for KeyMonitor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyMonitor").finish_non_exhaustive()
    }
}

impl KeyMonitor {
    /// Starts watching and calls `on_event` for every [`KeyEvent`], in order, on a thread of
    /// its own. The platform's input thread only queues events, so a slow callback never
    /// delays the user's typing.
    ///
    /// Fails with [`Error::PermissionDenied`] on macOS without Input Monitoring, and with
    /// [`Error::Unsupported`] on Wayland and platforms without a backend.
    pub fn start(mut on_event: impl FnMut(KeyEvent) + Send + 'static) -> Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let backend = sys::Monitor::start(sender)?;
        let dispatcher = std::thread::Builder::new()
            .name("key-monitor-events".into())
            .spawn(move || {
                for event in receiver {
                    on_event(event);
                }
            })
            .map_err(|err| Error::os("start the key monitor", err))?;
        Ok(Self {
            backend: Some(backend),
            dispatcher: Some(dispatcher),
        })
    }
}

impl Drop for KeyMonitor {
    fn drop(&mut self) {
        // Stopping the backend drops its sender, which ends the dispatcher's loop once the
        // events already queued are delivered.
        drop(self.backend.take());
        if let Some(dispatcher) = self.dispatcher.take()
            && dispatcher.join().is_err()
        {
            log::warn!("a key monitor callback panicked");
        }
    }
}

/// Sends keystrokes to the application in front, labelled so that a [`KeyMonitor`] does not
/// report them as typing.
///
/// Each method sends its keystrokes back to back and returns once the system has taken them.
/// Only Windows takes them atomically; elsewhere a key the user presses at the same moment
/// can land between them.
pub struct Injector {
    inner: sys::Injector,
}

impl fmt::Debug for Injector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Injector").finish_non_exhaustive()
    }
}

impl Injector {
    /// Prepares to send keystrokes: connects to the display server on X11.
    ///
    /// Fails with [`Error::Unsupported`] on Wayland and platforms without a backend.
    pub fn new() -> Result<Self> {
        Ok(Self {
            inner: sys::Injector::new()?,
        })
    }

    /// Presses Backspace `count` times, to remove a typed keyword.
    pub fn send_backspaces(&self, count: usize) -> Result<()> {
        if count == 0 {
            return Ok(());
        }
        self.inner.send_backspaces(count)
    }

    /// Presses the left arrow `count` times, to move the caret back into pasted text.
    pub fn send_left(&self, count: usize) -> Result<()> {
        if count == 0 {
            return Ok(());
        }
        self.inner.send_left(count)
    }

    /// Presses `chord` to paste. Pick the chord for the application in front with
    /// [`Shortcuts::for_frontmost_app`]: terminals paste with other chords than Control-V.
    pub fn send_paste(&self, chord: PasteChord) -> Result<()> {
        self.inner.send_chord(chord.keys())
    }

    /// Presses `chord` to copy. Used to read the selection of applications that do not
    /// expose it otherwise, see [`crate::selection`]. Pick the chord for the application in
    /// front with [`Shortcuts::for_frontmost_app`]: terminals on Windows and Linux take
    /// Control-C as an interrupt for the program running in them when nothing is selected,
    /// and some have no copy chord at all.
    pub fn send_copy(&self, chord: CopyChord) -> Result<()> {
        self.inner.send_chord(chord.keys())
    }
}

/// Whether the user has granted `permission`. Always true outside macOS.
pub fn permission_granted(permission: Permission) -> bool {
    crate::permissions::granted(permission)
}

/// Asks the user for `permission` and tells whether it is granted now. On macOS the system
/// shows its prompt once; after that the user can only change the setting in System Settings
/// (see [`Permission::settings_url`]), and a grant may only take effect after a restart of
/// the app. Always true outside macOS.
pub fn request_permission(permission: Permission) -> bool {
    crate::permissions::request(permission)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_become_events() {
        assert_eq!(
            classify(Key::Text("é".into()), Chord::Plain),
            KeyEvent::Text("é".into())
        );
        assert_eq!(classify(Key::Backspace, Chord::Plain), KeyEvent::Backspace);
        assert_eq!(classify(Key::Enter, Chord::Plain), KeyEvent::Enter);
        assert_eq!(classify(Key::Tab, Chord::Plain), KeyEvent::Tab);
        assert_eq!(classify(Key::Escape, Chord::Plain), KeyEvent::Escape);
        assert_eq!(
            classify(Key::Other, Chord::Plain),
            KeyEvent::Reset(ResetCause::Key)
        );
    }

    #[test]
    fn keys_pressed_with_shortcut_modifiers_reset() {
        for key in [
            Key::Text("c".into()),
            Key::Backspace,
            Key::Enter,
            Key::Other,
        ] {
            assert_eq!(
                classify(key.clone(), Chord::Shortcut),
                KeyEvent::Reset(ResetCause::Shortcut)
            );
            assert_eq!(
                classify(key, Chord::Paste),
                KeyEvent::Reset(ResetCause::Paste)
            );
        }
    }

    #[test]
    fn paste_shortcuts_on_windows_and_linux() {
        let held = |control, shift, other| Modifiers {
            control,
            shift,
            other,
        };
        let none = Modifiers::default();
        // Control-V, also with Shift as in terminals, and Shift-Insert paste.
        assert_eq!(
            pc_chord(PasteKey::V, held(true, false, false)),
            Chord::Paste
        );
        assert_eq!(pc_chord(PasteKey::V, held(true, true, false)), Chord::Paste);
        assert_eq!(
            pc_chord(PasteKey::Insert, held(false, true, false)),
            Chord::Paste
        );
        // Other modifiers make other shortcuts.
        assert_eq!(
            pc_chord(PasteKey::V, held(true, false, true)),
            Chord::Shortcut
        );
        assert_eq!(
            pc_chord(PasteKey::V, held(false, false, true)),
            Chord::Shortcut
        );
        assert_eq!(
            pc_chord(PasteKey::Insert, held(true, false, false)),
            Chord::Shortcut
        );
        assert_eq!(
            pc_chord(PasteKey::Insert, held(false, true, true)),
            Chord::Shortcut
        );
        assert_eq!(
            pc_chord(PasteKey::Other, held(true, false, false)),
            Chord::Shortcut
        );
        // Without a shortcut modifier the keys type or move as usual.
        assert_eq!(pc_chord(PasteKey::V, none), Chord::Plain);
        assert_eq!(
            pc_chord(PasteKey::V, held(false, true, false)),
            Chord::Plain
        );
        assert_eq!(pc_chord(PasteKey::Insert, none), Chord::Plain);
        assert_eq!(
            pc_chord(PasteKey::Other, held(false, true, false)),
            Chord::Plain
        );
    }

    #[test]
    fn control_characters_are_not_text() {
        for text in ["", "\u{8}", "\r", "\u{1b}", "\u{7f}", "a\u{0}"] {
            assert_eq!(
                classify(Key::Text(text.into()), Chord::Plain),
                KeyEvent::Reset(ResetCause::Key),
                "{text:?}"
            );
        }
    }

    #[test]
    fn handles_can_be_shared_between_threads() {
        fn shareable<T: Send + Sync>() {}
        shareable::<KeyMonitor>();
        shareable::<Injector>();
    }

    #[test]
    fn debug_output_never_shows_typed_text() {
        let debug = format!("{:?}", KeyEvent::Text("hunter2".into()));
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(debug.contains('7'), "{debug}");
    }
}
