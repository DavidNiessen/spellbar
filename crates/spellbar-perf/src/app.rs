//! Measurements of the real app: cold start to ready, bar show time and idle memory.
//!
//! Starts the app binary given with `--app` in a home of its own, with `SPELLBAR_CONFIG_DIR`
//! and `SPELLBAR_DATA_DIR` inside it (so it reads no settings, plugins or history of the person
//! running it), and with `SPELLBAR_PERF_REPORT` naming a file it reports its paints to (see
//! `apps/desktop/src-tauri/src/perf.rs`). Then shows and hides the bar through its command
//! line and sums the resident memory of the app and its webview processes once it is idle. Needs a display; CI runs it under Xvfb. Linux only: elsewhere
//! the app keeps its files where a different home does not move them.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::report::Metric;
use crate::stats::{millis, percentile};

/// How long the app may take to start before the run fails.
const START_TIMEOUT: Duration = Duration::from_mins(1);

/// How long a show may take to paint before the run fails.
const SHOW_TIMEOUT: Duration = Duration::from_secs(10);

/// How long the app gets to settle after starting and after the shows.
const SETTLE: Duration = Duration::from_secs(3);

/// What the app wrote to the report.
#[derive(Debug, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
enum Event {
    Ready { at: f64 },
    BarShown { ms: f64 },
}

/// The app under measurement; killed with its child processes when dropped.
struct App {
    binary: PathBuf,
    home: tempfile::TempDir,
    child: Child,
}

impl App {
    fn report(&self) -> PathBuf {
        self.home.path().join("perf.jsonl")
    }

