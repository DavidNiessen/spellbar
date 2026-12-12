//! One plugin's thread: its QuickJS runtime, the limits around every call, and the bridge
//! from its host API calls to the app.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use glinto_plugin::ipc::{
    ApiError, ApiErrorCode, Launch, Limits, MAX_FRAME_BYTES, RunError, RunErrorKind, RunOutcome,
    ToApp,
};
use glinto_plugin::{CommandMode, PluginId};
use rquickjs::loader::{BuiltinLoader, BuiltinResolver};
use rquickjs::{Context, Ctx, Exception, Function, Module, Object, Promise, Runtime};
use serde_json::Value;

use crate::{Outbox, Replies};

/// The module plugins import the host APIs from.
const API_MODULE: &str = "@glinto/api";
const API_SOURCE: &str = include_str!("js/api.js");
const PRELUDE: &str = include_str!("js/prelude.js");

/// Native stack of a plugin thread; the JavaScript stack limit stays well below it.
const THREAD_STACK_BYTES: usize = 16 * 1024 * 1024;
/// The deepest JavaScript stack a plugin may ask for.
const MAX_JS_STACK_BYTES: u64 = 8 * 1024 * 1024;
/// The longest console message passed on.
const MAX_LOG_CHARS: usize = 16 * 1024;
/// Room in a frame for everything around a view's content.
const FRAME_HEADROOM: usize = 64 * 1024;

/// Host call numbers, unique in this process.
static NEXT_API_CALL: AtomicU64 = AtomicU64::new(1);

/// Work for a plugin thread.
#[derive(Debug)]
pub(crate) enum Job {
    /// Run a command.
    Run {
        call: u64,
        command: String,
        mode: CommandMode,
        source: String,
        limits: Limits,
        launch: Launch,
    },
    /// Run an action handler of a view.
    Action { call: u64, view: u64, handler: u64 },
    /// Forget a view's handlers.
    Release { view: u64 },
}

impl Job {
    fn call(&self) -> Option<u64> {
        match self {
            Self::Run { call, .. } | Self::Action { call, .. } => Some(*call),
            Self::Release { .. } => None,
        }
    }
}

/// A running plugin thread. Dropping it closes the job queue; the thread then ends.
pub(crate) struct Worker {
    jobs: Sender<Job>,
    plugin: PluginId,
    outbox: Outbox,
}

impl Worker {
    /// Starts the thread for `plugin`.
    pub(crate) fn spawn(plugin: PluginId, outbox: Outbox, replies: Replies) -> Self {
        let (jobs, queue) = mpsc::channel();
        let thread_plugin = plugin.clone();
        let thread_outbox = outbox.clone();
        let started = thread::Builder::new()
            .name(format!("plugin {plugin}"))
            .stack_size(THREAD_STACK_BYTES)
            .spawn(move || {
                PluginThread {
                    plugin: thread_plugin,
                    outbox: thread_outbox,
                    replies,
                    budget: Rc::new(Budget::new()),
                    engine: None,
                    limits: Limits::default(),
                }
                .serve(&queue);
            });
        if let Err(error) = started {
            eprintln!("glinto-plugin-host: cannot start a thread for {plugin}: {error}");
        }
        Self {
            jobs,
            plugin,
            outbox,
        }
    }

    /// Queues a job; answers it with a failure when the thread is gone.
    pub(crate) fn send(&self, job: Job) {
        if let Err(mpsc::SendError(job)) = self.jobs.send(job)
            && let Some(call) = job.call()
        {
            self.outbox.send(&ToApp::Result {
                call,
                outcome: failed(
                    RunErrorKind::Unknown,
                    format!("the runtime of {} stopped", self.plugin),
                ),
            });
        }
    }
}

fn failed(kind: RunErrorKind, message: impl Into<String>) -> RunOutcome {
    RunOutcome::Failed {
        error: RunError::new(kind, message),
    }
}

/// Why the interrupt handler stopped a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trip {
    None,
    Slice,
    Timeout,
}

