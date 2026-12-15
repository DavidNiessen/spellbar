//! The hyper key on X11: the key's symbols and its place in the modifier map are cleared, so
//! it neither types nor locks; XRecord reports its presses and XTest presses Control, Alt,
//! Shift and Super while it is held. See [`crate::keyboard::hyper`].
//!
//! The keyboard mapping is the core one, shared by every client of the display. The desktop
//! may apply its layout again (a layout switch, a keyboard plugged in); a watcher sees the
//! `MappingNotify` that follows and takes the key over again. It uses a connection without
//! XKB, since the server sends core mapping notifications only to such clients.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use x11rb::connection::{Connection, RequestConnection as _};
use x11rb::protocol::Event;
use x11rb::protocol::record::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    self, AutoRepeatMode, ChangeKeyboardControlAux, ConnectionExt as _, KeyPressEvent, Mapping,
    MappingStatus, Window,
};
use x11rb::protocol::xtest::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::x11_utils::TryParse as _;
use xkeysym::Keysym;

use super::super::hyper::{
    HyperOptions, HyperTrigger, Machine, QuickPress, Release, remove_journal, save_journal,
};
use super::keymap::Keymap;
use super::{FROM_SERVER, SCROLL_BUTTONS, START_OF_DATA, START_TIMEOUT, connect, x11};
use crate::{Error, Result};

/// How often the watcher looks for mapping changes and for a stop request.
const WATCH_INTERVAL: Duration = Duration::from_millis(200);
/// How often to try a modifier map change while keys are held (the server answers `Busy`).
const MODMAP_ATTEMPTS: usize = 10;

/// The keys that may become the hyper key, in the order they are looked for.
fn trigger_symbols(trigger: HyperTrigger) -> &'static [Keysym] {
    match trigger {
        HyperTrigger::CapsLock => &[Keysym::Caps_Lock],
        HyperTrigger::RightControl => &[Keysym::Control_R],
        HyperTrigger::RightAlt => &[Keysym::Alt_R, Keysym::ISO_Level3_Shift],
        HyperTrigger::RightMeta => &[Keysym::Super_R, Keysym::Meta_R],
    }
}

/// The modifier keys the hyper key holds: left ones, as on the keyboard.
const MODIFIERS: [Keysym; 4] = [
    Keysym::Control_L,
    Keysym::Alt_L,
    Keysym::Shift_L,
    Keysym::Super_L,
];

/// The hyper key, working until dropped.
pub(in crate::keyboard) struct Hyper {
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    context: record::Context,
    recorder: Option<JoinHandle<()>>,
    watcher: Option<JoinHandle<()>>,
}

/// The key's mapping before the hyper key took it over.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Original {
    keysyms_per_keycode: u8,
    keysyms: Vec<u32>,
    /// The modifier map, `keycodes_per_modifier` keys for each of the eight modifiers.
    modifiers: Vec<u8>,
    auto_repeat: bool,
}

struct Shared {
    /// A connection without XKB: mapping changes, their notifications, XTest and the
    /// recording context.
    conn: RustConnection,
    root: Window,
    trigger: u8,
    modifiers: Vec<u8>,
    /// A key with no symbols, pressed to keep the Super key alone from opening the desktop's
    /// overview; `None` when every key has symbols.
    mask: Option<u8>,
    escape: Option<u8>,
    original: Mutex<Original>,
    /// Where `original` is saved while the key is taken over.
    journal: Option<PathBuf>,
    machine: Mutex<Machine>,
    /// Key presses this backend sent and has not seen come back yet.
    sent: Mutex<VecDeque<(u8, Instant)>>,
}

