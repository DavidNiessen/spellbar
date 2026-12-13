//! The client against a small Streamable HTTP server: answers in event streams with the
//! server's notifications and requests first, the server's own stream (GET), resuming a
//! broken stream with `Last-Event-ID`, sessions that end, and the DELETE at the end.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use spellbar_mcp::{Client, ConnectOptions, ServerConfig, Transport};

#[derive(Default)]
struct State {
    /// Sessions started so far.
    sessions: u32,
    /// The session the server knows.
    session: Option<String>,
    /// Whether GET opens a stream (else 405).
    get_stream: bool,
    /// What the server saw.
    log: Vec<String>,
    /// The open GET streams, to send messages on.
    listeners: Vec<TcpStream>,
    /// Answers kept for a resuming GET, by the last event ID the client saw.
    replays: HashMap<String, Value>,
}

struct TestServer {
    url: String,
    state: Arc<Mutex<State>>,
}

impl TestServer {
    fn start(get_stream: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bound");
        let url = format!("http://{}/mcp", listener.local_addr().expect("address"));
        let state = Arc::new(Mutex::new(State {
            get_stream,
            ..State::default()
        }));
        let shared = Arc::clone(&state);
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let state = Arc::clone(&shared);
                std::thread::spawn(move || handle(&stream, &state));
            }
        });
        Self { url, state }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("unpoisoned")
    }

    fn log(&self) -> Vec<String> {
        self.state().log.clone()
    }

    fn config(&self) -> ServerConfig {
        ServerConfig {
            name: "http".into(),
            enabled: true,
            transport: Transport::Http {
                url: self.url.clone(),
                headers: BTreeMap::from([("Authorization".into(), "Bearer test".into())]),
            },
        }
    }

    /// Waits until the log has a line that starts with `start`.
    fn wait_for_log(&self, start: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if self.log().iter().any(|line| line.starts_with(start)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("no “{start}” in {:?}", self.log());
    }
}

