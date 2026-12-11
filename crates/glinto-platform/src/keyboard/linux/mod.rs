//! Linux on X11: key and button presses recorded with XRecord, translated with the server's
//! XKB keymap and the locale's compose table, and keystrokes sent with XTest.
//!
//! XRecord reports input to every application, but only through the X server: in a Wayland
//! session it would see only what goes to X applications through Xwayland, so the backend
//! refuses to run there instead of missing most typing.

mod keymap;
mod suppress;
mod translate;

use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use x11rb::connection::{Connection, RequestConnection as _};
use x11rb::protocol::Event;
use x11rb::protocol::record::{self, ConnectionExt as _};
use x11rb::protocol::xkb::{self, ConnectionExt as _, EventType, MapPart, SelectEventsAux};
use x11rb::protocol::xproto::{
    self, Atom, AtomEnum, ButtonPressEvent, ChangeWindowAttributesAux, ConnectionExt as _,
    EventMask, KeyPressEvent, Window,
};
use x11rb::protocol::xtest::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::x11_utils::TryParse as _;
use xkeysym::Keysym;

use self::keymap::Keymap;
use self::translate::Translator;
use super::shortcuts::{Key as ChordKey, Keys, Modifier};
use super::{KeyEvent, ResetCause};
use crate::{Error, Permission, Result};

/// How long the X server gets to start recording.
const START_TIMEOUT: Duration = Duration::from_secs(5);

/// Categories of XRecord replies (the protocol's `RecordFromServer` and `StartOfData`).
const FROM_SERVER: u8 = 0;
const START_OF_DATA: u8 = 4;

/// Buttons 4 to 7 are the scroll wheel, which does not move the caret.
const SCROLL_BUTTONS: std::ops::RangeInclusive<u8> = 4..=7;

/// Records key and button presses until dropped.
pub(super) struct Monitor {
    control: Arc<RustConnection>,
    context: record::Context,
    thread: Option<JoinHandle<()>>,
}

impl Monitor {
    pub(super) fn start(events: Sender<KeyEvent>) -> Result<Self> {
        let (control, root) = connect()?;
        let version = control
            .extension_information(record::X11_EXTENSION_NAME)
            .map_err(|err| x11("query the RECORD extension", err))?;
        if version.is_none() {
            return Err(Error::unsupported(
                "watching the keyboard: the X server lacks the RECORD extension",
            ));
        }
        control
            .record_query_version(1, 13)
            .map_err(|err| x11("query the RECORD extension", err))?
            .reply()
            .map_err(|err| x11("query the RECORD extension", err))?;
        let keymap = Keymap::load(&control)?;
        let parts = MapPart::KEY_TYPES | MapPart::KEY_SYMS | MapPart::MODIFIER_MAP;
        control
            .xkb_select_events(
                xkb::ID::USE_CORE_KBD.into(),
                EventType::from(0u16),
                EventType::NEW_KEYBOARD_NOTIFY | EventType::MAP_NOTIFY,
                parts,
                parts,
                &SelectEventsAux::new(),
            )
            .map_err(|err| x11("watch the keyboard map", err))?;
        control
            .change_window_attributes(
                root,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
            )
            .map_err(|err| x11("watch the active window", err))?;
        let active_window = intern(&control, b"_NET_ACTIVE_WINDOW")?;

        let context = control
            .generate_id()
            .map_err(|err| x11("create a recording context", err))?;
        let empty = record::Range8 { first: 0, last: 0 };
        let empty_ext = record::ExtRange {
            major: empty,
            minor: record::Range16 { first: 0, last: 0 },
        };
        let range = record::Range {
            core_requests: empty,
            core_replies: empty,
            ext_requests: empty_ext,
            ext_replies: empty_ext,
            delivered_events: empty,
            device_events: record::Range8 {
                first: xproto::KEY_PRESS_EVENT,
                last: xproto::BUTTON_PRESS_EVENT,
            },
            errors: empty,
            client_started: false,
            client_died: false,
        };
        control
            .record_create_context(context, 0, &[record::CS::ALL_CLIENTS.into()], &[range])
            .map_err(|err| x11("create a recording context", err))?
            .check()
            .map_err(|err| x11("create a recording context", err))?;
        let control = Arc::new(control);

        // Recording takes over a connection: replies stream in until it is disabled.
        let (data, _) =
            x11rb::connect(None).map_err(|err| x11("open a recording connection", err))?;
        let watched = Arc::clone(&control);
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("key-monitor".into())
            .spawn(move || {
                // The compose state cannot move between threads: build the translator here.
                let mut watch = Watch {
                    control: watched,
                    root,
                    active_window,
                    active: None,
                    translator: Translator::new(keymap),
                    events,
                };
                watch.active = watch.active_window();
                record(&data, context, &mut watch, &ready);
            })
            .map_err(|err| Error::os("start the key monitor", err))?;
        let monitor = Self {
            control,
            context,
            thread: Some(thread),
        };
        match started.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok(monitor),
            Ok(Err(err)) => Err(err),
            Err(_) => Err(Error::os("XRecord", "recording did not start")),
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // Disabling the context makes the server end the reply stream, which ends the thread.
        let _ = self.control.record_disable_context(self.context);
        let _ = self.control.flush();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::warn!("the key monitor panicked");
        }
        let _ = self.control.record_free_context(self.context);
        let _ = self.control.flush();
    }
}

