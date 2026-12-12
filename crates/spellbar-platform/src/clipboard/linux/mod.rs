//! Linux: the X11 clipboard selection, watched with `XFixes`. On Wayland this is the Xwayland
//! selection, which compositors keep in sync with the Wayland clipboard.

use std::os::fd::{AsRawFd, RawFd};
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;

use super::{ChangeSource, Marks, SourceApp};
use crate::{Error, Result};

mod owner;
mod snapshot;
mod transfer;

pub(crate) use owner::{Owner, PasteWatch, Selection};
pub(crate) use snapshot::Snapshot;
pub(crate) use transfer::{Answer, Requestor};

/// Target that password managers offer, with the value `secret`, to keep a copy out of
/// clipboard histories. Its presence is enough: nothing else offers it.
const PASSWORD_HINT: &[u8] = b"x-kde-passwordManagerHint";

/// How long the selection owner gets to answer which targets it offers.
const TARGETS_TIMEOUT: Duration = Duration::from_millis(500);

struct Atoms {
    clipboard: Atom,
    targets: Atom,
    property: Atom,
    password_hint: Atom,
    active_window: Atom,
}

pub(super) struct X11Source {
    conn: RustConnection,
    window: Window,
    root: Window,
    atoms: Atoms,
}

pub(super) fn change_source() -> Result<Box<dyn ChangeSource>> {
    Ok(Box::new(X11Source::connect()?))
}

pub(super) fn frontmost_app() -> Option<SourceApp> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    let active = intern(&conn, b"_NET_ACTIVE_WINDOW").ok()?;
    active_app(&conn, root, active)
}

impl X11Source {
    fn connect() -> Result<Self> {
        let (conn, screen) = x11rb::connect(None).map_err(|err| {
            Error::unsupported(format!("watching the clipboard needs an X display: {err}"))
        })?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| x11("find the screen", "no such screen"))?
            .root;
        conn.xfixes_query_version(5, 0)
            .map_err(|err| x11("query XFixes", err))?
            .reply()
            .map_err(|err| Error::unsupported(format!("the XFixes extension: {err}")))?;
        let window = conn
            .generate_id()
            .map_err(|err| x11("create a window", err))?;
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
        .map_err(|err| x11("create a window", err))?;
        let atoms = Atoms {
            clipboard: intern(&conn, b"CLIPBOARD")?,
            targets: intern(&conn, b"TARGETS")?,
            property: intern(&conn, b"SPELLBAR_CLIPBOARD_TARGETS")?,
            password_hint: intern(&conn, PASSWORD_HINT)?,
            active_window: intern(&conn, b"_NET_ACTIVE_WINDOW")?,
        };
        conn.xfixes_select_selection_input(
            window,
            atoms.clipboard,
            SelectionEventMask::SET_SELECTION_OWNER,
        )
        .map_err(|err| x11("watch the clipboard", err))?;
        conn.flush()
            .map_err(|err| x11("watch the clipboard", err))?;
        Ok(Self {
            conn,
            window,
            root,
            atoms,
        })
    }

    /// Asks the new owner which targets it offers and looks for the password hint.
    fn marks(&self, time: u32) -> Result<Marks> {
        self.conn
            .convert_selection(
                self.window,
                self.atoms.clipboard,
                self.atoms.targets,
                self.atoms.property,
                time,
            )
            .map_err(|err| x11("ask for targets", err))?;
        self.conn
            .flush()
            .map_err(|err| x11("ask for targets", err))?;
        let deadline = Instant::now() + TARGETS_TIMEOUT;
        while let Some(event) = next_event(&self.conn, deadline)? {
            let Event::SelectionNotify(notify) = event else {
                continue;
            };
            if notify.requestor != self.window || notify.selection != self.atoms.clipboard {
                continue;
            }
            if notify.property == u32::from(AtomEnum::NONE) {
                return Ok(own_marks());
            }
            let reply = self
                .conn
                .get_property(true, self.window, notify.property, AtomEnum::ATOM, 0, 4096)
                .map_err(|err| x11("read targets", err))?
                .reply()
                .map_err(|err| x11("read targets", err))?;
            let concealed = reply
                .value32()
                .is_some_and(|mut targets| targets.any(|t| t == self.atoms.password_hint));
            return Ok(Marks {
                concealed,
                ..own_marks()
            });
        }
        // No answer in time: the copy is read like any other, as other clipboard tools do.
        log::debug!("the clipboard owner did not list its targets in time");
        Ok(own_marks())
    }
}

/// Marks without concealed or transient content: only whether this process made the change.
fn own_marks() -> Marks {
    Marks {
        own: super::own::is_own(None),
        ..Marks::default()
    }
}

impl ChangeSource for X11Source {
    fn next_change(&mut self, timeout: Duration) -> Result<Option<Marks>> {
        let deadline = Instant::now() + timeout;
        while let Some(event) = next_event(&self.conn, deadline)? {
            if let Event::XfixesSelectionNotify(notify) = event
                && notify.selection == self.atoms.clipboard
                && notify.owner != x11rb::NONE
            {
                // This process took the clipboard with a timestamp it marked: nothing to ask.
                if super::own::is_own(Some(u64::from(notify.selection_timestamp))) {
                    return Ok(Some(Marks {
                        own: true,
                        ..Marks::default()
                    }));
                }
                return self.marks(notify.timestamp).map(Some);
            }
        }
        Ok(None)
    }

