//! One run of a script: starting it, collecting its output as it arrives and stopping it.

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use spellbar_platform::script::{self, Launch, LaunchError, ProcessHandle};

use super::output::{Cleaner, Lines, Output};

/// How often a running script's listener hears about new output at most.
const NOTIFY_INTERVAL: Duration = Duration::from_millis(100);
/// How long to keep reading after the script exited, for output still in the pipes. Programs
/// the script left running in the background may hold them open for much longer.
const DRAIN_GRACE: Duration = Duration::from_millis(300);
/// How long a script may take to end after being asked to stop before it is killed.
const KILL_AFTER: Duration = Duration::from_secs(2);
/// How often the run checks whether the script has ended while it prints nothing.
const POLL: Duration = Duration::from_millis(50);

/// What to run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Invocation {
    /// The script file.
    pub script: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// The folder it runs in.
    pub working_dir: PathBuf,
    /// Variables set for it on top of Spellbar's environment.
    pub env: Vec<(String, String)>,
    /// Text written to its standard input, which is then closed; `None`: it reads nothing.
    pub stdin: Option<String>,
}

/// How a run went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Still going.
    Running,
    /// Exited with code 0.
    Succeeded,
    /// Exited with another code, or was ended by a signal.
    Failed {
        /// The exit code.
        code: Option<i32>,
        /// The signal that ended it (macOS and Linux).
        signal: Option<i32>,
    },
    /// The user stopped it.
    Stopped,
    /// It ran longer than allowed.
    TimedOut,
    /// It could not be started; the reason, for the user.
    NotStarted(String),
}

impl Status {
    /// Whether the run is over.
    pub fn is_finished(&self) -> bool {
        !matches!(self, Self::Running)
    }

    /// A short label: "Running", "Finished", "Failed (exit code 2)".
    pub fn label(&self) -> String {
        match self {
            Self::Running => "Running".into(),
            Self::Succeeded => "Finished".into(),
            Self::Failed {
                code: Some(code), ..
            } => format!("Failed (exit code {code})"),
            Self::Failed {
                signal: Some(signal),
                ..
            } => format!("Failed (signal {signal})"),
            Self::Failed { .. } => "Failed".into(),
            Self::Stopped => "Stopped".into(),
            Self::TimedOut => "Timed Out".into(),
            Self::NotStarted(_) => "Could Not Start".into(),
        }
    }
}

/// What a run tells its listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// New output arrived (at most every 100 ms).
    Output,
    /// The run is over; [`ScriptRun::status`] says how.
    Finished,
}

type Listener = Arc<dyn Fn(&ScriptRun, Event) + Send + Sync>;

#[derive(Debug)]
struct State {
    output: Output,
    /// Standard output alone, for adapters that read what the script prints.
    stdout_text: Output,
    stdout: Lines,
    stderr: Lines,
    status: Status,
    started: Instant,
    ended: Option<Instant>,
}

/// A script running on a thread of its own. Share it with an `Arc`.
pub struct ScriptRun {
    invocation: Invocation,
    state: Mutex<State>,
    finished: Condvar,
    process: Mutex<Option<ProcessHandle>>,
    stop: AtomicBool,
}

impl std::fmt::Debug for ScriptRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptRun")
            .field("script", &self.invocation.script)
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

/// A view of a run at one moment.
#[derive(Debug, Clone)]
pub struct Summary {
    /// How it went so far.
    pub status: Status,
    /// How long it ran (so far).
    pub duration: Duration,
    /// The first line of standard output with text.
    pub first_stdout: Option<String>,
    /// The last line of standard output with text.
    pub last_stdout: Option<String>,
    /// The last line of standard error with text.
    pub last_stderr: Option<String>,
}

impl Summary {
    /// What went wrong, in one line: the reason it did not start, else the last line of
    /// standard error, else the status.
    pub fn failure(&self) -> String {
        match &self.status {
            Status::NotStarted(reason) => reason.clone(),
            Status::TimedOut => "Timed out".into(),
            status => self
                .last_stderr
                .clone()
                .or_else(|| self.last_stdout.clone())
                .unwrap_or_else(|| status.label()),
        }
    }
}