/// The time limits of the current call, checked by QuickJS's interrupt handler. Everything
/// happens on the plugin's thread, so plain cells do.
#[derive(Debug)]
struct Budget {
    /// When the current stretch of uninterrupted script started; `None` while waiting for
    /// the app or between calls.
    slice_start: Cell<Option<Instant>>,
    slice: Cell<Duration>,
    /// When the whole call must be done.
    deadline: Cell<Option<Instant>>,
    tripped: Cell<Trip>,
}

impl Budget {
    fn new() -> Self {
        Self {
            slice_start: Cell::new(None),
            slice: Cell::new(Duration::ZERO),
            deadline: Cell::new(None),
            tripped: Cell::new(Trip::None),
        }
    }

    fn begin(&self, limits: &Limits) {
        let now = Instant::now();
        self.slice.set(Duration::from_millis(limits.slice_ms));
        self.slice_start.set(Some(now));
        self.deadline
            .set(Some(now + Duration::from_millis(limits.timeout_ms)));
        self.tripped.set(Trip::None);
    }

    fn end(&self) {
        self.slice_start.set(None);
        self.deadline.set(None);
    }

    /// The script waits for the app: the CPU slice stops counting.
    fn pause(&self) {
        self.slice_start.set(None);
    }

    fn resume(&self) {
        if self.deadline.get().is_some() {
            self.slice_start.set(Some(Instant::now()));
        }
    }

    fn remaining(&self) -> Duration {
        self.deadline.get().map_or(Duration::ZERO, |deadline| {
            deadline.saturating_duration_since(Instant::now())
        })
    }

    /// The interrupt handler: `true` stops the script.
    fn exceeded(&self) -> bool {
        let now = Instant::now();
        if self.deadline.get().is_some_and(|deadline| now >= deadline) {
            self.tripped.set(Trip::Timeout);
            return true;
        }
        if self
            .slice_start
            .get()
            .is_some_and(|start| now.duration_since(start) >= self.slice.get())
        {
            self.tripped.set(Trip::Slice);
            return true;
        }
        false
    }
}

/// A plugin's runtime with its one context.
struct Engine {
    context: Context,
    runtime: Runtime,
    /// Hash of the source each command's module was loaded from.
    loaded: HashMap<String, u64>,
    /// Counts reloads, so a changed module gets a new name.
    generation: u32,
}

struct PluginThread {
    plugin: PluginId,
    outbox: Outbox,
    replies: Replies,
    budget: Rc<Budget>,
    engine: Option<Engine>,
    /// The limits of the latest run, which its views' actions run with.
    limits: Limits,
}

impl PluginThread {
    fn serve(mut self, queue: &Receiver<Job>) {
        while let Ok(job) = queue.recv() {
            match job {
                Job::Run {
                    call,
                    command,
                    mode,
                    source,
                    limits,
                    launch,
                } => {
                    let outcome = self.run(&command, mode, &source, &limits, &launch);
                    self.outbox.send(&ToApp::Result { call, outcome });
                }
                Job::Action {
                    call,
                    view,
                    handler,
                } => {
                    let outcome = self.action(view, handler);
                    self.outbox.send(&ToApp::Result { call, outcome });
                }
                Job::Release { view } => self.release(view),
            }
        }
    }

    fn engine(&mut self, limits: &Limits) -> Result<&mut Engine, RunError> {
        let memory = usize::try_from(limits.memory_bytes).unwrap_or(usize::MAX);
        let stack = usize::try_from(limits.stack_bytes.min(MAX_JS_STACK_BYTES)).unwrap_or(0);
        if let Some(engine) = &self.engine {
            engine.runtime.set_memory_limit(memory);
            engine.runtime.set_max_stack_size(stack);
        } else {
            let engine = self.create_engine(memory, stack).map_err(|error| {
                RunError::new(
                    RunErrorKind::OutOfMemory,
                    format!("cannot start the plugin's runtime: {error}"),
                )
            })?;
            self.engine = Some(engine);
        }
        self.engine
            .as_mut()
            .ok_or_else(|| RunError::new(RunErrorKind::Unknown, "no runtime"))
    }

