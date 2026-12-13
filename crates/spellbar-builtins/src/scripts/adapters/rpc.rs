//! JSON-RPC 2.0 over standard input and output: a script that keeps running and answers
//! Spellbar's requests, one JSON message per line in each direction.
//!
//! Spellbar sends:
//!
//! | Method | Params | Result |
//! | --- | --- | --- |
//! | `initialize` | `{ "protocolVersion": 1, "adapter": "jsonrpc", "arguments": [...] }` | optional `{ "title", "placeholder" }`; an error `-32601` (method not found) is fine |
//! | `query` | `{ "query": "text", "arguments": [...] }` | a JSON item list ([`super::items`]) |
//! | `action` | `{ "item": { "id", "title", "arg" }, "action": "title", "value": "…", "query": "text" }` | an action result, below |
//! | `shutdown` (notification) | none | none; the process should exit |
//!
//! An action result is an object with a `type`: `close`, `hud` (`message`), `toast`
//! (`message`, `style`), `copy` or `paste` (`text`), `open` (`target`), `refresh`, `query`
//! (`query`: the new search text), `items` (a list to push) or `detail` (`markdown`); any
//! other type keeps the view as it is.
//!
//! The script may send the notifications `refresh` (query again) and `log`
//! (`{ "message": "…" }`, written to Spellbar's log). Lines that are not JSON are ignored
//! (logged at debug level), so stray prints do not break the session.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::process::ChildStdin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use serde_json::{Value, json};
use spellbar_core::protocol::{DetailView, View};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, ToastStyle, ViewController, ViewNotifier,
};
use spellbar_platform::script::{self, Launch, ProcessHandle};

use super::items::{ActionKind, ScriptList, ViewOptions};
use super::{ACTION_TIMEOUT, carry_out, failure, open};
use crate::scripts::{Script, ViewCell, lock};

/// The protocol version Spellbar speaks.
pub const PROTOCOL_VERSION: u32 = 1;
/// How long a `query` may take.
const QUERY_TIMEOUT: Duration = Duration::from_secs(15);
/// How long the process has to exit after `shutdown` before it is stopped.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(1);
/// Lines of standard error kept to explain failures.
const STDERR_LINES: usize = 20;
/// The longest line read from the process.
const MAX_LINE: usize = 8 * 1024 * 1024;

const METHOD_NOT_FOUND: i64 = -32601;

type Reply = mpsc::Sender<Result<Value, RpcError>>;

/// Why a request got no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcError {
    /// The script answered with an error.
    Remote {
        /// The JSON-RPC error code.
        code: i64,
        /// Its message.
        message: String,
    },
    /// No answer in time.
    TimedOut,
    /// The process is gone or could not start; why, for the user.
    Ended(String),
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Remote { message, .. } => f.write_str(message),
            Self::TimedOut => f.write_str("The script did not answer in time"),
            Self::Ended(reason) => f.write_str(reason),
        }
    }
}

struct Inner {
    stdin: Mutex<Option<ChildStdin>>,
    pending: Mutex<HashMap<u64, Reply>>,
    next_id: AtomicU64,
    handle: Option<ProcessHandle>,
    stderr: Mutex<VecDeque<String>>,
    ended: Mutex<Option<String>>,
    /// Counts `refresh` notifications.
    refreshes: AtomicU64,
    views: Mutex<Vec<Weak<ViewCell>>>,
}

impl Inner {
    fn end(&self, reason: &str) {
        let mut ended = lock(&self.ended);
        if ended.is_none() {
            *ended = Some(reason.to_owned());
        }
        drop(ended);
        for (_, reply) in lock(&self.pending).drain() {
            let _ = reply.send(Err(RpcError::Ended(reason.to_owned())));
        }
        self.notify_views();
    }

    fn notify_views(&self) {
        lock(&self.views).retain(|cell| {
            let Some(cell) = cell.upgrade() else {
                return false;
            };
            if let Some(notifier) = lock(&cell).as_ref() {
                notifier.notify();
            }
            true
        });
    }

