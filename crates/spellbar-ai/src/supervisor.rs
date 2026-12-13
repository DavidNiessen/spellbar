//! The app's side of the AI sidecar (AI-1): starts `spellbar-ai-host` on the first request,
//! streams answers back, stops it when idle and starts it again after a crash.
//!
//! - The sidecar starts on the first [`AiHost::generate`]. Each call's tokens and its end
//!   reach the caller's [`Sink`] on the thread that reads the sidecar.
//! - After [`HostConfig::idle_after`] without a call in flight, the sidecar is asked to exit
//!   (and killed if it does not), which gives the model's memory back; the next request
//!   starts it again and loads the model anew.
//! - When the sidecar exits during calls, each ends with a failure and the next call starts
//!   it again after a delay that doubles with each crash in a row (from
//!   [`HostConfig::backoff_min`] to [`HostConfig::backoff_max`]) and starts over once a
//!   sidecar ran for a minute. A call never waits more than 2 s for a restart and fails with
//!   [`AiError::Unavailable`] instead.
//! - A call with no token for [`HostConfig::stall_after`] means the sidecar is stuck in
//!   native code: it is killed and the call fails.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use crate::ipc::{self, GenerateRequest, Outcome, PROTOCOL_VERSION, ToApp, ToHost};

/// What happens to a call, in order: any number of tokens, then its end.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    /// More of the answer.
    Token(String),
    /// The call ended; nothing follows.
    Done(Outcome),
}

/// Receives a call's events. Called on the thread reading the sidecar, with the host's state
/// locked: return quickly and never call back into the [`AiHost`].
pub type Sink = Box<dyn FnMut(StreamEvent) + Send>;

/// How the sidecar is started and supervised.
#[derive(Debug, Clone)]
pub struct HostConfig {
    /// The `spellbar-ai-host` executable.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<OsString>,
    /// Extra environment variables for it.
    pub env: Vec<(OsString, OsString)>,
    /// How long the sidecar may sit without a call before it is stopped.
    pub idle_after: Duration,
    /// Delay before restarting after the first crash.
    pub backoff_min: Duration,
    /// Longest delay before restarting.
    pub backoff_max: Duration,
    /// Longest time a call may go without a token (loading the model included).
    pub stall_after: Duration,
}

impl HostConfig {
    /// The defaults for `program`.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
            idle_after: Duration::from_mins(5),
            backoff_min: Duration::from_millis(250),
            backoff_max: Duration::from_secs(30),
            stall_after: Duration::from_mins(3),
        }
    }
}

/// Why a call could not start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AiError {
    /// The sidecar cannot be started, or is waiting to restart.
    #[error("the AI runtime is not available: {0}")]
    Unavailable(String),
}

/// The message a call ends with when the sidecar went away.
pub const CRASHED: &str = "The AI runtime stopped unexpectedly. Try again.";
/// The message a call ends with when it got stuck.
pub const STALLED: &str = "The AI runtime stopped responding and was restarted.";

/// The longest wait for a restart that a call sits out; longer ones fail at once.
const MAX_RESTART_WAIT: Duration = Duration::from_secs(2);
/// A sidecar that ran this long resets the restart delay.
const STABLE_AFTER: Duration = Duration::from_mins(1);
/// How often the watcher looks at idle and stuck sidecars.
const WATCH_EVERY: Duration = Duration::from_millis(500);

/// The AI sidecar as the app uses it. Dropping it stops the sidecar.
pub struct AiHost {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for AiHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiHost")
            .field("program", &lock(&self.shared.config).program)
            .finish_non_exhaustive()
    }
}

struct Shared {
    config: Mutex<HostConfig>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    process: Option<Process>,
    generation: u64,
    next_call: u64,
    backoff: Duration,
    not_before: Option<Instant>,
    starts: u64,
    backends: Vec<String>,
}

struct Process {
    generation: u64,
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    started: Instant,
    /// When the last call ended, or the sidecar started.
    idle_since: Instant,
    pending: HashMap<u64, Pending>,
    /// Set when the app stopped it on purpose (idle, stuck): no crash.
    stopping: bool,
    stalled: bool,
}

