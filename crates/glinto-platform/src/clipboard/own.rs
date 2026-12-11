//! Clipboard changes that this process makes without the user copying anything, which a
//! [`Watcher`](super::Watcher) must not report: reading the selection by sending the copy
//! shortcut, inserting text through the clipboard (see [`crate::insert`]), and putting back
//! what was on the clipboard before.
//!
//! While an [`OwnChanges`] guard lives, every change counts as ours. When it is dropped it
//! remembers the platform's change count (macOS `changeCount`, Windows sequence number), and
//! a change that the watcher finds at exactly that count is ours too: polling may only look
//! after the guard is gone. A copy the user makes later moves the count past it and is
//! reported as usual.
//!
//! X11 has no change count, and the watcher learns of changes through events that it may
//! handle a moment after the guard is gone. There this process takes the clipboard with
//! timestamps it [marks](mark) as its own, and the watcher checks the timestamp that `XFixes`
//! reports with every new owner. The last [`MARKED`] timestamps are remembered.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

/// Shared by every watcher and guard of the process.
static OWN: Mutex<State> = Mutex::new(State {
    guards: 0,
    settled: None,
    marked: VecDeque::new(),
});

/// How many marked changes are remembered. Each insertion marks two.
#[cfg(any(target_os = "linux", test))]
const MARKED: usize = 16;

#[derive(Debug, PartialEq, Eq)]
struct State {
    /// Guards alive now.
    guards: usize,
    /// The change count when the last guard was dropped.
    settled: Option<u64>,
    /// Changes marked as own, oldest first.
    marked: VecDeque<u64>,
}

impl State {
    fn is_own(&self, count: Option<u64>) -> bool {
        self.guards > 0
            || count
                .is_some_and(|count| self.settled == Some(count) || self.marked.contains(&count))
    }

    #[cfg(any(target_os = "linux", test))]
    fn mark(&mut self, change: u64) {
        if self.marked.len() == MARKED {
            self.marked.pop_front();
        }
        self.marked.push_back(change);
    }
}

/// Marks the clipboard changes this process makes while it lives as its own.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "nothing changes the clipboard on this platform")
)]
#[derive(Debug)]
#[must_use = "changes count as own only while the guard lives"]
pub(crate) struct OwnChanges(());

#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code, reason = "nothing changes the clipboard on this platform")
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

/// Marks the change identified by `change` as this process's own, whether or not a guard
/// lives when the watcher sees it: on X11, the timestamp with which this process took the
/// clipboard.
#[cfg(target_os = "linux")]
pub(crate) fn mark(change: u64) {
    lock().mark(change);
}

/// Whether the change that left the clipboard at `count` (the change count on macOS and
/// Windows, the owner's timestamp on X11; `None` when unknown) was made by this process.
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
            marked: VecDeque::new(),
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

    #[test]
    fn marked_changes_are_own_until_many_later_ones_push_them_out() {
        let mut state = State {
            guards: 0,
            settled: None,
            marked: VecDeque::new(),
        };
        state.mark(100);
        assert!(state.is_own(Some(100)));
        assert!(!state.is_own(Some(101)));
        assert!(!state.is_own(None));
        for change in 0..MARKED as u64 {
            state.mark(200 + change);
        }
        assert!(!state.is_own(Some(100)), "forgotten");
        assert!(state.is_own(Some(200)));
        assert_eq!(state.marked.len(), MARKED);
    }
}