impl Hyper {
    pub(in crate::keyboard) fn start(
        options: HyperOptions,
        journal: Option<&Path>,
    ) -> Result<Self> {
        // Refuses Wayland and finds the keys on the XKB keymap.
        let (xkb_conn, _) = connect()?;
        let keymap = Keymap::load(&xkb_conn)?;
        drop(xkb_conn);
        let trigger = trigger_symbols(options.trigger)
            .iter()
            .find_map(|&sym| keymap.keycode(sym))
            .ok_or_else(|| Error::os("X11", "no key on the keyboard map is the chosen key"))?;
        let modifiers = MODIFIERS
            .iter()
            .map(|&sym| {
                keymap.keycode(sym).ok_or_else(|| {
                    let name = sym.name().unwrap_or("a modifier");
                    Error::os("X11", format!("no key on the keyboard map types {name}"))
                })
            })
            .collect::<Result<Vec<u8>>>()?;
        let escape = keymap.keycode(Keysym::Escape);

        let (conn, screen) =
            x11rb::connect(None).map_err(|err| x11("connect for the hyper key", err))?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| x11("find the screen", "no such screen"))?
            .root;
        for (name, extension) in [
            ("XTEST", xtest::X11_EXTENSION_NAME),
            ("RECORD", record::X11_EXTENSION_NAME),
        ] {
            let present = conn
                .extension_information(extension)
                .map_err(|err| x11("query the X server's extensions", err))?;
            if present.is_none() {
                return Err(Error::unsupported(format!(
                    "the hyper key: the X server lacks the {name} extension"
                )));
            }
        }
        let original = read_original(&conn, trigger)?;
        let mask = unassigned_key(&conn, trigger)?;
        let shared = Arc::new(Shared {
            conn,
            root,
            trigger,
            modifiers,
            mask,
            escape,
            original: Mutex::new(original),
            journal: journal.map(Path::to_owned),
            machine: Mutex::new(Machine::new(options.quick_press)),
            sent: Mutex::new(VecDeque::new()),
        });
        shared.save()?;
        if let Err(err) = shared.take_over() {
            shared.give_back();
            return Err(err);
        }

        let started = Self::record(&shared).and_then(|(context, recorder)| {
            let stop = Arc::new(AtomicBool::new(false));
            let mapping = Arc::clone(&shared);
            let stopping = Arc::clone(&stop);
            let watcher = std::thread::Builder::new()
                .name("hyper-key-mapping".into())
                .spawn(move || watch(&mapping, &stopping))
                .map_err(|err| Error::os("start the hyper key", err))?;
            Ok(Self {
                shared: Arc::clone(&shared),
                stop,
                context,
                recorder: Some(recorder),
                watcher: Some(watcher),
            })
        });
        if started.is_err() {
            shared.give_back();
        }
        started
    }

    /// Starts recording key and button events on a connection of its own.
    fn record(shared: &Arc<Shared>) -> Result<(record::Context, JoinHandle<()>)> {
        let conn = &shared.conn;
        let context = conn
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
        conn.record_create_context(context, 0, &[record::CS::ALL_CLIENTS.into()], &[range])
            .map_err(|err| x11("create a recording context", err))?
            .check()
            .map_err(|err| x11("create a recording context", err))?;
        let (data, _) =
            x11rb::connect(None).map_err(|err| x11("open a recording connection", err))?;
        let recorded = Arc::clone(shared);
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("hyper-key".into())
            .spawn(move || record_input(&data, context, &recorded, &ready))
            .map_err(|err| Error::os("start the hyper key", err))?;
        match started.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok((context, thread)),
            Ok(Err(err)) => Err(err),
            Err(_) => Err(Error::os("XRecord", "recording did not start")),
        }
    }
}

impl Drop for Hyper {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let conn = &self.shared.conn;
        let _ = conn.record_disable_context(self.context);
        let _ = conn.flush();
        for thread in [self.recorder.take(), self.watcher.take()]
            .into_iter()
            .flatten()
        {
            if thread.join().is_err() {
                log::warn!("the hyper key panicked");
            }
        }
        let _ = conn.record_free_context(self.context);
        // A key held while stopping lets its modifiers go.
        let held = self
            .shared
            .machine
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .release(Instant::now());
        if let Some(release) = held {
            self.shared.send_release(Release {
                quick: None,
                ..release
            });
        }
        self.shared.give_back();
    }
}

