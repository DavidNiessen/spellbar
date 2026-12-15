//! One plugin's thread: its QuickJS runtime, the limits around every call, timers, and the
//! bridge from its host API calls to the app.
//!
//! The thread is an event loop. It waits for work from the app (a command run, a callback,
//! the answer of an asynchronous host API call) and for its timers, and runs the plugin's
//! JavaScript for each, draining the promise jobs it leaves. A call (run or callback) waits
//! for the promise it returned while answers and timers keep arriving; work for the same
//! plugin that arrives meanwhile waits in a backlog. Between calls, timers and answers run
//! too, so a view can load data and render again on its own: the SDK then sends an update.

use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rquickjs::loader::{BuiltinLoader, BuiltinResolver};
use rquickjs::promise::PromiseState;
use rquickjs::{Context, Ctx, Exception, Function, Module, Object, Promise, Runtime};
use serde_json::Value;
use spellbar_plugin::PluginId;
use spellbar_plugin::ipc::{
    ApiError, ApiErrorCode, Launch, Limits, MAX_FRAME_BYTES, RunError, RunErrorKind, RunMode,
    RunOutcome, ToApp,
};

use crate::memory::{Meter, Metered};
use crate::{Outbox, Replies, Waiting};

/// The modules plugins may import, all provided by the SDK runtime.
const MODULES: [(&str, &str); 3] = [
    ("@spellbar/api", include_str!("js/api.gen.js")),
    ("react", include_str!("js/react.gen.js")),
    ("react/jsx-runtime", include_str!("js/jsx-runtime.gen.js")),
];
const PRELUDE: &str = include_str!("js/prelude.js");
/// `@spellbar/api` with React, built from `packages/api` (`pnpm -C packages/api build`).
const SDK: &str = include_str!("js/sdk.gen.js");

/// Native stack of a plugin thread; the JavaScript stack limit stays well below it.
const THREAD_STACK_BYTES: usize = 16 * 1024 * 1024;
/// The deepest JavaScript stack a plugin may ask for.
const MAX_JS_STACK_BYTES: u64 = 8 * 1024 * 1024;
/// The longest console message passed on.
const MAX_LOG_CHARS: usize = 16 * 1024;
/// Room in a frame for everything around a view's content.
const FRAME_HEADROOM: usize = 64 * 1024;
/// Timers that are due run at most this many times in a row before the thread looks for
/// other work, so a plugin that keeps scheduling zero-delay timers cannot starve it.
const MAX_TIMER_BURST: usize = 200;

/// Host call numbers, unique in this process.
static NEXT_API_CALL: AtomicU64 = AtomicU64::new(1);

/// Work for a plugin thread.
#[derive(Debug)]
pub(crate) enum Job {
    /// Run a command.
    Run {
        call: u64,
        command: String,
        mode: RunMode,
        source: String,
        limits: Limits,
        launch: Launch,
    },
    /// Run a callback of a view.
    Action {
        call: u64,
        view: u64,
        handler: u64,
        args: Vec<Value>,
    },
    /// Forget a view.
    Release { view: u64 },
    /// The answer to an asynchronous host API call.
    Reply {
        call: u64,
        result: Result<Value, ApiError>,
    },
}

