//! Inserting text against a real X server. Ignored by default; run under Xvfb with
//! `DISPLAY=:83 cargo test -p spellbar-platform --test insert -- --ignored`. Start Xvfb with
//! `-noreset`: otherwise it resets whenever its last client disconnects, which happens
//! between tests and drops the connections of the next one.
//!
//! Separate X connections play the other applications: one owns the clipboard before the
//! insertion, like the application the user copied from; another has the keyboard focus and
//! pastes when it receives Control-V, like the application the user types in. Others play
//! terminals, which paste with other chords and, like xterm, from the PRIMARY selection.

#![cfg(target_os = "linux")]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use spellbar_platform::clipboard::{Change, Clipboard, Watcher};
use spellbar_platform::insert::{InsertOptions, PASTE_TIMEOUT, insert_text};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
    InputFocus, KeyButMask, Keycode, PropMode, Property, SELECTION_NOTIFY_EVENT,
    SelectionNotifyEvent, SelectionRequestEvent, Timestamp, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// The clipboard and the keyboard focus are global: tests take turns.
fn exclusive() -> MutexGuard<'static, ()> {
    static DISPLAY: Mutex<()> = Mutex::new(());
    DISPLAY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How long to wait for anything the X server or another client does.
const PATIENCE: Duration = Duration::from_secs(5);

fn connect() -> (RustConnection, Window) {
    let (conn, screen) = x11rb::connect(None).expect("an X display");
    let root = conn.setup().roots[screen].root;
    (conn, root)
}

fn atom(conn: &RustConnection, name: &str) -> Atom {
    conn.intern_atom(false, name.as_bytes())
        .expect("atom")
        .reply()
        .expect("atom")
        .atom
}

fn window(conn: &RustConnection, root: Window, events: EventMask) -> Window {
    let window = conn.generate_id().expect("id");
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        0,
        0,
        10,
        10,
        0,
        WindowClass::INPUT_OUTPUT,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new().event_mask(events),
    )
    .expect("window");
    window
}