impl ScriptRun {
    /// Starts `invocation` on a new thread. `timeout` ends it after that long; `listener`
    /// hears about output and the end, on the run's thread.
    pub fn start(
        invocation: Invocation,
        timeout: Option<Duration>,
        listener: impl Fn(&Self, Event) + Send + Sync + 'static,
    ) -> Arc<Self> {
        let run = Arc::new(Self {
            invocation,
            state: Mutex::new(State {
                output: Output::default(),
                stdout_text: Output::default(),
                stdout: Lines::default(),
                stderr: Lines::default(),
                status: Status::Running,
                started: Instant::now(),
                ended: None,
            }),
            finished: Condvar::new(),
            process: Mutex::new(None),
            stop: AtomicBool::new(false),
        });
        let listener: Listener = Arc::new(listener);
        let worker = Arc::clone(&run);
        let worker_listener = Arc::clone(&listener);
        let spawned = std::thread::Builder::new()
            .name("script-run".into())
            .spawn(move || worker.execute(timeout, &worker_listener));
        if let Err(error) = spawned {
            run.finish(Status::NotStarted(format!(
                "Could not start a thread: {error}"
            )));
            listener(&run, Event::Finished);
        }
        run
    }

    /// What ran.
    pub fn invocation(&self) -> &Invocation {
        &self.invocation
    }

    /// Asks the script to stop; it is killed when it does not end within two seconds.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        if let Some(process) = lock(&self.process).as_ref() {
            process.terminate();
        }
    }

    /// How it went so far.
    pub fn status(&self) -> Status {
        lock(&self.state).status.clone()
    }

    /// The status, times and notable lines.
    pub fn summary(&self) -> Summary {
        let state = lock(&self.state);
        Summary {
            status: state.status.clone(),
            duration: state.ended.unwrap_or_else(Instant::now) - state.started,
            first_stdout: state.stdout.first().map(ToOwned::to_owned),
            last_stdout: state.stdout.last().map(ToOwned::to_owned),
            last_stderr: state.stderr.last().map(ToOwned::to_owned),
        }
    }

    /// All output kept, as a terminal would show it.
    pub fn output(&self) -> String {
        lock(&self.state).output.text()
    }

    /// Standard output alone, without terminal escape sequences, and whether its start was
    /// dropped for being too long.
    pub fn stdout(&self) -> (String, bool) {
        let state = lock(&self.state);
        (
            state.stdout_text.raw().to_owned(),
            state.stdout_text.truncated(),
        )
    }

    /// The last `lines` lines of output, and whether earlier output is left out.
    pub fn tail(&self, lines: usize) -> (String, bool) {
        lock(&self.state).output.tail(lines)
    }

    /// Whether the script printed anything.
    pub fn has_output(&self) -> bool {
        !lock(&self.state).output.is_empty()
    }

    /// Waits until the run is over, at most `timeout`; returns whether it is.
    pub fn wait(&self, timeout: Duration) -> bool {
        let state = lock(&self.state);
        let (state, _) = self
            .finished
            .wait_timeout_while(state, timeout, |state| !state.status.is_finished())
            .unwrap_or_else(PoisonError::into_inner);
        state.status.is_finished()
    }

    fn finish(&self, status: Status) {
        let mut state = lock(&self.state);
        state.status = status;
        state.ended = Some(Instant::now());
        drop(state);
        self.finished.notify_all();
    }

    fn execute(&self, timeout: Option<Duration>, listener: &Listener) {
        let status = self.supervise(timeout, listener);
        self.finish(status);
        listener(self, Event::Finished);
    }

    /// Runs the script to its end and says how it went.
    fn supervise(&self, timeout: Option<Duration>, listener: &Listener) -> Status {
        let launch = Launch {
            script: &self.invocation.script,
            args: &self.invocation.args,
            working_dir: &self.invocation.working_dir,
            env: &self.invocation.env,
            stdin: self.invocation.stdin.is_some(),
        };
        let mut process = match script::spawn(&launch) {
            Ok(process) => process,
            Err(error) => return Status::NotStarted(launch_message(&error)),
        };
        let handle = process.handle();
        *lock(&self.process) = Some(handle.clone());
        if let (Some(text), Some(mut pipe)) = (self.invocation.stdin.clone(), process.take_stdin())
        {
            // On a thread: a script that prints before it reads would otherwise wait on us.
            let spawned = std::thread::Builder::new()
                .name("script-input".into())
                .spawn(move || {
                    use std::io::Write as _;
                    // A script that exits without reading closes the pipe; that is its choice.
                    let _ = pipe.write_all(text.as_bytes());
                });
            if let Err(error) = spawned {
                log::warn!("could not give a script its input: {error}");
            }
        }
        if self.stop.load(Ordering::Acquire) {
            handle.terminate();
        }

        let (sender, receiver) = mpsc::channel();
        let mut open = 0;
        if let Some(stdout) = process.take_stdout() {
            open += read_stream(Stream::Out, stdout, sender.clone());
        }
        if let Some(stderr) = process.take_stderr() {
            open += read_stream(Stream::Err, stderr, sender);
        }

        let mut cleaners = [Cleaner::default(), Cleaner::default()];
        let mut exit: Option<(ExitStatus, Instant)> = None;
        let mut ending = Ending::new(timeout);
        let mut notified = Instant::now();
        let mut unseen = false;
        loop {
            match receiver.recv_timeout(POLL) {
                Ok(Chunk::Data(stream, bytes)) => {
                    let text = cleaners[stream as usize].push(&bytes);
                    self.append(stream, &text);
                    unseen = true;
                }
                Ok(Chunk::End) => open -= 1,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => open = 0,
            }
            match exit {
                // Keep reading what is still in the pipes, for a short while.
                Some((_, at)) if open == 0 || at.elapsed() >= DRAIN_GRACE => break,
                Some(_) => {}
                None => match process.try_wait() {
                    Ok(Some(status)) => exit = Some((status, Instant::now())),
                    Ok(None) => ending.check(self.stop.load(Ordering::Acquire), &handle),
                    Err(error) => {
                        log::warn!("cannot check on a script: {error}");
                        handle.kill();
                    }
                },
            }
            if unseen && notified.elapsed() >= NOTIFY_INTERVAL {
                unseen = false;
                notified = Instant::now();
                listener(self, Event::Output);
            }
        }
        self.flush(&mut cleaners);
        if unseen {
            listener(self, Event::Output);
        }
        let stopped = self.stop.load(Ordering::Acquire);
        match exit {
            Some((status, _)) if stopped && !status.success() => Status::Stopped,
            Some(_) if ending.timed_out => Status::TimedOut,
            Some((status, _)) if status.success() => Status::Succeeded,
            Some((status, _)) => Status::Failed {
                code: status.code(),
                signal: script::exit_signal(&status),
            },
            None => Status::Stopped,
        }
    }

    /// Adds what the cleaners still hold and ends the last lines.
    fn flush(&self, cleaners: &mut [Cleaner; 2]) {
        for (stream, cleaner) in [Stream::Out, Stream::Err].into_iter().zip(cleaners) {
            let text = cleaner.finish();
            self.append(stream, &text);
        }
        let mut state = lock(&self.state);
        state.stdout.finish();
        state.stderr.finish();
    }

    fn append(&self, stream: Stream, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut state = lock(&self.state);
        state.output.push(text);
        match stream {
            Stream::Out => {
                state.stdout.push(text);
                state.stdout_text.push(text);
            }
            Stream::Err => state.stderr.push(text),
        }
    }
}

