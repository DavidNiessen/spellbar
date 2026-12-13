//! Things that keep sending to a plugin after the call that started them returned: WebSocket
//! connections (`WebSocket` in `@spellbar/api`) and streamed AI answers. The plugin reads
//! what arrived by calling again (`websocket.receive`, `ai.next`); each such call waits a
//! while for something to arrive, on a thread of its own, so the plugin's runtime never blocks.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};
use spellbar_plugin::PluginId;
use tungstenite::client::IntoClientRequest;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tungstenite::{Message, WebSocket};

use super::lock;

/// The longest a read call waits for something to arrive.
pub(super) const LONGEST_WAIT: Duration = Duration::from_secs(20);

/// Events kept for a plugin that has not read them; more closes the stream.
const MAX_QUEUED: usize = 1024;

/// Open WebSocket connections per plugin.
pub(super) const MAX_SOCKETS: usize = 8;

/// The largest message a socket sends or receives.
const MAX_MESSAGE: usize = 1 << 20;

/// How long connecting and the opening handshake may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// How often a socket's thread looks for messages to send while none arrive.
const POLL: Duration = Duration::from_millis(25);

/// Events waiting for a plugin to read them.
#[derive(Debug, Default)]
pub(super) struct Inbox {
    state: Mutex<InboxState>,
    ready: Condvar,
}

#[derive(Debug, Default)]
struct InboxState {
    events: VecDeque<Value>,
    /// Nothing more will arrive.
    closed: bool,
}

/// What a read found.
#[derive(Debug, PartialEq)]
pub(super) struct Taken {
    /// The events, oldest first.
    pub events: Vec<Value>,
    /// Nothing more will arrive: the plugin stops reading.
    pub closed: bool,
}

impl Inbox {
    /// Adds an event; `false` when the plugin has fallen too far behind and the stream
    /// should end.
    pub fn push(&self, event: Value) -> bool {
        let mut state = lock(&self.state);
        if state.closed {
            return true;
        }
        if state.events.len() >= MAX_QUEUED {
            return false;
        }
        state.events.push_back(event);
        self.ready.notify_all();
        true
    }

    /// Adds a last event and ends the stream.
    pub fn close(&self, last: Option<Value>) {
        let mut state = lock(&self.state);
        if state.closed {
            return;
        }
        state.events.extend(last);
        state.closed = true;
        self.ready.notify_all();
    }

    /// Everything that arrived, waiting up to `wait` for the first event.
    pub fn take(&self, wait: Duration) -> Taken {
        let deadline = Instant::now() + wait;
        let mut state = lock(&self.state);
        while state.events.is_empty() && !state.closed {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self
                .ready
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        Taken {
            events: state.events.drain(..).collect(),
            closed: state.closed,
        }
    }
}

/// What the plugin asked an open socket to do.
#[derive(Debug)]
enum Outgoing {
    Text(String),
    Binary(Vec<u8>),
    Close(u16, String),
}

/// One open connection.
#[derive(Debug)]
struct Socket {
    plugin: PluginId,
    outgoing: Mutex<Sender<Outgoing>>,
    inbox: Arc<Inbox>,
}

/// A connected socket's transport: plain TCP, or TLS over it.
enum Stream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(stream) => stream,
            Self::Tls(stream) => &stream.sock,
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Tls(stream) => stream.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buf),
            Self::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Tls(stream) => stream.flush(),
        }
    }
}

/// A `ws:` or `wss:` URL taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SocketUrl {
    pub secure: bool,
    pub host: String,
    pub port: Option<u16>,
}

/// The scheme, host and port of a WebSocket URL; `None` for anything else.
pub(super) fn socket_url(url: &str) -> Option<SocketUrl> {
    let lower = url.to_ascii_lowercase();
    let (secure, web) = match lower.strip_prefix("wss://") {
        Some(rest) => (true, format!("https://{rest}")),
        None => (false, format!("http://{}", lower.strip_prefix("ws://")?)),
    };
    let (host, port) = super::api::url_host(&web)?;
    Some(SocketUrl { secure, host, port })
}