/// The next event, waiting up to [`PATIENCE`].
fn next_event(conn: &RustConnection) -> Event {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(event) = conn.poll_for_event().expect("event") {
            return event;
        }
        assert!(Instant::now() < deadline, "no event in time");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Asks the owner of `selection` for `target` and reads the answer, in parts if it comes
/// so. Events that are not part of the answer go to `other`.
fn fetch(
    conn: &RustConnection,
    window: Window,
    selection: &str,
    target: Atom,
    time: Timestamp,
    other: &mut VecDeque<Event>,
) -> Option<(Atom, Vec<u8>)> {
    let selection = atom(conn, selection);
    let property = atom(conn, "TEST_PASTE");
    let incr = atom(conn, "INCR");
    conn.convert_selection(window, selection, target, property, time)
        .expect("convert");
    conn.flush().expect("flush");
    let notify = loop {
        match next_event(conn) {
            Event::SelectionNotify(notify)
                if notify.requestor == window && notify.target == target =>
            {
                break notify;
            }
            event => other.push_back(event),
        }
    };
    if notify.property == x11rb::NONE {
        return None;
    }
    let take = || {
        let reply = conn
            .get_property(true, window, property, AtomEnum::ANY, 0, u32::MAX / 4)
            .expect("property")
            .reply()
            .expect("property");
        (reply.type_, reply.value)
    };
    let (kind, value) = take();
    if kind != incr {
        return Some((kind, value));
    }
    let mut data = Vec::new();
    let mut data_kind = x11rb::NONE;
    loop {
        match next_event(conn) {
            Event::PropertyNotify(notify)
                if notify.window == window
                    && notify.atom == property
                    && notify.state == Property::NEW_VALUE =>
            {
                let (kind, part) = take();
                if part.is_empty() {
                    return Some((data_kind, data));
                }
                data_kind = kind;
                data.extend_from_slice(&part);
            }
            event => other.push_back(event),
        }
    }
}

/// A fresh client's view of the clipboard.
struct Reader {
    conn: RustConnection,
    window: Window,
}

impl Reader {
    fn new() -> Self {
        let (conn, root) = connect();
        let window = window(&conn, root, EventMask::PROPERTY_CHANGE);
        Self { conn, window }
    }

    fn read(&self, target: &str) -> Option<Vec<u8>> {
        self.read_from("CLIPBOARD", target)
    }

    fn read_from(&self, selection: &str, target: &str) -> Option<Vec<u8>> {
        let target = atom(&self.conn, target);
        fetch(
            &self.conn,
            self.window,
            selection,
            target,
            x11rb::CURRENT_TIME,
            &mut VecDeque::new(),
        )
        .map(|(_, bytes)| bytes)
    }

    fn targets(&self) -> Vec<String> {
        let bytes = self.read("TARGETS").expect("targets");
        bytes
            .chunks_exact(4)
            .map(|word| {
                let atom = u32::from_ne_bytes(word.try_into().expect("a word"));
                let name = self.conn.get_atom_name(atom).expect("name").reply();
                String::from_utf8(name.expect("name").name).expect("an atom name")
            })
            .collect()
    }

    fn owner(&self) -> Window {
        self.owner_of("CLIPBOARD")
    }

    fn owner_of(&self, selection: &str) -> Window {
        self.conn
            .get_selection_owner(atom(&self.conn, selection))
            .expect("owner")
            .reply()
            .expect("owner")
            .owner
    }

    /// Leaves the clipboard without an owner.
    fn clear(&self) {
        self.clear_selection("CLIPBOARD");
    }

    fn clear_selection(&self, selection: &str) {
        self.conn
            .set_selection_owner(
                x11rb::NONE,
                atom(&self.conn, selection),
                x11rb::CURRENT_TIME,
            )
            .expect("clear");
        self.conn.sync().expect("sync");
    }
}

/// The application the user copied from: owns the clipboard with these targets until
/// another client takes it or it is dropped.
struct Copied {
    window: Window,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Copied {
    /// Offers `items` (target, data) on the clipboard, each as its own type. Data larger
    /// than `part` goes in parts.
    fn offer(items: &[(&str, &[u8])], part: usize) -> Self {
        Self::offer_on("CLIPBOARD", items, part)
    }

    /// Offers `items` on `selection`, like [`Copied::offer`].
    fn offer_on(selection: &str, items: &[(&str, &[u8])], part: usize) -> Self {
        let selection = selection.to_owned();
        let items: Vec<(String, Vec<u8>)> = items
            .iter()
            .map(|(target, data)| ((*target).to_owned(), data.to_vec()))
            .collect();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let (sender, receiver) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let (conn, root) = connect();
            let window = window(&conn, root, EventMask::NO_EVENT);
            let items: Vec<(Atom, Vec<u8>)> = items
                .into_iter()
                .map(|(target, data)| (atom(&conn, &target), data))
                .collect();
            let selection = atom(&conn, &selection);
            conn.set_selection_owner(window, selection, x11rb::CURRENT_TIME)
                .expect("own the selection");
            conn.sync().expect("sync");
            sender.send(window).expect("window");
            let server = Server {
                targets: atom(&conn, "TARGETS"),
                incr: atom(&conn, "INCR"),
                conn,
                items,
                part,
            };
            while !stopped.load(Ordering::Relaxed) {
                match server.conn.poll_for_event().expect("event") {
                    Some(Event::SelectionRequest(request)) => server.answer(&request),
                    Some(Event::SelectionClear(_)) => return,
                    Some(_) => {}
                    None => std::thread::sleep(Duration::from_millis(1)),
                }
            }
        });
        let window = receiver.recv_timeout(PATIENCE).expect("an owner window");
        Self {
            window,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Copied {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the owner thread");
        }
    }
}

struct Server {
    conn: RustConnection,
    items: Vec<(Atom, Vec<u8>)>,
    part: usize,
    targets: Atom,
    incr: Atom,
}

impl Server {
    fn answer(&self, request: &SelectionRequestEvent) {
        let property = if request.target == self.targets {
            let mut targets = vec![self.targets];
            targets.extend(self.items.iter().map(|(target, _)| *target));
            self.conn
                .change_property32(
                    PropMode::REPLACE,
                    request.requestor,
                    request.property,
                    AtomEnum::ATOM,
                    &targets,
                )
                .expect("targets");
            request.property
        } else if let Some((target, data)) = self.items.iter().find(|(t, _)| *t == request.target) {
            if data.len() > self.part {
                self.send_in_parts(request, *target, data);
                return;
            }
            self.conn
                .change_property8(
                    PropMode::REPLACE,
                    request.requestor,
                    request.property,
                    *target,
                    data,
                )
                .expect("data");
            request.property
        } else {
            x11rb::NONE
        };
        self.notify(request, property);
    }

    fn notify(&self, request: &SelectionRequestEvent, property: Atom) {
        let event = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property,
        };
        self.conn
            .send_event(false, request.requestor, EventMask::NO_EVENT, event)
            .expect("notify");
        self.conn.flush().expect("flush");
    }

    fn send_in_parts(&self, request: &SelectionRequestEvent, kind: Atom, data: &[u8]) {
        self.conn
            .change_window_attributes(
                request.requestor,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
            )
            .expect("watch the requestor");
        let size = u32::try_from(data.len()).expect("a small size");
        self.conn
            .change_property32(
                PropMode::REPLACE,
                request.requestor,
                request.property,
                self.incr,
                &[size],
            )
            .expect("announce");
        self.notify(request, request.property);
        for part in data.chunks(self.part).chain([&[][..]]) {
            loop {
                if let Event::PropertyNotify(notify) = next_event(&self.conn)
                    && notify.window == request.requestor
                    && notify.atom == request.property
                    && notify.state == Property::DELETE
                {
                    break;
                }
            }
            self.conn
                .change_property8(
                    PropMode::REPLACE,
                    request.requestor,
                    request.property,
                    kind,
                    part,
                )
                .expect("part");
            self.conn.flush().expect("flush");
        }
    }
}