/// Reads the key's symbols, the modifier map and the key's auto-repeat.
fn read_original(conn: &RustConnection, trigger: u8) -> Result<Original> {
    let mapping = conn
        .get_keyboard_mapping(trigger, 1)
        .map_err(|err| x11("read the keyboard map", err))?
        .reply()
        .map_err(|err| x11("read the keyboard map", err))?;
    let modifiers = conn
        .get_modifier_mapping()
        .map_err(|err| x11("read the modifier map", err))?
        .reply()
        .map_err(|err| x11("read the modifier map", err))?
        .keycodes;
    let control = conn
        .get_keyboard_control()
        .map_err(|err| x11("read the keyboard's auto-repeat", err))?
        .reply()
        .map_err(|err| x11("read the keyboard's auto-repeat", err))?;
    let auto_repeat = control.auto_repeats[usize::from(trigger / 8)] & (1 << (trigger % 8)) != 0;
    Ok(Original {
        keysyms_per_keycode: mapping.keysyms_per_keycode,
        keysyms: mapping.keysyms,
        modifiers,
        auto_repeat,
    })
}

/// A key code with no symbols at all, other than `trigger`.
fn unassigned_key(conn: &RustConnection, trigger: u8) -> Result<Option<u8>> {
    let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
    let count = max.saturating_sub(min).saturating_add(1);
    let mapping = conn
        .get_keyboard_mapping(min, count)
        .map_err(|err| x11("read the keyboard map", err))?
        .reply()
        .map_err(|err| x11("read the keyboard map", err))?;
    let width = usize::from(mapping.keysyms_per_keycode.max(1));
    Ok(mapping
        .keysyms
        .chunks(width)
        .zip(min..=max)
        .find(|(syms, keycode)| *keycode != trigger && syms.iter().all(|&sym| sym == 0))
        .map(|(_, keycode)| keycode))
}

/// `modifiers` without `keycode`.
fn without(modifiers: &[u8], keycode: u8) -> Vec<u8> {
    modifiers
        .iter()
        .map(|&key| if key == keycode { 0 } else { key })
        .collect()
}

/// Sets the modifier map, trying again while the server is busy (keys held).
fn set_modifier_map(conn: &RustConnection, keycodes: &[u8]) -> Result<()> {
    for _ in 0..MODMAP_ATTEMPTS {
        let status = conn
            .set_modifier_mapping(keycodes)
            .map_err(|err| x11("change the modifier map", err))?
            .reply()
            .map_err(|err| x11("change the modifier map", err))?
            .status;
        match status {
            MappingStatus::SUCCESS => return Ok(()),
            MappingStatus::BUSY => std::thread::sleep(Duration::from_millis(50)),
            _ => break,
        }
    }
    Err(x11("change the modifier map", "the server refused"))
}

/// The journal of a hyper key on `trigger` whose mapping was `original`.
fn journal_entry(trigger: u8, original: &Original) -> serde_json::Value {
    serde_json::json!({
        "x11": {
            "trigger": trigger,
            "keysymsPerKeycode": original.keysyms_per_keycode,
            "keysyms": original.keysyms,
            "modifiers": original.modifiers,
            "autoRepeat": original.auto_repeat,
        }
    })
}

/// The trigger and its mapping from a journal; `None` for another platform's.
fn parse_journal(saved: &serde_json::Value) -> Option<(u8, Original)> {
    let saved = saved.get("x11")?;
    let byte = |value: &serde_json::Value| u8::try_from(value.as_u64()?).ok();
    let trigger = byte(saved.get("trigger")?)?;
    let keysyms = saved
        .get("keysyms")?
        .as_array()?
        .iter()
        .map(|value| u32::try_from(value.as_u64()?).ok())
        .collect::<Option<Vec<u32>>>()?;
    let modifiers = saved
        .get("modifiers")?
        .as_array()?
        .iter()
        .map(byte)
        .collect::<Option<Vec<u8>>>()?;
    Some((
        trigger,
        Original {
            keysyms_per_keycode: byte(saved.get("keysymsPerKeycode")?)?,
            keysyms,
            modifiers,
            auto_repeat: saved.get("autoRepeat")?.as_bool()?,
        },
    ))
}