impl Job {
    fn call(&self) -> Option<u64> {
        match self {
            Self::Run { call, .. } | Self::Action { call, .. } => Some(*call),
            Self::Release { .. } | Self::Reply { .. } => None,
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
        let me = jobs.clone();
        let started = thread::Builder::new()
            .name(format!("plugin {plugin}"))
            .stack_size(THREAD_STACK_BYTES)
            .spawn(move || {
                PluginThread {
                    plugin: thread_plugin,
                    outbox: thread_outbox,
                    replies,
                    budget: Rc::new(Budget::new()),
                    timers: Rc::new(RefCell::new(Timers::default())),
                    engine: None,
                    limits: Limits::default(),
                    queue,
                    me,
                    backlog: RefCell::new(VecDeque::new()),
                    outstanding: Rc::new(Cell::new(0)),
                }
                .serve();
            });
        if let Err(error) = started {
            eprintln!("spellbar-plugin-host: cannot start a thread for {plugin}: {error}");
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

/// The time limits of the current stretch of plugin code, checked by QuickJS's interrupt
/// handler. Everything happens on the plugin's thread, so plain cells do.
#[derive(Debug)]
struct Budget {
    /// When the current stretch of uninterrupted script started; `None` while waiting for
    /// the app or between calls.
    slice_start: Cell<Option<Instant>>,
    slice: Cell<Duration>,
    /// When the whole call must be done.
    deadline: Cell<Option<Instant>>,
    tripped: Cell<Trip>,
    /// The runtime's memory, which its allocator meters.
    memory: Rc<Meter>,
}

impl Budget {
    fn new() -> Self {
        Self {
            slice_start: Cell::new(None),
            slice: Cell::new(Duration::ZERO),
            deadline: Cell::new(None),
            tripped: Cell::new(Trip::None),
            memory: Rc::default(),
        }
    }

    fn begin(&self, limits: &Limits) {
        let now = Instant::now();
        self.slice.set(Duration::from_millis(limits.slice_ms));
        self.slice_start.set(Some(now));
        self.deadline
            .set(Some(now + Duration::from_millis(limits.timeout_ms)));
        self.tripped.set(Trip::None);
        self.memory.begin();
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

/// The plugin's timers, by the number the prelude gave each.
#[derive(Debug, Default)]
struct Timers {
    queue: BinaryHeap<Reverse<(Instant, u64, u64)>>,
    /// The current arming of each timer; older entries in `queue` are stale.
    armed: HashMap<u64, u64>,
    next_arming: u64,
}

impl Timers {
    fn arm(&mut self, id: u64, delay: Duration) {
        self.next_arming += 1;
        self.armed.insert(id, self.next_arming);
        self.queue
            .push(Reverse((Instant::now() + delay, self.next_arming, id)));
    }

    fn disarm(&mut self, id: u64) {
        self.armed.remove(&id);
    }

    fn clear(&mut self) {
        self.queue.clear();
        self.armed.clear();
    }

    fn drop_stale(&mut self) {
        while let Some(Reverse((_, arming, id))) = self.queue.peek() {
            if self.armed.get(id) == Some(arming) {
                break;
            }
            self.queue.pop();
        }
    }

    /// When the next timer is due.
    fn next_due(&mut self) -> Option<Instant> {
        self.drop_stale();
        self.queue.peek().map(|Reverse((due, _, _))| *due)
    }

    /// A timer that is due now, disarmed.
    fn pop_due(&mut self, now: Instant) -> Option<u64> {
        self.drop_stale();
        match self.queue.peek() {
            Some(Reverse((due, _, _))) if *due <= now => {
                let Reverse((_, _, id)) = self.queue.pop()?;
                self.armed.remove(&id);
                Some(id)
            }
            _ => None,
        }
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
    timers: Rc<RefCell<Timers>>,
    engine: Option<Engine>,
    /// The limits of the latest run, which callbacks and timers run with.
    limits: Limits,
    queue: Receiver<Job>,
    /// This thread's own queue, for the answers of asynchronous calls.
    me: Sender<Job>,
    /// Work that arrived while a call waited.
    backlog: RefCell<VecDeque<Job>>,
    /// Asynchronous host API calls not answered yet.
    outstanding: Rc<Cell<usize>>,
}

/// What a wait inside a call ended with.
enum Waited {
    Job(Job),
    Timer,
    Deadline,
    Closed,
    /// Nothing is left that could settle the promise.
    Stuck,
}

impl PluginThread {
    fn serve(mut self) {
        loop {
            let job = if let Some(job) = self.backlog.get_mut().pop_front() {
                Some(job)
            } else {
                let due = self.timers.borrow_mut().next_due();
                let received = match due {
                    Some(due) => self
                        .queue
                        .recv_timeout(due.saturating_duration_since(Instant::now())),
                    None => self
                        .queue
                        .recv()
                        .map_err(|_| RecvTimeoutError::Disconnected),
                };
                match received {
                    Ok(job) => Some(job),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            };
            if let Some(job) = job {
                self.handle(job);
            }
            self.background(None);
        }
    }

    fn handle(&mut self, job: Job) {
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
                args,
            } => {
                let outcome = self.action(view, handler, &args);
                self.outbox.send(&ToApp::Result { call, outcome });
            }
            Job::Release { view } => self.release(view),
            Job::Reply { call, result } => self.background(Some((call, result))),
        }
    }

    fn engine(&mut self, limits: &Limits) -> Result<(), RunError> {
        let memory = usize::try_from(limits.memory_bytes).unwrap_or(usize::MAX);
        let stack = usize::try_from(limits.stack_bytes.min(MAX_JS_STACK_BYTES)).unwrap_or(0);
        // The allocator keeps the limit, not QuickJS (see `crate::memory`).
        self.budget.memory.set_limit(memory);
        if let Some(engine) = &self.engine {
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
        Ok(())
    }

    fn create_engine(&self, memory: usize, stack: usize) -> rquickjs::Result<Engine> {
        self.budget.memory.set_limit(memory);
        let runtime = Runtime::new_with_alloc(Metered(Rc::clone(&self.budget.memory)))?;
        runtime.set_max_stack_size(stack);
        let budget = Rc::clone(&self.budget);
        runtime.set_interrupt_handler(Some(Box::new(move || budget.exceeded())));
        let mut resolver = BuiltinResolver::default();
        let mut loader = BuiltinLoader::default();
        for (name, source) in MODULES {
            resolver = resolver.with_module(name);
            loader = loader.with_module(name, source);
        }
        runtime.set_loader(resolver, loader);
        let context = Context::full(&runtime)?;
        // Evaluating the SDK takes longer than a slice on slow machines; it is the app's own
        // code, so only the call's timeout applies.
        self.budget.begin(&Limits {
            slice_ms: u64::MAX / 4,
            ..Limits::default()
        });
        let installed = context.with(|ctx| self.install(&ctx));
        self.budget.end();
        installed?;
        self.timers.borrow_mut().clear();
        self.outstanding.set(0);
        Ok(Engine {
            context,
            runtime,
            loaded: HashMap::new(),
            generation: 0,
        })
    }

    /// Installs the native functions, the prelude and the SDK in a new context.
    fn install(&self, ctx: &Ctx<'_>) -> rquickjs::Result<()> {
        let globals = ctx.globals();
        let bridge = Rc::new(Bridge {
            plugin: self.plugin.clone(),
            outbox: self.outbox.clone(),
            replies: Arc::clone(&self.replies),
            budget: Rc::clone(&self.budget),
            me: self.me.clone(),
            outstanding: Rc::clone(&self.outstanding),
        });
        let sync = Rc::clone(&bridge);
        globals.set(
            "__spellbarCall",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, method: String, params: String| {
                    sync.call(&ctx, method, &params)
                },
            )?,
        )?;
        let asynchronous = Rc::clone(&bridge);
        globals.set(
            "__spellbarSend",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, method: String, params: String| {
                    asynchronous.send(&ctx, method, &params)
                },
            )?,
        )?;
        let plugin = self.plugin.clone();
        let outbox = self.outbox.clone();
        globals.set(
            "__spellbarLog",
            Function::new(ctx.clone(), move |level: String, message: String| {
                let message = truncate(message, MAX_LOG_CHARS);
                outbox.send(&ToApp::Log {
                    plugin: plugin.clone(),
                    level,
                    message,
                });
            })?,
        )?;
        let updates = Rc::clone(&bridge);
        globals.set(
            "__spellbarUpdate",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, view: f64, json: String| {
                updates.update(&ctx, view, &json)
            })?,
        )?;
        let timers = Rc::clone(&self.timers);
        globals.set(
            "__spellbarTimer",
            Function::new(ctx.clone(), move |id: f64, ms: f64| {
                let delay = Duration::from_secs_f64((ms / 1000.0).clamp(0.0, 1e9));
                timers.borrow_mut().arm(number(id), delay);
            })?,
        )?;
        let timers = Rc::clone(&self.timers);
        globals.set(
            "__spellbarClearTimer",
            Function::new(ctx.clone(), move |id: f64| {
                timers.borrow_mut().disarm(number(id));
            })?,
        )?;
        if test_hooks_enabled() {
            globals.set(
                "__spellbarTestAbort",
                Function::new(ctx.clone(), || -> () { std::process::abort() })?,
            )?;
        }
        ctx.eval::<(), _>(PRELUDE)?;
        ctx.eval::<(), _>(SDK)
    }

    fn run(
        &mut self,
        command: &str,
        mode: RunMode,
        source: &str,
        limits: &Limits,
        launch: &Launch,
    ) -> RunOutcome {
        self.limits = *limits;
        if let Err(error) = self.engine(limits) {
            return RunOutcome::Failed { error };
        }
        let Some(engine) = self.engine.as_mut() else {
            return failed(RunErrorKind::Unknown, "no runtime");
        };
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
        let mode_name = mode.as_str();
        let renders = mode.renders();
        self.budget.begin(limits);
        let result = self.with_context(|this, ctx| {
            let internals: Object<'_> = ctx.globals().get("__spellbar")?;
            if reload {
                let (module, promise) =
                    Module::declare(ctx.clone(), module_name, source)?.eval()?;
                this.wait(ctx, &promise)?;
                let register: Function<'_> = internals.get("register")?;
                register.call::<_, ()>((command, module.namespace()?))?;
            }
            let run: Function<'_> = internals.get("run")?;
            let promise: Promise<'_> = run.call((command, ctx.json_parse(props)?, mode_name))?;
            let value = this.wait(ctx, &promise)?;
            this.settle(ctx)?;
            if mode == RunMode::Tool {
                let Some(json) = value
                    .as_string()
                    .map(rquickjs::String::to_string)
                    .transpose()?
                else {
                    return Ok(failed(
                        RunErrorKind::InvalidModule,
                        "a tool must export defineTool(…)",
                    ));
                };
                return Ok(match serde_json::from_str(&json) {
                    Ok(value) => RunOutcome::Value { value },
                    Err(error) => failed(
                        RunErrorKind::InvalidModule,
                        format!("the tool's result is not JSON: {error}"),
                    ),
                });
            }
            if !renders {
                return Ok(RunOutcome::Done);
            }
            let Some(view) = value.as_number() else {
                return Ok(failed(
                    RunErrorKind::InvalidModule,
                    "a view, tray or widget must export a component",
                ));
            };
            let snapshot: Function<'_> = internals.get("snapshot")?;
            let json: Option<String> = snapshot.call((view,))?;
            Ok(match json.filter(|json| json != "null") {
                Some(json) => view_outcome(number(view), &json),
                None => failed(
                    RunErrorKind::InvalidModule,
                    "a view, tray or widget must render something",
                ),
            })
        });
        self.budget.end();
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

    fn action(&mut self, view: u64, handler: u64, args: &[Value]) -> RunOutcome {
        if self.engine.is_none() {
            return failed(
                RunErrorKind::Unknown,
                "the plugin was restarted; open the command again",
            );
        }
        let args = Value::Array(args.to_vec()).to_string();
        let limits = self.limits;
        self.budget.begin(&limits);
        let result = self.with_context(|this, ctx| {
            let internals: Object<'_> = ctx.globals().get("__spellbar")?;
            let invoke: Function<'_> = internals.get("invoke")?;
            let promise: Promise<'_> = invoke.call((view, handler, args))?;
            this.wait(ctx, &promise)?;
            this.settle(ctx)
        });
        self.budget.end();
        match result {
            Ok(()) => RunOutcome::Done,
            Err(error) => {
                self.after_failure(&error);
                RunOutcome::Failed { error }
            }
        }
    }

    fn release(&mut self, view: u64) {
        let limits = self.limits;
        self.budget.begin(&limits);
        let result = self.with_context(|_, ctx| {
            let internals: Object<'_> = ctx.globals().get("__spellbar")?;
            let release: Function<'_> = internals.get("release")?;
            release.call::<_, ()>((view,))?;
            ctx.drain_jobs().map_err(|error| job_error(ctx, &error))
        });
        self.budget.end();
        if let Err(error) = result {
            self.report(&error, "releasing a view");
        }
    }

    /// Runs due timers, or delivers an answer, between calls.
    fn background(&mut self, reply: Option<(u64, Result<Value, ApiError>)>) {
        if self.engine.is_none() {
            return;
        }
        if reply.is_none() && !self.timer_due() {
            return;
        }
        let limits = self.limits;
        self.budget.begin(&limits);
        let result = self.with_context(|this, ctx| {
            if let Some((call, result)) = reply {
                this.deliver(ctx, call, result)?;
            }
            this.settle(ctx)
        });
        self.budget.end();
        if let Err(error) = result {
            self.report(&error, "running a timer or callback");
        }
    }

    fn timer_due(&self) -> bool {
        self.timers
            .borrow_mut()
            .next_due()
            .is_some_and(|due| due <= Instant::now())
    }

    /// Runs `body` in the plugin's context, turning what went wrong into a [`RunError`].
    fn with_context<T>(
        &self,
        body: impl for<'js> FnOnce(&Self, &Ctx<'js>) -> rquickjs::Result<T>,
    ) -> Result<T, RunError> {
        let Some(engine) = &self.engine else {
            return Err(RunError::new(RunErrorKind::Unknown, "no runtime"));
        };
        let limits = self.limits;
        engine.context.with(|ctx| {
            body(self, &ctx).map_err(|error| caught(&ctx, error, &self.budget, &limits))
        })
    }

    /// Waits for `promise` to settle while answers and timers arrive, and returns its value.
    fn wait<'js>(
        &self,
        ctx: &Ctx<'js>,
        promise: &Promise<'js>,
    ) -> rquickjs::Result<rquickjs::Value<'js>> {
        loop {
            ctx.drain_jobs().map_err(|error| job_error(ctx, &error))?;
            match promise.state() {
                PromiseState::Resolved | PromiseState::Rejected => {
                    return promise.result().unwrap_or(Err(rquickjs::Error::WouldBlock));
                }
                PromiseState::Pending => {}
            }
            match self.wait_for_work() {
                Waited::Job(Job::Reply { call, result }) => self.deliver(ctx, call, result)?,
                Waited::Job(other) => self.backlog.borrow_mut().push_back(other),
                Waited::Timer => {
                    self.fire_due(ctx)?;
                }
                Waited::Deadline => {
                    self.budget.tripped.set(Trip::Timeout);
                    return Err(rquickjs::Error::WouldBlock);
                }
                Waited::Closed | Waited::Stuck => return Err(rquickjs::Error::WouldBlock),
            }
        }
    }

    /// Blocks until a job arrives, a timer is due or the call's time is up.
    fn wait_for_work(&self) -> Waited {
        let deadline = self.budget.deadline.get();
        let due = self.timers.borrow_mut().next_due();
        if due.is_none() && self.outstanding.get() == 0 {
            return Waited::Stuck;
        }
        let until = match (deadline, due) {
            (Some(deadline), Some(due)) => Some(deadline.min(due)),
            (deadline, due) => deadline.or(due),
        };
        self.budget.pause();
        let received = match until {
            Some(until) => self
                .queue
                .recv_timeout(until.saturating_duration_since(Instant::now())),
            None => self
                .queue
                .recv()
                .map_err(|_| RecvTimeoutError::Disconnected),
        };
        self.budget.resume();
        match received {
            Ok(job) => Waited::Job(job),
            Err(RecvTimeoutError::Disconnected) => Waited::Closed,
            Err(RecvTimeoutError::Timeout) => {
                if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                    Waited::Deadline
                } else {
                    Waited::Timer
                }
            }
        }
    }

    /// Settles the answer of an asynchronous call in JavaScript.
    fn deliver(
        &self,
        ctx: &Ctx<'_>,
        call: u64,
        result: Result<Value, ApiError>,
    ) -> rquickjs::Result<()> {
        let (ok, json) = match result {
            Ok(value) => (true, value.to_string()),
            Err(error) => (
                false,
                serde_json::to_string(&error).unwrap_or_else(|_| "{}".to_owned()),
            ),
        };
        self.outstanding
            .set(self.outstanding.get().saturating_sub(1));
        let internals: Object<'_> = ctx.globals().get("__spellbar")?;
        let reply: Function<'_> = internals.get("reply")?;
        #[allow(clippy::cast_precision_loss)]
        reply.call::<_, ()>((call as f64, ok, json))?;
        ctx.drain_jobs().map_err(|error| job_error(ctx, &error))
    }

    /// Runs the timers that are due.
    fn fire_due(&self, ctx: &Ctx<'_>) -> rquickjs::Result<bool> {
        let internals: Object<'_> = ctx.globals().get("__spellbar")?;
        let fire: Function<'_> = internals.get("fire")?;
        let mut fired = false;
        for _ in 0..MAX_TIMER_BURST {
            let due = self.timers.borrow_mut().pop_due(Instant::now());
            let Some(id) = due else { break };
            #[allow(clippy::cast_precision_loss)]
            fire.call::<_, ()>((id as f64,))?;
            ctx.drain_jobs().map_err(|error| job_error(ctx, &error))?;
            fired = true;
        }
        Ok(fired)
    }

    /// Runs promise jobs and the timers due now, until nothing is left to do at once: the
    /// renderer schedules its commits with zero-delay timers, so a view is up to date after.
    fn settle(&self, ctx: &Ctx<'_>) -> rquickjs::Result<()> {
        ctx.drain_jobs().map_err(|error| job_error(ctx, &error))?;
        self.fire_due(ctx).map(|_| ())
    }

    /// Logs a failure outside a call, where nobody waits for it.
    fn report(&mut self, error: &RunError, during: &str) {
        self.outbox.send(&ToApp::Log {
            plugin: self.plugin.clone(),
            level: "error".into(),
            message: truncate(format!("{during}: {}", error.message), MAX_LOG_CHARS),
        });
        self.after_failure(error);
    }

    /// A runtime that ran out of memory is dropped; the next call starts a fresh one.
    fn after_failure(&mut self, error: &RunError) {
        if error.kind == RunErrorKind::OutOfMemory {
            self.engine = None;
            self.timers.borrow_mut().clear();
            self.outstanding.set(0);
        }
    }
}

/// A JavaScript number as a non-negative integer.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn number(value: f64) -> u64 {
    if value.is_finite() && value > 0.0 {
        value as u64
    } else {
        0
    }
}