/// The TLS settings sockets use: the system's certificate verifier, like `fetch`.
fn tls_config() -> Result<Arc<rustls::ClientConfig>, String> {
    static CONFIG: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            use rustls_platform_verifier::BuilderVerifierExt as _;
            #[allow(
                deprecated,
                reason = "the provider `fetch` uses too; the app builds no other"
            )]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|error| error.to_string())?
                .with_platform_verifier()
                .map(|builder| Arc::new(builder.with_no_client_auth()))
                .map_err(|error| error.to_string())
        })
        .clone()
}

/// Opens the TCP connection, with TLS for `wss:`.
fn open_stream(target: &SocketUrl) -> Result<Stream, String> {
    let port = target.port.unwrap_or(if target.secure { 443 } else { 80 });
    let host = target.host.trim_start_matches('[').trim_end_matches(']');
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(|error| format!("cannot find {host}: {error}"))?;
    let mut last = format!("cannot find {host}");
    let tcp = addresses
        .into_iter()
        .find_map(
            |address| match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
                Ok(stream) => Some(stream),
                Err(error) => {
                    last = format!("cannot connect to {host}: {error}");
                    None
                }
            },
        )
        .ok_or(last)?;
    let _ = tcp.set_nodelay(true);
    tcp.set_read_timeout(Some(CONNECT_TIMEOUT))
        .and_then(|()| tcp.set_write_timeout(Some(CONNECT_TIMEOUT)))
        .map_err(|error| error.to_string())?;
    if !target.secure {
        return Ok(Stream::Plain(tcp));
    }
    let name = rustls::pki_types::ServerName::try_from(host.to_owned())
        .map_err(|error| format!("{host} is not a server name: {error}"))?;
    let connection = rustls::ClientConnection::new(tls_config()?, name)
        .map_err(|error| format!("cannot start TLS: {error}"))?;
    Ok(Stream::Tls(Box::new(rustls::StreamOwned::new(
        connection, tcp,
    ))))
}

/// The plugins' open WebSocket connections.
#[derive(Debug, Default)]
pub(super) struct Sockets {
    next: AtomicU64,
    open: Mutex<HashMap<u64, Arc<Socket>>>,
}

/// What [`Sockets::connect`] answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Connected {
    pub id: u64,
    /// The subprotocol the server chose.
    pub protocol: Option<String>,
}

impl Sockets {
    /// How many sockets `plugin` has open.
    pub fn count(&self, plugin: &PluginId) -> usize {
        lock(&self.open)
            .values()
            .filter(|socket| &socket.plugin == plugin)
            .count()
    }

    /// Connects to `url` (already allowed) for `plugin`, asking for `protocols`, and starts
    /// reading from it.
    pub fn connect(
        &self,
        plugin: &PluginId,
        url: &str,
        target: &SocketUrl,
        protocols: &[String],
    ) -> Result<Connected, String> {
        if self.count(plugin) >= MAX_SOCKETS {
            return Err(format!(
                "a plugin can keep {MAX_SOCKETS} WebSocket connections open"
            ));
        }
        let mut request = url
            .into_client_request()
            .map_err(|error| format!("{url:?} is not a WebSocket URL: {error}"))?;
        if !protocols.is_empty() {
            let value = protocols
                .join(", ")
                .parse()
                .map_err(|_| "a protocol name holds characters a header cannot")?;
            request
                .headers_mut()
                .insert("Sec-WebSocket-Protocol", value);
        }
        let stream = open_stream(target)?;
        let mut config = WebSocketConfig::default();
        config.max_message_size = Some(MAX_MESSAGE);
        config.max_frame_size = Some(MAX_MESSAGE);
        let (socket, response) =
            tungstenite::client::client_with_config(request, stream, Some(config)).map_err(
                |error| match error {
                    tungstenite::HandshakeError::Failure(error) => {
                        format!("the WebSocket handshake failed: {error}")
                    }
                    tungstenite::HandshakeError::Interrupted(_) => {
                        "the server did not answer the WebSocket handshake".to_owned()
                    }
                },
            )?;
        let protocol = response
            .headers()
            .get("Sec-WebSocket-Protocol")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        if let Some(chosen) = &protocol
            && !protocols.iter().any(|asked| asked == chosen)
        {
            return Err(format!(
                "the server chose protocol {chosen:?}, which was not asked for"
            ));
        }
        socket
            .get_ref()
            .tcp()
            .set_read_timeout(Some(POLL))
            .map_err(|error| error.to_string())?;
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (sender, receiver) = mpsc::channel();
        let inbox = Arc::new(Inbox::default());
        lock(&self.open).insert(
            id,
            Arc::new(Socket {
                plugin: plugin.clone(),
                outgoing: Mutex::new(sender),
                inbox: Arc::clone(&inbox),
            }),
        );
        let spawned = std::thread::Builder::new()
            .name("plugin websocket".into())
            .spawn(move || run(socket, &receiver, &inbox));
        if let Err(error) = spawned {
            lock(&self.open).remove(&id);
            return Err(format!("cannot start the connection: {error}"));
        }
        Ok(Connected { id, protocol })
    }

