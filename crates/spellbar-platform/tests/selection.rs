//! Reading the selection against a real X server. Ignored by default; run under Xvfb with
//! `DISPLAY=:81 cargo test -p spellbar-platform --test selection -- --ignored`. Start Xvfb with
//! `-noreset`: otherwise it resets whenever its last client disconnects, which happens
//! between tests and drops the connections of the next one.
//!
//! The selection is owned by a separate X connection, like another application, which
//! answers requests for it on a thread of its own.

#![cfg(target_os = "linux")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use spellbar_platform::selection::{Fallback, selected_text};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, Property, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent,
    Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// The selection and the active window are global: tests that use them take turns.
fn exclusive() -> MutexGuard<'static, ()> {
    static DISPLAY: Mutex<()> = Mutex::new(());
    DISPLAY.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read() -> Option<String> {
    selected_text(Fallback::CopyShortcut).expect("the selection")
}

/// How an owner offers its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Offer {
    /// As `UTF8_STRING`, in one piece.
    Utf8,
    /// As `UTF8_STRING`, in parts of this many bytes, as owners send large selections.
    Incremental(usize),
    /// Only as Latin-1 `STRING`, like old applications.
    Latin1,
}

/// An application that owns the PRIMARY selection until dropped, when it gives it up.
struct Owner {
    window: Window,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Owner {
    fn select(text: &str, offer: Offer) -> Self {
        let text = text.to_owned();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let (sender, receiver) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let server = Server::connect(text, offer);
            server
                .conn
                .set_selection_owner(server.window, AtomEnum::PRIMARY.into(), x11rb::CURRENT_TIME)
                .expect("own the selection");
            server.conn.sync().expect("sync");
            sender.send(server.window).expect("window");
            while !stopped.load(Ordering::Relaxed) {
                server.serve_pending();
            }
            server
                .conn
                .set_selection_owner(x11rb::NONE, AtomEnum::PRIMARY.into(), x11rb::CURRENT_TIME)
                .expect("give up the selection");
            server.conn.sync().expect("sync");
        });
        let window = receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("an owner window");
        Self {
            window,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the owner thread");
        }
    }
}

/// The owner's connection, answering requests for the selection.
struct Server {
    conn: RustConnection,
    window: Window,
    text: String,
    offer: Offer,
    targets: Atom,
    utf8: Atom,
    incr: Atom,
}

impl Server {
    fn connect(text: String, offer: Offer) -> Self {
        let (conn, screen) = x11rb::connect(None).expect("an X display");
        let root = conn.setup().roots[screen].root;
        let window = conn.generate_id().expect("id");
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new(),
        )
        .expect("window");
        let atom = |name: &[u8]| {
            conn.intern_atom(false, name)
                .expect("atom")
                .reply()
                .expect("atom")
                .atom
        };
        Self {
            targets: atom(b"TARGETS"),
            utf8: atom(b"UTF8_STRING"),
            incr: atom(b"INCR"),
            conn,
            window,
            text,
            offer,
        }
    }

    /// Answers the pending requests, or waits briefly when there are none.
    fn serve_pending(&self) {
        match self.conn.poll_for_event().expect("event") {
            Some(Event::SelectionRequest(request)) => self.answer(&request),
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(2)),
        }
    }

    fn answer(&self, request: &SelectionRequestEvent) {
        let string: Atom = AtomEnum::STRING.into();
        let served = if request.target == self.targets {
            self.conn
                .change_property32(
                    PropMode::REPLACE,
                    request.requestor,
                    request.property,
                    AtomEnum::ATOM,
                    &[self.targets, self.utf8, string],
                )
                .expect("targets");
            true
        } else if request.target == self.utf8 && self.offer != Offer::Latin1 {
            if let Offer::Incremental(part) = self.offer {
                self.send_incrementally(request, part);
                return;
            }
            self.put(request, self.utf8, self.text.as_bytes());
            true
        } else if request.target == string {
            let latin1: Vec<u8> = self
                .text
                .chars()
                .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
                .collect();
            self.put(request, string, &latin1);
            true
        } else {
            false
        };
        self.notify(
            request,
            if served {
                request.property
            } else {
                x11rb::NONE
            },
        );
    }

    fn put(&self, request: &SelectionRequestEvent, kind: Atom, bytes: &[u8]) {
        self.conn
            .change_property8(
                PropMode::REPLACE,
                request.requestor,
                request.property,
                kind,
                bytes,
            )
            .expect("put the selection");
    }

    fn notify(&self, request: &SelectionRequestEvent, property: Atom) {
        self.conn
            .send_event(
                false,
                request.requestor,
                EventMask::NO_EVENT,
                SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT,
                    sequence: 0,
                    time: request.time,
                    requestor: request.requestor,
                    selection: request.selection,
                    target: request.target,
                    property,
                },
            )
            .expect("notify");
        self.conn.flush().expect("flush");
    }

    /// The INCR protocol: announce the size, then put each part once the requestor has
    /// deleted the previous one, and end with an empty part.
    fn send_incrementally(&self, request: &SelectionRequestEvent, part: usize) {
        self.conn
            .change_window_attributes(
                request.requestor,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
            )
            .expect("watch the requestor");
        let size = u32::try_from(self.text.len()).expect("a small text");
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
        let parts = self.text.as_bytes().chunks(part).chain([&[][..]]);
        for bytes in parts {
            self.wait_for_deletion(request);
            self.put(request, self.utf8, bytes);
            self.conn.flush().expect("flush");
        }
    }

    fn wait_for_deletion(&self, request: &SelectionRequestEvent) {
        loop {
            let event = self.conn.wait_for_event().expect("event");
            if let Event::PropertyNotify(notify) = event
                && notify.window == request.requestor
                && notify.atom == request.property
                && notify.state == Property::DELETE
            {
                return;
            }
        }
    }
}

