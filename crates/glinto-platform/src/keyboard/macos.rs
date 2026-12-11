//! macOS: a listen-only event tap on a run loop thread, and keyboard events posted from an
//! event source whose user data marks them as ours.
//!
//! The text of a key press is the Unicode string the system attached to the event, which
//! follows the current input source, Shift and Option. Dead keys are composed inside the
//! receiving application, so the tap sees an accent and the following letter as separate
//! presses.

use std::cell::{Cell, OnceCell};
use std::ffi::{c_ulong, c_void};
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use objc2_core_foundation::{
    CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventMask, CGEventSource, CGEventSourceStateID,
    CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
    CGKeyCode, CGPreflightListenEventAccess, CGPreflightPostEventAccess,
    CGRequestListenEventAccess, CGRequestPostEventAccess,
};

use super::shortcuts::{Key as ChordKey, Keys, Modifier};
use super::{Chord, Key, KeyEvent, ResetCause, classify};
use crate::{Error, Permission, Result};

/// The user data of events this crate posts.
const OWN_EVENT: i64 = 0x0047_4c49_4e54;

/// How often the run loop thread checks for a stop request and for secure input.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Virtual key codes of the ANSI keyboard (`kVK_*` in Carbon's `Events.h`).
mod vk {
    pub(super) const ANSI_C: u16 = 0x08;
    pub(super) const ANSI_V: u16 = 0x09;
    pub(super) const RETURN: u16 = 0x24;
    pub(super) const TAB: u16 = 0x30;
    pub(super) const DELETE: u16 = 0x33;
    pub(super) const ESCAPE: u16 = 0x35;
    pub(super) const COMMAND: u16 = 0x37;
    pub(super) const SHIFT: u16 = 0x38;
    pub(super) const CONTROL: u16 = 0x3b;
    pub(super) const KEYPAD_ENTER: u16 = 0x4c;
    pub(super) const HELP: u16 = 0x72;
    pub(super) const LEFT_ARROW: u16 = 0x7b;
    /// Key codes up to here are keys of a physical keyboard.
    pub(super) const LAST: u16 = 0x7f;
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    /// Whether some application has secure event input enabled, which keeps key events
    /// from event taps. Returns a `Boolean`.
    safe fn IsSecureEventInputEnabled() -> u8;
}

/// Runs an event tap on its own run loop thread until dropped.
pub(super) struct Monitor {
    stop: Arc<AtomicBool>,
    run_loop: RunLoop,
    thread: Option<JoinHandle<()>>,
}

/// The tap thread's run loop, kept to wake it up for stopping.
struct RunLoop(CFRetained<CFRunLoop>);

// SAFETY: the handle is only used to call `CFRunLoopStop`, which Core Foundation documents as
// callable from any thread.
unsafe impl Send for RunLoop {}
// SAFETY: as above; a shared reference allows nothing else.
unsafe impl Sync for RunLoop {}

impl Monitor {
    pub(super) fn start(events: Sender<KeyEvent>) -> Result<Self> {
        if !CGPreflightListenEventAccess() {
            return Err(Error::PermissionDenied(Permission::InputMonitoring));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("key-monitor".into())
            .spawn(move || run_tap(events, &stopped, &ready))
            .map_err(|err| Error::os("start the key monitor", err))?;
        match started.recv() {
            Ok(Ok(run_loop)) => Ok(Self {
                stop,
                run_loop,
                thread: Some(thread),
            }),
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                Err(Error::os("start the key monitor", "the tap thread ended"))
            }
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.run_loop.0.stop();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::warn!("the key monitor panicked");
        }
    }
}

