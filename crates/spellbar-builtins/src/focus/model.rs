//! A focus session and its clock.

use serde::{Deserialize, Serialize};

/// A focus session: running, paused, or (in the history) over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// Unique among the sessions kept.
    pub id: u64,
    /// What the user wants to get done; may be empty.
    #[serde(default)]
    pub goal: String,
    /// The preset's ID, when one blocks or allows.
    #[serde(default)]
    pub preset: Option<String>,
    /// The preset's name when the session started.
    #[serde(default)]
    pub preset_name: Option<String>,
    /// When it started, in milliseconds since the Unix epoch.
    pub started_ms: i64,
    /// How long it is meant to run, extensions included.
    pub planned_ms: u64,
    /// When it was paused, while it is.
    #[serde(default)]
    pub paused_at_ms: Option<i64>,
    /// Time spent paused before the current pause.
    #[serde(default)]
    pub paused_ms: u64,
    /// When it ended.
    #[serde(default)]
    pub ended_ms: Option<i64>,
    /// It ran its whole time rather than being ended early.
    #[serde(default)]
    pub completed: bool,
    /// How often a blocked app or site came to the front.
    #[serde(default)]
    pub distractions: u32,
    /// Apps let through for this session, by key.
    #[serde(default)]
    pub allowed_apps: Vec<String>,
}

fn as_ms(span: i64) -> u64 {
    u64::try_from(span.max(0)).unwrap_or(0)
}

impl Session {
    /// A session starting at `now`.
    pub fn new(id: u64, goal: &str, planned_ms: u64, now: i64) -> Self {
        Self {
            id,
            goal: goal.trim().to_owned(),
            preset: None,
            preset_name: None,
            started_ms: now,
            planned_ms,
            paused_at_ms: None,
            paused_ms: 0,
            ended_ms: None,
            completed: false,
            distractions: 0,
            allowed_apps: Vec::new(),
        }
    }

    /// The goal, or a stand-in when there is none.
    pub fn title(&self) -> String {
        if self.goal.is_empty() {
            "Focus".into()
        } else {
            self.goal.clone()
        }
    }

    /// Whether it is paused.
    pub fn is_paused(&self) -> bool {
        self.paused_at_ms.is_some() && self.ended_ms.is_none()
    }

    /// Time spent focused by `now`: wall time since the start without pauses.
    pub fn focused_ms(&self, now: i64) -> u64 {
        let until = self.ended_ms.or(self.paused_at_ms).unwrap_or(now);
        as_ms(until - self.started_ms)
            .saturating_sub(self.paused_ms)
            .min(self.planned_ms)
    }

    /// Time left by `now`.
    pub fn remaining_ms(&self, now: i64) -> u64 {
        self.planned_ms.saturating_sub(self.focused_ms(now))
    }

    /// When it ends if it keeps running; `None` while paused or over.
    pub fn ends_at_ms(&self, now: i64) -> Option<i64> {
        if self.ended_ms.is_some() || self.paused_at_ms.is_some() {
            return None;
        }
        Some(now.saturating_add(i64::try_from(self.remaining_ms(now)).unwrap_or(i64::MAX)))
    }

    /// Pauses at `now`.
    pub fn pause(&mut self, now: i64) {
        if self.paused_at_ms.is_none() && self.ended_ms.is_none() {
            self.paused_at_ms = Some(now);
        }
    }

    /// Resumes at `now`.
    pub fn resume(&mut self, now: i64) {
        if let Some(at) = self.paused_at_ms.take() {
            self.paused_ms += as_ms(now - at);
        }
    }

    /// Adds `ms` to the planned time.
    pub fn extend(&mut self, ms: u64) {
        self.planned_ms = self.planned_ms.saturating_add(ms);
    }

    /// Ends at `now`; `completed` when its time ran out.
    pub fn end(&mut self, now: i64) {
        self.resume(now);
        self.completed = self.remaining_ms(now) == 0;
        self.ended_ms = Some(now);
    }
}

/// `"25 min"`, `"1 h 30 min"`, `"45 s"`.
pub fn describe(ms: u64) -> String {
    let minutes = (ms + 30_000) / 60_000;
    if ms < 60_000 {
        return format!("{} s", ms / 1000);
    }
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// `"24:59"` or `"1:02:03"`, rounding seconds up so a countdown never shows 0:00 early.
pub fn clock(ms: u64) -> String {
    let seconds = ms.div_ceil(1000);
    let (hours, minutes, seconds) = (seconds / 3600, (seconds / 60) % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}