    fn write(&self, message: &Value) -> Result<(), RpcError> {
        let mut stdin = lock(&self.stdin);
        let Some(pipe) = stdin.as_mut() else {
            return Err(RpcError::Ended(self.ended_reason()));
        };
        let mut line = message.to_string();
        line.push('\n');
        let written = pipe.write_all(line.as_bytes()).and_then(|()| pipe.flush());
        drop(stdin);
        written.map_err(|error| {
            // The process most likely ended; its own reason (exit code, last error line)
            // says more than the broken pipe, and arrives a moment later.
            for _ in 0..20 {
                if let Some(reason) = lock(&self.ended).clone() {
                    return RpcError::Ended(reason);
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            RpcError::Ended(format!("The script stopped reading: {error}"))
        })
    }

    fn ended_reason(&self) -> String {
        lock(&self.ended)
            .clone()
            .unwrap_or_else(|| "The script is not running".into())
    }

    /// Reads one message from the process.
    fn receive(&self, line: &str) {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            log::debug!("a JSON-RPC script printed a line that is not JSON: {line}");
            return;
        };
        let method = message.get("method").and_then(Value::as_str);
        let id = message.get("id").and_then(Value::as_u64);
        match (method, id) {
            (Some(method), Some(_)) => {
                // Spellbar answers no requests of its own.
                let answer = json!({
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "error": { "code": METHOD_NOT_FOUND, "message": format!("Unknown method {method}") }
                });
                let _ = self.write(&answer);
            }
            (Some("refresh"), None) => {
                self.refreshes.fetch_add(1, Ordering::AcqRel);
                self.notify_views();
            }
            (Some("log"), None) => {
                let text = message["params"]["message"].as_str().unwrap_or_default();
                log::info!("JSON-RPC script: {text}");
            }
            (Some(other), None) => log::debug!("unknown JSON-RPC notification {other}"),
            (None, Some(id)) => {
                let Some(reply) = lock(&self.pending).remove(&id) else {
                    return;
                };
                let result = match message.get("error") {
                    Some(error) if !error.is_null() => Err(RpcError::Remote {
                        code: error["code"].as_i64().unwrap_or_default(),
                        message: error["message"]
                            .as_str()
                            .unwrap_or("The script answered with an error")
                            .to_owned(),
                    }),
                    _ => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                };
                let _ = reply.send(result);
            }
            (None, None) => log::debug!("a JSON-RPC message without method or ID: {line}"),
        }
    }
}

/// A running JSON-RPC script. Share it with an `Arc`; dropping the last one asks the
/// process to shut down and stops it if it does not.
pub struct RpcClient {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for RpcClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RpcClient")
            .field("ended", &*lock(&self.inner.ended))
            .finish_non_exhaustive()
    }
}

