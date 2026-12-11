//! Linux on X11: the PRIMARY selection, read when its owner is the application in front.
//!
//! On Wayland the selection would come from the primary selection protocol or a portal, and
//! whether its owner is in front cannot be told from outside the compositor; reading it is
//! not supported yet.

use std::time::Duration;

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{Atom, AtomEnum};

use super::Fallback;
use crate::clipboard::{Answer, Requestor, front_window, intern, same_client};
use crate::{Error, Result};

/// How long the owner of the selection gets to answer each request.
const TIMEOUT: Duration = Duration::from_secs(1);

/// The most text read from the selection. Larger selections are refused rather than read
/// into memory.
const MAX_BYTES: usize = 16 * 1024 * 1024;

pub(super) fn selected_text(_: Fallback) -> Result<Option<String>> {
    if crate::clipboard::is_wayland() {
        return Err(Error::unsupported(
            "reading the selected text on Wayland, which needs the primary selection protocol \
             or a desktop portal that is not available yet",
        ));
    }
    Reader::connect()?.read()
}

/// A connection with a window to receive the selection on.
struct Reader {
    requestor: Requestor,
    utf8: Atom,
    active_window: Atom,
}

impl Reader {
    fn connect() -> Result<Self> {
        let requestor = Requestor::connect("reading the selected text")?;
        let utf8 = intern(requestor.conn(), b"UTF8_STRING")?;
        let active_window = intern(requestor.conn(), b"_NET_ACTIVE_WINDOW")?;
        Ok(Self {
            requestor,
            utf8,
            active_window,
        })
    }

    fn read(&self) -> Result<Option<String>> {
        let owner = self.requestor.owner(AtomEnum::PRIMARY.into())?;
        if owner == x11rb::NONE {
            return Ok(None);
        }
        let conn = self.requestor.conn();
        let mask = conn.setup().resource_id_mask;
        if let Some(front) = front_window(conn, self.requestor.root(), self.active_window)
            && !same_client(owner, front, mask)
        {
            log::debug!("the primary selection belongs to an application that is not in front");
            return Ok(None);
        }
        if let Some(bytes) = self.convert(self.utf8)? {
            return Ok(text(String::from_utf8_lossy(&bytes).into_owned()));
        }
        // Owners that predate UTF-8 offer Latin-1 as STRING.
        if let Some(bytes) = self.convert(AtomEnum::STRING.into())? {
            return Ok(text(bytes.iter().map(|&byte| char::from(byte)).collect()));
        }
        Ok(None)
    }

    /// Asks the owner for the selection as `target`. `None` when it refuses or does not
    /// answer in time.
    fn convert(&self, target: Atom) -> Result<Option<Vec<u8>>> {
        let answer =
            self.requestor
                .convert(AtomEnum::PRIMARY.into(), target, MAX_BYTES, TIMEOUT)?;
        Ok(match answer {
            Answer::Data(data) => Some(data.bytes),
            Answer::Refused => None,
            Answer::Silent => {
                log::debug!("the owner of the primary selection did not answer in time");
                None
            }
        })
    }
}

/// Selected text, `None` for an empty selection.
fn text(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_selections_are_none() {
        assert_eq!(text(String::new()), None);
        assert_eq!(text("a".into()), Some("a".into()));
    }
}