    fn socket(&self, plugin: &PluginId, id: u64) -> Result<Arc<Socket>, String> {
        lock(&self.open)
            .get(&id)
            .filter(|socket| &socket.plugin == plugin)
            .cloned()
            .ok_or_else(|| format!("WebSocket {id} is not open"))
    }

    fn send_outgoing(&self, plugin: &PluginId, id: u64, message: Outgoing) -> Result<(), String> {
        let socket = self.socket(plugin, id)?;
        let sent = lock(&socket.outgoing).send(message);
        sent.map_err(|_| format!("WebSocket {id} is closed"))
    }

    /// Sends a text message.
    pub fn send_text(&self, plugin: &PluginId, id: u64, text: String) -> Result<(), String> {
        if text.len() > MAX_MESSAGE {
            return Err(format!("a message can be up to {MAX_MESSAGE} bytes"));
        }
        self.send_outgoing(plugin, id, Outgoing::Text(text))
    }

    /// Sends a binary message.
    pub fn send_binary(&self, plugin: &PluginId, id: u64, bytes: Vec<u8>) -> Result<(), String> {
        if bytes.len() > MAX_MESSAGE {
            return Err(format!("a message can be up to {MAX_MESSAGE} bytes"));
        }
        self.send_outgoing(plugin, id, Outgoing::Binary(bytes))
    }

    /// Starts closing a socket; its `close` event follows. Closing one already closed does
    /// nothing.
    pub fn close(&self, plugin: &PluginId, id: u64, code: u16, reason: String) {
        if let Ok(socket) = self.socket(plugin, id) {
            let _ = lock(&socket.outgoing).send(Outgoing::Close(code, reason));
        }
    }

    /// What arrived on a socket, waiting up to `wait`; a socket that closed and was read to
    /// the end is forgotten.
    pub fn receive(&self, plugin: &PluginId, id: u64, wait: Duration) -> Result<Taken, String> {
        let socket = self.socket(plugin, id)?;
        let taken = socket.inbox.take(wait);
        if taken.closed {
            lock(&self.open).remove(&id);
        }
        Ok(taken)
    }

    /// Closes every socket of `plugin`, whose runtime is gone.
    pub fn close_all(&self, plugin: &PluginId) {
        lock(&self.open).retain(|_, socket| {
            if &socket.plugin == plugin {
                let _ = lock(&socket.outgoing).send(Outgoing::Close(1001, String::new()));
                false
            } else {
                true
            }
        });
    }
}

fn close_event(code: u16, reason: &str, clean: bool) -> Value {
    json!({ "type": "close", "code": code, "reason": reason, "wasClean": clean })
}