/// Creates the tap, reports the run loop through `ready` and runs it until `stop` is set.
fn run_tap(events: Sender<KeyEvent>, stop: &AtomicBool, ready: &Sender<Result<RunLoop>>) {
    let state = Box::new(TapState {
        events,
        tap: OnceCell::new(),
        target: Cell::new(0),
    });
    let mask: CGEventMask = [
        CGEventType::KeyDown,
        CGEventType::LeftMouseDown,
        CGEventType::RightMouseDown,
        CGEventType::OtherMouseDown,
    ]
    .iter()
    .fold(0, |mask, kind| mask | 1 << kind.0);
    let user_info: *const TapState = &raw const *state;
    // SAFETY: `tap_callback` matches the callback type, and `user_info` points to `state`,
    // which outlives the tap: the tap is invalidated below, before `state` is dropped.
    let tap = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            mask,
            Some(tap_callback),
            user_info.cast_mut().cast::<c_void>(),
        )
    };
    let Some(tap) = tap else {
        // Creating a tap fails when the process may not observe input.
        let _ = ready.send(Err(Error::PermissionDenied(Permission::InputMonitoring)));
        return;
    };
    let (Some(source), Some(run_loop)) = (
        CFMachPort::new_run_loop_source(None, Some(&tap), 0),
        CFRunLoop::current(),
    ) else {
        tap.invalidate();
        let _ = ready.send(Err(Error::os(
            "CFRunLoop",
            "could not schedule the event tap",
        )));
        return;
    };
    // SAFETY: reading constants that Core Foundation initialises before any code runs.
    let (common_modes, default_mode) = unsafe { (kCFRunLoopCommonModes, kCFRunLoopDefaultMode) };
    run_loop.add_source(Some(&source), common_modes);
    let _ = state.tap.set(tap.clone());
    CGEvent::tap_enable(&tap, true);
    if ready.send(Ok(RunLoop(run_loop.clone()))).is_err() {
        return;
    }
    let mut secure = false;
    while !stop.load(Ordering::Acquire) {
        CFRunLoop::run_in_mode(default_mode, POLL_INTERVAL.as_secs_f64(), false);
        // While secure input is on the tap gets no keys at all: report it once, so that
        // typing before and after a password field is not joined together.
        let now_secure = IsSecureEventInputEnabled() != 0;
        if now_secure && !secure {
            state.send(KeyEvent::Reset(ResetCause::SecureInput));
        }
        secure = now_secure;
    }
    CGEvent::tap_enable(&tap, false);
    run_loop.remove_source(Some(&source), common_modes);
    tap.invalidate();
}

/// What the tap callback works with. Lives on the tap thread.
struct TapState {
    events: Sender<KeyEvent>,
    /// The tap itself, to enable it again when the system disables it.
    tap: OnceCell<CFRetained<CFMachPort>>,
    /// The process that received the last key press.
    target: Cell<i64>,
}

impl TapState {
    fn handle(&self, kind: CGEventType, event: &CGEvent) {
        match kind {
            CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                if let Some(tap) = self.tap.get() {
                    CGEvent::tap_enable(tap, true);
                }
            }
            CGEventType::KeyDown => self.key_down(event),
            CGEventType::LeftMouseDown
            | CGEventType::RightMouseDown
            | CGEventType::OtherMouseDown => {
                self.send(KeyEvent::Reset(ResetCause::Click));
            }
            _ => {}
        }
    }

    fn key_down(&self, event: &CGEvent) {
        let event = Some(event);
        if CGEvent::integer_value_field(event, CGEventField::EventSourceUserData) == OWN_EVENT {
            return;
        }
        let target = CGEvent::integer_value_field(event, CGEventField::EventTargetUnixProcessID);
        if target != 0 {
            let previous = self.target.replace(target);
            if previous != 0 && previous != target {
                self.send(KeyEvent::Reset(ResetCause::Focus));
            }
        }
        let keycode = CGEvent::integer_value_field(event, CGEventField::KeyboardEventKeycode);
        let keycode = u16::try_from(keycode).unwrap_or(u16::MAX);
        let key = key_for(keycode, &unicode_string(event));
        let flags = CGEvent::flags(event);
        let command = flags.contains(CGEventFlags::MaskCommand);
        let control = flags.contains(CGEventFlags::MaskControl);
        // Option selects characters, but Option-Backspace deletes a whole word.
        let chord = if command && !control && is_v_key(keycode) {
            // Shift and Option paste and match style.
            Chord::Paste
        } else if command
            || control
            || (flags.contains(CGEventFlags::MaskAlternate) && key == Key::Backspace)
        {
            Chord::Shortcut
        } else {
            Chord::Plain
        };
        self.send(classify(key, chord));
    }

    fn send(&self, event: KeyEvent) {
        // The receiver is gone only while the monitor is being dropped.
        let _ = self.events.send(event);
    }
}