    fn create_engine(&self, memory: usize, stack: usize) -> rquickjs::Result<Engine> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(memory);
        runtime.set_max_stack_size(stack);
        let budget = Rc::clone(&self.budget);
        runtime.set_interrupt_handler(Some(Box::new(move || budget.exceeded())));
        runtime.set_loader(
            BuiltinResolver::default().with_module(API_MODULE),
            BuiltinLoader::default().with_module(API_MODULE, API_SOURCE),
        );
        let context = Context::full(&runtime)?;
        context.with(|ctx| -> rquickjs::Result<()> {
            let globals = ctx.globals();
            let bridge = Bridge {
                plugin: self.plugin.clone(),
                outbox: self.outbox.clone(),
                replies: Arc::clone(&self.replies),
                budget: Rc::clone(&self.budget),
            };
            globals.set(
                "__glintoCall",
                Function::new(
                    ctx.clone(),
                    move |ctx: Ctx<'_>, method: String, params: String| {
                        bridge.call(&ctx, method, &params)
                    },
                )?,
            )?;
            let plugin = self.plugin.clone();
            let outbox = self.outbox.clone();
            globals.set(
                "__glintoLog",
                Function::new(ctx.clone(), move |level: String, message: String| {
                    let message = truncate(message, MAX_LOG_CHARS);
                    outbox.send(&ToApp::Log {
                        plugin: plugin.clone(),
                        level,
                        message,
                    });
                })?,
            )?;
            if test_hooks_enabled() {
                globals.set(
                    "__glintoTestAbort",
                    Function::new(ctx.clone(), || -> () { std::process::abort() })?,
                )?;
            }
            ctx.eval::<(), _>(PRELUDE)
        })?;
        Ok(Engine {
            context,
            runtime,
            loaded: HashMap::new(),
            generation: 0,
        })
    }

    fn run(
        &mut self,
        command: &str,
        mode: CommandMode,
        source: &str,
        limits: &Limits,
        launch: &Launch,
    ) -> RunOutcome {
        self.limits = *limits;
        let budget = Rc::clone(&self.budget);
        let engine = match self.engine(limits) {
            Ok(engine) => engine,
            Err(error) => return RunOutcome::Failed { error },
        };
        budget.begin(limits);
        let hash = {
            let mut hasher = DefaultHasher::new();
            source.hash(&mut hasher);
            hasher.finish()
        };
        let reload = engine.loaded.get(command) != Some(&hash);
        if reload {
            engine.generation += 1;
        }
        let module_name = format!("{command}.js?{}", engine.generation);
        let props = serde_json::json!({
            "command": command,
            "arguments": launch.arguments,
        })
        .to_string();
        let result = engine.context.with(|ctx| {
            let attempt = || -> rquickjs::Result<RunOutcome> {
                let internals: Object<'_> = ctx.globals().get("__glinto")?;
                if reload {
                    let (module, promise) =
                        Module::declare(ctx.clone(), module_name, source)?.eval()?;
                    promise.finish::<()>()?;
                    let register: Function<'_> = internals.get("register")?;
                    register.call::<_, ()>((command, module.namespace()?))?;
                }
                let run: Function<'_> = internals.get("run")?;
                let promise: Promise<'_> = run.call((command, ctx.json_parse(props)?))?;
                let value: rquickjs::Value<'_> = promise.finish()?;
                if mode != CommandMode::View {
                    return Ok(RunOutcome::Done);
                }
                let render: Function<'_> = internals.get("render")?;
                let rendered: Option<rquickjs::Array<'_>> = render.call((value,))?;
                Ok(match rendered {
                    Some(pair) => view_outcome(pair.get(0)?, &pair.get::<String>(1)?),
                    None => failed(
                        RunErrorKind::InvalidModule,
                        "a view command must return a view object",
                    ),
                })
            };
            attempt().map_err(|error| caught(&ctx, error, &budget, limits))
        });
        budget.end();
        match result {
            Ok(outcome) => {
                if let Some(engine) = &mut self.engine {
                    engine.loaded.insert(command.to_owned(), hash);
                }
                outcome
            }
            Err(error) => {
                if reload && let Some(engine) = &mut self.engine {
                    // A module that failed to load is loaded again next time.
                    engine.loaded.remove(command);
                }
                self.after_failure(&error);
                RunOutcome::Failed { error }
            }
        }
    }

    fn action(&mut self, view: u64, handler: u64) -> RunOutcome {
        let Some(engine) = &self.engine else {
            return failed(
                RunErrorKind::Unknown,
                "the plugin was restarted; open the command again",
            );
        };
        let limits = self.limits;
        let budget = Rc::clone(&self.budget);
        budget.begin(&limits);
        let result = engine.context.with(|ctx| {
            let attempt = || -> rquickjs::Result<()> {
                let internals: Object<'_> = ctx.globals().get("__glinto")?;
                let invoke: Function<'_> = internals.get("invoke")?;
                let promise: Promise<'_> = invoke.call((view, handler))?;
                promise.finish::<()>()
            };
            attempt().map_err(|error| caught(&ctx, error, &budget, &limits))
        });
        budget.end();
        match result {
            Ok(()) => RunOutcome::Done,
            Err(error) => {
                self.after_failure(&error);
                RunOutcome::Failed { error }
            }
        }
    }

    fn release(&self, view: u64) {
        if let Some(engine) = &self.engine {
            engine.context.with(|ctx| {
                let release = || -> rquickjs::Result<()> {
                    let internals: Object<'_> = ctx.globals().get("__glinto")?;
                    let release: Function<'_> = internals.get("release")?;
                    release.call((view,))
                };
                if let Err(error) = release() {
                    eprintln!(
                        "glinto-plugin-host: releasing a view of {}: {error}",
                        self.plugin
                    );
                }
            });
        }
    }

    /// A runtime that ran out of memory is dropped; the next call starts a fresh one.
    fn after_failure(&mut self, error: &RunError) {
        if error.kind == RunErrorKind::OutOfMemory {
            self.engine = None;
        }
    }
}

