//! When `background` and `tray` commands run (EXT-4): every command with an interval runs
//! soon after its plugin loads and then once per interval, at least a minute apart, each run
//! moved by a little jitter so plugins loaded together do not all wake at once.
//!
//! [`Schedule`] is the plain timetable; [`Plugins`](super::Plugins) runs it on a thread of
//! its own and carries out what is due one command at a time.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use spellbar_plugin::PluginId;

/// The shortest interval, whatever the manifest says.
pub const MIN_INTERVAL: Duration = Duration::from_mins(1);
/// The most a run is moved, as a fraction of its interval (and at most [`MAX_JITTER`]).
const JITTER_FRACTION: u32 = 10;
/// The most a run is moved.
const MAX_JITTER: Duration = Duration::from_secs(30);
/// The first run after loading comes within this much time.
const FIRST_RUN_WITHIN: Duration = Duration::from_secs(10);

/// A command that runs on an interval.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Job {
    /// The plugin.
    pub plugin: PluginId,
    /// The command's name.
    pub command: String,
}

#[derive(Debug, Clone)]
struct Entry {
    interval: Duration,
    due: Instant,
    runs: u64,
}

/// The timetable of interval commands.
#[derive(Debug, Default)]
pub struct Schedule {
    entries: BTreeMap<Job, Entry>,
}

/// A pseudo-random jitter for a job's `run`th run, from 0 to `limit`, stable for tests.
fn jitter(job: &Job, run: u64, limit: Duration) -> Duration {
    if limit.is_zero() {
        return Duration::ZERO;
    }
    let mut hasher = DefaultHasher::new();
    (job, run).hash(&mut hasher);
    let limit_ms = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX).max(1);
    Duration::from_millis(hasher.finish() % limit_ms)
}

impl Schedule {
    /// Replaces the timetable with `jobs` and their intervals, keeping when jobs that stay
    /// are due (a reload does not run everything again) and adding new ones to run soon.
    pub fn set(&mut self, jobs: impl IntoIterator<Item = (Job, Duration)>, now: Instant) {
        let mut entries = BTreeMap::new();
        for (job, interval) in jobs {
            let interval = interval.max(MIN_INTERVAL);
            let entry = match self.entries.remove(&job) {
                Some(mut entry) => {
                    if interval < entry.interval {
                        entry.due = entry.due.min(now + interval);
                    }
                    entry.interval = interval;
                    entry
                }
                None => Entry {
                    due: now + jitter(&job, 0, FIRST_RUN_WITHIN),
                    interval,
                    runs: 0,
                },
            };
            entries.insert(job, entry);
        }
        self.entries = entries;
    }

    /// When the next job is due.
    pub fn next_due(&self) -> Option<Instant> {
        self.entries.values().map(|entry| entry.due).min()
    }

    /// The jobs due at `now`, each rescheduled one interval (plus jitter) later.
    pub fn take_due(&mut self, now: Instant) -> Vec<Job> {
        let mut due = Vec::new();
        for (job, entry) in &mut self.entries {
            if entry.due <= now {
                entry.runs += 1;
                let limit = (entry.interval / JITTER_FRACTION).min(MAX_JITTER);
                entry.due = now + entry.interval + jitter(job, entry.runs, limit);
                due.push(job.clone());
            }
        }
        due
    }

    /// Runs `job` again at once (a user asked for it), then on its usual interval.
    pub fn run_now(&mut self, job: &Job, now: Instant) {
        if let Some(entry) = self.entries.get_mut(job) {
            entry.due = now;
        }
    }

    /// When `job` runs next, if it is on the timetable.
    pub fn due(&self, job: &Job) -> Option<Instant> {
        self.entries.get(job).map(|entry| entry.due)
    }

    /// How many jobs there are.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(command: &str) -> Job {
        Job {
            plugin: PluginId::parse("acme.issues").expect("id"),
            command: command.into(),
        }
    }

    #[test]
    fn jobs_run_soon_then_every_interval_with_jitter() {
        let start = Instant::now();
        let mut schedule = Schedule::default();
        schedule.set(
            [
                (job("sync"), Duration::from_mins(15)),
                // Too short: runs every minute.
                (job("tick"), Duration::from_secs(5)),
            ],
            start,
        );
        assert!(
            schedule
                .next_due()
                .is_some_and(|due| due <= start + FIRST_RUN_WITHIN)
        );
        let first = schedule.take_due(start + FIRST_RUN_WITHIN);
        assert_eq!(first, [job("sync"), job("tick")]);
        assert!(schedule.take_due(start + FIRST_RUN_WITHIN).is_empty());

        let mut at = start + FIRST_RUN_WITHIN;
        let mut tick_runs = Vec::new();
        for _ in 0..10 {
            let next = schedule.next_due().expect("due");
            assert!(
                next >= at + MIN_INTERVAL || next >= at,
                "never earlier than now"
            );
            at = next;
            for job in schedule.take_due(at) {
                if job.command == "tick" {
                    tick_runs.push(at);
                }
            }
        }
        for pair in tick_runs.windows(2) {
            let gap = pair[1] - pair[0];
            assert!(gap >= MIN_INTERVAL, "{gap:?}");
            assert!(
                gap <= MIN_INTERVAL + MIN_INTERVAL / JITTER_FRACTION,
                "{gap:?}"
            );
        }
    }

    #[test]
    fn reloading_keeps_the_timetable() {
        let start = Instant::now();
        let mut schedule = Schedule::default();
        schedule.set([(job("sync"), Duration::from_hours(1))], start);
        schedule.take_due(start + FIRST_RUN_WITHIN);
        let due = schedule.next_due().expect("due");
        schedule.set(
            [
                (job("sync"), Duration::from_hours(1)),
                (job("new"), Duration::from_mins(5)),
            ],
            start + Duration::from_mins(1),
        );
        assert_eq!(schedule.len(), 2);
        // The new job runs soon; the old one keeps its time.
        assert!(schedule.next_due().expect("due") < due);
        schedule.set([(job("new"), Duration::from_mins(5))], start);
        assert_eq!(schedule.len(), 1);
        schedule.run_now(&job("new"), start);
        assert_eq!(schedule.take_due(start), [job("new")]);
        schedule.set([], start);
        assert!(schedule.is_empty());
    }
}