    fn frontmost_app(&mut self) -> Option<SourceApp> {
        active_app(&self.conn, self.root, self.atoms.active_window)
    }
}

impl Drop for X11Source {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.window);
        let _ = self.conn.flush();
    }
}

/// The next event on `conn`, waiting until `deadline`.
fn next_event(conn: &RustConnection, deadline: Instant) -> Result<Option<Event>> {
    loop {
        if let Some(event) = conn
            .poll_for_event()
            .map_err(|err| x11("read events", err))?
        {
            return Ok(Some(event));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        wait_readable(&[conn.stream().as_raw_fd()], Some(deadline))?;
    }
}

/// Waits until one of `fds` has data to read or `deadline` passes (`None`: no limit). Also
/// returns early when a signal interrupts the wait.
fn wait_readable(fds: &[RawFd], deadline: Option<Instant>) -> Result<()> {
    let mut polled: Vec<libc::pollfd> = fds
        .iter()
        .map(|&fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    let timeout = deadline.map_or(-1, |deadline| {
        let left = deadline.saturating_duration_since(Instant::now());
        // Round up, so that the wait does not end just before the deadline.
        i32::try_from(left.as_micros().div_ceil(1000)).unwrap_or(i32::MAX)
    });
    let count = libc::nfds_t::try_from(polled.len()).unwrap_or(libc::nfds_t::MAX);
    // SAFETY: `polled` holds `count` valid, initialised pollfds and lives across the call.
    let ready = unsafe { libc::poll(polled.as_mut_ptr(), count, timeout) };
    if ready < 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::Interrupted {
            return Err(x11("wait for events", err));
        }
    }
    Ok(())
}

/// The class of the active window, from `_NET_ACTIVE_WINDOW` and `WM_CLASS`.
fn active_app(conn: &RustConnection, root: Window, active_window: Atom) -> Option<SourceApp> {
    let active = conn
        .get_property(false, root, active_window, AtomEnum::WINDOW, 0, 1)
        .ok()?
        .reply()
        .ok()?
        .value32()?
        .next()
        .filter(|&window| window != x11rb::NONE)?;
    let class = conn
        .get_property(false, active, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)
        .ok()?
        .reply()
        .ok()?;
    let (instance, class) = parse_wm_class(&class.value)?;
    let class = if class.is_empty() { instance } else { class };
    Some(SourceApp {
        id: class.clone(),
        name: class,
    })
}

/// The window of the application in front: the active window that the window manager
/// announces, or else the window with the input focus.
pub(crate) fn front_window(
    conn: &RustConnection,
    root: Window,
    active_window: Atom,
) -> Option<Window> {
    let active = conn
        .get_property(false, root, active_window, AtomEnum::WINDOW, 0, 1)
        .ok()?
        .reply()
        .ok()
        .and_then(|reply| reply.value32()?.next())
        .filter(|&window| window != x11rb::NONE);
    active.or_else(|| {
        let focus = conn.get_input_focus().ok()?.reply().ok()?.focus;
        (![x11rb::NONE, POINTER_ROOT, root].contains(&focus)).then_some(focus)
    })
}

/// `PointerRoot`, an input focus that follows the pointer instead of naming a window.
const POINTER_ROOT: Window = 1;

/// Whether two windows were created by the same X client. The server hands every client a
/// range of resource ids: the bits outside the resource id mask name the client.
pub(crate) fn same_client(a: Window, b: Window, mask: u32) -> bool {
    a & !mask == b & !mask
}

/// Whether this is a Wayland session, where the X display (if any) is Xwayland and sees
/// neither the keyboard nor the selections of Wayland applications.
pub(crate) fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
        || std::env::var_os("XDG_SESSION_TYPE").is_some_and(|value| value == "wayland")
}

/// `WM_CLASS` is the instance name and the class name, each terminated by a NUL.
pub(crate) fn parse_wm_class(value: &[u8]) -> Option<(String, String)> {
    let mut parts = value.split(|&b| b == 0);
    let instance = String::from_utf8_lossy(parts.next()?).into_owned();
    let class = String::from_utf8_lossy(parts.next().unwrap_or_default()).into_owned();
    (!instance.is_empty() || !class.is_empty()).then_some((instance, class))
}

pub(crate) fn intern(conn: &RustConnection, name: &[u8]) -> Result<Atom> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_belong_to_the_client_in_their_high_bits() {
        let mask = 0x001f_ffff;
        assert!(same_client(0x0420_0001, 0x0420_0abc, mask));
        assert!(!same_client(0x0420_0001, 0x0440_0001, mask));
    }

    #[test]
    fn wm_class_is_split_at_nul() {
        assert_eq!(
            parse_wm_class(b"gnome-terminal-server\0Gnome-terminal\0"),
            Some(("gnome-terminal-server".into(), "Gnome-terminal".into()))
        );
        assert_eq!(
            parse_wm_class(b"xterm\0"),
            Some(("xterm".into(), String::new()))
        );
        assert_eq!(parse_wm_class(b""), None);
    }
}
