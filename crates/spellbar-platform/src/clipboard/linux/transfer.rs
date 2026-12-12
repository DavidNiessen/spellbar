//! Asking the owner of an X11 selection for its data: `ConvertSelection`, the answer in a
//! property of our window, and the incremental (`INCR`) protocol for large data.

use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, Property, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;

use super::{intern, next_event, x11};
use crate::{Error, Result};

/// Data of a selection target as its owner sent it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Data {
    /// The type of the property, such as `UTF8_STRING` or `ATOM`.
    pub kind: Atom,
    /// 8, 16 or 32: how the server orders the bytes of each item.
    pub format: u8,
    /// The items, in this client's byte order.
    pub bytes: Vec<u8>,
}

/// Selection data can hold anything that was copied: only its shape is printed.
impl std::fmt::Debug for Data {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Data")
            .field("kind", &self.kind)
            .field("format", &self.format)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

impl Data {
    /// The items of 32-bit data, such as the atoms of a `TARGETS` answer.
    pub(crate) fn words(&self) -> Vec<u32> {
        if self.format != 32 {
            return Vec::new();
        }
        self.bytes
            .chunks_exact(4)
            .map(|word| u32::from_ne_bytes([word[0], word[1], word[2], word[3]]))
            .collect()
    }
}

/// How the owner of a selection answered a request.
#[derive(Debug)]
pub(crate) enum Answer {
    /// It sent the data.
    Data(Data),
    /// It does not offer the target, or nobody owns the selection.
    Refused,
    /// It did not answer within the timeout.
    Silent,
}

/// A connection with a window to receive selection data on.
pub(crate) struct Requestor {
    conn: RustConnection,
    root: Window,
    window: Window,
    property: Atom,
    incr: Atom,
}

impl Requestor {
    /// Connects to the X display. `purpose` completes "… needs an X display" in the error
    /// when there is none.
    pub(crate) fn connect(purpose: &str) -> Result<Self> {
        let (conn, screen) = x11rb::connect(None)
            .map_err(|err| Error::unsupported(format!("{purpose} needs an X display: {err}")))?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| x11("find the screen", "no such screen"))?
            .root;
        let window = conn
            .generate_id()
            .map_err(|err| x11("create a window", err))?;
        // Property changes announce the parts of data sent incrementally.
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
        let property = intern(&conn, b"SPELLBAR_SELECTION")?;
        let incr = intern(&conn, b"INCR")?;
        Ok(Self {
            conn,
            root,
            window,
            property,
            incr,
        })
    }

    pub(crate) fn conn(&self) -> &RustConnection {
        &self.conn
    }

    pub(crate) fn root(&self) -> Window {
        self.root
    }

    /// The window that owns `selection`, [`x11rb::NONE`] when nobody does.
    pub(crate) fn owner(&self, selection: Atom) -> Result<Window> {
        Ok(self
            .conn
            .get_selection_owner(selection)
            .map_err(|err| x11("find the selection owner", err))?
            .reply()
            .map_err(|err| x11("find the selection owner", err))?
            .owner)
    }

    /// Asks the owner of `selection` for its data as `target`. Waits up to `timeout` for the
    /// answer and for each part of an incremental transfer. Data larger than `limit` bytes is
    /// refused with an error rather than read into memory.
    pub(crate) fn convert(
        &self,
        selection: Atom,
        target: Atom,
        limit: usize,
        timeout: Duration,
    ) -> Result<Answer> {
        self.conn
            .convert_selection(
                self.window,
                selection,
                target,
                self.property,
                x11rb::CURRENT_TIME,
            )
            .map_err(|err| x11("ask for the selection", err))?;
        self.conn
            .flush()
            .map_err(|err| x11("ask for the selection", err))?;
        let deadline = Instant::now() + timeout;
        loop {
            let Some(event) = next_event(&self.conn, deadline)? else {
                return Ok(Answer::Silent);
            };
            let Event::SelectionNotify(notify) = event else {
                continue;
            };
            // A late answer to an earlier request names another target.
            if notify.requestor != self.window
                || notify.selection != selection
                || notify.target != target
            {
                continue;
            }
            if notify.property == x11rb::NONE {
                return Ok(Answer::Refused);
            }
            return self.take_property(limit, timeout).map(Answer::Data);
        }
    }

    /// Reads and deletes the property the owner put the data in, following the incremental
    /// transfer of large data.
    fn take_property(&self, limit: usize, timeout: Duration) -> Result<Data> {
        let first = self.take_value(limit)?;
        if first.kind != self.incr {
            return Ok(first);
        }
        // The INCR property holds a lower bound of the size.
        if first
            .words()
            .first()
            .is_some_and(|&size| usize::try_from(size).unwrap_or(usize::MAX) > limit)
        {
            return Err(x11("read the selection", "the data is too large"));
        }
        // Deleting the INCR property (done above) asks for the first part; each part
        // arrives as a new value, and an empty one ends the transfer.
        let mut data: Option<Data> = None;
        loop {
            let deadline = Instant::now() + timeout;
            let part = loop {
                let Some(event) = next_event(&self.conn, deadline)? else {
                    return Err(x11("read the selection", "the owner stopped sending it"));
                };
                if let Event::PropertyNotify(notify) = event
                    && notify.window == self.window
                    && notify.atom == self.property
                    && notify.state == Property::NEW_VALUE
                {
                    let read = data.as_ref().map_or(0, |data| data.bytes.len());
                    break self.take_value(limit - read)?;
                }
            };
            if part.bytes.is_empty() {
                return Ok(data.unwrap_or(Data {
                    kind: part.kind,
                    format: part.format,
                    bytes: Vec::new(),
                }));
            }
            match &mut data {
                Some(data) => data.bytes.extend_from_slice(&part.bytes),
                None => data = Some(part),
            }
        }
    }

    /// The type, format and bytes of the property, which is deleted. Fails when it holds more
    /// than `limit` bytes.
    fn take_value(&self, limit: usize) -> Result<Data> {
        let words = u32::try_from(limit.div_ceil(4)).unwrap_or(u32::MAX);
        let reply = self
            .conn
            .get_property(true, self.window, self.property, AtomEnum::ANY, 0, words)
            .map_err(|err| x11("read the selection", err))?
            .reply()
            .map_err(|err| x11("read the selection", err))?;
        if reply.bytes_after > 0 || reply.value.len() > limit {
            // A partial read leaves the property in place; it is replaced by the next answer.
            return Err(x11("read the selection", "the data is too large"));
        }
        Ok(Data {
            kind: reply.type_,
            format: reply.format,
            bytes: reply.value,
        })
    }
}

impl Drop for Requestor {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.window);
        let _ = self.conn.flush();
    }
}
