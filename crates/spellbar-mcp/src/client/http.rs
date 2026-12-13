//! The Streamable HTTP transport (MCP 2025-11-25, "Transports"): each message the client
//! sends is a POST to the server's one endpoint.
//!
//! - A request is answered with JSON, or with an event stream (`text/event-stream`) that
//!   may carry the server's notifications and requests before the response. Notifications
//!   reach the [`NotificationListener`]; the server's requests are answered with a POST
//!   (`ping` with an empty result, anything else as unknown).
//! - The server's `Mcp-Session-Id` from `initialize` goes along with every later message,
//!   with `MCP-Protocol-Version`. A 404 for a message with a session ID means the session
//!   ended: the channel says so ([`Channel::take_expired`]) and the client starts a new one.
//! - After the handshake, a GET opens a stream for messages the server sends on its own,
//!   when the server offers one (a 405 means it does not). It is opened again when it ends.
//! - Streams are resumed: when one breaks before the response came, a GET with
//!   `Last-Event-ID` asks the server to replay what was missed, waiting what the server's
//!   `retry` field asks for in between.
//! - Closing the channel ends the session with a DELETE.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Channel, McpError, NotificationListener, Wait};
use crate::jsonrpc::{self, METHOD_NOT_FOUND, Message, RpcError};

