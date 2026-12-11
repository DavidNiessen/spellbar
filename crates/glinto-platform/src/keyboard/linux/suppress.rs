//! Telling our own XTest input apart from the user's typing.
//!
//! XRecord reports XTest key presses exactly like real ones, and nothing in the protocol
//! says which client sent them. So the injector announces the key codes it is about to press,
//! and the monitor swallows each announced press when it comes back. See the module
//! documentation of [`crate::keyboard`] for the trade-offs.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use crate::keyboard::SUPPRESSION_WINDOW;

/// Key presses the injectors of this process have sent and the monitor has not seen yet.
/// XRecord reports input from every connection, so one list serves all of them.
static EXPECTED: Mutex<Expected> = Mutex::new(Expected::new());

/// Announces key presses that are about to be sent.
pub(super) fn expect(keycodes: impl IntoIterator<Item = u8>) {
    let now = Instant::now();
    EXPECTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .expect(keycodes, now);
}

/// Whether a press of `keycode` is one of ours, forgetting it if so.
pub(super) fn is_own(keycode: u8) -> bool {
    let now = Instant::now();
    EXPECTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take(keycode, now)
}

/// Expected key presses in the order they were sent, each with the time it expires.
#[derive(Debug)]
struct Expected {
    presses: VecDeque<(u8, Instant)>,
}

impl Expected {
    const fn new() -> Self {
        Self {
            presses: VecDeque::new(),
        }
    }

    fn expect(&mut self, keycodes: impl IntoIterator<Item = u8>, now: Instant) {
        let expires = now + SUPPRESSION_WINDOW;
        self.presses
            .extend(keycodes.into_iter().map(|keycode| (keycode, expires)));
    }

    /// Takes the first expected press of `keycode`. Presses expected before it were lost on
    /// the way, since the server reports input in the order it was sent; they are dropped so
    /// that they cannot swallow later typing.
    fn take(&mut self, keycode: u8, now: Instant) -> bool {
        while self
            .presses
            .front()
            .is_some_and(|&(_, expires)| expires <= now)
        {
            self.presses.pop_front();
        }
        let Some(position) = self.presses.iter().position(|&(code, _)| code == keycode) else {
            return false;
        };
        self.presses.drain(..=position);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const BACKSPACE: u8 = 22;
    const CONTROL: u8 = 37;
    const V: u8 = 55;
    const A: u8 = 38;

    #[test]
    fn announced_presses_are_swallowed_once() {
        let now = Instant::now();
        let mut expected = Expected::new();
        expected.expect([BACKSPACE, BACKSPACE, CONTROL, V], now);
        assert!(expected.take(BACKSPACE, now));
        assert!(expected.take(BACKSPACE, now));
        assert!(expected.take(CONTROL, now));
        assert!(expected.take(V, now));
        assert!(!expected.take(V, now));
        assert!(!expected.take(BACKSPACE, now));
    }

    #[test]
    fn typing_in_between_is_reported() {
        let now = Instant::now();
        let mut expected = Expected::new();
        expected.expect([BACKSPACE, BACKSPACE], now);
        assert!(!expected.take(A, now));
        assert!(expected.take(BACKSPACE, now));
        assert!(!expected.take(A, now));
        assert!(expected.take(BACKSPACE, now));
    }

    #[test]
    fn the_count_of_reported_presses_stays_right() {
        // The user presses Backspace just before the injected ones arrive: one of the three
        // presses is reported, whichever it is.
        let now = Instant::now();
        let mut expected = Expected::new();
        expected.expect([BACKSPACE, BACKSPACE], now);
        let reported = (0..3).filter(|_| !expected.take(BACKSPACE, now)).count();
        assert_eq!(reported, 1);
    }

    #[test]
    fn lost_presses_are_skipped() {
        let now = Instant::now();
        let mut expected = Expected::new();
        expected.expect([CONTROL, V], now);
        // The Control press never came back.
        assert!(expected.take(V, now));
        assert!(!expected.take(CONTROL, now));
    }

    #[test]
    fn expected_presses_expire() {
        let now = Instant::now();
        let mut expected = Expected::new();
        expected.expect([BACKSPACE], now);
        let later = now + SUPPRESSION_WINDOW + Duration::from_millis(1);
        assert!(!expected.take(BACKSPACE, later));
        assert!(expected.presses.is_empty());
    }
}
