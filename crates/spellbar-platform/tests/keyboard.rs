//! The keyboard monitor and injector against a real X server. Ignored by default; run under
//! Xvfb with `DISPLAY=:79 cargo test -p spellbar-platform --test keyboard -- --ignored`.
//!
//! Typing comes from a separate X connection through XTest, like a user or another tool:
//! nothing marks it as the crate's own.

#![cfg(target_os = "linux")]

use std::sync::mpsc::{self, Receiver};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use spellbar_platform::keyboard::{
    CopyChord, Injector, KeyEvent, KeyMonitor, PasteChord, ResetCause,
};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{self, ConnectionExt as _, Window};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use xkeysym::key;

/// The keyboard is global: tests that use it take turns.
fn exclusive() -> MutexGuard<'static, ()> {
    static KEYBOARD: Mutex<()> = Mutex::new(());
    KEYBOARD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sends input through XTest on a connection of its own.
struct Typist {
    conn: RustConnection,
    root: Window,
    min_keycode: u8,
    per_keycode: usize,
    keysyms: Vec<u32>,
}

impl Typist {
    fn connect() -> Self {
        let (conn, screen) = x11rb::connect(None).expect("an X display");
        let root = conn.setup().roots[screen].root;
        let min_keycode = conn.setup().min_keycode;
        let count = conn.setup().max_keycode - min_keycode + 1;
        let mapping = conn
            .get_keyboard_mapping(min_keycode, count)
            .expect("request")
            .reply()
            .expect("keyboard mapping");
        Self {
            conn,
            root,
            min_keycode,
            per_keycode: usize::from(mapping.keysyms_per_keycode),
            keysyms: mapping.keysyms,
        }
    }

    /// The key whose first symbol is `keysym`.
    fn keycode(&self, keysym: u32) -> u8 {
        let index = self
            .keysyms
            .chunks(self.per_keycode)
            .position(|syms| syms.first() == Some(&keysym))
            .expect("a key for the symbol");
        self.min_keycode + u8::try_from(index).expect("a key code")
    }

    fn fake(&self, kind: u8, detail: u8) {
        self.conn
            .xtest_fake_input(kind, detail, x11rb::CURRENT_TIME, self.root, 0, 0, 0)
            .expect("fake input");
    }

    /// Presses the keys in order, then releases them in reverse.
    fn chord(&self, keysyms: &[u32]) {
        let keycodes: Vec<u8> = keysyms.iter().map(|&sym| self.keycode(sym)).collect();
        for &keycode in &keycodes {
            self.fake(xproto::KEY_PRESS_EVENT, keycode);
        }
        for &keycode in keycodes.iter().rev() {
            self.fake(xproto::KEY_RELEASE_EVENT, keycode);
        }
        self.conn.sync().expect("sync");
    }

    fn click(&self, button: u8) {
        self.fake(xproto::BUTTON_PRESS_EVENT, button);
        self.fake(xproto::BUTTON_RELEASE_EVENT, button);
        self.conn.sync().expect("sync");
    }
}

fn monitor() -> (KeyMonitor, Receiver<KeyEvent>) {
    let (sender, receiver) = mpsc::channel();
    let monitor = KeyMonitor::start(move |event| {
        let _ = sender.send(event);
    })
    .expect("key monitor");
    (monitor, receiver)
}

fn next(events: &Receiver<KeyEvent>) -> KeyEvent {
    events
        .recv_timeout(Duration::from_secs(5))
        .expect("a key event")
}

fn text(text: &str) -> KeyEvent {
    KeyEvent::Text(text.into())
}

#[test]
#[ignore = "needs an X display"]
fn typing_is_reported() {
    let _turn = exclusive();
    let (_monitor, events) = monitor();
    let typist = Typist::connect();

    typist.chord(&[key::h]);
    assert_eq!(next(&events), text("h"));
    typist.chord(&[key::Shift_L, key::i]);
    assert_eq!(next(&events), text("I"));
    typist.chord(&[key::semicolon]);
    assert_eq!(next(&events), text(";"));
    typist.chord(&[key::BackSpace]);
    assert_eq!(next(&events), KeyEvent::Backspace);
    typist.chord(&[key::Return]);
    assert_eq!(next(&events), KeyEvent::Enter);
    typist.chord(&[key::Tab]);
    assert_eq!(next(&events), KeyEvent::Tab);
    typist.chord(&[key::Escape]);
    assert_eq!(next(&events), KeyEvent::Escape);
    typist.chord(&[key::Left]);
    assert_eq!(next(&events), KeyEvent::Reset(ResetCause::Key));
    typist.chord(&[key::Control_L, key::c]);
    assert_eq!(next(&events), KeyEvent::Reset(ResetCause::Shortcut));
    typist.chord(&[key::Control_L, key::v]);
    assert_eq!(next(&events), KeyEvent::Reset(ResetCause::Paste));
    typist.chord(&[key::Control_L, key::Shift_L, key::v]);
    assert_eq!(next(&events), KeyEvent::Reset(ResetCause::Paste));
    typist.chord(&[key::Shift_L, key::Insert]);
    assert_eq!(next(&events), KeyEvent::Reset(ResetCause::Paste));
    typist.chord(&[key::Control_L, key::Alt_L, key::v]);
    assert_eq!(next(&events), KeyEvent::Reset(ResetCause::Shortcut));
    typist.click(1);
    assert_eq!(next(&events), KeyEvent::Reset(ResetCause::Click));

    // Modifiers alone and the scroll wheel report nothing.
    typist.chord(&[key::Shift_L]);
    typist.click(4);
    typist.chord(&[key::z]);
    assert_eq!(next(&events), text("z"));
}

#[test]
#[ignore = "needs an X display"]
fn own_keystrokes_are_not_reported() {
    let _turn = exclusive();
    let (_monitor, events) = monitor();
    let typist = Typist::connect();
    let injector = Injector::new().expect("injector");

    typist.chord(&[key::a]);
    assert_eq!(next(&events), text("a"));
    injector.send_backspaces(3).expect("backspaces");
    injector.send_left(2).expect("left arrows");
    for chord in [
        PasteChord::ControlV,
        PasteChord::ControlShiftV,
        PasteChord::ShiftInsert,
    ] {
        injector.send_paste(chord).expect("paste chord");
    }
    for chord in [
        CopyChord::ControlC,
        CopyChord::ControlShiftC,
        CopyChord::ControlInsert,
    ] {
        injector.send_copy(chord).expect("copy chord");
    }
    typist.chord(&[key::b]);
    // Nothing the injector sent comes before the next real key.
    assert_eq!(next(&events), text("b"));
}

#[test]
#[ignore = "needs an X display"]
fn monitors_stop_when_dropped() {
    let _turn = exclusive();
    let (monitor, events) = monitor();
    let typist = Typist::connect();
    typist.chord(&[key::x]);
    assert_eq!(next(&events), text("x"));
    drop(monitor);
    // The callback, and with it the sender, is gone.
    assert_eq!(
        events.recv_timeout(Duration::from_secs(1)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
}