/// Called by the system on the tap thread for every event the tap listens to.
unsafe extern "C-unwind" fn tap_callback(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: `user_info` is the `TapState` that `run_tap` keeps alive while the tap exists,
    // and the system passes an event that is valid for the duration of the call.
    let (state, event_ref) = unsafe { (&*user_info.cast::<TapState>(), event.as_ref()) };
    state.handle(kind, event_ref);
    event.as_ptr()
}

/// What a key is, from its virtual key code and the text the system attached to it.
fn key_for(keycode: u16, text: &str) -> Key {
    match keycode {
        vk::DELETE => Key::Backspace,
        vk::RETURN | vk::KEYPAD_ENTER => Key::Enter,
        vk::TAB => Key::Tab,
        vk::ESCAPE => Key::Escape,
        // Arrows, function keys, Home, End and the like carry characters from the private
        // use area that AppKit reserves for them.
        _ if text.chars().any(|c| ('\u{F700}'..='\u{F8FF}').contains(&c)) => Key::Other,
        _ => Key::Text(text.to_owned()),
    }
}

/// The Unicode string attached to a keyboard event.
fn unicode_string(event: Option<&CGEvent>) -> String {
    let mut buffer = [0u16; 8];
    let mut length: c_ulong = 0;
    // SAFETY: the buffer and length outlive the call, which writes at most `buffer.len()`
    // UTF-16 units.
    unsafe {
        CGEvent::keyboard_get_unicode_string(
            event,
            buffer.len() as c_ulong,
            &raw mut length,
            buffer.as_mut_ptr(),
        );
    }
    let length = usize::try_from(length).map_or(0, |length| length.min(buffer.len()));
    String::from_utf16_lossy(&buffer[..length])
}

/// Posts keyboard events from an event source labelled as ours.
pub(super) struct Injector;

#[allow(
    clippy::unnecessary_wraps,
    clippy::unused_self,
    reason = "the same interface on every platform"
)]
impl Injector {
    pub(super) fn new() -> Result<Self> {
        Ok(Self)
    }

    pub(super) fn send_backspaces(&self, count: usize) -> Result<()> {
        let source = own_source()?;
        for _ in 0..count {
            post(&source, vk::DELETE, CGEventFlags::empty())?;
        }
        Ok(())
    }

    pub(super) fn send_left(&self, count: usize) -> Result<()> {
        let source = own_source()?;
        // Arrow keys carry these flags when typed on a keyboard.
        let flags = CGEventFlags::MaskSecondaryFn | CGEventFlags::MaskNumericPad;
        for _ in 0..count {
            post(&source, vk::LEFT_ARROW, flags)?;
        }
        Ok(())
    }