/// What the application in front saw.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Pasted(Option<String>),
    Left,
}

/// How the application in front reacts to Control-V.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reaction {
    /// Asks for the clipboard right away.
    Paste,
    /// Asks only after this long, with the time of the key press.
    PasteLate(Duration),
}

/// How an application pastes: the key and the modifiers held with it, and the selection
/// it then reads.
#[derive(Debug, Clone, Copy)]
struct Pastes {
    /// The `WM_CLASS` class, which the window manager would announce as the active window's.
    /// `None`: no class and no active window, as without a window manager.
    class: Option<&'static str>,
    keysym: u32,
    modifiers: KeyButMask,
    selection: &'static str,
}

const V: u32 = 0x76;
const INSERT: u32 = 0xff63;

/// An ordinary application: Control-V pastes the clipboard.
const ORDINARY: Pastes = Pastes {
    class: None,
    keysym: V,
    modifiers: KeyButMask::CONTROL,
    selection: "CLIPBOARD",
};

/// The application the user types in: has the keyboard focus and pastes as `app` says.
struct Front {
    seen: Receiver<Seen>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// The connection that announced the window as active, to take that back.
    announced: Option<(RustConnection, Window)>,
}

impl Front {
    fn focus(reaction: Reaction) -> Self {
        Self::app(ORDINARY, reaction)
    }

