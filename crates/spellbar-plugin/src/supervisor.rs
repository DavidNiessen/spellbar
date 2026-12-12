//! The app's side of the plugin host (EXT-2): starts the sidecar, sends it work, answers its
//! host API calls and keeps it running.
//!
//! - The host starts on the first call. When it exits or crashes, every call in flight fails
//!   with [`HostError::Crashed`] and the next call starts it again, after a delay that doubles
//!   with each crash in a row (from [`HostConfig::backoff_min`] to
//!   [`HostConfig::backoff_max`]) and starts over once a host ran for a minute.
//! - A call that is not answered within its timeout plus [`HostConfig::grace`] means the host
//!   is stuck in native code: it is killed, and the crash counts against that call's plugin.
//! - Each crash counts against the plugins that had a call in flight. A plugin with
//!   [`HostConfig::max_crashes`] crashes within [`HostConfig::crash_window`] is disabled with
//!   a reason the app shows, until [`PluginHost::enable`] is called.
//!
//! None of this blocks or crashes the caller beyond the call's own timeout: the bar keeps
//! working whatever the host does.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::ipc::RunMode;
use crate::ipc::{
    self, ApiError, ApiErrorCode, Launch, Limits, PROTOCOL_VERSION, RunOutcome, ToApp, ToHost,
};
use crate::manifest::PluginId;

/// What the app does for plugins: their host API calls and their logs.
pub trait ApiHandler: Send + Sync + 'static {
    /// Carries out a host API call of `plugin`. Called on a thread of its own; may block.
    fn call(&self, plugin: &PluginId, method: &str, params: Value) -> Result<Value, ApiError>;

    /// A line the plugin logged with `console`.
    fn log(&self, plugin: &PluginId, level: &str, message: &str) {
        match level {
            "error" => log::error!(target: "plugins", "{plugin}: {message}"),
            "warn" => log::warn!(target: "plugins", "{plugin}: {message}"),
            "debug" => log::debug!(target: "plugins", "{plugin}: {message}"),
            _ => log::info!(target: "plugins", "{plugin}: {message}"),
        }
    }

    /// `plugin` rendered one of its open views again ([`ToApp::Update`]). Called on the
    /// thread that reads the host, before the result of the callback that caused it.
    fn update(&self, _plugin: &PluginId, _view: u64, _content: Value) {}

    /// `plugin` was disabled because it kept crashing the host.
    fn disabled(&self, _plugin: &PluginId, _reason: &str) {}
}

/// How the host is started and supervised.
#[derive(Debug, Clone)]
pub struct HostConfig {
    /// The `spellbar-plugin-host` executable.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<OsString>,
    /// Extra environment variables for it.
    pub env: Vec<(OsString, OsString)>,
    /// Crashes within [`crash_window`](Self::crash_window) that disable a plugin.
    pub max_crashes: usize,
    /// See [`max_crashes`](Self::max_crashes).
    pub crash_window: Duration,
    /// Delay before restarting after the first crash.
    pub backoff_min: Duration,
    /// Longest delay before restarting.
    pub backoff_max: Duration,
    /// Time beyond a call's own timeout before the host counts as stuck.
    pub grace: Duration,
}

impl HostConfig {
    /// The defaults for `program`.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
            max_crashes: 3,
            crash_window: Duration::from_mins(10),
            backoff_min: Duration::from_millis(250),
            backoff_max: Duration::from_secs(30),
            grace: Duration::from_secs(2),
        }
    }
}

/// Why a call did not get an answer from plugin code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HostError {
    /// The plugin is disabled.
    #[error("{0}")]
    Disabled(String),
    /// The host cannot be started, or is waiting to restart.
    #[error("the plugin host is not available: {0}")]
    Unavailable(String),
    /// The host exited during the call.
    #[error("the plugin host stopped unexpectedly")]
    Crashed,
    /// The host did not answer in time and was stopped.
    #[error("the plugin did not respond and was stopped")]
    Unresponsive,
}

/// The longest wait for a restart that a call sits out; longer ones fail at once.
const MAX_RESTART_WAIT: Duration = Duration::from_secs(2);
/// A host that ran this long resets the restart delay.
const STABLE_AFTER: Duration = Duration::from_mins(1);

/// The plugin host as the app uses it. Dropping it stops the host.
pub struct PluginHost {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for PluginHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost")
            .field("program", &self.shared.config.program)
            .finish_non_exhaustive()
    }
}

