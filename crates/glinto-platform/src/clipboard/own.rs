//! Clipboard changes that this process makes without the user copying anything, which a
//! [`Watcher`](super::Watcher) must not report: reading the selection by sending the copy
//! shortcut, and putting back what was on the clipboard before.
//!
//! While an [`OwnChanges`] guard lives, every change counts as ours. When it is dropped it
//! remembers the platform's change count (macOS `changeCount`, Windows sequence number), and
//! a change that the watcher finds at exactly that count is ours too: polling may only look
//! after the guard is gone. A copy the user makes later moves the count past it and is
//! reported as usual. Where the platform has no change count (X11), only changes seen while a
//! guard lives are ours; nothing in this crate changes the clipboard on its own there, since
//! the selection is read from the primary selection.

use std::sync::{Mutex, PoisonError};

/// Shared by every watcher and guard of the process.
static OWN: Mutex<State> = Mutex::new(State {
    guards: 0,
    settled: None,
});

#[derive(Debug, PartialEq, Eq)]
struct State {
    /// Guards alive now.
    guards: usize,
    /// The change count when the last guard was dropped.
    settled: Option<u64>,
}

impl State {
    fn is_own(&self, count: Option<u64>) -> bool {
        self.guards > 0 || count.is_some_and(|count| self.settled == Some(count))
    }
}

/// Marks the clipboard changes this process makes while it lives as its own.
#[cfg_attr(
    not(any(target_os = "macos", windows)),
    allow(
        dead_code,
        reason = "only the copy shortcut changes the clipboard on its own"
    )
)]
#[derive(Debug)]
#[must_use = "changes count as own only while the guard lives"]
pub(crate) struct OwnChanges(());

#[cfg_attr(
    not(any(target_os = "macos", windows)),
    allow(
        dead_code,
        reason = "only the copy shortcut changes the clipboard on its own"
    )
)]
impl OwnChanges {
    pub(crate) fn begin() -> Self {
        lock().guards += 1;
        Self(())
    }
}

impl Drop for OwnChanges {
    fn drop(&mut self) {
        #[cfg(any(target_os = "macos", windows))]
        let count = super::sys::change_count();
        #[cfg(not(any(target_os = "macos", windows)))]
        let count = None;
        let mut state = lock();
        state.guards = state.guards.saturating_sub(1);
        state.settled = count;
    }
}

/// Whether the change that left the clipboard at `count` (`None` where the platform has no
/// change count) was made by this process.
pub(crate) fn is_own(count: Option<u64>) -> bool {
    lock().is_own(count)
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    OWN.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_during_a_guard_and_at_its_end_count_are_own() {
        let mut state = State {
            guards: 1,
            settled: None,
        };
        assert!(state.is_own(Some(7)));
        assert!(state.is_own(None));
        state.guards = 0;
        state.settled = Some(9);
        assert!(state.is_own(Some(9)));
        // The user copied after the guard ended, or the platform has no count.
        assert!(!state.is_own(Some(10)));
        assert!(!state.is_own(None));
        state.settled = None;
        assert!(!state.is_own(Some(9)));
    }
}