    fn app(app: Pastes, reaction: Reaction) -> Self {
        let (conn, root) = connect();
        let window = window(
            &conn,
            root,
            EventMask::KEY_PRESS | EventMask::PROPERTY_CHANGE,
        );
        let announced = app.class.map(|class| {
            let wm_class = format!("{}\0{class}\0", class.to_lowercase());
            conn.change_property8(
                PropMode::REPLACE,
                window,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                wm_class.as_bytes(),
            )
            .expect("class");
            let (announcer, root) = connect();
            announcer
                .change_property32(
                    PropMode::REPLACE,
                    root,
                    atom(&announcer, "_NET_ACTIVE_WINDOW"),
                    AtomEnum::WINDOW,
                    &[window],
                )
                .expect("active window");
            announcer.sync().expect("sync");
            (announcer, root)
        });
        conn.map_window(window).expect("map");
        conn.sync().expect("sync");
        conn.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)
            .expect("focus");
        conn.sync().expect("sync");
        let paste = keycode(&conn, app.keysym);
        let left = keycode(&conn, 0xff51);
        let utf8 = atom(&conn, "UTF8_STRING");
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let (sender, seen) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let mut pending = VecDeque::new();
            while !stopped.load(Ordering::Relaxed) {
                let event = match pending.pop_front() {
                    Some(event) => Some(event),
                    None => conn.poll_for_event().expect("event"),
                };
                let Some(Event::KeyPress(press)) = event else {
                    if event.is_none() {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    continue;
                };
                if press.detail == left {
                    report(&sender, Seen::Left);
                } else if press.detail == paste
                    && press.state & (KeyButMask::CONTROL | KeyButMask::SHIFT) == app.modifiers
                {
                    if let Reaction::PasteLate(delay) = reaction {
                        std::thread::sleep(delay);
                    }
                    let pasted =
                        fetch(&conn, window, app.selection, utf8, press.time, &mut pending)
                            .map(|(_, bytes)| String::from_utf8(bytes).expect("UTF-8"));
                    report(&sender, Seen::Pasted(pasted));
                }
            }
        });
        Self {
            seen,
            stop,
            thread: Some(thread),
            announced,
        }
    }

    /// What it saw, waiting until it has seen `count` things.
    fn saw(&self, count: usize) -> Vec<Seen> {
        (0..count)
            .map(|_| self.seen.recv_timeout(PATIENCE).expect("seen"))
            .collect()
    }
}

fn report(sender: &Sender<Seen>, seen: Seen) {
    let _ = sender.send(seen);
}

impl Drop for Front {
    fn drop(&mut self) {
        if let Some((announcer, root)) = &self.announced {
            let active = atom(announcer, "_NET_ACTIVE_WINDOW");
            announcer
                .delete_property(*root, active)
                .expect("no active window");
            announcer.sync().expect("sync");
        }
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the front thread");
        }
    }
}

/// The key that types `sym` without modifiers.
fn keycode(conn: &RustConnection, sym: u32) -> Keycode {
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let mapping = conn
        .get_keyboard_mapping(min, max - min + 1)
        .expect("mapping")
        .reply()
        .expect("mapping");
    let per = usize::from(mapping.keysyms_per_keycode);
    let index = mapping
        .keysyms
        .chunks(per)
        .position(|syms| syms.first() == Some(&sym))
        .expect("a key for the symbol");
    min + u8::try_from(index).expect("a keycode")
}

/// Changes the clipboard watcher reported.
struct Reported {
    changes: Arc<Mutex<Vec<Change>>>,
    _watcher: Watcher,
}

impl Reported {
    fn watch() -> Self {
        let changes = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&changes);
        let watcher = Watcher::start(
            |_| true,
            move |change| recorded.lock().expect("changes").push(change),
        )
        .expect("watcher");
        Self {
            changes,
            _watcher: watcher,
        }
    }

    /// The changes so far, which are forgotten.
    fn take(&self, settle: Duration) -> Vec<Change> {
        std::thread::sleep(settle);
        std::mem::take(&mut *self.changes.lock().expect("changes"))
    }
}

fn insert(text: &str, caret: Option<usize>) {
    let options = InsertOptions {
        caret,
        ..InsertOptions::default()
    };
    insert_text(text, &options).expect("inserted");
}

const SECRET_HINT: &str = "x-kde-passwordManagerHint";

