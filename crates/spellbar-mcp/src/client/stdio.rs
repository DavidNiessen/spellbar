//! The stdio transport: a program Spellbar starts, one JSON-RPC message per line on its
//! standard input and output. Its standard error is logged.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Channel, McpError, NotificationListener, Wait};
use crate::jsonrpc::{self, METHOD_NOT_FOUND, Message, RpcError};

/// How often a waiting request looks whether it was cancelled.
const POLL: Duration = Duration::from_millis(50);
/// Lines of standard error kept for the message when the server stops.
const STDERR_LINES: usize = 5;

type Pending = Arc<Mutex<HashMap<u64, Sender<Result<Value, RpcError>>>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct StdioChannel {
    child: Mutex<Child>,
    stdin: Arc<Mutex<ChildStdin>>,
    pending: Pending,
    stderr: Arc<Mutex<VecDeque<String>>>,
}

fn write_line(stdin: &Mutex<ChildStdin>, message: &Value) -> std::io::Result<()> {
    let mut line = message.to_string();
    line.push('\n');
    let mut stdin = lock(stdin);
    stdin.write_all(line.as_bytes())?;
    stdin.flush()
}

impl StdioChannel {
    pub(crate) fn start(
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        on_notification: Option<NotificationListener>,
    ) -> Result<Self, McpError> {
        let mut builder = Command::new(command);
        builder
            .args(args)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            builder.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = builder
            .spawn()
            .map_err(|error| McpError::Transport(format!("Could not start {command}: {error}")))?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            return Err(McpError::Transport("The server's pipes are missing".into()));
        };
        let stdin = Arc::new(Mutex::new(stdin));
        let pending: Pending = Arc::default();
        let errors: Arc<Mutex<VecDeque<String>>> = Arc::default();

        let lines = Arc::clone(&errors);
        let name = command.to_owned();
        std::thread::Builder::new()
            .name("mcp-stderr".into())
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    log::debug!("MCP server {name}: {line}");
                    let mut lines = lock(&lines);
                    if lines.len() == STDERR_LINES {
                        lines.pop_front();
                    }
                    lines.push_back(line);
                }
            })
            .map_err(|error| McpError::Transport(error.to_string()))?;

        let waiting = Arc::clone(&pending);
        let replies = Arc::clone(&stdin);
        std::thread::Builder::new()
            .name("mcp-stdout".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if line.trim().is_empty() {
                        continue;
                    }
                    let Ok(message) = serde_json::from_str::<Message>(&line) else {
                        log::debug!("MCP server wrote a line that is not JSON-RPC: {line}");
                        continue;
                    };
                    dispatch(message, &waiting, &replies, on_notification.as_ref());
                }
                // The server stopped: wake everyone waiting.
                lock(&waiting).clear();
            })
            .map_err(|error| McpError::Transport(error.to_string()))?;

        Ok(Self {
            child: Mutex::new(child),
            stdin,
            pending,
            stderr: errors,
        })
    }

    fn stopped(&self) -> McpError {
        let status = lock(&self.child).try_wait().ok().flatten();
        let last = lock(&self.stderr).back().cloned();
        let mut message = match status {
            Some(status) => format!("The server stopped ({status})"),
            None => "The server closed its output".to_owned(),
        };
        if let Some(last) = last {
            message.push_str(": ");
            message.push_str(&last);
        }
        McpError::Transport(message)
    }
}

fn dispatch(
    message: Message,
    pending: &Pending,
    stdin: &Mutex<ChildStdin>,
    on_notification: Option<&NotificationListener>,
) {
    if message.is_response() {
        let Some(id) = message.number() else {
            return;
        };
        if let Some(sender) = lock(pending).remove(&id) {
            let answer = match message.error {
                Some(error) => Err(error),
                None => Ok(message.result.unwrap_or(Value::Null)),
            };
            let _ = sender.send(answer);
        }
        return;
    }
    let Some(method) = message.method else {
        return;
    };
    match message.id {
        // A request from the server: only `ping` is answered.
        Some(id) => {
            let reply = if method == "ping" {
                jsonrpc::result(id, json!({}))
            } else {
                jsonrpc::error(id, &RpcError::new(METHOD_NOT_FOUND, "Not supported"))
            };
            let _ = write_line(stdin, &reply);
        }
        None => {
            if let Some(listener) = on_notification {
                listener(&method);
            }
        }
    }
}

impl Channel for StdioChannel {
    fn request(&self, id: u64, message: &Value, wait: &Wait<'_>) -> Result<Value, McpError> {
        let (sender, receiver) = mpsc::channel();
        lock(&self.pending).insert(id, sender);
        if write_line(&self.stdin, message).is_err() {
            lock(&self.pending).remove(&id);
            return Err(self.stopped());
        }
        let deadline = Instant::now() + wait.timeout;
        loop {
            match receiver.recv_timeout(POLL) {
                Ok(answer) => return answer.map_err(McpError::Rpc),
                Err(RecvTimeoutError::Disconnected) => return Err(self.stopped()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let gave_up = if (wait.cancelled)() {
                Some(McpError::Cancelled)
            } else if Instant::now() >= deadline {
                Some(McpError::Timeout)
            } else {
                None
            };
            if let Some(error) = gave_up {
                lock(&self.pending).remove(&id);
                return Err(error);
            }
        }
    }

    fn notify(&self, message: &Value) -> Result<(), McpError> {
        write_line(&self.stdin, message).map_err(|_| self.stopped())
    }

    fn close(&self) {
        let mut child = lock(&self.child);
        if child.try_wait().ok().flatten().is_none() {
            let _ = child.kill();
        }
        let _ = child.wait();
    }
}