/// Sets `_NET_ACTIVE_WINDOW` like a window manager, and removes it when dropped.
struct ActiveWindow {
    conn: RustConnection,
    root: Window,
    atom: Atom,
}

impl ActiveWindow {
    fn set(window: Window) -> Self {
        let (conn, screen) = x11rb::connect(None).expect("an X display");
        let root = conn.setup().roots[screen].root;
        let atom = conn
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")
            .expect("atom")
            .reply()
            .expect("atom")
            .atom;
        conn.change_property32(PropMode::REPLACE, root, atom, AtomEnum::WINDOW, &[window])
            .expect("set the active window");
        conn.sync().expect("sync");
        Self { conn, root, atom }
    }
}

impl Drop for ActiveWindow {
    fn drop(&mut self) {
        let _ = self.conn.delete_property(self.root, self.atom);
        let _ = self.conn.sync();
    }
}

/// A window of a client other than the owner.
fn other_window() -> (RustConnection, Window) {
    let (conn, screen) = x11rb::connect(None).expect("an X display");
    let root = conn.setup().roots[screen].root;
    let window = conn.generate_id().expect("id");
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_OUTPUT,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new(),
    )
    .expect("window");
    conn.sync().expect("sync");
    (conn, window)
}

#[test]
#[ignore = "needs an X display"]
fn the_primary_selection_is_read() {
    let _turn = exclusive();
    let text = "Grüße, 世界 🌍\nsecond line";
    let _owner = Owner::select(text, Offer::Utf8);
    assert_eq!(read().as_deref(), Some(text));
    // The fallback makes no difference on X11.
    assert_eq!(
        selected_text(Fallback::Never)
            .expect("the selection")
            .as_deref(),
        Some(text)
    );
}

#[test]
#[ignore = "needs an X display"]
fn nothing_is_selected_without_an_owner() {
    let _turn = exclusive();
    drop(Owner::select("gone", Offer::Utf8));
    assert_eq!(read(), None);
    let _owner = Owner::select("", Offer::Utf8);
    assert_eq!(read(), None, "an empty selection");
}

#[test]
#[ignore = "needs an X display"]
fn large_selections_arrive_in_parts() {
    let _turn = exclusive();
    let text: String = "0123456789abcdef".repeat(4096);
    let _owner = Owner::select(&text, Offer::Incremental(10_000));
    assert_eq!(read(), Some(text));
}

#[test]
#[ignore = "needs an X display"]
fn latin1_owners_are_understood() {
    let _turn = exclusive();
    let _owner = Owner::select("café", Offer::Latin1);
    assert_eq!(read().as_deref(), Some("café"));
}

#[test]
#[ignore = "needs an X display"]
fn selections_of_applications_in_the_background_are_ignored() {
    let _turn = exclusive();
    let owner = Owner::select("stale", Offer::Utf8);
    let (_other, other) = other_window();
    {
        let _active = ActiveWindow::set(other);
        assert_eq!(read(), None, "another application is in front");
    }
    let _active = ActiveWindow::set(owner.window);
    assert_eq!(read().as_deref(), Some("stale"));
}
