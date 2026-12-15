//! Spellbar's own MCP server: Streamable HTTP on `127.0.0.1`, for agents on this computer.
//!
//! Every request needs the bearer token from the token file, a `Host` on this computer and
//! no `Origin` from elsewhere (so web pages cannot reach it). A client names itself in
//! `initialize`; it sees and calls tools only once the user approved it
//! ([`ServerHandler::admit`]). Answers are plain JSON; there is no event stream.

mod http;

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{Value, json};

use crate::jsonrpc::{self, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, Message, RpcError};
use crate::{PROTOCOL_VERSION, STATELESS_VERSION, SUPPORTED_VERSIONS};
use http::{HttpRequest, HttpResponse};

/// The error code for a client the user has not approved.
pub const NOT_APPROVED: i64 = -32001;
/// The name a client without a session goes by.
pub const UNNAMED_CLIENT: &str = "unnamed client";
/// Sessions kept at most; the oldest go first.
const MAX_SESSIONS: usize = 256;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A tool the server offers.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalTool {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// What it does.
    pub description: String,
    /// The JSON Schema of its input.
    pub input_schema: Value,
}

/// Whether a client may use the tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// The user approved it.
    Allowed,
    /// The user has not decided yet.
    Waiting,
    /// The user refused it.
    Refused,
}

/// What the server serves.
pub trait ServerHandler: Send + Sync {
    /// The tools offered.
    fn tools(&self) -> Vec<LocalTool>;
    /// Whether `client` may use them; called on `initialize` and before each listing and
    /// call, so a new client can be recorded for the user to decide on.
    fn admit(&self, client: &str) -> Admission;
    /// Runs tool `name` for `client`; an `Err` is the tool's failure, told to the client.
    fn call(&self, client: &str, name: &str, arguments: &Value) -> Result<String, String>;
}

/// A random hex string of `bytes` bytes.
///
/// # Errors
///
/// When the system has no randomness to give.
pub fn random_hex(bytes: usize) -> io::Result<String> {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(buffer
        .iter()
        .flat_map(|byte| {
            [
                DIGITS[usize::from(byte >> 4)],
                DIGITS[usize::from(byte & 15)],
            ]
        })
        .map(char::from)
        .collect())
}

struct State {
    token: String,
    port: u16,
    handler: Arc<dyn ServerHandler>,
    /// Client names by session ID, oldest first.
    sessions: Mutex<Vec<(String, String)>>,
}

/// The running server; dropping it stops it.
pub struct Server {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

impl Server {
    /// Listens on `127.0.0.1:port` (0 picks a free port) and serves `handler` to clients
    /// that present `token`.
    ///
    /// # Errors
    ///
    /// When the port cannot be opened.
    pub fn start(port: u16, token: String, handler: Arc<dyn ServerHandler>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(State {
            token,
            port: address.port(),
            handler,
            sessions: Mutex::new(Vec::new()),
        });
        let stopping = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("mcp-server".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stopping.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = stream else {
                        continue;
                    };
                    let state = Arc::clone(&state);
                    let spawned = std::thread::Builder::new()
                        .name("mcp-connection".into())
                        .spawn(move || serve(&state, stream));
                    if let Err(error) = spawned {
                        log::warn!("MCP server: {error}");
                    }
                }
            })?;
        log::info!("MCP server listening on http://{address}/mcp");
        Ok(Self {
            address,
            stop,
            thread: Some(thread),
        })
    }

    /// Where it listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Its endpoint: `http://127.0.0.1:<port>/mcp`.
    pub fn url(&self) -> String {
        format!("http://{}/mcp", self.address)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wakes the accepting thread.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_secs(1));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(state: &State, mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let response = match HttpRequest::read(&mut stream) {
        Ok(request) => respond(state, &request),
        Err(response) => response,
    };
    if let Err(error) = response.write(&mut stream) {
        log::debug!("MCP server: could not answer: {error}");
    }
}

/// Whether two strings are equal, taking as long whatever they hold.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |difference, (x, y)| difference | (x ^ y))
            == 0
}

fn local_origin(origin: &str, port: u16) -> bool {
    origin == "null"
        || [
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
        ]
        .iter()
        .any(|allowed| allowed == origin)
}