/// Reads from `socket` into `inbox` and sends what `outgoing` brings, until either side
/// closes.
fn run(mut socket: WebSocket<Stream>, outgoing: &Receiver<Outgoing>, inbox: &Inbox) {
    let mut close: Option<(u16, String)> = None;
    let mut closing = false;
    loop {
        // What the plugin wants sent.
        loop {
            let sent = match outgoing.try_recv() {
                Ok(Outgoing::Text(text)) => socket.send(Message::text(text)),
                Ok(Outgoing::Binary(bytes)) => socket.send(Message::binary(bytes)),
                Ok(Outgoing::Close(code, reason)) if !closing => {
                    closing = true;
                    socket.close(Some(CloseFrame {
                        code: CloseCode::from(code),
                        reason: reason.into(),
                    }))
                }
                Ok(Outgoing::Close(..)) => Ok(()),
                // Nobody can send any more: the socket was forgotten.
                Err(TryRecvError::Disconnected) if !closing => {
                    closing = true;
                    socket.close(None)
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            };
            if let Err(error) = sent {
                if !is_idle(&error) {
                    inbox.push(json!({ "type": "error", "message": error.to_string() }));
                    inbox.close(Some(close_event(1006, "", false)));
                    return;
                }
                break;
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                if !inbox.push(json!({ "type": "message", "text": text.as_str() })) {
                    overflow(&mut socket, inbox);
                    return;
                }
            }
            Ok(Message::Binary(bytes)) => {
                let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
                if !inbox.push(json!({ "type": "message", "binary": data })) {
                    overflow(&mut socket, inbox);
                    return;
                }
            }
            Ok(Message::Close(frame)) => {
                close = Some(frame.map_or((1005, String::new()), |frame| {
                    (u16::from(frame.code), frame.reason.as_str().to_owned())
                }));
            }
            Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => {}
            Err(error) if is_idle(&error) => {
                // Answers to pings wait in the socket's buffer.
                let _ = socket.flush();
            }
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                let (code, reason) = close.unwrap_or((1005, String::new()));
                inbox.close(Some(close_event(code, &reason, true)));
                return;
            }
            Err(error) => {
                inbox.push(json!({ "type": "error", "message": error.to_string() }));
                inbox.close(Some(close_event(1006, "", false)));
                return;
            }
        }
    }
}

/// A read or write that found nothing to do in time.
fn is_idle(error: &tungstenite::Error) -> bool {
    matches!(
        error,
        tungstenite::Error::Io(error)
            if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
    )
}

