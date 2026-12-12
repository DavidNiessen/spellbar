//! A timer or stopwatch and what can happen to it. Times are wall-clock milliseconds since
//! the Unix epoch, so a timer saved to disk ends at the same moment after a restart.

use serde::{Deserialize, Serialize};

/// A countdown or a stopwatch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timer {
    /// Unique among the timers.
    pub id: u64,
    /// What it is for; may be empty.
    #[serde(default)]
    pub label: String,
    /// Length of a countdown in milliseconds; `None` for a stopwatch.
    pub total_ms: Option<u64>,
    /// Time counted before the current run (while paused, all of it).
    #[serde(default)]
    pub elapsed_before_ms: u64,
    /// When the current run started; `None` while paused or finished.
    pub running_since_ms: Option<i64>,
    /// When a countdown ran out; `None` while it runs or is paused.
    #[serde(default)]
    pub finished_at_ms: Option<i64>,
    /// Started as a Pomodoro session.
    #[serde(default)]
    pub pomodoro: bool,
}

/// What a timer is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Counting.
    Running,
    /// Paused.
    Paused,
    /// A countdown that ran out.
    Finished,
}

impl Timer {
    /// A countdown of `total_ms`, running from `now`.
    pub fn countdown(id: u64, label: impl Into<String>, total_ms: u64, now: i64) -> Self {
        Self {
            id,
            label: label.into(),
            total_ms: Some(total_ms),
            elapsed_before_ms: 0,
            running_since_ms: Some(now),
            finished_at_ms: None,
            pomodoro: false,
        }
    }

    /// A stopwatch, running from `now`.
    pub fn stopwatch(id: u64, label: impl Into<String>, now: i64) -> Self {
        Self {
            total_ms: None,
            ..Self::countdown(id, label, 0, now)
        }
    }

    /// Whether this is a stopwatch.
    pub fn is_stopwatch(&self) -> bool {
        self.total_ms.is_none()
    }

    /// What it is doing.
    pub fn status(&self) -> Status {
        if self.finished_at_ms.is_some() {
            Status::Finished
        } else if self.running_since_ms.is_some() {
            Status::Running
        } else {
            Status::Paused
        }
    }

    /// Time counted at `now`. For a countdown never more than its length.
    pub fn elapsed_ms(&self, now: i64) -> u64 {
        let running = self
            .running_since_ms
            .map_or(0, |since| u64::try_from(now - since).unwrap_or(0));
        let elapsed = self.elapsed_before_ms.saturating_add(running);
        self.total_ms.map_or(elapsed, |total| elapsed.min(total))
    }

    /// Time left of a countdown at `now`; `None` for a stopwatch.
    pub fn remaining_ms(&self, now: i64) -> Option<u64> {
        self.total_ms
            .map(|total| total.saturating_sub(self.elapsed_ms(now)))
    }

    /// When a running countdown ends.
    pub fn ends_at_ms(&self) -> Option<i64> {
        let total = self.total_ms?;
        let since = self.running_since_ms?;
        let left = i64::try_from(total.saturating_sub(self.elapsed_before_ms)).ok()?;
        Some(since.saturating_add(left))
    }

    /// Stops counting at `now`. Does nothing unless running.
    pub fn pause(&mut self, now: i64) {
        if self.status() == Status::Running {
            self.elapsed_before_ms = self.elapsed_ms(now);
            self.running_since_ms = None;
        }
    }

    /// Counts on from `now`. Does nothing unless paused.
    pub fn resume(&mut self, now: i64) {
        if self.status() == Status::Paused {
            self.running_since_ms = Some(now);
        }
    }

    /// Starts over from `now`.
    pub fn restart(&mut self, now: i64) {
        self.elapsed_before_ms = 0;
        self.running_since_ms = Some(now);
        self.finished_at_ms = None;
    }

