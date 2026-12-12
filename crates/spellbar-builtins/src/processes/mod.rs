//! Processes (APP-5): the running processes with their CPU and memory use and the ports
//! they listen on; quit, force quit, end a process with everything it started, show the
//! executable, copy the process ID.
//!
//! The list refreshes every two seconds while it is open: a [`Monitor`] samples on a thread
//! of its own that ends once the list closes. Processes of installed applications are
//! grouped under the application, with its icon; the [`ProcessHost`] says which application
//! a process runs.

mod group;
#[cfg(test)]
mod tests;
mod view;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use spellbar_core::SectionKind;
use spellbar_core::protocol::{ActionSpec as Action, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{ActionContext, Outcome, ViewNotifier};
pub use spellbar_platform::processes::SystemLoad;
use spellbar_platform::processes::{Listener, LoadSampler, ProcessInfo, Sampler};

pub use group::{ProcessApp, is_app_process};
pub use view::ProcessesView;

/// Provider ID of the Processes command.
pub const PROVIDER: &str = "processes";
/// How often an open list samples the processes.
const INTERVAL: Duration = Duration::from_secs(2);
/// The first sample's CPU use needs a second one this much later.
const FIRST_INTERVAL: Duration = Duration::from_millis(500);
/// Ports are read every this many samples: it reads every socket of every process.
const PORTS_EVERY: u32 = 3;
/// Open lists refreshed by one monitor; older ones are forgotten.
const MAX_NOTIFIERS: usize = 8;

/// Where processes come from, and how they end.
pub trait ProcessSource: Send + Sync {
    /// Every running process. CPU use is measured since the previous call.
    fn sample(&self) -> Vec<ProcessInfo>;
    /// The ports processes listen on, by process ID.
    fn ports(&self) -> BTreeMap<u32, Vec<Listener>>;
    /// Asks a process to quit, or ends it at once when `force`.
    ///
    /// # Errors
    ///
    /// When the process cannot be ended, as a message for the user.
    fn end(&self, pid: u32, force: bool) -> Result<(), String>;
    /// CPU use since the previous call and memory use of the whole computer, if known.
    fn load(&self) -> Option<SystemLoad> {
        None
    }
}

/// The computer's processes.
#[derive(Debug, Default)]
pub struct SystemProcesses {
    sampler: Mutex<Sampler>,
    load: Mutex<LoadSampler>,
}

impl ProcessSource for SystemProcesses {
    fn sample(&self) -> Vec<ProcessInfo> {
        lock(&self.sampler)
            .sample()
            .inspect_err(|error| log::warn!("could not list the processes: {error}"))
            .unwrap_or_default()
    }

    fn ports(&self) -> BTreeMap<u32, Vec<Listener>> {
        spellbar_platform::processes::listening_ports()
            .inspect_err(|error| log::debug!("could not read listening ports: {error}"))
            .unwrap_or_default()
    }

    fn end(&self, pid: u32, force: bool) -> Result<(), String> {
        let ended = if force {
            spellbar_platform::processes::force_quit(pid)
        } else {
            spellbar_platform::processes::quit(pid)
        };
        ended.map_err(|error| match error {
            spellbar_platform::Error::Os { message, .. } => message,
            other => other.to_string(),
        })
    }

    fn load(&self) -> Option<SystemLoad> {
        lock(&self.load)
            .sample()
            .inspect_err(|error| log::debug!("could not read the system load: {error}"))
            .ok()
    }
}

/// What the process list needs from the app.
pub trait ProcessHost: Send + Sync {
    /// The installed application `process` runs, if any. Called once per executable and
    /// process name; the answer is kept.
    fn app_for(&self, process: &ProcessInfo) -> Option<ProcessApp>;
    /// Shows a file in the file manager.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn reveal(&self, path: &Path) -> Result<(), String>;
}

/// The processes at one moment.
#[derive(Debug, Default, Clone)]
pub(crate) struct Snapshot {
    pub(crate) processes: Vec<ProcessInfo>,
    /// Ports, by process ID.
    pub(crate) ports: BTreeMap<u32, Vec<Listener>>,
    /// The application of each process, by index into `processes`.
    pub(crate) apps: Vec<Option<ProcessApp>>,
    /// Whether CPU use was measured: false after the first sample.
    pub(crate) measured: bool,
}

#[derive(Default)]
struct State {
    snapshot: Arc<Snapshot>,
    samples: u32,
    /// Applications by executable and process name.
    apps: HashMap<(Option<std::path::PathBuf>, String), Option<ProcessApp>>,
}

/// Samples the processes for an open list.
pub struct Monitor {
    source: Arc<dyn ProcessSource>,
    host: Arc<dyn ProcessHost>,
    state: Mutex<State>,
    /// The open lists: every process, and an application's processes on top of it.
    notifiers: Mutex<Vec<ViewNotifier>>,
}

impl std::fmt::Debug for Monitor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Monitor").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Monitor {
    /// A monitor that has not sampled yet.
    pub fn new(source: Arc<dyn ProcessSource>, host: Arc<dyn ProcessHost>) -> Arc<Self> {
        Arc::new(Self {
            source,
            host,
            state: Mutex::new(State::default()),
            notifiers: Mutex::new(Vec::new()),
        })
    }

    /// Samples on a thread of its own until the monitor is dropped: soon after the first
    /// sample, to measure CPU use, then every two seconds.
    pub fn start(self: &Arc<Self>) {
        let weak: Weak<Self> = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("processes".into())
            .spawn(move || {
                let mut wait = FIRST_INTERVAL;
                loop {
                    std::thread::sleep(wait);
                    let Some(monitor) = weak.upgrade() else {
                        return;
                    };
                    monitor.refresh();
                    drop(monitor);
                    wait = INTERVAL;
                }
            });
        if let Err(error) = spawned {
            log::warn!("the process list will not refresh: {error}");
        }
    }

    /// Samples the processes now and tells the open list.
    pub fn refresh(&self) {
        let processes = self.source.sample();
        let (read_ports, previous) = {
            let state = lock(&self.state);
            (
                state.samples % PORTS_EVERY == 1,
                Arc::clone(&state.snapshot),
            )
        };
        let ports = if read_ports {
            self.source.ports()
        } else {
            previous.ports.clone()
        };
        let mut state = lock(&self.state);
        // New executables are looked up once; the rest come from what was found before.
        for process in &processes {
            state
                .apps
                .entry((process.exe.clone(), process.name.clone()))
                .or_insert_with(|| self.host.app_for(process));
        }
        let apps = group::assign(&processes, |process| {
            state
                .apps
                .get(&(process.exe.clone(), process.name.clone()))
                .and_then(Option::as_ref)
        })
        .into_iter()
        .map(Option::<&ProcessApp>::cloned)
        .collect();
        state.snapshot = Arc::new(Snapshot {
            measured: state.samples > 0,
            processes,
            ports,
            apps,
        });
        state.samples += 1;
        drop(state);
        for notifier in lock(&self.notifiers).iter() {
            notifier.notify();
        }
    }

    pub(crate) fn snapshot(&self) -> Arc<Snapshot> {
        Arc::clone(&lock(&self.state).snapshot)
    }

    fn attach(&self, notifier: ViewNotifier) {
        let mut notifiers = lock(&self.notifiers);
        notifiers.push(notifier);
        let excess = notifiers.len().saturating_sub(MAX_NOTIFIERS);
        notifiers.drain(..excess);
    }

    pub(crate) fn source(&self) -> &dyn ProcessSource {
        self.source.as_ref()
    }

    pub(crate) fn host(&self) -> &dyn ProcessHost {
        self.host.as_ref()
    }
}

/// The Processes command.
pub fn commands(source: Arc<dyn ProcessSource>, host: Arc<dyn ProcessHost>) -> CommandsProvider {
    let list = Command::new("list", "Processes", move |_: &str, _: &ActionContext| {
        let monitor = Monitor::new(Arc::clone(&source), Arc::clone(&host));
        monitor.refresh();
        monitor.start();
        Ok(Outcome::Push(Box::new(ProcessesView::new(monitor))))
    })
    .with_subtitle("CPU, memory and ports; quit or force quit")
    .with_icon(Icon::Glyph {
        name: "activity".into(),
    })
    .with_keywords(&[
        "kill",
        "force quit",
        "task manager",
        "activity monitor",
        "system monitor",
        "cpu",
        "memory",
        "port",
        "pid",
        "end task",
    ])
    .with_action(Action::new("open", "Open Command").with_shortcut("Enter"));
    CommandsProvider::new(PROVIDER, SectionKind::Commands, vec![list])
}