/// The modifier map `current` with `trigger` back in the modifiers `saved` had it in, where
/// there is room; `None` when it needs no change.
fn modifiers_with(current: &[u8], saved: &[u8], trigger: u8) -> Option<Vec<u8>> {
    if current.contains(&trigger) || !saved.contains(&trigger) {
        return None;
    }
    if current.len() != saved.len() {
        return Some(saved.to_vec());
    }
    // Eight modifiers, the same number of keys each.
    let width = current.len() / 8;
    let mut map = current.to_vec();
    for (index, _) in saved.iter().enumerate().filter(|(_, key)| **key == trigger) {
        if width == 0 {
            break;
        }
        let row = index / width * width;
        if let Some(free) = map[row..row + width].iter().position(|key| *key == 0) {
            map[row + free] = trigger;
        }
    }
    (map != current).then_some(map)
}

impl Hyper {
    /// Puts back the mapping a journal saved, if the key is still taken over: no symbols.
    pub(in crate::keyboard) fn recover(saved: &serde_json::Value) -> Result<bool> {
        let Some((trigger, original)) = parse_journal(saved) else {
            return Ok(false);
        };
        let (conn, _) = x11rb::connect(None).map_err(|err| x11("connect", err))?;
        let current = read_original(&conn, trigger)?;
        if current.keysyms.iter().any(|&sym| sym != 0) {
            // The desktop gave the key its symbols back already.
            return Ok(false);
        }
        conn.change_keyboard_mapping(1, trigger, original.keysyms_per_keycode, &original.keysyms)
            .map_err(|err| x11("restore the keyboard map", err))?
            .check()
            .map_err(|err| x11("restore the keyboard map", err))?;
        if let Some(map) = modifiers_with(&current.modifiers, &original.modifiers, trigger) {
            set_modifier_map(&conn, &map)?;
        }
        let mode = if original.auto_repeat {
            AutoRepeatMode::ON
        } else {
            AutoRepeatMode::OFF
        };
        conn.change_keyboard_control(
            &ChangeKeyboardControlAux::new()
                .key(u32::from(trigger))
                .auto_repeat_mode(mode),
        )
        .map_err(|err| x11("restore the key's auto-repeat", err))?;
        conn.sync()
            .map_err(|err| x11("restore the keyboard map", err))?;
        Ok(true)
    }
}

impl Shared {
    /// Clears the key's symbols and modifiers and turns its auto-repeat off.
    fn take_over(&self) -> Result<()> {
        let width = self
            .original
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keysyms_per_keycode;
        self.conn
            .change_keyboard_mapping(1, self.trigger, width, &vec![0; usize::from(width)])
            .map_err(|err| x11("change the keyboard map", err))?
            .check()
            .map_err(|err| x11("change the keyboard map", err))?;
        let current = self
            .conn
            .get_modifier_mapping()
            .map_err(|err| x11("read the modifier map", err))?
            .reply()
            .map_err(|err| x11("read the modifier map", err))?
            .keycodes;
        if current.contains(&self.trigger) {
            self.set_modifiers(&without(&current, self.trigger))?;
        }
        self.conn
            .change_keyboard_control(
                &ChangeKeyboardControlAux::new()
                    .key(u32::from(self.trigger))
                    .auto_repeat_mode(AutoRepeatMode::OFF),
            )
            .map_err(|err| x11("turn off the key's auto-repeat", err))?;
        self.conn
            .sync()
            .map_err(|err| x11("change the keyboard map", err))
    }

    /// Puts the key's symbols, modifiers and auto-repeat back. Failures are logged: there is
    /// nobody to tell.
    fn give_back(&self) {
        let original = self.original.lock().unwrap_or_else(PoisonError::into_inner);
        let restored = self
            .conn
            .change_keyboard_mapping(
                1,
                self.trigger,
                original.keysyms_per_keycode,
                &original.keysyms,
            )
            .map(drop)
            .map_err(|err| x11("restore the keyboard map", err))
            .and_then(|()| self.set_modifiers(&original.modifiers))
            .and_then(|()| {
                let mode = if original.auto_repeat {
                    AutoRepeatMode::ON
                } else {
                    AutoRepeatMode::OFF
                };
                self.conn
                    .change_keyboard_control(
                        &ChangeKeyboardControlAux::new()
                            .key(u32::from(self.trigger))
                            .auto_repeat_mode(mode),
                    )
                    .map(drop)
                    .map_err(|err| x11("restore the key's auto-repeat", err))
            })
            .and_then(|()| {
                self.conn
                    .sync()
                    .map_err(|err| x11("restore the keyboard map", err))
            });
        match restored {
            Ok(()) => {
                if let Some(journal) = &self.journal {
                    remove_journal(journal);
                }
            }
            Err(err) => log::warn!("could not give the hyper key back: {err}"),
        }
    }