    pub(super) fn send_chord(&self, keys: Keys) -> Result<()> {
        let source = own_source()?;
        let modifiers: Vec<(CGKeyCode, CGEventFlags)> = keys
            .modifiers
            .iter()
            .map(|&modifier| match modifier {
                Modifier::Control => (vk::CONTROL, CGEventFlags::MaskControl),
                Modifier::Shift => (vk::SHIFT, CGEventFlags::MaskShift),
                Modifier::Command => (vk::COMMAND, CGEventFlags::MaskCommand),
            })
            .collect();
        // Shortcuts follow the characters, not the key positions; where no key types the
        // letter (non-Latin input sources), shortcuts use the ANSI positions.
        let key = match keys.key {
            ChordKey::V => keycode_for(Some(&source), "v", vk::ANSI_V).unwrap_or(vk::ANSI_V),
            ChordKey::C => keycode_for(Some(&source), "c", vk::ANSI_C).unwrap_or(vk::ANSI_C),
            // Insert sits where Mac keyboards have Help.
            ChordKey::Insert => vk::HELP,
        };
        let mut flags = CGEventFlags::empty();
        let mut result = Ok(());
        let mut held = 0;
        for &(keycode, flag) in &modifiers {
            flags |= flag;
            result = key_event(&source, keycode, true, flags);
            if result.is_err() {
                break;
            }
            held += 1;
        }
        if result.is_ok() {
            result = post(&source, key, flags);
        }
        // Always release the modifiers that were pressed, even if a key failed, so that
        // none sticks.
        for &(keycode, flag) in modifiers[..held].iter().rev() {
            flags.remove(flag);
            result = result.and(key_event(&source, keycode, false, flags));
        }
        result
    }
}

/// An event source with private state, whose events carry [`OWN_EVENT`].
fn own_source() -> Result<CFRetained<CGEventSource>> {
    if !CGPreflightPostEventAccess() {
        return Err(Error::PermissionDenied(Permission::Accessibility));
    }
    let source = CGEventSource::new(CGEventSourceStateID::Private)
        .ok_or_else(|| Error::os("CGEventSourceCreate", "no event source"))?;
    CGEventSource::set_user_data(Some(&source), OWN_EVENT);
    Ok(source)
}

/// Presses and releases a key.
fn post(source: &CGEventSource, keycode: CGKeyCode, flags: CGEventFlags) -> Result<()> {
    key_event(source, keycode, true, flags)?;
    key_event(source, keycode, false, flags)
}

fn key_event(
    source: &CGEventSource,
    keycode: CGKeyCode,
    down: bool,
    flags: CGEventFlags,
) -> Result<()> {
    let event = CGEvent::new_keyboard_event(Some(source), keycode, down)
        .ok_or_else(|| Error::os("CGEventCreateKeyboardEvent", "no event"))?;
    CGEvent::set_flags(Some(&event), flags);
    CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&event));
    Ok(())
}

/// The key that types `text` in the current input source, found by asking the system what
/// each key would type, starting with the likely key `first`. Shortcuts follow the
/// characters, not the key positions, so Command-V must use the key that types "v" (another
/// key on Dvorak, for example).
fn keycode_for(source: Option<&CGEventSource>, text: &str, first: CGKeyCode) -> Option<CGKeyCode> {
    std::iter::once(first).chain(0..=vk::LAST).find(|&keycode| {
        CGEvent::new_keyboard_event(source, keycode, true)
            .is_some_and(|event| unicode_string(Some(&event)) == text)
    })
}

/// Whether `keycode` is the key that Command-V uses: the one that types "v" in the current
/// input source, or the ANSI V key where no key does (non-Latin input sources). Looked up
/// on every press with Command held, so that a switch of the input source is followed.
fn is_v_key(keycode: CGKeyCode) -> bool {
    keycode == keycode_for(None, "v", vk::ANSI_V).unwrap_or(vk::ANSI_V)
}

pub(super) fn permission_granted(permission: Permission) -> bool {
    match permission {
        Permission::InputMonitoring => CGPreflightListenEventAccess(),
        Permission::Accessibility => CGPreflightPostEventAccess(),
    }
}

pub(super) fn request_permission(permission: Permission) -> bool {
    match permission {
        Permission::InputMonitoring => CGRequestListenEventAccess(),
        Permission::Accessibility => CGRequestPostEventAccess(),
    }
}