struct Pending {
    sink: Sink,
    last_event: Instant,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl AiHost {
    /// A sidecar that starts on the first call.
    pub fn new(config: HostConfig) -> Self {
        let backoff = config.backoff_min;
        let shared = Arc::new(Shared {
            config: Mutex::new(config),
            state: Mutex::new(State {
                backoff,
                ..State::default()
            }),
        });
        let weak = Arc::downgrade(&shared);
        let watcher = thread::Builder::new()
            .name("ai host watcher".into())
            .spawn(move || watch(&weak));
        if let Err(error) = watcher {
            log::error!("ai host: cannot watch the sidecar: {error}");
        }
        Self { shared }
    }

    /// Changes how long the sidecar may sit idle.
    pub fn set_idle_after(&self, idle_after: Duration) {
        lock(&self.shared.config).idle_after = idle_after;
    }

    /// Starts a call; its tokens and end go to `sink`. Answers the call's number, for
    /// [`cancel`](Self::cancel).
    ///
    /// # Errors
    ///
    /// When the sidecar cannot be started now; `sink` is not called then.
    pub fn generate(&self, request: GenerateRequest, sink: Sink) -> Result<u64, AiError> {
        let mut state = self.lock_running()?;
        state.next_call += 1;
        let call = state.next_call;
        let process = state
            .process
            .as_mut()
            .ok_or_else(|| AiError::Unavailable("not running".into()))?;
        process.pending.insert(
            call,
            Pending {
                sink,
                last_event: Instant::now(),
            },
        );
        let stdin = Arc::clone(&process.stdin);
        let generation = process.generation;
        drop(state);
        let message = ToHost::Generate {
            call,
            request: Box::new(request),
        };
        if let Err(error) = ipc::write_frame(&mut *lock(&stdin), &message) {
            log::warn!("ai host: cannot send a request: {error}");
            // The reader sees the exit and ends the call.
            self.shared.kill(generation, false);
        }
        Ok(call)
    }

    /// Stops a call early. Its sink still gets its end (cancelled).
    pub fn cancel(&self, call: u64) {
        let stdin = {
            let state = lock(&self.shared.state);
            state
                .process
                .as_ref()
                .filter(|process| process.pending.contains_key(&call))
                .map(|process| Arc::clone(&process.stdin))
        };
        if let Some(stdin) = stdin
            && let Err(error) = ipc::write_frame(&mut *lock(&stdin), &ToHost::Cancel { call })
        {
            log::debug!("ai host: cannot cancel: {error}");
        }
    }

    /// Stops the sidecar now (calls in flight end as failed), freeing its memory.
    pub fn stop(&self) {
        let generation = lock(&self.shared.state)
            .process
            .as_ref()
            .map(|process| process.generation);
        if let Some(generation) = generation {
            self.shared.shutdown(generation);
        }
    }

    /// Whether a sidecar process is running.
    pub fn is_running(&self) -> bool {
        lock(&self.shared.state).process.is_some()
    }

    /// How many sidecar processes were started.
    pub fn starts(&self) -> u64 {
        lock(&self.shared.state).starts
    }

    /// The inference backends the last sidecar reported, such as `cpu` or `metal`.
    pub fn backends(&self) -> Vec<String> {
        lock(&self.shared.state).backends.clone()
    }

    fn lock_running(&self) -> Result<MutexGuard<'_, State>, AiError> {
        let mut state = lock(&self.shared.state);
        if state.process.is_some() {
            return Ok(state);
        }
        if let Some(not_before) = state.not_before {
            let wait = not_before.saturating_duration_since(Instant::now());
            if wait > MAX_RESTART_WAIT {
                return Err(AiError::Unavailable(format!(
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
        let config = lock(&self.shared.config).clone();
        Shared::start(&self.shared, &mut state, &config).map_err(|error| {
            AiError::Unavailable(format!(
                "cannot start {}: {error}",
                config.program.display()
            ))
        })?;
        Ok(state)
    }
}

impl Drop for AiHost {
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

/// Stops idle and stuck sidecars until the host is dropped.
fn watch(shared: &Weak<Shared>) {
    loop {
        thread::sleep(WATCH_EVERY);
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let (idle_after, stall_after) = {
            let config = lock(&shared.config);
            (config.idle_after, config.stall_after)
        };
        let (idle, stalled) = {
            let state = lock(&shared.state);
            match &state.process {
                Some(process) if !process.stopping => {
                    let now = Instant::now();
                    let idle = process.pending.is_empty()
                        && now.duration_since(process.idle_since) >= idle_after;
                    let stalled = process
                        .pending
                        .values()
                        .any(|pending| now.duration_since(pending.last_event) >= stall_after);
                    (
                        idle.then_some(process.generation),
                        stalled.then_some(process.generation),
                    )
                }
                _ => (None, None),
            }
        };
        if let Some(generation) = idle {
            log::info!("ai host: idle, stopping the sidecar");
            shared.shutdown(generation);
        }
        if let Some(generation) = stalled {
            log::warn!("ai host: a call is stuck, stopping the sidecar");
            shared.kill(generation, true);
        }
    }
}

impl Shared {
    fn start(shared: &Arc<Self>, state: &mut State, config: &HostConfig) -> io::Result<()> {
        let mut command = Command::new(&config.program);
        command
            .args(&config.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .envs(config.env.iter().map(|(key, value)| (key, value)));
        let mut child = command.spawn()?;
        let (Some(mut stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            return Err(io::Error::other("no pipes to the AI sidecar"));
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
        let now = Instant::now();
        state.process = Some(Process {
            generation,
            child,
            stdin: Arc::new(Mutex::new(stdin)),
            started: now,
            idle_since: now,
            pending: HashMap::new(),
            stopping: false,
            stalled: false,
        });
        thread::Builder::new()
            .name("ai host stderr".into())
            .spawn(move || {
                for line in BufReader::new(stderr).lines() {
                    match line {
                        Ok(line) => log::warn!(target: "ai-host", "{line}"),
                        Err(_) => break,
                    }
                }
            })?;
        let reader = Arc::clone(shared);
        thread::Builder::new()
            .name("ai host reader".into())
            .spawn(move || reader.read(generation, BufReader::new(stdout)))?;
        log::info!("ai host started (start {})", state.starts);
        Ok(())
    }

    fn read(&self, generation: u64, mut stdout: impl io::Read) {
        match ipc::read_frame::<ToApp>(&mut stdout) {
            Ok(Some(ToApp::Hello {
                protocol,
                version,
                backends,
            })) if protocol == PROTOCOL_VERSION => {
                log::debug!("ai host {version} speaks protocol {protocol}; backends {backends:?}");
                lock(&self.state).backends = backends;
            }
            other => {
                log::error!("ai host: unexpected greeting {other:?}");
                self.exited(generation);
                return;
            }
        }
        loop {
            match ipc::read_frame::<ToApp>(&mut stdout) {
                Ok(Some(message)) => self.receive(generation, message),
                Ok(None) => break,
                Err(error) => {
                    log::error!("ai host: unreadable message: {error}");
                    break;
                }
            }
        }
        self.exited(generation);
    }

    fn receive(&self, generation: u64, message: ToApp) {
        match message {
            ToApp::Hello { .. } => {}
            ToApp::Token { call, text } => {
                let mut state = lock(&self.state);
                if let Some(pending) = state
                    .process
                    .as_mut()
                    .filter(|process| process.generation == generation)
                    .and_then(|process| process.pending.get_mut(&call))
                {
                    pending.last_event = Instant::now();
                    (pending.sink)(StreamEvent::Token(text));
                }
            }
            ToApp::Done { call, outcome } => {
                let pending = {
                    let mut state = lock(&self.state);
                    state
                        .process
                        .as_mut()
                        .filter(|process| process.generation == generation)
                        .and_then(|process| {
                            let pending = process.pending.remove(&call);
                            if process.pending.is_empty() {
                                process.idle_since = Instant::now();
                            }
                            pending
                        })
                };
                if let Some(mut pending) = pending {
                    (pending.sink)(StreamEvent::Done(outcome));
                }
            }
            ToApp::Log { level, message } => match level.as_str() {
                "error" => log::error!(target: "ai-host", "{message}"),
                "warn" => log::warn!(target: "ai-host", "{message}"),
                "debug" => log::debug!(target: "ai-host", "{message}"),
                _ => log::info!(target: "ai-host", "{message}"),
            },
        }
    }

    /// Asks the sidecar of `generation` to exit, and kills it if it does not soon.
    fn shutdown(&self, generation: u64) {
        let stdin = {
            let mut state = lock(&self.state);
            let Some(process) = state
                .process
                .as_mut()
                .filter(|process| process.generation == generation)
            else {
                return;
            };
            process.stopping = true;
            Arc::clone(&process.stdin)
        };
        let _ = ipc::write_frame(&mut *lock(&stdin), &ToHost::Shutdown);
        for _ in 0..50 {
            thread::sleep(Duration::from_millis(10));
            let gone = lock(&self.state)
                .process
                .as_ref()
                .is_none_or(|process| process.generation != generation);
            if gone {
                return;
            }
        }
        self.kill(generation, false);
    }

    /// Kills the sidecar of `generation`; the reader then sees it exit.
    fn kill(&self, generation: u64, stalled: bool) {
        let mut state = lock(&self.state);
        if let Some(process) = state
            .process
            .as_mut()
            .filter(|process| process.generation == generation)
        {
            process.stalled |= stalled;
            process.stopping |= stalled;
            if let Err(error) = process.child.kill() {
                log::warn!("ai host: cannot stop it: {error}");
            }
        }
    }

    /// The sidecar of `generation` is gone: end its calls, plan the restart.
    fn exited(&self, generation: u64) {
        let (pending, message) = {
            let mut state = lock(&self.state);
            let Some(mut process) = state
                .process
                .take_if(|process| process.generation == generation)
            else {
                return;
            };
            let _ = process.child.kill();
            let status = process.child.wait();
            let now = Instant::now();
            let crashed = !process.stopping || process.stalled;
            if crashed {
                log::warn!("ai host exited: {status:?}");
                if now.duration_since(process.started) >= STABLE_AFTER {
                    state.backoff = lock(&self.config).backoff_min;
                }
                let delay = state.backoff;
                state.backoff = (state.backoff * 2).min(lock(&self.config).backoff_max);
                state.not_before = Some(now + delay);
            } else {
                log::info!("ai host stopped: {status:?}");
                state.not_before = None;
            }
            let message = if process.stalled { STALLED } else { CRASHED };
            (std::mem::take(&mut process.pending), message)
        };
        for (_, mut pending) in pending {
            (pending.sink)(StreamEvent::Done(Outcome::Failed {
                error: message.to_owned(),
            }));
        }
    }
}