/// How often a waiting request looks whether it was cancelled.
const POLL: Duration = Duration::from_millis(50);
/// The largest answer read, in bytes.
const MAX_BODY: u64 = 16 * 1024 * 1024;
/// The largest single event of a stream, in bytes.
const MAX_EVENT: usize = 4 * 1024 * 1024;
/// How long to wait before resuming a stream when the server did not say (`retry`).
const DEFAULT_RETRY: Duration = Duration::from_secs(1);
/// The longest wait before resuming, whatever the server says.
const MAX_RETRY: Duration = Duration::from_secs(30);
/// Tries to resume one request's stream before giving up on its answer.
const RESUME_TRIES: u32 = 5;
/// A quiet stream is closed and opened again after this long, so that a listener whose
/// client is gone does not wait on a server that never writes.
const STREAM_IDLE: Duration = Duration::from_mins(5);
/// Failed tries in a row to open the server's own stream before it is left closed.
const LISTEN_TRIES: u32 = 8;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An HTTP agent with the app's TLS set-up that hands every status back. `timeout` bounds
/// each exchange; `None` leaves only the idle limit, for long-lived streams.
#[expect(
    deprecated,
    reason = "ring is the TLS provider the app ships; it lacks only post-quantum key exchange"
)]
pub(crate) fn agent(timeout: Option<Duration>, local: bool) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let mut config = ureq::Agent::config_builder().tls_config(tls);
    if local {
        // A server on this computer is never reached through a proxy.
        config = config.proxy(None);
    }
    config = match timeout {
        Some(timeout) => config.timeout_global(Some(timeout)),
        None => config.timeout_per_read(Some(STREAM_IDLE)),
    };
    config
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .user_agent(concat!("Spellbar/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}

#[derive(Default)]
struct Session {
    id: Option<String>,
    version: Option<String>,
    /// The server ended the session (a 404 for a message with its ID).
    expired: bool,
}

/// One event of a stream.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Event {
    /// Its ID, which resumes the stream after it.
    pub id: Option<String>,
    /// Its data, lines joined with `\n`; empty for an event that only primes resumption.
    pub data: String,
    /// How long the server asks to wait before reconnecting.
    pub retry: Option<Duration>,
}

/// Reads the events of a `text/event-stream` body (the WHATWG event stream format).
pub(crate) struct EventReader<R> {
    reader: BufReader<R>,
    line: String,
}

impl<R: Read> EventReader<R> {
    pub(crate) fn new(body: R) -> Self {
        Self {
            reader: BufReader::new(body),
            line: String::new(),
        }
    }

    /// The next event, or `None` at the end of the stream. An event with no field the
    /// client uses is skipped.
    pub(crate) fn next_event(&mut self) -> io::Result<Option<Event>> {
        let mut event = Event::default();
        let mut has_data = false;
        let mut fields = false;
        loop {
            self.line.clear();
            let read = self
                .reader
                .by_ref()
                .take(MAX_EVENT as u64 + 1)
                .read_line(&mut self.line)?;
            if read == 0 {
                // A last event without its blank line is incomplete and dropped, as the
                // format asks.
                return Ok(None);
            }
            let line = self.line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                if fields {
                    return Ok(Some(event));
                }
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (name, value) = match line.split_once(':') {
                Some((name, value)) => (name, value.strip_prefix(' ').unwrap_or(value)),
                None => (line, ""),
            };
            match name {
                "data" => {
                    if has_data {
                        event.data.push('\n');
                    }
                    event.data.push_str(value);
                    has_data = true;
                    fields = true;
                    if event.data.len() > MAX_EVENT {
                        return Err(io::Error::other("an event is too large"));
                    }
                }
                // An ID with a NUL is ignored, as the format asks.
                "id" if !value.contains('\0') => {
                    event.id = Some(value.to_owned());
                    fields = true;
                }
                "retry" => {
                    if let Ok(millis) = value.parse::<u64>() {
                        event.retry = Some(Duration::from_millis(millis));
                        fields = true;
                    }
                }
                _ => {}
            }
        }
    }
}

/// Where a POST's answer is.
enum Reply {
    /// Nothing to read: the server accepted a notification or response (202).
    Accepted,
    /// Messages in a JSON body.
    Json(Vec<Message>),
    /// An event stream.
    Stream(ureq::Body),
}

/// What the channel's threads share.
struct Shared {
    /// For exchanges, bounded by the request timeout.
    agent: ureq::Agent,
    /// For the server's own stream and resumed ones, which stay open.
    stream_agent: ureq::Agent,
    url: String,
    headers: BTreeMap<String, String>,
    session: Mutex<Session>,
    /// Requests waiting for their response, by ID.
    pending: Mutex<HashMap<u64, Sender<Result<Value, McpError>>>>,
    on_notification: Option<NotificationListener>,
    closed: AtomicBool,
    /// Whether the server's own stream is open or being opened.
    listening: AtomicBool,
    /// The last event ID of the server's own stream, to resume it.
    listen_event: Mutex<Option<String>>,
}

impl Shared {
    fn with_headers<B>(&self, mut request: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        let session = lock(&self.session);
        if let Some(id) = &session.id {
            request = request.header("Mcp-Session-Id", id);
        }
        if let Some(version) = &session.version {
            request = request.header("MCP-Protocol-Version", version);
        }
        request
    }

    fn post_request(&self) -> ureq::RequestBuilder<ureq::typestate::WithBody> {
        self.with_headers(
            self.agent
                .post(&self.url)
                .header("Content-Type", "application/json")
                .header("Accept", "application/json, text/event-stream"),
        )
    }

    /// A GET for a stream, resuming after `last_event` when given.
    fn get_stream(
        &self,
        last_event: Option<&str>,
    ) -> Result<ureq::http::Response<ureq::Body>, McpError> {
        let mut request = self
            .stream_agent
            .get(&self.url)
            .header("Accept", "text/event-stream");
        if let Some(id) = last_event {
            request = request.header("Last-Event-ID", id);
        }
        self.with_headers(request)
            .call()
            .map_err(|error| McpError::Transport(format!("Could not reach the server: {error}")))
    }

    /// Takes a response's session ID and tells what it holds; a status that is not a
    /// success is the error to report.
    fn reply(
        &self,
        response: ureq::http::Response<ureq::Body>,
        sent_session: bool,
    ) -> Result<Reply, McpError> {
        let status = response.status().as_u16();
        if let Some(id) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
        {
            lock(&self.session).id = Some(id.to_owned());
        }
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut body = response.into_body();
        if status == 404 && sent_session {
            let mut session = lock(&self.session);
            session.id = None;
            session.expired = true;
            return Err(McpError::Transport(
                "The server ended the session (404)".into(),
            ));
        }
        if !(200..300).contains(&status) {
            let text = body
                .with_config()
                .limit(64 * 1024)
                .read_to_string()
                .unwrap_or_default();
            return Err(status_error(status, &text));
        }
        if status == 202 {
            return Ok(Reply::Accepted);
        }
        if content_type.starts_with("text/event-stream") {
            return Ok(Reply::Stream(body));
        }
        let text = body
            .with_config()
            .limit(MAX_BODY)
            .read_to_string()
            .map_err(|error| McpError::Transport(error.to_string()))?;
        if text.trim().is_empty() {
            return Ok(Reply::Accepted);
        }
        let value: Value = serde_json::from_str(&text)
            .map_err(|_| McpError::Transport("The server's answer is not JSON".into()))?;
        let messages = match value {
            Value::Array(items) => items,
            other => vec![other],
        };
        Ok(Reply::Json(
            messages
                .into_iter()
                .filter_map(|value| serde_json::from_value::<Message>(value).ok())
                .collect(),
        ))
    }

    /// Sends a message that has no response (a notification, or a response to the server).
    fn send(&self, message: &Value) -> Result<(), McpError> {
        let sent_session = lock(&self.session).id.is_some();
        let response = self
            .post_request()
            .send(message.to_string().as_bytes())
            .map_err(|error| McpError::Transport(format!("Could not reach the server: {error}")))?;
        self.reply(response, sent_session).map(|_| ())
    }

    /// Hands a message from the server to whoever waits for it.
    fn dispatch(&self, message: Message) {
        if message.is_response() {
            let Some(id) = message.number() else {
                return;
            };
            if let Some(sender) = lock(&self.pending).remove(&id) {
                let _ = sender.send(match message.error {
                    Some(error) => Err(McpError::Rpc(error)),
                    None => Ok(message.result.unwrap_or(Value::Null)),
                });
            }
            return;
        }
        let Some(method) = message.method else {
            return;
        };
        match message.id {
            // A request of the server's: only `ping` is answered; the client offers no
            // capabilities (sampling, roots, elicitation).
            Some(id) => {
                let reply = if method == "ping" {
                    jsonrpc::result(id, json!({}))
                } else {
                    jsonrpc::error(id, &RpcError::new(METHOD_NOT_FOUND, "Not supported"))
                };
                if let Err(error) = self.send(&reply) {
                    log::debug!("could not answer the MCP server's {method}: {error}");
                }
            }
            None => {
                if let Some(listener) = &self.on_notification {
                    listener(&method);
                }
            }
        }
    }

    /// Ends waiting request `id` with `error`, unless it was answered.
    fn fail(&self, id: u64, error: McpError) {
        if let Some(sender) = lock(&self.pending).remove(&id) {
            let _ = sender.send(Err(error));
        }
    }

    fn answered(&self, id: u64) -> bool {
        !lock(&self.pending).contains_key(&id)
    }

    /// Reads `stream` until request `id` is answered, resuming it when it breaks.
    fn read_until_answered(&self, id: u64, stream: ureq::Body) {
        let mut reader = EventReader::new(stream.into_reader());
        let mut last_event: Option<String> = None;
        let mut retry = DEFAULT_RETRY;
        let mut tries = 0;
        loop {
            match reader.next_event() {
                Ok(Some(event)) => {
                    if let Some(event_id) = event.id {
                        last_event = Some(event_id);
                    }
                    if let Some(wait) = event.retry {
                        retry = wait.min(MAX_RETRY);
                    }
                    if !event.data.is_empty() {
                        tries = 0;
                        self.dispatch_data(&event.data);
                        if self.answered(id) {
                            // The server closes the stream after the response; reading
                            // stops here either way.
                            return;
                        }
                    }
                }
                Ok(None) | Err(_) => {
                    if self.answered(id) || self.closed.load(Ordering::Relaxed) {
                        return;
                    }
                    let Some(resume) = last_event.clone() else {
                        return self.fail(
                            id,
                            McpError::Transport(
                                "The server ended the stream without an answer".into(),
                            ),
                        );
                    };
                    tries += 1;
                    if tries > RESUME_TRIES {
                        return self.fail(
                            id,
                            McpError::Transport("The stream broke and could not be resumed".into()),
                        );
                    }
                    std::thread::sleep(retry);
                    if self.answered(id) {
                        return;
                    }
                    match self.resume(&resume) {
                        Ok(body) => reader = EventReader::new(body.into_reader()),
                        Err(error) => {
                            log::debug!("could not resume the MCP stream: {error}");
                        }
                    }
                }
            }
        }
    }

    /// A GET that replays a stream after event `last_event`.
    fn resume(&self, last_event: &str) -> Result<ureq::Body, McpError> {
        let sent_session = lock(&self.session).id.is_some();
        let response = self.get_stream(Some(last_event))?;
        match self.reply(response, sent_session)? {
            Reply::Stream(body) => Ok(body),
            Reply::Json(messages) => {
                for message in messages {
                    self.dispatch(message);
                }
                Err(McpError::Transport("The server sent no stream".into()))
            }
            Reply::Accepted => Err(McpError::Transport("The server sent no stream".into())),
        }
    }

    fn dispatch_data(&self, data: &str) {
        match serde_json::from_str::<Value>(data) {
            Ok(Value::Array(items)) => {
                for item in items {
                    if let Ok(message) = serde_json::from_value::<Message>(item) {
                        self.dispatch(message);
                    }
                }
            }
            Ok(value) => {
                if let Ok(message) = serde_json::from_value::<Message>(value) {
                    self.dispatch(message);
                }
            }
            Err(_) => log::debug!("MCP server sent an event that is not JSON-RPC"),
        }
    }
}

/// Keeps the server's own stream open while the channel lives.
fn listen(shared: &Weak<Shared>) {
    let mut failures = 0;
    let mut retry = DEFAULT_RETRY;
    loop {
        let Some(channel) = shared.upgrade() else {
            return;
        };
        if channel.closed.load(Ordering::Relaxed) {
            channel.listening.store(false, Ordering::Relaxed);
            return;
        }
        let last_event = lock(&channel.listen_event).clone();
        let sent_session = lock(&channel.session).id.is_some();
        let opened = channel
            .get_stream(last_event.as_deref())
            .and_then(|response| {
                let status = response.status().as_u16();
                // The server offers no stream of its own, or the session is gone: the
                // next request starts a new one, and the stream with it.
                if status == 405 || (status == 404 && sent_session) {
                    return Ok(None);
                }
                channel.reply(response, sent_session).map(Some)
            });
        let body = match opened {
            Ok(Some(Reply::Stream(body))) => body,
            Ok(Some(Reply::Json(messages))) => {
                for message in messages {
                    channel.dispatch(message);
                }
                channel.listening.store(false, Ordering::Relaxed);
                return;
            }
            Ok(None | Some(Reply::Accepted)) => {
                channel.listening.store(false, Ordering::Relaxed);
                return;
            }
            Err(error) => {
                failures += 1;
                log::debug!("the MCP server's stream did not open: {error}");
                if failures >= LISTEN_TRIES {
                    channel.listening.store(false, Ordering::Relaxed);
                    return;
                }
                let wait = (retry * 2u32.pow(failures.min(5))).min(MAX_RETRY);
                drop(channel);
                std::thread::sleep(wait);
                continue;
            }
        };
        drop(channel);
        let mut reader = EventReader::new(body.into_reader());
        loop {
            let event = reader.next_event();
            let Some(channel) = shared.upgrade() else {
                return;
            };
            if channel.closed.load(Ordering::Relaxed) {
                channel.listening.store(false, Ordering::Relaxed);
                return;
            }
            match event {
                Ok(Some(event)) => {
                    failures = 0;
                    if let Some(id) = event.id {
                        *lock(&channel.listen_event) = Some(id);
                    }
                    if let Some(wait) = event.retry {
                        retry = wait.min(MAX_RETRY);
                    }
                    if !event.data.is_empty() {
                        channel.dispatch_data(&event.data);
                    }
                }
                // The stream ended or broke (or sat idle too long): open it again.
                Ok(None) | Err(_) => break,
            }
        }
        std::thread::sleep(retry);
    }
}

pub(crate) struct HttpChannel {
    shared: Arc<Shared>,
}

impl HttpChannel {
    pub(crate) fn new(
        url: &str,
        headers: &BTreeMap<String, String>,
        timeout: Duration,
        on_notification: Option<NotificationListener>,
    ) -> Self {
        let local = crate::config::is_local(url);
        Self {
            shared: Arc::new(Shared {
                agent: agent(Some(timeout), local),
                stream_agent: agent(None, local),
                url: url.to_owned(),
                headers: headers.clone(),
                session: Mutex::default(),
                pending: Mutex::default(),
                on_notification,
                closed: AtomicBool::new(false),
                listening: AtomicBool::new(false),
                listen_event: Mutex::default(),
            }),
        }
    }
}

fn status_error(status: u16, body: &str) -> McpError {
    let detail = body.trim();
    let detail = if detail.is_empty() || detail.len() > 300 {
        String::new()
    } else {
        format!(": {detail}")
    };
    McpError::Transport(match status {
        401 | 403 => format!("The server refused the request ({status}){detail}"),
        404 => format!("No MCP server at this URL (404){detail}"),
        _ => format!("The server answered {status}{detail}"),
    })
}

impl Channel for HttpChannel {
    fn request(&self, id: u64, message: &Value, wait: &Wait<'_>) -> Result<Value, McpError> {
        let (sender, receiver) = mpsc::channel();
        lock(&self.shared.pending).insert(id, sender);
        let request = self.shared.post_request();
        let sent_session = lock(&self.shared.session).id.is_some();
        let body = message.to_string();
        let shared = Arc::clone(&self.shared);
        // The exchange runs on its own thread so that the caller can give up while it waits.
        let spawned = std::thread::Builder::new()
            .name("mcp-http".into())
            .spawn(move || {
                let reply = request
                    .send(body.as_bytes())
                    .map_err(|error| {
                        McpError::Transport(format!("Could not reach the server: {error}"))
                    })
                    .and_then(|response| shared.reply(response, sent_session));
                match reply {
                    Err(error) => shared.fail(id, error),
                    Ok(Reply::Json(messages)) => {
                        for message in messages {
                            shared.dispatch(message);
                        }
                        shared.fail(id, McpError::Transport("The server did not answer".into()));
                    }
                    Ok(Reply::Stream(stream)) => shared.read_until_answered(id, stream),
                    // The answer comes on the server's own stream, when it has one.
                    Ok(Reply::Accepted) => {
                        if !shared.listening.load(Ordering::Relaxed) {
                            shared
                                .fail(id, McpError::Transport("The server did not answer".into()));
                        }
                    }
                }
            });
        if let Err(error) = spawned {
            lock(&self.shared.pending).remove(&id);
            return Err(McpError::Transport(error.to_string()));
        }
        let deadline = Instant::now() + wait.timeout;
        let gave_up = loop {
            match receiver.recv_timeout(POLL) {
                Ok(answer) => return answer,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(McpError::Transport("The request failed".into()));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if (wait.cancelled)() {
                break McpError::Cancelled;
            }
            if Instant::now() >= deadline {
                break McpError::Timeout;
            }
        };
        lock(&self.shared.pending).remove(&id);
        Err(gave_up)
    }

    fn notify(&self, message: &Value) -> Result<(), McpError> {
        self.shared.send(message)
    }

    fn set_version(&self, version: &str) {
        lock(&self.shared.session).version = Some(version.to_owned());
    }

    fn ready(&self) {
        if self.shared.closed.load(Ordering::Relaxed)
            || self.shared.listening.swap(true, Ordering::Relaxed)
        {
            return;
        }
        let shared = Arc::downgrade(&self.shared);
        if let Err(error) = std::thread::Builder::new()
            .name("mcp-http-listen".into())
            .spawn(move || listen(&shared))
        {
            log::debug!("could not open the MCP server's stream: {error}");
            self.shared.listening.store(false, Ordering::Relaxed);
        }
    }

    fn take_expired(&self) -> bool {
        std::mem::take(&mut lock(&self.shared.session).expired)
    }

    fn close(&self) {
        self.shared.closed.store(true, Ordering::Relaxed);
        let id = lock(&self.shared.session).id.take();
        if let Some(id) = id {
            let mut request = self.shared.agent.delete(&self.shared.url);
            for (name, value) in &self.shared.headers {
                request = request.header(name, value);
            }
            request = request.header("Mcp-Session-Id", &id);
            if let Some(version) = &lock(&self.shared.session).version {
                request = request.header("MCP-Protocol-Version", version);
            }
            // A 405 means the server does not let clients end sessions; nothing to do.
            let _ = request.call();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(text: &str) -> Vec<Event> {
        let mut reader = EventReader::new(text.as_bytes());
        let mut events = Vec::new();
        while let Some(event) = reader.next_event().expect("readable") {
            events.push(event);
        }
        events
    }

    #[test]
    fn streams_are_read_event_by_event() {
        let read = events(
            ": a comment\r\nid: 1\r\ndata:\r\n\r\n\
             event: message\nretry: 2500\ndata: {\"a\":\ndata:  1}\n\n\
             id: 2\ndata: {}\n\n\
             data: cut off",
        );
        assert_eq!(
            read,
            [
                Event {
                    id: Some("1".into()),
                    data: String::new(),
                    retry: None
                },
                Event {
                    id: None,
                    data: "{\"a\":\n 1}".into(),
                    retry: Some(Duration::from_millis(2500))
                },
                Event {
                    id: Some("2".into()),
                    data: "{}".into(),
                    retry: None
                },
            ]
        );
        assert!(events("event: only a name\n\n").is_empty());
    }
}
