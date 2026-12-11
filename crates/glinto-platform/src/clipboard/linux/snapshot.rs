//! A saved copy of the X11 clipboard: the data of every target its owner offers.
//!
//! X11 keeps no copy of the clipboard anywhere: the owner hands out its data on request. So
//! the copy asks the owner for `TARGETS` and then for the data of every target it lists,
//! private ones such as `x-kde-passwordManagerHint` included, and keeps each answer exactly
//! as it came: type, format and bytes. Putting the copy back makes this process's
//! [`Owner`] the owner of the clipboard, serving those answers, until another application
//! takes the clipboard. The PRIMARY selection is saved and put back the same way.

use std::sync::Arc;
use std::time::Duration;

use x11rb::protocol::xproto::{Atom, AtomEnum};

use super::owner::{Offer, Owner, Selection};
use super::transfer::{Answer, Requestor};
use super::{intern, x11};
use crate::Result;
use crate::insert::MAX_SAVED_BYTES;

/// How long the owner gets to answer each request, and to send each part of large data.
const TIMEOUT: Duration = Duration::from_secs(1);

/// The most targets an owner can list that are read.
const MAX_TARGETS: usize = 1024;

/// Targets that ask the owner to do something or describe the selection itself rather than
/// hold data. The owner of a restored copy answers `TARGETS` and `TIMESTAMP` itself.
const META_TARGETS: [&[u8]; 7] = [
    b"TARGETS",
    b"MULTIPLE",
    b"TIMESTAMP",
    b"SAVE_TARGETS",
    b"DELETE",
    b"INSERT_SELECTION",
    b"INSERT_PROPERTY",
];

/// Everything that was on the clipboard, or on the PRIMARY selection.
#[derive(Debug)]
pub(crate) struct Snapshot {
    selection: Selection,
    /// `None` when nobody owned the selection.
    offer: Option<Arc<Offer>>,
}

impl Snapshot {
    /// Asks the clipboard's owner for all its data. Targets the owner refuses are left out:
    /// nobody could paste them anyway. Fails when the owner stops answering, or when the
    /// data exceeds [`MAX_SAVED_BYTES`]: nothing should replace a clipboard that cannot be put
    /// back.
    pub(crate) fn take() -> Result<Self> {
        Self::take_selection(Selection::Clipboard)
    }

    /// Asks the owner of `selection` for all its data, like [`Snapshot::take`].
    pub(crate) fn take_selection(selection: Selection) -> Result<Self> {
        let requestor = Requestor::connect("saving the clipboard")?;
        let conn = requestor.conn();
        let name = match selection {
            Selection::Clipboard => intern(conn, b"CLIPBOARD")?,
            Selection::Primary => AtomEnum::PRIMARY.into(),
        };
        if requestor.owner(name)? == x11rb::NONE {
            return Ok(Self {
                selection,
                offer: None,
            });
        }
        let targets_atom = intern(conn, b"TARGETS")?;
        let meta = META_TARGETS
            .iter()
            .map(|name| intern(conn, name))
            .collect::<Result<Vec<Atom>>>()?;
        let listed = match requestor.convert(name, targets_atom, MAX_TARGETS * 4, TIMEOUT)? {
            Answer::Data(data) => data.words(),
            // An owner that does not list its targets: try the text targets.
            Answer::Refused => vec![intern(conn, b"UTF8_STRING")?, AtomEnum::STRING.into()],
            Answer::Silent => return Err(silent()),
        };
        let mut items = Vec::new();
        let mut left = MAX_SAVED_BYTES;
        for target in wanted(&listed, &meta) {
            match requestor.convert(name, target, left, TIMEOUT)? {
                // A format of 0 means the owner said yes but left no property.
                Answer::Data(data) if data.format != 0 => {
                    left -= data.bytes.len();
                    items.push((target, data));
                }
                Answer::Data(_) | Answer::Refused => {
                    log::debug!("the clipboard owner refused target {target}");
                }
                Answer::Silent => return Err(silent()),
            }
        }
        Ok(Self {
            selection,
            offer: Some(Arc::new(Offer { items })),
        })
    }

    /// An empty selection, which [`Snapshot::restore`] gives up.
    pub(crate) fn empty(selection: Selection) -> Self {
        Self {
            selection,
            offer: None,
        }
    }

    /// Makes this process the owner of the selection, serving the saved data; or gives up
    /// the selection when nobody owned it.
    pub(crate) fn restore(&self) -> Result<()> {
        let owner = Owner::get()?;
        match &self.offer {
            Some(offer) => owner.own(self.selection, Arc::clone(offer)),
            None => owner.release(self.selection),
        }
    }
}

fn silent() -> crate::Error {
    x11("save the selection", "its owner did not answer in time")
}

/// The listed targets that hold data, each once, in the owner's order.
fn wanted(listed: &[Atom], meta: &[Atom]) -> Vec<Atom> {
    let mut wanted: Vec<Atom> = Vec::new();
    for &target in listed {
        if target != x11rb::NONE && !meta.contains(&target) && !wanted.contains(&target) {
            wanted.push(target);
        }
    }
    wanted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_and_repeated_targets_are_not_read() {
        let meta = [10, 11];
        assert_eq!(wanted(&[10, 5, 0, 6, 5, 11, 7], &meta), vec![5, 6, 7]);
    }
}