struct Shared {
    config: HostConfig,
    handler: Arc<dyn ApiHandler>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    process: Option<Process>,
    generation: u64,
    next_call: u64,
    /// The current restart delay, and when the host may start again.
    backoff: Duration,
    not_before: Option<Instant>,
    crashes: HashMap<PluginId, VecDeque<Instant>>,
    disabled: HashMap<PluginId, String>,
    /// How many hosts were started, for tests and diagnostics.
    starts: u64,
}

struct Process {
    generation: u64,
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    started: Instant,
    pending: HashMap<u64, Pending>,
    /// The plugin whose stuck call made the app kill this host.
    culprit: Option<PluginId>,
}

struct Pending {
    plugin: PluginId,
    answer: Sender<Result<RunOutcome, HostError>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PluginHost {
    /// A host that starts on the first call.
    pub fn new(config: HostConfig, handler: Arc<dyn ApiHandler>) -> Self {
        let backoff = config.backoff_min;
        Self {
            shared: Arc::new(Shared {
                config,
                handler,
                state: Mutex::new(State {
                    backoff,
                    ..State::default()
                }),
            }),
        }
    }

    /// Runs a command (or renders a widget, whose `command` is `widget:<name>`) and waits for
    /// its outcome.
    pub fn run(
        &self,
        plugin: &PluginId,
        command: &str,
        mode: impl Into<RunMode>,
        source: String,
        limits: Limits,
        launch: Launch,
    ) -> Result<RunOutcome, HostError> {
        self.request(plugin, limits.timeout_ms, |call| ToHost::Run {
            call,
            plugin: plugin.clone(),
            command: command.to_owned(),
            mode: mode.into(),
            source,
            limits,
            launch,
        })
    }

    /// Runs a callback of a view with its arguments and waits for it.
    pub fn action(
        &self,
        plugin: &PluginId,
        view: u64,
        handler: u64,
        args: Vec<Value>,
        timeout_ms: u64,
    ) -> Result<RunOutcome, HostError> {
        self.request(plugin, timeout_ms, |call| ToHost::Action {
            call,
            plugin: plugin.clone(),
            view,
            handler,
            args,
        })
    }

    /// Tells the host a view closed.
    pub fn release(&self, plugin: &PluginId, view: u64) {
        self.notify(&ToHost::Release {
            plugin: plugin.clone(),
            view,
        });
    }

    /// Drops a plugin's runtime, for example after its files changed or it was removed.
    pub fn unload(&self, plugin: &PluginId) {
        self.notify(&ToHost::Unload {
            plugin: plugin.clone(),
        });
    }

    /// Why `plugin` is disabled, if it is.
    pub fn disabled_reason(&self, plugin: &PluginId) -> Option<String> {
        lock(&self.shared.state).disabled.get(plugin).cloned()
    }

    /// Lets a disabled plugin run again and forgets its crashes.
    pub fn enable(&self, plugin: &PluginId) {
        let mut state = lock(&self.shared.state);
        state.disabled.remove(plugin);
        state.crashes.remove(plugin);
    }

    /// How many times a host process was started.
    pub fn starts(&self) -> u64 {
        lock(&self.shared.state).starts
    }

    /// Whether a host process is running.
    pub fn is_running(&self) -> bool {
        lock(&self.shared.state).process.is_some()
    }

    fn notify(&self, message: &ToHost) {
        let stdin = lock(&self.shared.state)
            .process
            .as_ref()
            .map(|process| Arc::clone(&process.stdin));
        if let Some(stdin) = stdin
            && let Err(error) = ipc::write_frame(&mut *lock(&stdin), message)
        {
            log::debug!("plugin host: {error}");
        }
    }

    fn request(
        &self,
        plugin: &PluginId,
        timeout_ms: u64,
        message: impl FnOnce(u64) -> ToHost,
    ) -> Result<RunOutcome, HostError> {
        let (answer, receiver) = mpsc::channel();
        let (generation, call) = {
            let mut state = self.lock_running(plugin)?;
            state.next_call += 1;
            let call = state.next_call;
            let process = state
                .process
                .as_mut()
                .ok_or_else(|| HostError::Unavailable("not running".into()))?;
            process.pending.insert(
                call,
                Pending {
                    plugin: plugin.clone(),
                    answer,
                },
            );
            let generation = process.generation;
            let stdin = Arc::clone(&process.stdin);
            drop(state);
            if let Err(error) = ipc::write_frame(&mut *lock(&stdin), &message(call)) {
                log::warn!("plugin host: cannot send a request: {error}");
                lock(&self.shared.state)
                    .process
                    .as_mut()
                    .map(|process| process.pending.remove(&call));
                return Err(HostError::Crashed);
            }
            (generation, call)
        };
        let wait = Duration::from_millis(timeout_ms) + self.shared.config.grace;
        match receiver.recv_timeout(wait) {
            Ok(result) => result,
            Err(RecvTimeoutError::Disconnected) => Err(HostError::Crashed),
            Err(RecvTimeoutError::Timeout) => {
                log::warn!("plugin host: {plugin} did not answer call {call}; stopping the host");
                self.shared.kill(generation, plugin);
                Err(HostError::Unresponsive)
            }
        }
    }

    /// Locks the state with a running host, starting one if needed.
    fn lock_running(&self, plugin: &PluginId) -> Result<MutexGuard<'_, State>, HostError> {
        let mut state = lock(&self.shared.state);
        if let Some(reason) = state.disabled.get(plugin) {
            return Err(HostError::Disabled(reason.clone()));
        }
        if state.process.is_some() {
            return Ok(state);
        }
        if let Some(not_before) = state.not_before {
            let wait = not_before.saturating_duration_since(Instant::now());
            if wait > MAX_RESTART_WAIT {
                return Err(HostError::Unavailable(format!(
                    "restarting in {} s",
                    wait.as_secs().max(1)
                )));
            }
            drop(state);
            thread::sleep(wait);
            state = lock(&self.shared.state);
            if state.process.is_some() {
                return Ok(state);
            }
        }
        Shared::start(&self.shared, &mut state).map_err(|error| {
            HostError::Unavailable(format!(
                "cannot start {}: {error}",
                self.shared.config.program.display()
            ))
        })?;
        Ok(state)
    }
}