fn view_outcome(view: u64, json: &str) -> RunOutcome {
    if json.len() > MAX_FRAME_BYTES - FRAME_HEADROOM {
        return failed(
            RunErrorKind::InvalidModule,
            format!(
                "the view is larger than {} bytes",
                MAX_FRAME_BYTES - FRAME_HEADROOM
            ),
        );
    }
    match serde_json::from_str(json) {
        Ok(content) => RunOutcome::View { view, content },
        Err(error) => failed(
            RunErrorKind::InvalidModule,
            format!("the view is not plain data: {error}"),
        ),
    }
}

/// Turns what QuickJS reported into a failure for the app.
fn caught(ctx: &Ctx<'_>, error: rquickjs::Error, budget: &Budget, limits: &Limits) -> RunError {
    match budget.tripped.get() {
        Trip::Slice => {
            return RunError::new(
                RunErrorKind::Interrupted,
                format!(
                    "the plugin ran for more than {} ms without pausing and was stopped",
                    limits.slice_ms
                ),
            );
        }
        Trip::Timeout => {
            return RunError::new(
                RunErrorKind::TimedOut,
                format!("the plugin did not finish within {} ms", limits.timeout_ms),
            );
        }
        Trip::None => {}
    }
    let out_of_memory = || {
        RunError::new(
            RunErrorKind::OutOfMemory,
            format!(
                "the plugin used more than its {} MB of memory",
                limits.memory_bytes / (1024 * 1024)
            ),
        )
    };
    match error {
        rquickjs::Error::Allocation => out_of_memory(),
        rquickjs::Error::WouldBlock => RunError::new(
            RunErrorKind::Exception,
            "the command returned a promise that never settles",
        ),
        rquickjs::Error::Exception => {
            let thrown = ctx.catch();
            let (message, stack) = match thrown.as_exception() {
                Some(exception) => (
                    exception.message().unwrap_or_default(),
                    exception.stack().unwrap_or_default(),
                ),
                None => (describe(ctx, thrown.clone()), String::new()),
            };
            let name: String = thrown
                .as_object()
                .and_then(|object| object.get("name").ok())
                .unwrap_or_default();
            if message.contains("out of memory") {
                out_of_memory()
            } else if message.contains("stack overflow")
                || message.contains("Maximum call stack size exceeded")
            {
                RunError::new(
                    RunErrorKind::StackOverflow,
                    "the plugin nested calls deeper than its stack allows",
                )
            } else if message.contains("has no default export function") {
                RunError::new(RunErrorKind::InvalidModule, message)
            } else {
                let head = if name.is_empty() {
                    message
                } else {
                    format!("{name}: {message}")
                };
                let text = if stack.trim().is_empty() {
                    head
                } else {
                    format!("{head}\n{}", stack.trim_end())
                };
                RunError::new(RunErrorKind::Exception, text)
            }
        }
        other => RunError::new(RunErrorKind::Exception, other.to_string()),
    }
}