#[test]
#[ignore = "needs an X display"]
fn text_is_pasted_and_the_clipboard_comes_back_exactly() {
    let _turn = exclusive();
    let reported = Reported::watch();
    let binary: Vec<u8> = (0..=255).collect();
    let copied = Copied::offer(
        &[
            ("UTF8_STRING", b"the earlier copy"),
            (SECRET_HINT, b"secret"),
            ("application/x-spellbar-test", &binary),
        ],
        usize::MAX,
    );
    let before = reported.take(Duration::from_millis(500));
    assert_eq!(before.len(), 1, "the earlier copy was seen: {before:?}");

    let front = Front::focus(Reaction::Paste);
    let text = "Grüße 👋🏽\nvon Spellbar";
    let caret = text.find("von").expect("a caret");
    let started = Instant::now();
    insert(text, Some(caret));
    assert!(
        started.elapsed() < PASTE_TIMEOUT,
        "the paste was noticed: {:?}",
        started.elapsed()
    );
    let mut seen = front.saw(1 + "von Spellbar".len());
    assert_eq!(seen.remove(0), Seen::Pasted(Some(text.to_owned())));
    assert!(seen.iter().all(|seen| *seen == Seen::Left), "{seen:?}");

    let reader = Reader::new();
    assert_ne!(reader.owner(), copied.window, "the clipboard was taken");
    assert_ne!(reader.owner(), x11rb::NONE);
    assert_eq!(
        reader.read("UTF8_STRING").as_deref(),
        Some(&b"the earlier copy"[..])
    );
    assert_eq!(reader.read(SECRET_HINT).as_deref(), Some(&b"secret"[..]));
    assert_eq!(
        reader.read("application/x-spellbar-test"),
        Some(binary.clone())
    );
    let targets = reader.targets();
    for target in ["UTF8_STRING", SECRET_HINT, "application/x-spellbar-test"] {
        assert!(targets.iter().any(|t| t == target), "{targets:?}");
    }
    assert!(!targets.iter().any(|t| t == "STRING"), "{targets:?}");
    assert_eq!(reader.read("STRING"), None, "not offered before");

    let after = reported.take(Duration::from_millis(500));
    assert!(after.is_empty(), "the watcher saw the insertion: {after:?}");
}

#[test]
#[ignore = "needs an X display"]
fn an_empty_clipboard_is_left_empty() {
    let _turn = exclusive();
    let reader = Reader::new();
    reader.clear();
    let reported = Reported::watch();
    let front = Front::focus(Reaction::Paste);
    insert("from an empty clipboard", None);
    assert_eq!(
        front.saw(1),
        [Seen::Pasted(Some("from an empty clipboard".into()))]
    );
    assert_eq!(reader.owner(), x11rb::NONE);
    assert!(reported.take(Duration::from_millis(500)).is_empty());
}

#[test]
#[ignore = "needs an X display"]
fn large_data_goes_in_parts_both_ways() {
    let _turn = exclusive();
    let large: Vec<u8> = (0..600_000u32)
        .map(|i| u8::try_from(i % 251).expect("a byte"))
        .collect();
    let _copied = Copied::offer(
        &[("UTF8_STRING", b"small"), ("image/x-spellbar-test", &large)],
        64 * 1024,
    );
    let front = Front::focus(Reaction::Paste);
    let text = "0123456789abcdef".repeat(20_000);
    insert(&text, None);
    assert_eq!(front.saw(1), [Seen::Pasted(Some(text))]);
    let reader = Reader::new();
    assert_eq!(reader.read("image/x-spellbar-test"), Some(large));
    assert_eq!(reader.read("UTF8_STRING").as_deref(), Some(&b"small"[..]));
}

#[test]
#[ignore = "needs an X display"]
fn a_late_paste_still_gets_the_text_and_others_the_restored_copy() {
    let _turn = exclusive();
    let _copied = Copied::offer(&[("UTF8_STRING", b"restored")], usize::MAX);
    let front = Front::focus(Reaction::PasteLate(
        PASTE_TIMEOUT + Duration::from_millis(200),
    ));
    let started = Instant::now();
    insert("late", None);
    assert!(started.elapsed() >= PASTE_TIMEOUT, "waited for the paste");
    let reader = Reader::new();
    assert_eq!(
        reader.read("UTF8_STRING").as_deref(),
        Some(&b"restored"[..])
    );
    // The front asks with the time of its key press, from before the clipboard came back.
    assert_eq!(front.saw(1), [Seen::Pasted(Some("late".into()))]);
    assert_eq!(
        reader.read("UTF8_STRING").as_deref(),
        Some(&b"restored"[..])
    );
}