impl Drop for PluginHost {
    fn drop(&mut self) {
        let process = lock(&self.shared.state).process.take();
        if let Some(mut process) = process {
            let _ = ipc::write_frame(&mut *lock(&process.stdin), &ToHost::Shutdown);
            let deadline = Instant::now() + Duration::from_millis(500);
            while Instant::now() < deadline {
                if matches!(process.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            let _ = process.child.kill();
            let _ = process.child.wait();
        }
    }
}

impl Shared {
    fn start(shared: &Arc<Self>, state: &mut State) -> io::Result<()> {
        let mut command = Command::new(&shared.config.program);
        command
            .args(&shared.config.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .envs(shared.config.env.iter().map(|(key, value)| (key, value)));
        let mut child = command.spawn()?;
        let (Some(mut stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            return Err(io::Error::other("no pipes to the plugin host"));
        };
        ipc::write_frame(
            &mut stdin,
            &ToHost::Hello {
                protocol: PROTOCOL_VERSION,
            },
        )?;
        state.generation += 1;
        state.starts += 1;
        let generation = state.generation;
        let stdin = Arc::new(Mutex::new(stdin));
        state.process = Some(Process {
            generation,
            child,
            stdin: Arc::clone(&stdin),
            started: Instant::now(),
            pending: HashMap::new(),
            culprit: None,
        });
        thread::Builder::new()
            .name("plugin host stderr".into())
            .spawn(move || {
                for line in BufReader::new(stderr).lines() {
                    match line {
                        Ok(line) => log::warn!(target: "plugin-host", "{line}"),
                        Err(_) => break,
                    }
                }
            })?;
        let reader = Arc::clone(shared);
        thread::Builder::new()
            .name("plugin host reader".into())
            .spawn(move || reader.read(generation, BufReader::new(stdout), &stdin))?;
        log::info!("plugin host started (start {})", state.starts);
        Ok(())
    }

    /// Reads the host's messages until it exits.
    fn read(
        self: &Arc<Self>,
        generation: u64,
        mut stdout: impl io::Read,
        stdin: &Arc<Mutex<ChildStdin>>,
    ) {
        match ipc::read_frame::<ToApp>(&mut stdout) {
            Ok(Some(ToApp::Hello { protocol, version })) if protocol == PROTOCOL_VERSION => {
                log::debug!("plugin host {version} speaks protocol {protocol}");
            }
            other => {
                log::error!("plugin host: unexpected greeting {other:?}");
                self.exited(generation);
                return;
            }
        }
        loop {
            match ipc::read_frame::<ToApp>(&mut stdout) {
                Ok(Some(message)) => self.receive(generation, message, stdin),
                Ok(None) => break,
                Err(error) => {
                    log::error!("plugin host: unreadable message: {error}");
                    break;
                }
            }
        }
        self.exited(generation);
    }

    fn receive(self: &Arc<Self>, generation: u64, message: ToApp, stdin: &Arc<Mutex<ChildStdin>>) {
        match message {
            ToApp::Hello { .. } => {}
            ToApp::Result { call, outcome } => {
                let pending = lock(&self.state)
                    .process
                    .as_mut()
                    .filter(|process| process.generation == generation)
                    .and_then(|process| process.pending.remove(&call));
                if let Some(pending) = pending {
                    let _ = pending.answer.send(Ok(outcome));
                }
            }
            ToApp::Api {
                call,
                plugin,
                method,
                params,
            } => {
                let handler = Arc::clone(&self.handler);
                let reply_to = Arc::clone(stdin);
                let spawned =
                    thread::Builder::new()
                        .name("plugin api call".into())
                        .spawn(move || {
                            let result = handler.call(&plugin, &method, params);
                            let reply = ToHost::ApiReply { call, result };
                            if let Err(error) = ipc::write_frame(&mut *lock(&reply_to), &reply) {
                                log::debug!("plugin host: cannot answer an API call: {error}");
                            }
                        });
                if let Err(error) = spawned {
                    log::error!("plugin host: cannot answer an API call: {error}");
                    let reply = ToHost::ApiReply {
                        call,
                        result: Err(ApiError::new(ApiErrorCode::Failed, "the app is busy")),
                    };
                    let _ = ipc::write_frame(&mut *lock(stdin), &reply);
                }
            }
            ToApp::Update {
                plugin,
                view,
                content,
            } => self.handler.update(&plugin, view, content),
            ToApp::Log {
                plugin,
                level,
                message,
            } => self.handler.log(&plugin, &level, &message),
        }
    }

    /// Kills the host of `generation` because `plugin`'s call is stuck.
    fn kill(&self, generation: u64, plugin: &PluginId) {
        let mut state = lock(&self.state);
        if let Some(process) = state
            .process
            .as_mut()
            .filter(|process| process.generation == generation)
        {
            process.culprit = Some(plugin.clone());
            if let Err(error) = process.child.kill() {
                log::warn!("plugin host: cannot stop it: {error}");
            }
        }
    }

    /// The host of `generation` is gone: fail its calls, count the crash, plan the restart.
    fn exited(&self, generation: u64) {
        let mut disabled = Vec::new();
        {
            let mut state = lock(&self.state);
            let Some(mut process) = state
                .process
                .take_if(|process| process.generation == generation)
            else {
                return;
            };
            let _ = process.child.kill();
            let status = process.child.wait();
            log::warn!("plugin host exited: {status:?}");
            let now = Instant::now();
            let mut blamed: Vec<PluginId> = match process.culprit.take() {
                Some(culprit) => vec![culprit],
                None => process
                    .pending
                    .values()
                    .map(|pending| pending.plugin.clone())
                    .collect(),
            };
            blamed.sort();
            blamed.dedup();
            for (_, pending) in process.pending.drain() {
                let _ = pending.answer.send(Err(HostError::Crashed));
            }
            for plugin in blamed {
                let window = self.config.crash_window;
                let crashes = state.crashes.entry(plugin.clone()).or_default();
                crashes.push_back(now);
                while crashes
                    .front()
                    .is_some_and(|time| now.duration_since(*time) > window)
                {
                    crashes.pop_front();
                }
                if crashes.len() >= self.config.max_crashes {
                    let reason = format!(
                        "Disabled after stopping the plugin host {} times in {} minutes",
                        crashes.len(),
                        window.as_secs() / 60
                    );
                    state.disabled.insert(plugin.clone(), reason.clone());
                    disabled.push((plugin, reason));
                }
            }
            if now.duration_since(process.started) >= STABLE_AFTER {
                state.backoff = self.config.backoff_min;
            }
            let delay = state.backoff;
            state.backoff = (state.backoff * 2).min(self.config.backoff_max);
            state.not_before = Some(now + delay);
        }
        for (plugin, reason) in disabled {
            log::warn!("plugin {plugin}: {reason}");
            self.handler.disabled(&plugin, &reason);
        }
    }
}