/// Streams recorded input from `data` until the context is disabled or the connection fails.
fn record(
    data: &RustConnection,
    context: record::Context,
    watch: &mut Watch,
    ready: &Sender<Result<()>>,
) {
    let replies = match data.record_enable_context(context) {
        Ok(replies) => replies,
        Err(err) => {
            let _ = ready.send(Err(x11("start recording", err)));
            return;
        }
    };
    for reply in replies {
        let reply = match reply {
            Ok(reply) => reply,
            Err(err) => {
                let err = x11("record input", err);
                log::warn!("the key monitor stopped: {err}");
                let _ = ready.send(Err(err));
                return;
            }
        };
        match reply.category {
            START_OF_DATA => {
                let _ = ready.send(Ok(()));
            }
            FROM_SERVER => {
                for event in reply.data.chunks_exact(32) {
                    watch.handle(event);
                }
            }
            _ => {}
        }
    }
}

/// The monitor thread's state: the translator and what it knows about the session.
struct Watch {
    control: Arc<RustConnection>,
    root: Window,
    active_window: Atom,
    /// The active window when last checked.
    active: Option<Window>,
    translator: Translator,
    events: Sender<KeyEvent>,
}

impl Watch {
    /// Handles one recorded device event, in the wire format of core events.
    fn handle(&mut self, raw: &[u8]) {
        match raw[0] & 0x7f {
            xproto::KEY_PRESS_EVENT => {
                let Ok((press, _)) = KeyPressEvent::try_parse(raw) else {
                    return;
                };
                if suppress::is_own(press.detail) {
                    return;
                }
                self.follow_session();
                if let Some(event) = self.translator.press(press.detail, u16::from(press.state)) {
                    self.send(event);
                }
            }
            xproto::BUTTON_PRESS_EVENT => {
                let Ok((press, _)) = ButtonPressEvent::try_parse(raw) else {
                    return;
                };
                if SCROLL_BUTTONS.contains(&press.detail) {
                    return;
                }
                self.follow_session();
                self.translator.reset();
                self.send(KeyEvent::Reset(ResetCause::Click));
            }
            _ => {}
        }
    }

    /// Catches up with what happened since the last press: a new keyboard map, or another
    /// active window, which is reported as a reset.
    fn follow_session(&mut self) {
        let mut keymap_changed = false;
        let mut active_changed = false;
        while let Ok(Some(event)) = self.control.poll_for_event() {
            match event {
                Event::XkbNewKeyboardNotify(_) | Event::XkbMapNotify(_) => keymap_changed = true,
                Event::PropertyNotify(notify) if notify.atom == self.active_window => {
                    active_changed = true;
                }
                _ => {}
            }
        }
        if keymap_changed {
            match Keymap::load(&*self.control) {
                Ok(keymap) => self.translator.set_keymap(keymap),
                Err(err) => log::warn!("the key monitor keeps the old keyboard map: {err}"),
            }
        }
        if active_changed {
            let active = self.active_window();
            if active != self.active {
                self.active = active;
                self.translator.reset();
                self.send(KeyEvent::Reset(ResetCause::Focus));
            }
        }
    }

    fn active_window(&self) -> Option<Window> {
        self.control
            .get_property(false, self.root, self.active_window, AtomEnum::WINDOW, 0, 1)
            .ok()?
            .reply()
            .ok()?
            .value32()?
            .next()
            .filter(|&window| window != x11rb::NONE)
    }

    fn send(&self, event: KeyEvent) {
        // The receiver is gone only while the monitor is being dropped.
        let _ = self.events.send(event);
    }
}

/// Sends keystrokes with XTest.
pub(super) struct Injector {
    conn: RustConnection,
    root: Window,
}

impl Injector {
    pub(super) fn new() -> Result<Self> {
        let (conn, root) = connect()?;
        let version = conn
            .extension_information(xtest::X11_EXTENSION_NAME)
            .map_err(|err| x11("query the XTEST extension", err))?;
        if version.is_none() {
            return Err(Error::unsupported(
                "sending keystrokes: the X server lacks the XTEST extension",
            ));
        }
        Ok(Self { conn, root })
    }

