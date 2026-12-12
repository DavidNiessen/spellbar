//! Paste sequentially (CLIP-1): put several clips on the clipboard one after another, so the
//! user pastes them in turn with the usual paste shortcut.
//!
//! The user picks the first clip in the history; the sequence holds it and every clip copied
//! after it, oldest first, the order they were copied in. The first one goes on the
//! clipboard right away. Each time the keyboard monitor reports the paste shortcut
//! ([`ResetCause::Paste`]) in another application, the next clip replaces it once the
//! application has had [`SETTLE`] to read the clipboard. After the last one is pasted, the
//! sequence ends and the last clip stays on the clipboard.
//!
//! Copying anything else ends the sequence, as does starting another. Pastes in the app's own
//! windows do not count, and neither do the pastes the app sends itself (snippets, "Paste to
//! Active App"), since the monitor never reports injected keys. Pasting with the mouse or a
//! menu cannot be seen, so the next clip then only comes with the next paste shortcut.

use std::collections::VecDeque;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use spellbar_core::ActionError;
use spellbar_platform::keyboard::{KeyEvent, ResetCause};

use super::{ClipboardService, content, identity_hash};

/// How long an application gets to read the clipboard after the paste shortcut before the
/// next clip replaces it. Applications read it while they handle the shortcut, within a few
/// milliseconds; the margin covers busy ones.
pub const SETTLE: Duration = Duration::from_millis(300);

/// A running sequence.
#[derive(Debug)]
pub(super) struct Sequence {
    /// The clips still to put on the clipboard, in order.
    queue: VecDeque<i64>,
    /// How many clips the sequence started with.
    total: usize,
    /// Which of them is on the clipboard now, counted from 1.
    current: usize,
    /// Increases with every paste seen, so only the latest one moves the sequence on.
    generation: u64,
}

/// Where a running sequence stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SequenceStatus {
    /// Which clip is on the clipboard now, counted from 1.
    pub current: usize,
    /// How many clips the sequence has.
    pub total: usize,
}

impl ClipboardService {
    /// Starts pasting clip `from` and every clip copied after it, in the order they were
    /// copied, and puts the first one on the clipboard. Returns how many clips the
    /// sequence has. Replaces a sequence that is running.
    ///
    /// # Errors
    ///
    /// Fails when the clip is unknown or cannot be put on the clipboard.
    pub fn start_sequence(&self, from: i64) -> Result<usize, ActionError> {
        let mut order: Vec<(i64, i64)> = self
            .clips()
            .iter()
            .map(|clip| (clip.meta.last_copied_at, clip.meta.id))
            .collect();
        order.sort_unstable();
        let start = order
            .iter()
            .position(|&(_, id)| id == from)
            .ok_or_else(|| ActionError::ItemNotFound(from.to_string()))?;
        let mut queue: VecDeque<i64> = order[start..].iter().map(|&(_, id)| id).collect();
        let total = queue.len();
        let first = queue.pop_front().unwrap_or(from);
        self.put_on_clipboard(first)?;
        *self.sequence() = Some(Sequence {
            queue,
            total,
            current: 1,
            generation: 0,
        });
        log::info!("paste sequence started with {total} clips");
        Ok(total)
    }

    /// Ends the running sequence, if there is one. Returns whether there was.
    pub fn stop_sequence(&self) -> bool {
        self.sequence().take().is_some()
    }

    /// Where the running sequence stands; `None` when none runs.
    pub fn sequence_status(&self) -> Option<SequenceStatus> {
        self.sequence().as_ref().map(|sequence| SequenceStatus {
            current: sequence.current,
            total: sequence.total,
        })
    }

    /// Takes one key event: a paste shortcut moves a running sequence on, after [`SETTLE`].
    pub fn handle_key(self: &Arc<Self>, event: &KeyEvent) {
        if !matches!(event, KeyEvent::Reset(ResetCause::Paste)) {
            return;
        }
        let Some(generation) = self.paste_seen() else {
            return;
        };
        let service = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("paste-sequence".into())
            .spawn(move || {
                std::thread::sleep(SETTLE);
                service.advance(generation);
            });
        if let Err(error) = spawned {
            log::warn!("could not move the paste sequence on: {error}");
        }
    }

    /// Notes a paste shortcut; returns the generation to [`advance`](Self::advance) with,
    /// or `None` when no sequence runs or the paste happened in the app's own window.
    pub(super) fn paste_seen(&self) -> Option<u64> {
        if self.output.has_focus() {
            return None;
        }
        let mut sequence = self.sequence();
        let sequence = sequence.as_mut()?;
        sequence.generation += 1;
        Some(sequence.generation)
    }

    /// Puts the next clip on the clipboard, or ends the sequence after the last one, unless
    /// another paste came after the one that asked for this.
    pub(super) fn advance(&self, generation: u64) {
        let mut slot = self.sequence();
        let Some(sequence) = slot.as_mut() else {
            return;
        };
        if sequence.generation != generation {
            return;
        }
        let Some(next) = sequence.queue.pop_front() else {
            *slot = None;
            drop(slot);
            log::info!("paste sequence finished");
            self.output.notify("Paste Sequence Finished");
            return;
        };
        sequence.current += 1;
        drop(slot);
        if let Err(error) = self.put_on_clipboard(next) {
            log::warn!("paste sequence stopped: {error}");
            self.stop_sequence();
            self.output.notify_failure("Paste Sequence Stopped");
        }
    }

    /// Ends the sequence because the user copied something else.
    pub(super) fn copied_elsewhere(&self) {
        if self.stop_sequence() {
            log::info!("paste sequence ended by a new copy");
        }
    }

    /// Puts a clip on the clipboard without moving it in the history.
    fn put_on_clipboard(&self, id: i64) -> Result<(), ActionError> {
        let contents = self.contents(id)?;
        *self
            .own_write
            .lock()
            .unwrap_or_else(PoisonError::into_inner) =
            content::encode(&contents).map(|encoded| identity_hash(&encoded.identity));
        self.output.copy(&contents).map_err(ActionError::Failed)
    }

    fn sequence(&self) -> std::sync::MutexGuard<'_, Option<Sequence>> {
        self.sequence.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