/// The plugin stopped reading: the connection ends.
fn overflow(socket: &mut WebSocket<Stream>, inbox: &Inbox) {
    let _ = socket.close(Some(CloseFrame {
        code: CloseCode::Policy,
        reason: "the plugin stopped reading".into(),
    }));
    let _ = socket.flush();
    inbox.close(Some(close_event(
        1008,
        "more messages arrived than the plugin read",
        false,
    )));
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    fn plugin() -> PluginId {
        PluginId::parse("com.example.sockets").expect("an ID")
    }

    /// A server that answers every text message with it in capitals, and closes when it
    /// receives "bye".
    fn echo_server() -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            let callback =
                |request: &tungstenite::handshake::server::Request,
                 mut response: tungstenite::handshake::server::Response| {
                    if request.headers().get("Sec-WebSocket-Protocol").is_some() {
                        response
                            .headers_mut()
                            .insert("Sec-WebSocket-Protocol", "chat".parse().expect("header"));
                    }
                    Ok(response)
                };
            let mut socket = tungstenite::accept_hdr(stream, callback).expect("handshake");
            loop {
                match socket.read() {
                    Ok(Message::Text(text)) if text.as_str() == "bye" => {
                        socket
                            .close(Some(CloseFrame {
                                code: CloseCode::Normal,
                                reason: "see you".into(),
                            }))
                            .expect("close");
                    }
                    Ok(Message::Text(text)) => socket
                        .send(Message::text(text.as_str().to_uppercase()))
                        .expect("send"),
                    Ok(Message::Binary(bytes)) => {
                        socket.send(Message::binary(bytes)).expect("send");
                    }
                    Ok(_) => {}
                    Err(_) => return,
                }
            }
        });
        (format!("ws://{address}/chat"), server)
    }

    fn receive_all(sockets: &Sockets, id: u64, until: usize) -> Vec<Value> {
        let mut events = Vec::new();
        while events.len() < until {
            let taken = sockets
                .receive(&plugin(), id, Duration::from_secs(5))
                .expect("receive");
            assert!(!taken.events.is_empty(), "something arrives in time");
            events.extend(taken.events);
        }
        events
    }

    #[test]
    fn talks_to_a_server_and_hears_it_close() {
        let (url, server) = echo_server();
        let sockets = Sockets::default();
        let target = socket_url(&url).expect("a socket URL");
        assert!(!target.secure);
        let connected = sockets
            .connect(&plugin(), &url, &target, &["chat".to_owned()])
            .expect("connect");
        assert_eq!(connected.protocol.as_deref(), Some("chat"));
        assert_eq!(sockets.count(&plugin()), 1);

        sockets
            .send_text(&plugin(), connected.id, "hello".into())
            .expect("send");
        sockets
            .send_binary(&plugin(), connected.id, vec![1, 2, 3])
            .expect("send");
        let events = receive_all(&sockets, connected.id, 2);
        assert_eq!(events[0], json!({ "type": "message", "text": "HELLO" }));
        assert_eq!(events[1], json!({ "type": "message", "binary": "AQID" }));

        sockets
            .send_text(&plugin(), connected.id, "bye".into())
            .expect("send");
        let events = receive_all(&sockets, connected.id, 1);
        assert_eq!(
            events[0],
            json!({ "type": "close", "code": 1000, "reason": "see you", "wasClean": true })
        );
        // Read to the end, the socket is gone.
        assert_eq!(sockets.count(&plugin()), 0);
        assert!(
            sockets
                .send_text(&plugin(), connected.id, "x".into())
                .is_err()
        );
        server.join().expect("server");
    }

    #[test]
    fn closing_from_the_plugin_and_other_plugins_cannot_touch_it() {
        let (url, server) = echo_server();
        let sockets = Sockets::default();
        let target = socket_url(&url).expect("a socket URL");
        let connected = sockets
            .connect(&plugin(), &url, &target, &[])
            .expect("connect");
        assert_eq!(connected.protocol, None);
        let other = PluginId::parse("com.example.other").expect("an ID");
        assert!(sockets.send_text(&other, connected.id, "x".into()).is_err());
        assert!(
            sockets
                .receive(&other, connected.id, Duration::ZERO)
                .is_err()
        );

        sockets.close(&plugin(), connected.id, 1000, "done".into());
        let events = receive_all(&sockets, connected.id, 1);
        assert_eq!(events[0]["type"], "close");
        assert_eq!(events[0]["code"], 1000);
        server.join().expect("server");
    }

    #[test]
    fn reads_socket_urls() {
        assert_eq!(
            socket_url("wss://Echo.Example.com:8443/path?q=1"),
            Some(SocketUrl {
                secure: true,
                host: "echo.example.com".into(),
                port: Some(8443),
            })
        );
        assert_eq!(
            socket_url("ws://localhost/x").map(|url| url.secure),
            Some(false)
        );
        assert_eq!(socket_url("https://example.com"), None);
        assert_eq!(socket_url("wss://"), None);
    }

    #[test]
    fn an_inbox_waits_and_ends() {
        let inbox = Inbox::default();
        assert_eq!(
            inbox.take(Duration::from_millis(10)),
            Taken {
                events: Vec::new(),
                closed: false,
            }
        );
        assert!(inbox.push(json!(1)));
        inbox.close(Some(json!(2)));
        assert_eq!(
            inbox.take(Duration::from_secs(5)),
            Taken {
                events: vec![json!(1), json!(2)],
                closed: true,
            }
        );
        let full = Inbox::default();
        for index in 0..MAX_QUEUED {
            assert!(full.push(json!(index)));
        }
        assert!(!full.push(json!("one too many")));
    }
}