    pub(super) fn send_backspaces(&self, count: usize) -> Result<()> {
        let keymap = Keymap::load(&self.conn)?;
        let backspace = key(&keymap, Keysym::BackSpace)?;
        self.send(&taps(backspace, count))
    }

    pub(super) fn send_left(&self, count: usize) -> Result<()> {
        let keymap = Keymap::load(&self.conn)?;
        let left = key(&keymap, Keysym::Left)?;
        self.send(&taps(left, count))
    }

    pub(super) fn send_chord(&self, keys: Keys) -> Result<()> {
        let keymap = Keymap::load(&self.conn)?;
        let modifiers = keys
            .modifiers
            .iter()
            .map(|&modifier| match modifier {
                Modifier::Control => {
                    key(&keymap, Keysym::Control_L).or_else(|_| key(&keymap, Keysym::Control_R))
                }
                Modifier::Shift => {
                    key(&keymap, Keysym::Shift_L).or_else(|_| key(&keymap, Keysym::Shift_R))
                }
                Modifier::Command => {
                    key(&keymap, Keysym::Super_L).or_else(|_| key(&keymap, Keysym::Super_R))
                }
            })
            .collect::<Result<Vec<u8>>>()?;
        let main = match keys.key {
            ChordKey::V => key(&keymap, Keysym::v)?,
            ChordKey::C => key(&keymap, Keysym::c)?,
            ChordKey::Insert => key(&keymap, Keysym::Insert)?,
        };
        self.send(&chord(&modifiers, main))
    }

    /// Presses (`true`) and releases keys in order and waits until the server has handled
    /// them, announcing the presses to the monitor first.
    fn send(&self, strokes: &[(u8, bool)]) -> Result<()> {
        suppress::expect(
            strokes
                .iter()
                .filter(|&&(_, press)| press)
                .map(|&(keycode, _)| keycode),
        );
        for &(keycode, press) in strokes {
            let kind = if press {
                xproto::KEY_PRESS_EVENT
            } else {
                xproto::KEY_RELEASE_EVENT
            };
            self.conn
                .xtest_fake_input(kind, keycode, x11rb::CURRENT_TIME, self.root, 0, 0, 0)
                .map_err(|err| x11("send keystrokes", err))?;
        }
        self.conn.sync().map_err(|err| x11("send keystrokes", err))
    }
}

/// Presses `modifiers` in order, then presses and releases `main`, then releases the
/// modifiers in reverse order.
fn chord(modifiers: &[u8], main: u8) -> Vec<(u8, bool)> {
    let pressed = modifiers.iter().map(|&keycode| (keycode, true));
    let released = modifiers.iter().rev().map(|&keycode| (keycode, false));
    pressed
        .chain([(main, true), (main, false)])
        .chain(released)
        .collect()
}

/// Presses and releases of one key, `count` times.
fn taps(keycode: u8, count: usize) -> Vec<(u8, bool)> {
    [(keycode, true), (keycode, false)].repeat(count)
}

/// The key that produces `sym` without modifiers.
fn key(keymap: &Keymap, sym: Keysym) -> Result<u8> {
    keymap.keycode(sym).ok_or_else(|| {
        let name = sym.name().unwrap_or("the symbol");
        Error::os("X11", format!("no key on the keyboard map types {name}"))
    })
}

pub(super) fn permission_granted(_: Permission) -> bool {
    true
}

pub(super) fn request_permission(_: Permission) -> bool {
    true
}

/// Connects to the X display with XKB enabled, refusing Wayland sessions.
fn connect() -> Result<(RustConnection, Window)> {
    if crate::clipboard::is_wayland() {
        return Err(Error::unsupported(
            "watching the keyboard and sending keystrokes on Wayland, which needs the input \
             helper that is not available yet",
        ));
    }
    let (conn, screen) = x11rb::connect(None).map_err(|err| {
        Error::unsupported(format!(
            "watching the keyboard and sending keystrokes need an X display: {err}"
        ))
    })?;
    let root = conn
        .setup()
        .roots
        .get(screen)
        .ok_or_else(|| x11("find the screen", "no such screen"))?
        .root;
    let xkb = conn
        .xkb_use_extension(1, 0)
        .map_err(|err| x11("enable XKB", err))?
        .reply()
        .map_err(|err| x11("enable XKB", err))?;
    if !xkb.supported {
        return Err(Error::unsupported(
            "watching the keyboard: the X server lacks the XKB extension",
        ));
    }
    Ok((conn, root))
}

fn intern(conn: &RustConnection, name: &[u8]) -> Result<Atom> {
    Ok(conn
        .intern_atom(false, name)
        .map_err(|err| x11("intern an atom", err))?
        .reply()
        .map_err(|err| x11("intern an atom", err))?
        .atom)
}

fn x11(what: &str, err: impl std::fmt::Display) -> Error {
    Error::Os {
        api: "X11",
        message: format!("{what}: {err}"),
    }
}