/// Ends a script that was asked to stop or ran out of time: politely first, then by force.
struct Ending {
    started: Instant,
    timeout: Option<Duration>,
    asked: Option<Instant>,
    timed_out: bool,
}

impl Ending {
    fn new(timeout: Option<Duration>) -> Self {
        Self {
            started: Instant::now(),
            timeout,
            asked: None,
            timed_out: false,
        }
    }

    /// Called while the script runs.
    fn check(&mut self, stop_requested: bool, handle: &ProcessHandle) {
        match self.asked {
            None => {
                let expired = self
                    .timeout
                    .is_some_and(|limit| self.started.elapsed() >= limit);
                if expired || stop_requested {
                    self.timed_out = expired && !stop_requested;
                    handle.terminate();
                    self.asked = Some(Instant::now());
                }
            }
            Some(at) if at.elapsed() >= KILL_AFTER => handle.kill(),
            Some(_) => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    Out = 0,
    Err = 1,
}

enum Chunk {
    Data(Stream, Vec<u8>),
    End,
}

/// Reads a pipe on a thread of its own until it closes; returns how many streams it opened.
fn read_stream(
    stream: Stream,
    mut reader: impl Read + Send + 'static,
    sender: mpsc::Sender<Chunk>,
) -> usize {
    let spawned = std::thread::Builder::new()
        .name("script-output".into())
        .spawn(move || {
            let mut buffer = [0; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if sender
                            .send(Chunk::Data(stream, buffer[..read].to_vec()))
                            .is_err()
                        {
                            return;
                        }
                    }
                }
            }
            let _ = sender.send(Chunk::End);
        });
    match spawned {
        Ok(_) => 1,
        Err(error) => {
            log::warn!("cannot read a script's output: {error}");
            0
        }
    }
}