impl RpcClient {
    /// Starts `script` with `args` in `working_dir`. A script that cannot start gives a client
    /// whose requests all fail with the reason.
    pub fn start(script: &Script, args: &[String]) -> Arc<Self> {
        let working_dir = script.working_dir();
        let env = vec![("SPELLBAR_ADAPTER".to_owned(), "jsonrpc".to_owned())];
        let launch = Launch {
            script: &script.path,
            args,
            working_dir: &working_dir,
            env: &env,
            stdin: true,
        };
        let spawned = script::spawn(&launch);
        let mut process = match spawned {
            Ok(process) => process,
            Err(error) => {
                let inner = Self::inner(None, None);
                inner.end(&format!("The script could not start: {error}"));
                return Arc::new(Self { inner });
            }
        };
        let inner = Self::inner(process.take_stdin(), Some(process.handle()));
        if let Some(stdout) = process.take_stdout() {
            let reader = Arc::downgrade(&inner);
            spawn("jsonrpc-read", move || {
                let mut lines = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match (&mut lines).take(MAX_LINE as u64).read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    let Some(inner) = reader.upgrade() else {
                        break;
                    };
                    inner.receive(line.trim_end());
                }
            });
        }
        if let Some(stderr) = process.take_stderr() {
            let reader = Arc::downgrade(&inner);
            spawn("jsonrpc-stderr", move || {
                for line in BufReader::new(stderr).lines() {
                    let Ok(line) = line else { break };
                    let Some(inner) = reader.upgrade() else {
                        break;
                    };
                    let mut kept = lock(&inner.stderr);
                    if kept.len() == STDERR_LINES {
                        kept.pop_front();
                    }
                    kept.push_back(line);
                }
            });
        }
        let waiter = Arc::downgrade(&inner);
        spawn("jsonrpc-wait", move || {
            let status = process.wait();
            let Some(inner) = waiter.upgrade() else {
                return;
            };
            let last = lock(&inner.stderr).back().cloned();
            let reason = match (status, last) {
                (_, Some(line)) => line,
                (Ok(status), None) if status.success() => "The script ended".to_owned(),
                (Ok(status), None) => match status.code() {
                    Some(code) => format!("The script ended with exit code {code}"),
                    None => "The script was stopped".to_owned(),
                },
                (Err(error), None) => format!("The script could not be watched: {error}"),
            };
            inner.end(&reason);
        });
        Arc::new(Self { inner })
    }

    fn inner(stdin: Option<ChildStdin>, handle: Option<ProcessHandle>) -> Arc<Inner> {
        Arc::new(Inner {
            stdin: Mutex::new(stdin),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            handle,
            stderr: Mutex::new(VecDeque::new()),
            ended: Mutex::new(None),
            refreshes: AtomicU64::new(0),
            views: Mutex::new(Vec::new()),
        })
    }

    /// Sends a request and waits for its result.
    ///
    /// # Errors
    ///
    /// See [`RpcError`].
    pub fn request(
        &self,
        method: &str,
        params: &Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        if lock(&self.inner.ended).is_some() {
            return Err(RpcError::Ended(self.inner.ended_reason()));
        }
        let id = self.inner.next_id.fetch_add(1, Ordering::AcqRel);
        let (sender, receiver) = mpsc::channel();
        lock(&self.inner.pending).insert(id, sender);
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if let Err(error) = self.inner.write(&message) {
            lock(&self.inner.pending).remove(&id);
            return Err(error);
        }
        match receiver.recv_timeout(timeout) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                lock(&self.inner.pending).remove(&id);
                Err(RpcError::TimedOut)
            }
            Err(RecvTimeoutError::Disconnected) => Err(RpcError::Ended(self.inner.ended_reason())),
        }
    }

    /// Sends a notification, which has no answer.
    pub fn notify(&self, method: &str, params: Option<Value>) {
        let mut message = json!({ "jsonrpc": "2.0", "method": method });
        if let Some(params) = params {
            message["params"] = params;
        }
        let _ = self.inner.write(&message);
    }

    /// Why the process ended, if it did.
    pub fn ended(&self) -> Option<String> {
        lock(&self.inner.ended).clone()
    }

    /// How many `refresh` notifications arrived.
    fn refreshes(&self) -> u64 {
        self.inner.refreshes.load(Ordering::Acquire)
    }

    fn follow(&self, cell: &Arc<ViewCell>) {
        lock(&self.inner.views).push(Arc::downgrade(cell));
    }
}

impl Drop for RpcClient {
    fn drop(&mut self) {
        self.notify("shutdown", None);
        // Closing standard input tells scripts that read until its end to stop as well.
        lock(&self.inner.stdin).take();
        let Some(handle) = self.inner.handle.clone() else {
            return;
        };
        let inner = Arc::clone(&self.inner);
        spawn("jsonrpc-stop", move || {
            std::thread::sleep(SHUTDOWN_GRACE);
            if lock(&inner.ended).is_none() {
                handle.terminate();
                std::thread::sleep(Duration::from_secs(2));
                if lock(&inner.ended).is_none() {
                    handle.kill();
                }
            }
        });
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(work) {
        log::warn!("could not start {name}: {error}");
    }
}

#[derive(Debug, Default)]
struct State {
    list: ScriptList,
    failure: Option<String>,
    loading: bool,
    generation: u64,
    title: Option<String>,
}

/// The rows a JSON-RPC script answers for the query. The script keeps running while any of
/// its views is open.
pub struct RpcView {
    client: Arc<RpcClient>,
    script: Arc<Script>,
    args: Vec<String>,
    title: String,
    state: Arc<Mutex<State>>,
    /// The query and refresh count last asked for.
    asked: Option<(String, u64)>,
    /// The rows were the answer to an action; they are not asked for again.
    fixed: bool,
    notifier: Arc<ViewCell>,
}

impl std::fmt::Debug for RpcView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RpcView")
            .field("script", &self.script.path)
            .finish_non_exhaustive()
    }
}