    /// Saves the key's mapping before the take-over to the journal, if there is one.
    fn save(&self) -> Result<()> {
        let Some(journal) = &self.journal else {
            return Ok(());
        };
        let original = self.original.lock().unwrap_or_else(PoisonError::into_inner);
        save_journal(journal, &journal_entry(self.trigger, &original))
    }

    /// Sets the modifier map, trying again while the server is busy (keys held).
    fn set_modifiers(&self, keycodes: &[u8]) -> Result<()> {
        set_modifier_map(&self.conn, keycodes)
    }

    /// The desktop changed the keyboard map: when it gave the key its symbols back, take it
    /// over again, keeping the new symbols to restore.
    fn mapping_changed(&self) {
        let Ok(current) = read_original(&self.conn, self.trigger) else {
            return;
        };
        let reassigned = current.keysyms.iter().any(|&sym| sym != 0);
        let remodified = current.modifiers.contains(&self.trigger);
        if !reassigned && !remodified {
            return;
        }
        {
            let mut original = self.original.lock().unwrap_or_else(PoisonError::into_inner);
            if reassigned {
                original.keysyms_per_keycode = current.keysyms_per_keycode;
                original.keysyms = current.keysyms;
            }
            original.modifiers = current.modifiers;
        }
        if let Err(err) = self.save() {
            log::warn!("could not save the hyper key's journal: {err}");
        }
        if let Err(err) = self.take_over() {
            log::warn!("could not take the hyper key over again: {err}");
        }
    }

    /// Handles one recorded device event.
    fn handle(&self, raw: &[u8]) {
        let kind = raw[0] & 0x7f;
        let Ok((event, _)) = KeyPressEvent::try_parse(raw) else {
            return;
        };
        let keycode = event.detail;
        let now = Instant::now();
        match kind {
            xproto::KEY_PRESS_EVENT if keycode == self.trigger => {
                let press = self
                    .machine
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .press(now);
                if press {
                    let strokes: Vec<(u8, bool)> =
                        self.modifiers.iter().map(|&key| (key, true)).collect();
                    self.send(&strokes);
                }
            }
            xproto::KEY_RELEASE_EVENT if keycode == self.trigger => {
                let release = self
                    .machine
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .release(now);
                if let Some(release) = release {
                    self.send_release(release);
                }
            }
            xproto::KEY_PRESS_EVENT => {
                if !self.was_sent(keycode, now) {
                    self.machine
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .other_input();
                }
            }
            xproto::BUTTON_PRESS_EVENT if !SCROLL_BUTTONS.contains(&keycode) => {
                self.machine
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .other_input();
            }
            _ => {}
        }
    }

    /// Whether a press of `keycode` is one this backend sent, forgetting it if so.
    fn was_sent(&self, keycode: u8, now: Instant) -> bool {
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        sent.retain(|(_, expires)| *expires > now);
        if let Some(index) = sent.iter().position(|(key, _)| *key == keycode) {
            sent.remove(index);
            return true;
        }
        false
    }

    fn send_release(&self, release: Release) {
        let mut strokes = Vec::with_capacity(8);
        if release.mask
            && let Some(mask) = self.mask
        {
            strokes.extend([(mask, true), (mask, false)]);
        }
        strokes.extend(self.modifiers.iter().rev().map(|&key| (key, false)));
        if release.quick == Some(QuickPress::Escape)
            && let Some(escape) = self.escape
        {
            strokes.extend([(escape, true), (escape, false)]);
        }
        self.send(&strokes);
    }