#[test]
#[ignore = "needs an X display"]
fn a_later_copy_of_this_process_takes_over_and_is_put_back_too() {
    let _turn = exclusive();
    let _copied = Copied::offer(&[("UTF8_STRING", b"first")], usize::MAX);
    let front = Front::focus(Reaction::Paste);
    insert("one", None);
    assert_eq!(front.saw(1), [Seen::Pasted(Some("one".into()))]);

    // The app copies through its own clipboard, which takes over from the owner.
    let mut clipboard = Clipboard::new().expect("clipboard");
    clipboard.write_text("copied in the app").expect("write");
    let reader = Reader::new();
    assert_eq!(
        reader.read("UTF8_STRING").as_deref(),
        Some(&b"copied in the app"[..])
    );

    insert("two", None);
    assert_eq!(front.saw(1), [Seen::Pasted(Some("two".into()))]);
    assert_eq!(
        reader.read("UTF8_STRING").as_deref(),
        Some(&b"copied in the app"[..])
    );
    assert_eq!(clipboard.read_text().as_deref(), Some("copied in the app"));
}

#[test]
#[ignore = "needs an X display"]
fn terminals_get_their_paste_chord() {
    let _turn = exclusive();
    let _copied = Copied::offer(&[("UTF8_STRING", b"before")], usize::MAX);
    let terminal = Pastes {
        class: Some("Gnome-terminal"),
        keysym: V,
        modifiers: KeyButMask::CONTROL | KeyButMask::SHIFT,
        selection: "CLIPBOARD",
    };
    let front = Front::app(terminal, Reaction::Paste);
    let started = Instant::now();
    insert("ls -la", None);
    assert!(started.elapsed() < PASTE_TIMEOUT, "the paste was noticed");
    assert_eq!(front.saw(1), [Seen::Pasted(Some("ls -la".into()))]);
    let reader = Reader::new();
    assert_eq!(reader.read("UTF8_STRING").as_deref(), Some(&b"before"[..]));
}

#[test]
#[ignore = "needs an X display"]
fn xterm_pastes_from_primary_which_comes_back_too() {
    let _turn = exclusive();
    let reported = Reported::watch();
    let _copied = Copied::offer(&[("UTF8_STRING", b"copied")], usize::MAX);
    let selected = Copied::offer_on("PRIMARY", &[("UTF8_STRING", b"selected")], usize::MAX);
    reported.take(Duration::from_millis(500));
    let xterm = Pastes {
        class: Some("XTerm"),
        keysym: INSERT,
        modifiers: KeyButMask::SHIFT,
        selection: "PRIMARY",
    };
    let front = Front::app(xterm, Reaction::Paste);
    let started = Instant::now();
    insert("echo hi", None);
    assert!(
        started.elapsed() < PASTE_TIMEOUT,
        "the paste from PRIMARY was noticed: {:?}",
        started.elapsed()
    );
    assert_eq!(front.saw(1), [Seen::Pasted(Some("echo hi".into()))]);

    let reader = Reader::new();
    assert_ne!(reader.owner_of("PRIMARY"), selected.window);
    assert_eq!(
        reader.read_from("PRIMARY", "UTF8_STRING").as_deref(),
        Some(&b"selected"[..])
    );
    assert_eq!(reader.read("UTF8_STRING").as_deref(), Some(&b"copied"[..]));
    let after = reported.take(Duration::from_millis(500));
    assert!(after.is_empty(), "the watcher saw the insertion: {after:?}");

    // Without a selection before, PRIMARY is given up again.
    drop(selected);
    reader.clear_selection("PRIMARY");
    insert("pwd", None);
    assert_eq!(front.saw(1), [Seen::Pasted(Some("pwd".into()))]);
    assert_eq!(reader.owner_of("PRIMARY"), x11rb::NONE);
}