impl RpcView {
    /// Starts `script` with `args` and shows its answers.
    pub fn new(script: Arc<Script>, args: Vec<String>) -> Self {
        let client = RpcClient::start(&script, &args);
        let view = Self::with_client(client, script, args);
        let state = Arc::downgrade(&view.state);
        let client = Arc::clone(&view.client);
        let arguments = view.args.clone();
        spawn("jsonrpc-initialize", move || {
            let params = json!({
                "protocolVersion": PROTOCOL_VERSION,
                "adapter": "jsonrpc",
                "arguments": arguments,
            });
            match client.request("initialize", &params, QUERY_TIMEOUT) {
                Ok(result) => {
                    if let Some(state) = state.upgrade() {
                        let mut state = lock(&state);
                        state.title = result["title"].as_str().map(ToOwned::to_owned);
                        if let Some(placeholder) = result["placeholder"].as_str() {
                            state.list.placeholder = Some(placeholder.to_owned());
                        }
                    }
                    client.inner.notify_views();
                }
                Err(RpcError::Remote {
                    code: METHOD_NOT_FOUND,
                    ..
                }) => {}
                Err(error) => log::info!("a JSON-RPC script did not initialize: {error}"),
            }
        });
        view
    }

    fn with_client(client: Arc<RpcClient>, script: Arc<Script>, args: Vec<String>) -> Self {
        let notifier: Arc<ViewCell> = Arc::new(Mutex::new(None));
        client.follow(&notifier);
        Self {
            title: script.title(),
            client,
            script,
            args,
            state: Arc::new(Mutex::new(State {
                loading: true,
                ..State::default()
            })),
            asked: None,
            fixed: false,
            notifier,
        }
    }

    fn ask(&mut self, query: &str, refreshes: u64) {
        self.asked = Some((query.to_owned(), refreshes));
        let generation = {
            let mut state = lock(&self.state);
            state.generation += 1;
            state.loading = true;
            state.generation
        };
        let client = Arc::clone(&self.client);
        let state = Arc::downgrade(&self.state);
        let notifier = Arc::downgrade(&self.notifier);
        let params = json!({ "query": query, "arguments": self.args });
        spawn("jsonrpc-query", move || {
            let result = client.request("query", &params, QUERY_TIMEOUT);
            let Some(state) = state.upgrade() else {
                return;
            };
            let mut state = lock(&state);
            if state.generation != generation {
                return;
            }
            state.loading = false;
            match result {
                Ok(value) => {
                    let placeholder = state.list.placeholder.take();
                    state.list = ScriptList::from_value(value);
                    if state.list.placeholder.is_none() {
                        state.list.placeholder = placeholder;
                    }
                    state.failure = None;
                }
                Err(error) => {
                    state.list.items.clear();
                    state.failure = Some(error.to_string());
                }
            }
            drop(state);
            if let Some(cell) = notifier.upgrade()
                && let Some(notifier) = lock(&cell).as_ref()
            {
                notifier.notify();
            }
        });
    }