    fn command(binary: &Path, home: &Path) -> Command {
        let mut command = Command::new(binary);
        let runtime = home.join("run");
        command
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_RUNTIME_DIR", runtime)
            // The app resolves its folders through these first (`paths`), so one set in the
            // caller's environment must not leak into the measured run.
            .env("SPELLBAR_CONFIG_DIR", home.join("config").join("spellbar"))
            .env("SPELLBAR_DATA_DIR", home.join("data").join("spellbar"))
            .env("SPELLBAR_PERF_REPORT", home.join("perf.jsonl"))
            .env("SPELLBAR_SKIP_ONBOARDING", "1")
            .env("SPELLBAR_KEEP_OPEN", "1")
            .env("WEBKIT_DISABLE_DMABUF_RENDERER", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    fn start(binary: &Path) -> Result<(Self, SystemTime), String> {
        let home = tempfile::tempdir().map_err(|error| format!("no temporary home: {error}"))?;
        let runtime = home.path().join("run");
        std::fs::create_dir_all(&runtime).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700))
                .map_err(|error| error.to_string())?;
        }
        let started = SystemTime::now();
        let child = Self::command(binary, home.path())
            .spawn()
            .map_err(|error| format!("could not start {}: {error}", binary.display()))?;
        Ok((
            Self {
                binary: binary.to_owned(),
                home,
                child,
            },
            started,
        ))
    }

    /// Runs `spellbar <arguments>` against the app.
    fn cli(&self, argument: &str) -> Result<(), String> {
        let status = Self::command(&self.binary, self.home.path())
            .arg(argument)
            .status()
            .map_err(|error| format!("could not run `spellbar {argument}`: {error}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("`spellbar {argument}` failed: {status}"))
        }
    }

    /// The events reported so far.
    fn events(&self) -> Vec<Event> {
        std::fs::read_to_string(self.report())
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// Waits until `found` picks something out of the events, or `timeout` passes.
    fn wait_for<T>(
        &mut self,
        timeout: Duration,
        what: &str,
        found: impl Fn(&[Event]) -> Option<T>,
    ) -> Result<T, String> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(value) = found(&self.events()) {
                return Ok(value);
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                return Err(format!("the app exited ({status}) before {what}"));
            }
            if Instant::now() > deadline {
                return Err(format!("timed out waiting for {what}"));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The memory of the app and every process under it, in bytes: their proportional set
    /// size where Linux reports it, so libraries they share count once.
    fn memory(&self) -> Result<u64, String> {
        let mut system =
            System::new().map_err(|error| format!("cannot list processes: {error}"))?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        let root = Pid::from_u32(self.child.id());
        Ok(tree(&system, root)
            .into_iter()
            .filter_map(|pid| {
                proportional(pid).or_else(|| system.process(pid).map(sysinfo::Process::memory))
            })
            .sum())
    }
}

/// The proportional set size of `pid` in bytes: its resident memory with every page it
/// shares divided among the processes sharing it.
fn proportional(pid: Pid) -> Option<u64> {
    let rollup = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?;
    pss_bytes(&rollup)
}

/// The `Pss:` line of `/proc/<pid>/smaps_rollup`, in bytes.
fn pss_bytes(rollup: &str) -> Option<u64> {
    let line = rollup.lines().find(|line| line.starts_with("Pss:"))?;
    let kilobytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kilobytes * 1024)
}

/// `root` and every process below it.
fn tree(system: &System, root: Pid) -> Vec<Pid> {
    let mut found = vec![root];
    let mut index = 0;
    while let Some(&parent) = found.get(index) {
        found.extend(
            system
                .processes()
                .iter()
                // On Linux threads are listed too, sharing their process's memory.
                .filter(|(_, process)| {
                    process.parent() == Some(parent) && process.thread_kind().is_none()
                })
                .map(|(pid, _)| *pid),
        );
        index += 1;
    }
    found
}

impl Drop for App {
    fn drop(&mut self) {
        let root = Pid::from_u32(self.child.id());
        // The webview's processes first: they could outlive the app.
        if let Ok(mut system) = System::new() {
            system.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing(),
            );
            for pid in tree(&system, root)
                .into_iter()
                .rev()
                .filter(|pid| *pid != root)
            {
                if let Some(process) = system.process(pid) {
                    process.kill();
                }
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts the app at `binary`, shows the bar `shows` times and measures.
///
/// # Errors
///
/// When the app does not start, show or report in time, or off Linux.
pub fn measure(binary: &Path, shows: usize) -> Result<Vec<Metric>, String> {
    if !cfg!(target_os = "linux") {
        return Err("measuring the app is supported on Linux only".into());
    }
    let (mut app, started) = App::start(binary)?;
    let at = app.wait_for(START_TIMEOUT, "the app to be ready", |events| {
        events.iter().find_map(|event| match event {
            Event::Ready { at } => Some(*at),
            Event::BarShown { .. } => None,
        })
    })?;
    let spawned = started
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?;
    let ready = at - millis(spawned);
    std::thread::sleep(SETTLE);

    let mut samples = Vec::with_capacity(shows);
    for _ in 0..shows {
        let before = shown(&app.events()).len();
        app.cli("show")?;
        let ms = app.wait_for(SHOW_TIMEOUT, "the bar to show", |events| {
            shown(events).get(before).copied()
        })?;
        samples.push(Duration::from_secs_f64(ms / 1000.0));
        app.cli("hide")?;
        std::thread::sleep(Duration::from_millis(200));
    }
    std::thread::sleep(SETTLE);
    #[allow(clippy::cast_precision_loss, reason = "megabytes")]
    let memory = app.memory()? as f64 / 1_048_576.0;

    let mut metrics = vec![Metric::ms("app-cold-start-ms", ready)];
    if let (Some(p50), Some(p95)) = (percentile(&samples, 0.5), percentile(&samples, 0.95)) {
        metrics.push(Metric::ms("app-bar-show-p50-ms", millis(p50)));
        metrics.push(Metric::ms("app-bar-show-p95-ms", millis(p95)));
    }
    metrics.push(Metric::mb("app-idle-memory-mb", memory));
    Ok(metrics)
}

/// The show times reported, in order.
fn shown(events: &[Event]) -> Vec<f64> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::BarShown { ms } => Some(*ms),
            Event::Ready { .. } => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_events_the_app_writes() {
        let events: Vec<Event> = [
            r#"{"event":"ready","at":1000.5}"#,
            r#"{"event":"barShown","ms":12.0}"#,
            "junk",
        ]
        .iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
        assert!(matches!(events[0], Event::Ready { at } if (at - 1000.5).abs() < f64::EPSILON));
        assert_eq!(shown(&events), [12.0]);
    }

    #[test]
    fn reads_the_proportional_set_size() {
        let rollup = "55d0-7ffd ---p 00000000 00:00 0  [rollup]\nRss:  2048 kB\nPss:  1500 kB\n";
        assert_eq!(pss_bytes(rollup), Some(1500 * 1024));
        assert_eq!(pss_bytes("Rss: 1 kB"), None);
    }
}