fn respond(state: &State, request: &HttpRequest) -> HttpResponse {
    let host_ok = request.header("host").is_some_and(|host| {
        host == format!("127.0.0.1:{}", state.port) || host == format!("localhost:{}", state.port)
    });
    if !host_ok {
        return HttpResponse::text(421, "Use http://127.0.0.1 to reach this server");
    }
    if request
        .header("origin")
        .is_some_and(|origin| !local_origin(origin, state.port))
    {
        return HttpResponse::text(403, "Requests from web pages are not allowed");
    }
    let authorized = request
        .header("authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|token| same(token.trim(), &state.token));
    if !authorized {
        return HttpResponse::text(
            401,
            "Send the token from Spellbar's token file as a Bearer token",
        )
        .with_header("WWW-Authenticate", "Bearer");
    }
    if request.path != "/mcp" {
        return HttpResponse::text(404, "The MCP endpoint is /mcp");
    }
    let session = request.header("mcp-session-id").map(str::to_owned);
    match request.method.as_str() {
        "POST" => {}
        "DELETE" => {
            if let Some(session) = session {
                lock(&state.sessions).retain(|(id, _)| *id != session);
            }
            return HttpResponse::empty(200);
        }
        _ => return HttpResponse::text(405, "Use POST").with_header("Allow", "POST, DELETE"),
    }
    let Ok(value) = serde_json::from_slice::<Value>(&request.body) else {
        return HttpResponse::json(&jsonrpc::error(
            Value::Null,
            &RpcError::new(jsonrpc::PARSE_ERROR, "Not JSON"),
        ));
    };
    let Ok(message) = serde_json::from_value::<Message>(value) else {
        return HttpResponse::json(&jsonrpc::error(
            Value::Null,
            &RpcError::new(jsonrpc::INVALID_REQUEST, "Send one JSON-RPC message"),
        ));
    };
    let (Some(method), Some(id)) = (message.method.as_deref(), message.id.clone()) else {
        // Notifications and responses need no answer.
        return HttpResponse::empty(202);
    };
    let client = match &session {
        Some(session) => lock(&state.sessions)
            .iter()
            .find(|(id, _)| id == session)
            .map(|(_, client)| client.clone()),
        None => None,
    };
    if method == "initialize" {
        return initialize(state, id, message.params.as_ref());
    }
    if session.is_some() && client.is_none() {
        return HttpResponse::text(404, "The session ended; initialize again");
    }
    let client = client.unwrap_or_else(|| UNNAMED_CLIENT.to_owned());
    let answer = handle(state, &client, method, message.params.as_ref());
    HttpResponse::json(&match answer {
        Ok(result) => jsonrpc::result(id, result),
        Err(error) => jsonrpc::error(id, &error),
    })
}

fn server_info() -> Value {
    json!({ "name": "spellbar", "title": "Spellbar", "version": env!("CARGO_PKG_VERSION") })
}

fn capabilities() -> Value {
    json!({ "tools": { "listChanged": false } })
}

fn initialize(state: &State, id: Value, params: Option<&Value>) -> HttpResponse {
    let params = params.cloned().unwrap_or_default();
    let asked = params["protocolVersion"].as_str().unwrap_or_default();
    let version = if SUPPORTED_VERSIONS.contains(&asked) && asked != STATELESS_VERSION {
        asked
    } else {
        PROTOCOL_VERSION
    };
    let client = params["clientInfo"]["name"]
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(UNNAMED_CLIENT)
        .chars()
        .take(80)
        .collect::<String>();
    if state.handler.admit(&client) == Admission::Refused {
        return HttpResponse::json(&jsonrpc::error(
            id,
            &RpcError::new(NOT_APPROVED, "Spellbar's user turned this client away"),
        ));
    }
    let Ok(session) = random_hex(16) else {
        return HttpResponse::json(&jsonrpc::error(
            id,
            &RpcError::new(INTERNAL_ERROR, "No session could be made"),
        ));
    };
    {
        let mut sessions = lock(&state.sessions);
        if sessions.len() >= MAX_SESSIONS {
            sessions.remove(0);
        }
        sessions.push((session.clone(), client));
    }
    HttpResponse::json(&jsonrpc::result(
        id,
        json!({
            "protocolVersion": version,
            "capabilities": capabilities(),
            "serverInfo": server_info(),
            "instructions": "Spellbar's tools for this computer: files, calendar, timers and more. \
                             The user approves each client in Spellbar's settings.",
        }),
    ))
    .with_header("Mcp-Session-Id", &session)
}

fn admitted(state: &State, client: &str) -> Result<(), RpcError> {
    match state.handler.admit(client) {
        Admission::Allowed => Ok(()),
        Admission::Waiting => Err(RpcError::new(
            NOT_APPROVED,
            format!("Approve “{client}” in Spellbar: Settings › AI › Spellbar as an MCP Server"),
        )),
        Admission::Refused => Err(RpcError::new(
            NOT_APPROVED,
            "Spellbar's user turned this client away",
        )),
    }
}

fn handle(
    state: &State,
    client: &str,
    method: &str,
    params: Option<&Value>,
) -> Result<Value, RpcError> {
    match method {
        "ping" => Ok(json!({})),
        "server/discover" => Ok(json!({
            "supportedVersions": SUPPORTED_VERSIONS,
            "capabilities": capabilities(),
            "serverInfo": server_info(),
        })),
        "tools/list" => {
            admitted(state, client)?;
            let tools: Vec<Value> = state
                .handler
                .tools()
                .into_iter()
                .map(|tool| {
                    json!({
                        "name": tool.name,
                        "title": tool.title,
                        "description": tool.description,
                        "inputSchema": tool.input_schema,
                    })
                })
                .collect();
            Ok(json!({ "tools": tools }))
        }
        "tools/call" => {
            admitted(state, client)?;
            let params = params.cloned().unwrap_or_default();
            let Some(name) = params["name"].as_str() else {
                return Err(RpcError::new(INVALID_PARAMS, "Name the tool"));
            };
            if !state.handler.tools().iter().any(|tool| tool.name == name) {
                return Err(RpcError::new(INVALID_PARAMS, format!("No tool “{name}”")));
            }
            let arguments = if params["arguments"].is_object() {
                params["arguments"].clone()
            } else {
                json!({})
            };
            let (text, is_error) = match state.handler.call(client, name, &arguments) {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            };
            Ok(json!({
                "content": [{ "type": "text", "text": text }],
                "isError": is_error,
            }))
        }
        other => Err(RpcError::new(
            METHOD_NOT_FOUND,
            format!("Unknown method {other}"),
        )),
    }
}

#[cfg(test)]
mod tests;