/// Why a script did not start, for the user.
fn launch_message(error: &LaunchError) -> String {
    match error {
        LaunchError::NotFound(_) => "The script file no longer exists".into(),
        LaunchError::NotExecutable(_) => {
            "The script is not executable; use Make Executable in its actions".into()
        }
        LaunchError::NoWorkingDir(path) => {
            format!("The folder {} does not exist", path.display())
        }
        other => {
            let mut message = other.to_string();
            if let Some(first) = message.get(..1) {
                let upper = first.to_uppercase();
                message.replace_range(..1, &upper);
            }
            message
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    fn script(dir: &std::path::Path, body: &str) -> Invocation {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join("test.sh");
        std::fs::write(&path, format!("#!/bin/sh\n{body}")).expect("written");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        Invocation {
            script: path,
            args: vec!["arg".into()],
            working_dir: dir.to_path_buf(),
            ..Invocation::default()
        }
    }

    #[test]
    fn passes_input_and_variables_and_keeps_standard_output_apart() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut invocation = script(
            dir.path(),
            "read line\necho \"got $line and $GREETING\"\necho noise >&2\n",
        );
        invocation.stdin = Some("piped text\n".into());
        invocation.env = vec![("GREETING".into(), "hello".into())];
        let run = ScriptRun::start(invocation, None, |_, _| {});
        assert!(run.wait(Duration::from_secs(10)));
        assert_eq!(run.status(), Status::Succeeded);
        assert_eq!(run.stdout().0, "got piped text and hello\n");
        assert!(run.output().contains("noise"));
    }

    #[test]
    fn collects_both_streams_and_the_exit_code() {
        let dir = tempfile::tempdir().expect("tempdir");
        let events = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&events);
        let run = ScriptRun::start(
            script(
                dir.path(),
                "printf '\\033[31mfirst %s\\033[0m\\n' \"$1\"\necho problem >&2\nprintf last\nexit 4\n",
            ),
            None,
            move |_, event| {
                if event == Event::Finished {
                    seen.fetch_add(1, Ordering::SeqCst);
                }
            },
        );
        assert!(run.wait(Duration::from_secs(10)));
        let summary = run.summary();
        assert_eq!(
            summary.status,
            Status::Failed {
                code: Some(4),
                signal: None
            }
        );
        assert_eq!(summary.first_stdout.as_deref(), Some("first arg"));
        assert_eq!(summary.last_stdout.as_deref(), Some("last"));
        assert_eq!(summary.last_stderr.as_deref(), Some("problem"));
        assert_eq!(summary.failure(), "problem");
        let output = run.output();
        // The two streams are separate pipes, so their order may vary.
        for part in ["first arg\n", "problem\n", "last"] {
            assert!(output.contains(part), "{output:?}");
        }
        assert_eq!(summary.status.label(), "Failed (exit code 4)");
        // The listener hears about the end once, after the status is final.
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(events.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn stopping_ends_the_run() {
        let dir = tempfile::tempdir().expect("tempdir");
        let run = ScriptRun::start(
            script(dir.path(), "echo started\nsleep 30\n"),
            None,
            |_, _| {},
        );
        let started = Instant::now();
        while !run.has_output() {
            assert!(started.elapsed() < Duration::from_secs(5), "no output");
            std::thread::sleep(Duration::from_millis(10));
        }
        run.stop();
        assert!(run.wait(Duration::from_secs(5)));
        assert_eq!(run.status(), Status::Stopped);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn timeouts_end_the_run() {
        let dir = tempfile::tempdir().expect("tempdir");
        let run = ScriptRun::start(
            script(dir.path(), "sleep 30\n"),
            Some(Duration::from_millis(200)),
            |_, _| {},
        );
        assert!(run.wait(Duration::from_secs(5)));
        assert_eq!(run.status(), Status::TimedOut);
        assert_eq!(run.summary().failure(), "Timed out");
    }

    #[test]
    fn background_programs_do_not_hold_the_run_open() {
        let dir = tempfile::tempdir().expect("tempdir");
        let run = ScriptRun::start(
            script(dir.path(), "sleep 30 &\necho done\n"),
            None,
            |_, _| {},
        );
        assert!(run.wait(Duration::from_secs(5)));
        assert_eq!(run.status(), Status::Succeeded);
        assert_eq!(run.summary().last_stdout.as_deref(), Some("done"));
    }

    #[test]
    fn scripts_that_cannot_start_say_why() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut invocation = script(dir.path(), "echo hi\n");
        invocation.script = dir.path().join("missing.sh");
        let run = ScriptRun::start(invocation, None, |_, _| {});
        assert!(run.wait(Duration::from_secs(5)));
        assert_eq!(run.summary().failure(), "The script file no longer exists");
        assert_eq!(run.status().label(), "Could Not Start");
    }
}