struct Request {
    method: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn read_request(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let method = line.split_whitespace().next()?.to_owned();
    let mut headers = HashMap::new();
    loop {
        line.clear();
        reader.read_line(&mut line).ok()?;
        let text = line.trim_end();
        if text.is_empty() {
            break;
        }
        let (name, value) = text.split_once(':')?;
        headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
    }
    let length = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(Request {
        method,
        headers,
        body,
    })
}

fn respond(mut stream: &TcpStream, status: &str, headers: &[(&str, &str)], body: &str) {
    let mut head = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    let _ = write!(
        head,
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// Starts an event stream; the events follow with [`event`].
fn open_stream(mut stream: &TcpStream, session: Option<&str>) {
    let mut head = String::from(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n",
    );
    if let Some(session) = session {
        let _ = write!(head, "Mcp-Session-Id: {session}\r\n");
    }
    head.push_str("Connection: close\r\n\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.flush();
}

fn event(mut stream: &TcpStream, id: Option<&str>, data: Option<&Value>) {
    let mut text = String::new();
    if let Some(id) = id {
        let _ = writeln!(text, "id: {id}");
    }
    match data {
        Some(data) => {
            let _ = write!(text, "data: {data}\n\n");
        }
        None => text.push_str("data:\n\n"),
    }
    let _ = stream.write_all(text.as_bytes());
    let _ = stream.flush();
}

fn result(id: &Value, result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn text_result(id: &Value, text: &str) -> Value {
    result(
        id,
        &json!({ "content": [{ "type": "text", "text": text }] }),
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "the whole test server, one branch per case"
)]
fn handle(stream: &TcpStream, state: &Mutex<State>) {
    let Some(request) = read_request(stream) else {
        return;
    };
    let lock = || state.lock().expect("unpoisoned");
    let session = request.headers.get("mcp-session-id").cloned();
    assert_eq!(
        request.headers.get("authorization").map(String::as_str),
        Some("Bearer test"),
        "the configured headers go along"
    );
    match request.method.as_str() {
        "DELETE" => {
            let mut state = lock();
            state
                .log
                .push(format!("DELETE {}", session.unwrap_or_default()));
            state.session = None;
            for listener in state.listeners.drain(..) {
                let _ = listener.shutdown(Shutdown::Both);
            }
            drop(state);
            respond(stream, "200 OK", &[], "");
        }
        "GET" => {
            let last = request.headers.get("last-event-id").cloned();
            let mut state = lock();
            let line = match &last {
                Some(last) => format!("GET last={last}"),
                None if state.get_stream => "GET".into(),
                None => "GET 405".into(),
            };
            state.log.push(line);
            if !state.get_stream && last.is_none() {
                drop(state);
                return respond(stream, "405 Method Not Allowed", &[], "");
            }
            if session.is_none() || session != state.session {
                drop(state);
                return respond(stream, "404 Not Found", &[], "");
            }
            if let Some(last) = last {
                let replay = state.replays.remove(&last);
                drop(state);
                open_stream(stream, None);
                if let Some(replay) = replay {
                    event(stream, Some("r2"), Some(&replay));
                }
                return;
            }
            let id = format!("g{}", state.listeners.len() + 1);
            state
                .listeners
                .push(stream.try_clone().expect("cloned stream"));
            drop(state);
            open_stream(stream, None);
            event(stream, Some(&id), None);
            // The connection stays open in `listeners`.
        }
        "POST" => {
            let message: Value = serde_json::from_slice(&request.body).expect("JSON");
            let method = message["method"].as_str().map(str::to_owned);
            let id = message["id"].clone();
            let Some(method) = method else {
                // A response to one of the server's own requests.
                lock()
                    .log
                    .push(format!("answered {}", id.as_str().unwrap_or_default()));
                return respond(stream, "202 Accepted", &[], "");
            };
            if method == "initialize" {
                let mut state = lock();
                state.sessions += 1;
                let new = format!("s-{}", state.sessions);
                state.session = Some(new.clone());
                state.log.push(format!("initialize {new}"));
                drop(state);
                let answer = result(
                    &id,
                    &json!({
                        "protocolVersion": message["params"]["protocolVersion"],
                        "capabilities": { "tools": { "listChanged": true } },
                        "serverInfo": { "name": "http-test", "version": "1.0.0" }
                    }),
                );
                return respond(
                    stream,
                    "200 OK",
                    &[
                        ("Content-Type", "application/json"),
                        ("Mcp-Session-Id", &new),
                    ],
                    &answer.to_string(),
                );
            }
            {
                let mut state = lock();
                if session.is_none() || session != state.session {
                    state.log.push(format!("404 {method}"));
                    drop(state);
                    return respond(stream, "404 Not Found", &[], "");
                }
                assert_eq!(
                    request
                        .headers
                        .get("mcp-protocol-version")
                        .map(String::as_str),
                    Some("2025-11-25")
                );
                state.log.push(format!("POST {method}"));
            }
            if id.is_null() {
                return respond(stream, "202 Accepted", &[], "");
            }
            match method.as_str() {
                "ping" => respond(
                    stream,
                    "200 OK",
                    &[("Content-Type", "application/json")],
                    &result(&id, &json!({})).to_string(),
                ),
                "tools/list" => {
                    open_stream(stream, None);
                    event(stream, Some("l1"), None);
                    event(
                        stream,
                        Some("l2"),
                        Some(
                            &json!({ "jsonrpc": "2.0", "method": "notifications/message",
                            "params": { "level": "info", "data": "listing" } }),
                        ),
                    );
                    event(
                        stream,
                        Some("l3"),
                        Some(&json!({ "jsonrpc": "2.0", "id": "srv-1", "method": "ping" })),
                    );
                    event(
                        stream,
                        Some("l4"),
                        Some(&result(
                            &id,
                            &json!({ "tools": [
                                { "name": "echo", "description": "Answers its text",
                                  "inputSchema": { "type": "object" } },
                                { "name": "resume", "description": "Breaks its stream",
                                  "inputSchema": { "type": "object" } }
                            ] }),
                        )),
                    );
                }
                "tools/call" => {
                    let arguments = &message["params"]["arguments"];
                    match message["params"]["name"].as_str().unwrap_or_default() {
                        "echo" => {
                            open_stream(stream, None);
                            event(
                                stream,
                                Some("c1"),
                                Some(&text_result(
                                    &id,
                                    arguments["text"].as_str().unwrap_or_default(),
                                )),
                            );
                        }
                        "resume" => {
                            // The stream breaks before the answer; a GET resumes it.
                            lock()
                                .replays
                                .insert("r1".into(), text_result(&id, "resumed"));
                            open_stream(stream, None);
                            event(stream, Some("r1"), None);
                            let _ = stream.shutdown(Shutdown::Both);
                        }
                        "announce" => {
                            let listeners: Vec<TcpStream> = lock()
                                .listeners
                                .iter()
                                .filter_map(|listener| listener.try_clone().ok())
                                .collect();
                            for listener in &listeners {
                                event(
                                    listener,
                                    Some("g-change"),
                                    Some(&json!({ "jsonrpc": "2.0",
                                        "method": "notifications/tools/list_changed" })),
                                );
                            }
                            respond(
                                stream,
                                "200 OK",
                                &[("Content-Type", "application/json")],
                                &text_result(&id, &format!("told {}", listeners.len())).to_string(),
                            );
                        }
                        "expire" => {
                            let mut state = lock();
                            state.session = None;
                            for listener in state.listeners.drain(..) {
                                let _ = listener.shutdown(Shutdown::Both);
                            }
                            drop(state);
                            respond(
                                stream,
                                "200 OK",
                                &[("Content-Type", "application/json")],
                                &text_result(&id, "expired").to_string(),
                            );
                        }
                        other => respond(
                            stream,
                            "200 OK",
                            &[("Content-Type", "application/json")],
                            &json!({ "jsonrpc": "2.0", "id": id, "error": {
                                "code": -32602, "message": format!("Unknown tool: {other}") } })
                            .to_string(),
                        ),
                    }
                }
                _ => respond(
                    stream,
                    "200 OK",
                    &[("Content-Type", "application/json")],
                    &json!({ "jsonrpc": "2.0", "id": id, "error": {
                        "code": -32601, "message": "Method not found" } })
                    .to_string(),
                ),
            }
        }
        _ => respond(stream, "405 Method Not Allowed", &[], ""),
    }
}

fn listening() -> (ConnectOptions, Arc<Mutex<Vec<String>>>) {
    let heard = Arc::new(Mutex::new(Vec::<String>::new()));
    let listener = Arc::clone(&heard);
    let options = ConnectOptions {
        timeout: Duration::from_secs(20),
        on_notification: Some(Arc::new(move |method: &str| {
            listener.lock().expect("unpoisoned").push(method.to_owned());
        })),
        ..ConnectOptions::default()
    };
    (options, heard)
}

fn wait_to_hear(heard: &Mutex<Vec<String>>, method: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if heard
            .lock()
            .expect("unpoisoned")
            .iter()
            .any(|heard| heard == method)
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!(
        "never heard {method}: {:?}",
        heard.lock().expect("unpoisoned")
    );
}

#[test]
fn streams_carry_notifications_and_requests_before_the_answer() {
    let server = TestServer::start(true);
    let (options, heard) = listening();
    let client = Client::connect(&server.config(), &options).expect("connected");
    assert_eq!(client.version(), "2025-11-25");
    assert_eq!(client.server_name(), "http-test");

    let tools = client.list_tools().expect("tools");
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, ["echo", "resume"]);
    wait_to_hear(&heard, "notifications/message");
    server.wait_for_log("answered srv-1");

    let never = || false;
    let echo = client
        .call_tool("echo", &json!({ "text": "hi" }), &never)
        .expect("echo");
    assert_eq!(echo.text, "hi");

    // The server's own stream: opened after the handshake, with the session.
    server.wait_for_log("GET");
    let deadline = Instant::now() + Duration::from_secs(10);
    while server.state().listeners.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let told = client
        .call_tool("announce", &json!({}), &never)
        .expect("announced");
    assert_eq!(told.text, "told 1");
    wait_to_hear(&heard, "notifications/tools/list_changed");

    drop(client);
    server.wait_for_log("DELETE s-1");
    let log = server.log();
    assert_eq!(log[0], "initialize s-1");
    assert_eq!(log[1], "POST notifications/initialized");
}

#[test]
fn a_broken_stream_is_resumed_with_the_last_event_id() {
    let server = TestServer::start(false);
    let client = Client::connect(&server.config(), &listening().0).expect("connected");
    let answer = client
        .call_tool("resume", &json!({}), &|| false)
        .expect("resumed");
    assert_eq!(answer.text, "resumed");
    let log = server.log();
    assert!(log.contains(&"GET last=r1".to_owned()), "{log:?}");
    // This server has no stream of its own, and the client did without it.
    assert!(log.contains(&"GET 405".to_owned()), "{log:?}");
}

#[test]
fn an_ended_session_is_started_again() {
    let server = TestServer::start(true);
    let client = Client::connect(&server.config(), &listening().0).expect("connected");
    let never = || false;
    assert_eq!(
        client
            .call_tool("expire", &json!({}), &never)
            .expect("expired")
            .text,
        "expired"
    );
    let echo = client
        .call_tool("echo", &json!({ "text": "again" }), &never)
        .expect("answered in a new session");
    assert_eq!(echo.text, "again");
    let log = server.log();
    assert!(log.contains(&"404 tools/call".to_owned()), "{log:?}");
    assert!(log.contains(&"initialize s-2".to_owned()), "{log:?}");
}

#[test]
fn an_unknown_tool_is_an_rpc_error() {
    let server = TestServer::start(false);
    let client = Client::connect(&server.config(), &listening().0).expect("connected");
    let error = client
        .call_tool("nope", &json!({}), &|| false)
        .expect_err("unknown");
    assert!(
        matches!(&error, spellbar_mcp::McpError::Rpc(error) if error.code == -32602),
        "{error:?}"
    );
}
