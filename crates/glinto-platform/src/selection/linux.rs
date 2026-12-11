//! Linux on X11: the PRIMARY selection, read when its owner is the application in front.
//!
//! On Wayland the selection would come from the primary selection protocol or a portal, and
//! whether its owner is in front cannot be told from outside the compositor; reading it is
//! not supported yet.

use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, Property, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;

use super::Fallback;
use crate::clipboard::{intern, next_event, x11};
use crate::{Error, Result};

/// How long the owner of the selection gets to answer each request.
const TIMEOUT: Duration = Duration::from_secs(1);

/// The most text read from the selection. Larger selections are refused rather than read
/// into memory.
const MAX_BYTES: usize = 16 * 1024 * 1024;

/// `PointerRoot`, an input focus that follows the pointer instead of naming a window.
const POINTER_ROOT: Window = 1;

pub(super) fn selected_text(_: Fallback) -> Result<Option<String>> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
        || std::env::var_os("XDG_SESSION_TYPE").is_some_and(|value| value == "wayland");
    if wayland {
        return Err(Error::unsupported(
            "reading the selected text on Wayland, which needs the primary selection protocol \
             or a desktop portal that is not available yet",
        ));
    }
    Reader::connect()?.read()
}

struct Atoms {
    utf8: Atom,
    incr: Atom,
    property: Atom,
    active_window: Atom,
}

/// A connection with a window to receive the selection on.
struct Reader {
    conn: RustConnection,
    root: Window,
    window: Window,
    atoms: Atoms,
}

impl Reader {
    fn connect() -> Result<Self> {
        let (conn, screen) = x11rb::connect(None).map_err(|err| {
            Error::unsupported(format!(
                "reading the selected text needs an X display: {err}"
            ))
        })?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| x11("find the screen", "no such screen"))?
            .root;
        let window = conn
            .generate_id()
            .map_err(|err| x11("create a window", err))?;
        // Property changes announce the parts of a selection sent incrementally.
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
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )
        .map_err(|err| x11("create a window", err))?;
        let atoms = Atoms {
            utf8: intern(&conn, b"UTF8_STRING")?,
            incr: intern(&conn, b"INCR")?,
            property: intern(&conn, b"GLINTO_SELECTION")?,
            active_window: intern(&conn, b"_NET_ACTIVE_WINDOW")?,
        };
        Ok(Self {
            conn,
            root,
            window,
            atoms,
        })
    }

    fn read(&self) -> Result<Option<String>> {
        let owner = self
            .conn
            .get_selection_owner(AtomEnum::PRIMARY.into())
            .map_err(|err| x11("find the selection owner", err))?
            .reply()
            .map_err(|err| x11("find the selection owner", err))?
            .owner;
        if owner == x11rb::NONE {
            return Ok(None);
        }
        let mask = self.conn.setup().resource_id_mask;
        if let Some(front) = self.front_window()
            && !same_client(owner, front, mask)
        {
            log::debug!("the primary selection belongs to an application that is not in front");
            return Ok(None);
        }
        if let Some(bytes) = self.convert(self.atoms.utf8)? {
            return Ok(text(String::from_utf8_lossy(&bytes).into_owned()));
        }
        // Owners that predate UTF-8 offer Latin-1 as STRING.
        if let Some(bytes) = self.convert(AtomEnum::STRING.into())? {
            return Ok(text(bytes.iter().map(|&byte| char::from(byte)).collect()));
        }
        Ok(None)
    }

    /// The window of the application in front: the active window that the window manager
    /// announces, or else the window with the input focus.
    fn front_window(&self) -> Option<Window> {
        let active = self
            .conn
            .get_property(
                false,
                self.root,
                self.atoms.active_window,
                AtomEnum::WINDOW,
                0,
                1,
            )
            .ok()?
            .reply()
            .ok()
            .and_then(|reply| reply.value32()?.next())
            .filter(|&window| window != x11rb::NONE);
        active.or_else(|| {
            let focus = self.conn.get_input_focus().ok()?.reply().ok()?.focus;
            (![x11rb::NONE, POINTER_ROOT, self.root].contains(&focus)).then_some(focus)
        })
    }

    /// Asks the owner for the selection as `target`. `None` when it refuses or does not
    /// answer in time.
    fn convert(&self, target: Atom) -> Result<Option<Vec<u8>>> {
        self.conn
            .convert_selection(
                self.window,
                AtomEnum::PRIMARY.into(),
                target,
                self.atoms.property,
                x11rb::CURRENT_TIME,
            )
            .map_err(|err| x11("ask for the selection", err))?;
        self.conn
            .flush()
            .map_err(|err| x11("ask for the selection", err))?;
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let Some(event) = next_event(&self.conn, deadline)? else {
                log::debug!("the owner of the primary selection did not answer in time");
                return Ok(None);
            };
            let Event::SelectionNotify(notify) = event else {
                continue;
            };
            if notify.requestor != self.window || notify.selection != AtomEnum::PRIMARY.into() {
                continue;
            }
            if notify.property == x11rb::NONE {
                return Ok(None);
            }
            return self.take_property().map(Some);
        }
    }

    /// Reads and deletes the property the owner put the selection in, following the
    /// incremental transfer of large selections.
    fn take_property(&self) -> Result<Vec<u8>> {
        let (kind, bytes) = self.take_value()?;
        if kind != self.atoms.incr {
            return Ok(bytes);
        }
        // Deleting the INCR property (done above) asks for the first part; each part
        // arrives as a new value, and an empty one ends the transfer.
        let mut text = Vec::new();
        loop {
            let deadline = Instant::now() + TIMEOUT;
            let part = loop {
                let Some(event) = next_event(&self.conn, deadline)? else {
                    return Err(x11("read the selection", "the owner stopped sending it"));
                };
                if let Event::PropertyNotify(notify) = event
                    && notify.window == self.window
                    && notify.atom == self.atoms.property
                    && notify.state == Property::NEW_VALUE
                {
                    break self.take_value()?.1;
                }
            };
            if part.is_empty() {
                return Ok(text);
            }
            if text.len() + part.len() > MAX_BYTES {
                return Err(x11("read the selection", "the selection is too large"));
            }
            text.extend_from_slice(&part);
        }
    }

    /// The type and the bytes of the selection property, which is deleted.
    fn take_value(&self) -> Result<(Atom, Vec<u8>)> {
        let max_words = u32::try_from(MAX_BYTES / 4).unwrap_or(u32::MAX);
        let reply = self
            .conn
            .get_property(
                true,
                self.window,
                self.atoms.property,
                AtomEnum::ANY,
                0,
                max_words,
            )
            .map_err(|err| x11("read the selection", err))?
            .reply()
            .map_err(|err| x11("read the selection", err))?;
        if reply.bytes_after > 0 {
            return Err(x11("read the selection", "the selection is too large"));
        }
        Ok((reply.type_, reply.value))
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.window);
        let _ = self.conn.flush();
    }
}

/// Whether two windows were created by the same X client. The server hands every client a
/// range of resource ids: the bits outside the resource id mask name the client.
fn same_client(a: Window, b: Window, mask: u32) -> bool {
    a & !mask == b & !mask
}

/// Selected text, `None` for an empty selection.
fn text(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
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
    fn empty_selections_are_none() {
        assert_eq!(text(String::new()), None);
        assert_eq!(text("a".into()), Some("a".into()));
    }
}