/// Turns a failed promise job into the error of the call it happened in.
fn job_error(ctx: &Ctx<'_>, error: &rquickjs::JobError) -> rquickjs::Error {
    match error.into_value(ctx) {
        Ok(value) => ctx.throw(value),
        Err(problem) => problem,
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
    // However QuickJS reported it: an error, or `null` when not even that fit.
    if budget.memory.refused() {
        if matches!(error, rquickjs::Error::Exception) {
            drop(ctx.catch());
        }
        return out_of_memory();
    }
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
            // An API error (with a `code`) already says what went wrong in words; its
            // `Error` name would only get in the way of the user reading it.
            let api_error = thrown
                .as_object()
                .and_then(|object| object.get::<_, Option<String>>("code").ok().flatten())
                .is_some();
            let name: String = if api_error {
                String::new()
            } else {
                thrown
                    .as_object()
                    .and_then(|object| object.get("name").ok())
                    .unwrap_or_default()
            };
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
            } else if message.contains("is no longer available") {
                RunError::new(RunErrorKind::Unknown, message)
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
    cfg!(debug_assertions) && std::env::var_os("SPELLBAR_PLUGIN_HOST_TEST_HOOKS").is_some()
}

/// Carries a plugin's host API calls and view updates to the app.
struct Bridge {
    plugin: PluginId,
    outbox: Outbox,
    replies: Replies,
    budget: Rc<Budget>,
    me: Sender<Job>,
    outstanding: Rc<Cell<usize>>,
}

impl Bridge {
    fn params(ctx: &Ctx<'_>, params: &str) -> rquickjs::Result<Value> {
        serde_json::from_str(params)
            .map_err(|error| Exception::throw_type(ctx, &format!("bad parameters: {error}")))
    }

    fn register(&self, waiting: Waiting) -> u64 {
        let call = NEXT_API_CALL.fetch_add(1, Ordering::Relaxed);
        self.replies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(call, waiting);
        call
    }

    /// A synchronous call: blocks until the app answers.
    fn call(&self, ctx: &Ctx<'_>, method: String, params: &str) -> rquickjs::Result<String> {
        let params = Self::params(ctx, params)?;
        let (sender, receiver) = mpsc::channel();
        let call = self.register(Waiting::Sync(sender));
        self.outbox.send(&ToApp::Api {
            call,
            plugin: self.plugin.clone(),
            method,
            params,
        });
        self.budget.pause();
        // Outside a call (a timer) there is no deadline; give the app a call's worth.
        let wait = match self.budget.remaining() {
            Duration::ZERO => Duration::from_millis(Limits::default().timeout_ms),
            remaining => remaining,
        };
        let answer = receiver.recv_timeout(wait);
        self.budget.resume();
        let result = match answer {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                self.replies
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&call);
                if self.budget.deadline.get().is_some() && self.budget.remaining().is_zero() {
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

    /// An asynchronous call: the answer arrives later as a [`Job::Reply`].
    fn send(&self, ctx: &Ctx<'_>, method: String, params: &str) -> rquickjs::Result<f64> {
        let params = Self::params(ctx, params)?;
        let call = self.register(Waiting::Async(self.me.clone()));
        self.outstanding.set(self.outstanding.get() + 1);
        self.outbox.send(&ToApp::Api {
            call,
            plugin: self.plugin.clone(),
            method,
            params,
        });
        #[allow(clippy::cast_precision_loss)]
        Ok(call as f64)
    }

    /// A new rendering of a view the app shows.
    fn update(&self, ctx: &Ctx<'_>, view: f64, json: &str) -> rquickjs::Result<()> {
        if json.len() > MAX_FRAME_BYTES - FRAME_HEADROOM {
            return Err(Exception::throw_range(
                ctx,
                &format!(
                    "the view is larger than {} bytes",
                    MAX_FRAME_BYTES - FRAME_HEADROOM
                ),
            ));
        }
        let content = serde_json::from_str(json).map_err(|error| {
            Exception::throw_type(ctx, &format!("the view is not plain data: {error}"))
        })?;
        self.outbox.send(&ToApp::Update {
            plugin: self.plugin.clone(),
            view: number(view),
            content,
        });
        Ok(())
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