    /// Marks a running countdown finished when it has run out at `now`; returns whether it
    /// just finished.
    pub fn finish_if_due(&mut self, now: i64) -> bool {
        match self.ends_at_ms() {
            Some(end) if end <= now && self.status() == Status::Running => {
                self.elapsed_before_ms = self.total_ms.unwrap_or(0);
                self.running_since_ms = None;
                self.finished_at_ms = Some(end);
                true
            }
            _ => false,
        }
    }

    /// The name shown for it: the label, else "5 min Timer" or "Stopwatch".
    pub fn title(&self) -> String {
        if !self.label.is_empty() {
            return self.label.clone();
        }
        match self.total_ms {
            Some(total) => format!("{} Timer", describe(total)),
            None => "Stopwatch".into(),
        }
    }
}

/// `"04:59"`, `"1:04:59"`: a clock face for a time, rounded up to the second so that a
/// countdown never shows 00:00 before it ends.
pub fn clock(ms: u64, round_up: bool) -> String {
    let seconds = if round_up {
        ms.div_ceil(1000)
    } else {
        ms / 1000
    };
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// `"25 min"`, `"1 h 30 min"`, `"90 s"`, `"1 h"`.
pub fn describe(ms: u64) -> String {
    let seconds = ms.div_ceil(1000);
    if seconds < 60 || (seconds < 600 && !seconds.is_multiple_of(60)) {
        if seconds < 60 {
            return format!("{seconds} s");
        }
        return format!("{} min {} s", seconds / 60, seconds % 60);
    }
    let minutes = seconds.div_ceil(60);
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_countdown_runs_pauses_and_finishes() {
        let mut timer = Timer::countdown(1, "tea", 10_000, 1_000);
        assert_eq!(timer.status(), Status::Running);
        assert_eq!(timer.remaining_ms(4_000), Some(7_000));
        assert_eq!(timer.ends_at_ms(), Some(11_000));
        timer.pause(4_000);
        assert_eq!(timer.status(), Status::Paused);
        assert_eq!(timer.remaining_ms(100_000), Some(7_000));
        assert_eq!(timer.ends_at_ms(), None);
        timer.resume(20_000);
        assert_eq!(timer.ends_at_ms(), Some(27_000));
        assert!(!timer.finish_if_due(26_999));
        assert!(timer.finish_if_due(27_500));
        assert_eq!(timer.status(), Status::Finished);
        assert_eq!(timer.finished_at_ms, Some(27_000));
        assert!(!timer.finish_if_due(30_000), "finishes once");
        assert_eq!(timer.remaining_ms(30_000), Some(0));
        timer.restart(40_000);
        assert_eq!(timer.status(), Status::Running);
        assert_eq!(timer.ends_at_ms(), Some(50_000));
    }

    #[test]
    fn a_stopwatch_counts_up() {
        let mut watch = Timer::stopwatch(2, "", 0);
        assert_eq!(watch.elapsed_ms(65_000), 65_000);
        assert_eq!(watch.remaining_ms(65_000), None);
        assert!(!watch.finish_if_due(i64::MAX));
        watch.pause(65_000);
        watch.resume(100_000);
        assert_eq!(watch.elapsed_ms(101_000), 66_000);
        assert_eq!(watch.title(), "Stopwatch");
    }

    #[test]
    fn clocks_round_up_countdowns() {
        assert_eq!(clock(299_001, true), "05:00");
        assert_eq!(clock(299_001, false), "04:59");
        assert_eq!(clock(3_725_000, false), "1:02:05");
        assert_eq!(clock(0, true), "00:00");
    }

    #[test]
    fn describes_lengths() {
        assert_eq!(describe(1_500_000), "25 min");
        assert_eq!(describe(5_400_000), "1 h 30 min");
        assert_eq!(describe(3_600_000), "1 h");
        assert_eq!(describe(90_000), "1 min 30 s");
        assert_eq!(describe(45_000), "45 s");
        assert_eq!(Timer::countdown(1, "", 300_000, 0).title(), "5 min Timer");
    }
}