    /// Presses (`true`) and releases keys in order with XTest.
    fn send(&self, strokes: &[(u8, bool)]) {
        let expires = Instant::now() + crate::keyboard::SUPPRESSION_WINDOW;
        self.sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(
                strokes
                    .iter()
                    .filter(|&&(_, press)| press)
                    .map(|&(keycode, _)| (keycode, expires)),
            );
        let sent = strokes
            .iter()
            .try_for_each(|&(keycode, press)| {
                let kind = if press {
                    xproto::KEY_PRESS_EVENT
                } else {
                    xproto::KEY_RELEASE_EVENT
                };
                self.conn
                    .xtest_fake_input(kind, keycode, x11rb::CURRENT_TIME, self.root, 0, 0, 0)
                    .map(drop)
            })
            .map_err(|err| x11("send keystrokes", err))
            .and_then(|()| self.conn.flush().map_err(|err| x11("send keystrokes", err)));
        if let Err(err) = sent {
            log::warn!("the hyper key could not send its keys: {err}");
        }
    }
}

/// Streams recorded input until the context is disabled or the connection fails.
fn record_input(
    data: &RustConnection,
    context: record::Context,
    shared: &Shared,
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
                log::warn!("the hyper key stopped: {err}");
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
                    shared.handle(event);
                }
            }
            _ => {}
        }
    }
}

/// Takes the key over again whenever the desktop changes the keyboard map, until `stop`.
fn watch(shared: &Shared, stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        let mut changed = false;
        while let Ok(Some(event)) = shared.conn.poll_for_event() {
            if let Event::MappingNotify(notify) = event
                && (notify.request == Mapping::KEYBOARD || notify.request == Mapping::MODIFIER)
            {
                changed = true;
            }
        }
        if changed {
            shared.mapping_changed();
        }
        std::thread::sleep(WATCH_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_leaves_the_modifier_map_and_nothing_else_does() {
        // Shift: 50 62; Lock: 66; Control: 37 105.
        let map = [50, 62, 66, 0, 37, 105];
        assert_eq!(without(&map, 66), [50, 62, 0, 0, 37, 105]);
        assert_eq!(without(&map, 9), map);
    }

    #[test]
    fn journals_round_trip_and_ignore_other_platforms() {
        let original = Original {
            keysyms_per_keycode: 2,
            keysyms: [0xffe5, 0].to_vec(),
            modifiers: [50, 62, 66, 0, 37, 105].to_vec(),
            auto_repeat: true,
        };
        let text = journal_entry(66, &original).to_string();
        let read: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(parse_journal(&read), Some((66, original)));
        assert_eq!(parse_journal(&serde_json::json!({ "hidutil": {} })), None);
        // Another platform's journal is no reason to reach the X server.
        assert!(!Hyper::recover(&serde_json::json!({ "hidutil": {} })).expect("nothing"));
    }

    #[test]
    fn the_key_goes_back_into_its_modifier_where_there_is_room() {
        // Two keys per modifier: Shift 50 62, Lock 66 –, Control 37 105, the rest empty.
        let saved = [50, 62, 66, 0, 37, 105, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let cleared = without(&saved, 66);
        assert_eq!(
            modifiers_with(&cleared, &saved, 66).as_deref(),
            Some(&saved[..])
        );
        // The desktop put another key in its place: the other slot of the row is used.
        let mut moved = cleared.clone();
        moved[2] = 77;
        let back = modifiers_with(&moved, &saved, 66).expect("changed");
        assert_eq!(&back[2..4], [77, 66]);
        // Already there, or never there: nothing to do.
        assert_eq!(modifiers_with(&saved, &saved, 66), None);
        assert_eq!(modifiers_with(&cleared, &cleared, 66), None);
    }

    #[test]
    fn every_trigger_has_symbols_to_look_for() {
        for trigger in [
            HyperTrigger::CapsLock,
            HyperTrigger::RightControl,
            HyperTrigger::RightAlt,
            HyperTrigger::RightMeta,
        ] {
            assert!(!trigger_symbols(trigger).is_empty());
        }
    }
}