    /// What the script answered to an action.
    fn answer(&mut self, result: Value) -> Result<Outcome, ActionError> {
        let kind = result
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("keep")
            .to_owned();
        let text = |key: &str| {
            result
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Ok(match kind.as_str() {
            "close" => ActionOutcome::Close.into(),
            "hud" => ActionOutcome::Hud {
                message: text("message"),
            }
            .into(),
            "toast" => ActionOutcome::Toast {
                style: if text("style") == "failure" {
                    ToastStyle::Failure
                } else {
                    ToastStyle::Success
                },
                message: text("message"),
            }
            .into(),
            "copy" => carry_out(ActionKind::Copy, text("text"), self.script.folder())?,
            "paste" => carry_out(ActionKind::Paste, text("text"), self.script.folder())?,
            "open" => {
                open(&text("target"), self.script.folder())?;
                ActionOutcome::Close.into()
            }
            "refresh" => {
                self.asked = None;
                Outcome::Refresh
            }
            "query" => {
                self.asked = None;
                ActionOutcome::SetQuery {
                    query: text("query"),
                }
                .into()
            }
            "items" => {
                let mut view = Self::with_client(
                    Arc::clone(&self.client),
                    Arc::clone(&self.script),
                    self.args.clone(),
                );
                view.fixed = true;
                if let Some(title) = result.get("title").and_then(Value::as_str) {
                    title.clone_into(&mut view.title);
                }
                *lock(&view.state) = State {
                    list: ScriptList::from_value(result),
                    ..State::default()
                };
                Outcome::Push(Box::new(view))
            }
            "detail" => Outcome::Push(Box::new(StaticDetail {
                title: result
                    .get("title")
                    .and_then(Value::as_str)
                    .map_or_else(|| self.title.clone(), ToOwned::to_owned),
                markdown: text("markdown"),
            })),
            _ => ActionOutcome::KeepOpen.into(),
        })
    }
}

impl ViewController for RpcView {
    fn title(&self) -> String {
        lock(&self.state)
            .title
            .clone()
            .filter(|_| !self.fixed)
            .unwrap_or_else(|| self.title.clone())
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        *lock(&self.notifier) = Some(notifier);
    }

    fn render(&mut self, query: &str) -> View {
        if !self.fixed {
            let refreshes = self.client.refreshes();
            let current = self
                .asked
                .as_ref()
                .is_some_and(|(asked, seen)| asked == query && *seen == refreshes);
            if !current {
                self.ask(query, refreshes);
            }
        }
        let state = lock(&self.state);
        let ended = self.client.ended();
        let failure = state.failure.clone().or_else(|| {
            ended
                .filter(|_| state.list.items.is_empty() && !self.fixed)
                .map(|reason| format!("The script is not running: {reason}"))
        });
        state
            .list
            .view(
                self.script.folder(),
                ViewOptions {
                    filtering: self.fixed,
                    loading: state.loading && failure.is_none(),
                    failure: failure.as_deref(),
                    run_first: true,
                },
            )
            .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let item = lock(&self.state)
            .list
            .get(item_id)
            .cloned()
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let action = item
            .action(action_id, true)
            .ok_or_else(|| ActionError::Unsupported {
                item: item_id.to_owned(),
                action: action_id.to_owned(),
            })?;
        let value = action.value.clone().unwrap_or_else(|| item.value());
        if action.kind != ActionKind::Run {
            return carry_out(action.kind, value, self.script.folder());
        }
        let params = json!({
            "item": { "id": item.id, "title": item.title, "arg": item.arg },
            "action": action.title,
            "value": value,
            "query": context.query,
        });
        match self.client.request("action", &params, ACTION_TIMEOUT) {
            Ok(result) => self.answer(result),
            Err(error) => Ok(failure(error.to_string())),
        }
    }
}

/// Markdown a script answered with.
#[derive(Debug)]
struct StaticDetail {
    title: String,
    markdown: String,
}

impl ViewController for StaticDetail {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn render(&mut self, _query: &str) -> View {
        DetailView {
            markdown: self.markdown.clone(),
            metadata: Vec::new(),
            actions: vec![
                spellbar_core::protocol::ActionSpec::new("copy", "Copy").with_shortcut("Enter"),
            ],
            loading: false,
        }
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        match action_id {
            "copy" => Ok(ActionOutcome::CopyText {
                text: self.markdown.clone(),
            }
            .into()),
            other => Err(ActionError::Unsupported {
                item: String::new(),
                action: other.to_owned(),
            }),
        }
    }
}
