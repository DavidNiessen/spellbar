//! The frames windows had before Spellbar moved them, for the Restore command (WIN-1).

use std::collections::HashMap;
use std::hash::Hash;

use super::Rect;

/// How far, in each edge, a window may be from where Spellbar put it and still count as
/// unmoved. Windows that size in steps (terminals snap to whole character cells) and window
/// managers that keep windows off panels land a little away from the requested frame.
pub const PLACED_TOLERANCE: i32 = 32;

/// The frame each window had before a run of window commands, so that Restore can put it
/// back. Kept in memory only, for at most `capacity` windows: the least recently moved one
/// is forgotten first.
#[derive(Debug, Clone)]
pub struct RestoreHistory<K> {
    entries: HashMap<K, Entry>,
    capacity: usize,
    clock: u64,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    /// The frame before the first command of the run.
    original: Rect,
    /// Where the last command put the window.
    placed: Rect,
    /// When the window was last moved, to forget the oldest first.
    used: u64,
}

impl<K: Eq + Hash + Clone> RestoreHistory<K> {
    /// An empty history for at most `capacity` windows (at least one).
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            capacity: capacity.max(1),
            clock: 0,
        }
    }

    /// Notes that a command moved `window` from `before` to `placed`. When the window still
    /// sits where the previous command put it, this continues that run and the frame from
    /// before the run is kept; otherwise (the user moved it since, or it is new) `before`
    /// becomes the frame to restore.
    pub fn record(&mut self, window: K, before: Rect, placed: Rect) {
        self.clock += 1;
        let used = self.clock;
        let original = match self.entries.get(&window) {
            Some(entry) if entry.placed.approx_eq(&before, PLACED_TOLERANCE) => entry.original,
            _ => before,
        };
        self.entries.insert(
            window,
            Entry {
                original,
                placed,
                used,
            },
        );
        if self.entries.len() > self.capacity
            && let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone())
        {
            self.entries.remove(&oldest);
        }
    }

    /// The frame to put `window` back to, if a command moved it. The entry stays until
    /// [`forget`](Self::forget), so a restore that fails can be tried again.
    pub fn original(&self, window: &K) -> Option<Rect> {
        self.entries.get(window).map(|entry| entry.original)
    }

    /// Forgets `window`, after it was restored.
    pub fn forget(&mut self, window: &K) {
        self.entries.remove(window);
    }

    /// How many windows are remembered.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no window is remembered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Rect = Rect::new(100, 100, 800, 600);
    const LEFT: Rect = Rect::new(0, 0, 960, 1080);
    const RIGHT: Rect = Rect::new(960, 0, 960, 1080);

    #[test]
    fn a_run_of_commands_restores_to_the_frame_before_it() {
        let mut history = RestoreHistory::new(8);
        assert_eq!(history.original(&1), None);
        history.record(1, START, LEFT);
        // The window manager kept a terminal a few pixels short of the request.
        history.record(1, Rect::new(0, 0, 955, 1071), RIGHT);
        assert_eq!(history.original(&1), Some(START));
        history.forget(&1);
        assert_eq!(history.original(&1), None);
        assert!(history.is_empty());
    }

    #[test]
    fn moving_the_window_by_hand_starts_a_new_run() {
        let mut history = RestoreHistory::new(8);
        history.record(1, START, LEFT);
        let dragged = Rect::new(400, 300, 700, 500);
        history.record(1, dragged, RIGHT);
        assert_eq!(history.original(&1), Some(dragged));
    }

    #[test]
    fn windows_are_remembered_separately() {
        let mut history = RestoreHistory::new(8);
        history.record(1, START, LEFT);
        history.record(2, RIGHT, LEFT);
        assert_eq!(history.original(&1), Some(START));
        assert_eq!(history.original(&2), Some(RIGHT));
        assert_eq!(history.len(), 2);
    }

    #[test]
    fn the_least_recently_moved_window_is_forgotten_first() {
        let mut history = RestoreHistory::new(2);
        history.record(1, START, LEFT);
        history.record(2, START, LEFT);
        history.record(1, LEFT, RIGHT);
        history.record(3, START, LEFT);
        assert_eq!(history.len(), 2);
        assert_eq!(history.original(&2), None);
        assert_eq!(history.original(&1), Some(START));
        assert_eq!(history.original(&3), Some(START));
        assert_eq!(RestoreHistory::<u8>::new(0).capacity, 1);
    }
}
