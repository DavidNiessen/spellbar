//! The clipboard against a real display server. Ignored by default; run with
//! `cargo test -p spellbar-platform --test clipboard -- --ignored` in a desktop session (or under
//! Xvfb on Linux).

use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use spellbar_platform::clipboard::{Change, Clipboard, Contents, Image, Watcher};

/// The clipboard is global: tests that use it take turns.
fn exclusive() -> MutexGuard<'static, ()> {
    static CLIPBOARD: Mutex<()> = Mutex::new(());
    CLIPBOARD.lock().unwrap_or_else(PoisonError::into_inner)
}

#[test]
#[ignore = "needs a desktop session"]
fn copies_round_trip_and_are_reported() {
    let _turn = exclusive();
    let (sender, receiver) = mpsc::channel();
    let _watcher = Watcher::start(
        |_| true,
        move |change| {
            let _ = sender.send(change);
        },
    )
    .expect("watcher");
    let mut clipboard = Clipboard::new().expect("clipboard");

    clipboard
        .write(&Contents::text("spellbar clipboard test"))
        .expect("write text");
    let change = receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("a change");
    let Change::Copied { contents, .. } = change else {
        panic!("unexpected {change:?}");
    };
    assert_eq!(contents.text.as_deref(), Some("spellbar clipboard test"));

    let image = Image {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
    };
    clipboard
        .write(&Contents {
            image: Some(image.clone()),
            ..Contents::default()
        })
        .expect("write image");
    let change = receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("a change");
    let Change::Copied { contents, .. } = change else {
        panic!("unexpected {change:?}");
    };
    assert_eq!(contents.image, Some(image));
    assert_eq!(
        clipboard.read().image.map(|i| (i.width, i.height)),
        Some((2, 1))
    );
}

/// A password manager's copy: an X11 selection owner that offers the password hint target.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs an X display"]
fn password_manager_copies_are_skipped_unread() {
    let _turn = exclusive();
    let (sender, receiver) = mpsc::channel();
    let _watcher = Watcher::start(
        |_| true,
        move |change| {
            let _ = sender.send(change);
        },
    )
    .expect("watcher");

    let owner = x11_owner::PasswordOwner::take_clipboard();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let change = loop {
        if let Ok(change) = receiver.try_recv() {
            break change;
        }
        assert!(std::time::Instant::now() < deadline, "no change reported");
        owner.answer_requests();
    };
    assert!(
        matches!(
            change,
            Change::Skipped {
                reason: spellbar_platform::clipboard::Skipped::Concealed,
                ..
            }
        ),
        "{change:?}"
    );
    assert!(!owner.text_was_read(), "the password was read");
}

#[cfg(target_os = "linux")]
mod x11_owner {
    use std::cell::Cell;
    use std::time::Duration;

    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{
        Atom, AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode,
        SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, WindowClass,
    };
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;

    /// Owns the clipboard like a password manager: it offers text and the password hint.
    pub struct PasswordOwner {
        conn: RustConnection,
        targets: Atom,
        utf8: Atom,
        hint: Atom,
        text_read: Cell<bool>,
    }

    impl PasswordOwner {
        pub fn take_clipboard() -> Self {
            let (conn, screen) = x11rb::connect(None).expect("display");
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
                WindowClass::INPUT_ONLY,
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
            let clipboard = atom(b"CLIPBOARD");
            let owner = Self {
                targets: atom(b"TARGETS"),
                utf8: atom(b"UTF8_STRING"),
                hint: atom(b"x-kde-passwordManagerHint"),
                text_read: Cell::new(false),
                conn,
            };
            owner
                .conn
                .set_selection_owner(window, clipboard, x11rb::CURRENT_TIME)
                .expect("own");
            owner.conn.flush().expect("flush");
            owner
        }

        /// Answers the pending selection requests, or waits briefly when there are none.
        pub fn answer_requests(&self) {
            match self.conn.poll_for_event().expect("event") {
                Some(Event::SelectionRequest(request)) => self.answer(&request),
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }

        pub fn text_was_read(&self) -> bool {
            self.text_read.get()
        }

        fn answer(&self, request: &SelectionRequestEvent) {
            if request.target == self.targets {
                self.conn
                    .change_property32(
                        PropMode::REPLACE,
                        request.requestor,
                        request.property,
                        AtomEnum::ATOM,
                        &[self.targets, self.utf8, self.hint],
                    )
                    .expect("targets");
            } else {
                self.text_read.set(true);
                self.conn
                    .change_property8(
                        PropMode::REPLACE,
                        request.requestor,
                        request.property,
                        self.utf8,
                        b"hunter2",
                    )
                    .expect("text");
            }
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
                        property: request.property,
                    },
                )
                .expect("notify");
            self.conn.flush().expect("flush");
        }
    }
}