/// A thrown value that is not an `Error`, as text.
fn describe<'js>(ctx: &Ctx<'js>, value: rquickjs::Value<'js>) -> String {
    if let Some(text) = value.as_string().and_then(|text| text.to_string().ok()) {
        return text;
    }
    ctx.json_stringify(value)
        .ok()
        .flatten()
        .and_then(|text| text.to_string().ok())
        .unwrap_or_else(|| "a value that is not an Error".to_owned())
}

fn truncate(mut text: String, max: usize) -> String {
    if let Some((index, _)) = text.char_indices().nth(max) {
        text.truncate(index);
        text.push('…');
    }
    text
}

/// Test builds may offer a function that aborts the host, so the app's crash handling can
/// be tested with a real crash. Never in release builds.
fn test_hooks_enabled() -> bool {
    cfg!(debug_assertions) && std::env::var_os("GLINTO_PLUGIN_HOST_TEST_HOOKS").is_some()
}

/// Carries a plugin's host API calls to the app and waits for the answer.
struct Bridge {
    plugin: PluginId,
    outbox: Outbox,
    replies: Replies,
    budget: Rc<Budget>,
}

impl Bridge {
    fn call(&self, ctx: &Ctx<'_>, method: String, params: &str) -> rquickjs::Result<String> {
        let params: Value = serde_json::from_str(params)
            .map_err(|error| Exception::throw_type(ctx, &format!("bad parameters: {error}")))?;
        let call = NEXT_API_CALL.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();
        self.replies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(call, sender);
        self.outbox.send(&ToApp::Api {
            call,
            plugin: self.plugin.clone(),
            method,
            params,
        });
        self.budget.pause();
        let answer = receiver.recv_timeout(self.budget.remaining());
        self.budget.resume();
        let result = match answer {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                self.replies
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&call);
                if self.budget.remaining().is_zero() {
                    // The call ran out of time while waiting; the interrupt handler stops
                    // the script as soon as it runs again, and this is why.
                    self.budget.tripped.set(Trip::Timeout);
                }
                Err(ApiError::new(
                    ApiErrorCode::Failed,
                    "the app did not answer in time",
                ))
            }
        };
        match result {
            Ok(value) => Ok(value.to_string()),
            Err(error) => Err(throw_api_error(ctx, &error)),
        }
    }
}

/// Throws an `Error` with the API error's message and its code in `code`.
fn throw_api_error(ctx: &Ctx<'_>, error: &ApiError) -> rquickjs::Error {
    let code = serde_json::to_value(error.code)
        .ok()
        .and_then(|code| code.as_str().map(str::to_owned))
        .unwrap_or_default();
    match Exception::from_message(ctx.clone(), &error.message) {
        Ok(exception) => {
            let object = exception.into_object();
            if let Err(problem) = object.set("code", code) {
                return problem;
            }
            ctx.throw(object.into_value())
        }
        Err(problem) => problem,
    }
}
