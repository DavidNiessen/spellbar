//! The Streamable HTTP transport: each message is a POST to the server's endpoint, answered
//! with JSON or a short event stream that carries the response.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{Channel, McpError, Wait};
use crate::jsonrpc::Message;

/// How often a waiting request looks whether it was cancelled.
const POLL: Duration = Duration::from_millis(50);
/// The largest answer read, in bytes.
const MAX_BODY: u64 = 16 * 1024 * 1024;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An HTTP agent with the app's TLS set-up that hands every status back.
#[expect(
    deprecated,
    reason = "ring is the TLS provider the app ships; it lacks only post-quantum key exchange"
)]
pub(crate) fn agent(timeout: Duration, local: bool) -> ureq::Agent {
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
    config
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(timeout))
        .user_agent(concat!("Spellbar/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}

#[derive(Default)]
struct Session {
    id: Option<String>,
    version: Option<String>,
}

pub(crate) struct HttpChannel {
    agent: ureq::Agent,
    url: String,
    headers: BTreeMap<String, String>,
    session: Arc<Mutex<Session>>,
}

impl HttpChannel {
    pub(crate) fn new(url: &str, headers: &BTreeMap<String, String>, timeout: Duration) -> Self {
        Self {
            agent: agent(timeout, crate::config::is_local(url)),
            url: url.to_owned(),
            headers: headers.clone(),
            session: Arc::default(),
        }
    }

    fn post(&self) -> ureq::RequestBuilder<ureq::typestate::WithBody> {
        let mut request = self
            .agent
            .post(&self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream");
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
        404 => format!("No MCP server at this URL, or its session ended (404){detail}"),
        _ => format!("The server answered {status}{detail}"),
    })
}

/// Reads the answer to request `id` from a response body: one JSON message, a batch, or an
/// event stream whose `data` carries it.
fn read_answer(id: u64, event_stream: bool, body: impl Read) -> Result<Value, McpError> {
    let find = |message: Message| -> Option<Result<Value, McpError>> {
        (message.is_response() && message.number() == Some(id)).then(|| match message.error {
            Some(error) => Err(McpError::Rpc(error)),
            None => Ok(message.result.unwrap_or(Value::Null)),
        })
    };
    let mut reader = BufReader::new(body.take(MAX_BODY));
    if !event_stream {
        let mut text = String::new();
        reader
            .read_to_string(&mut text)
            .map_err(|error| McpError::Transport(error.to_string()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|_| McpError::Transport("The server's answer is not JSON".into()))?;
        let messages = match value {
            Value::Array(items) => items,
            other => vec![other],
        };
        return messages
            .into_iter()
            .filter_map(|value| serde_json::from_value::<Message>(value).ok())
            .find_map(find)
            .unwrap_or_else(|| Err(McpError::Transport("The server did not answer".into())));
    }
    let mut data = String::new();
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader
            .read_line(&mut line)
            .map_err(|error| McpError::Transport(error.to_string()))?;
        let text = line.trim_end_matches(['\r', '\n']);
        if read == 0 || text.is_empty() {
            if !data.is_empty() {
                if let Some(answer) = serde_json::from_str::<Message>(&data).ok().and_then(find) {
                    return answer;
                }
                data.clear();
            }
            if read == 0 {
                return Err(McpError::Transport(
                    "The server ended the stream without an answer".into(),
                ));
            }
        } else if let Some(rest) = text.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
        }
    }
}

impl Channel for HttpChannel {
    fn request(&self, id: u64, message: &Value, wait: &Wait<'_>) -> Result<Value, McpError> {
        let request = self.post();
        let body = message.to_string();
        let session = Arc::clone(&self.session);
        let (sender, receiver) = mpsc::channel();
        // The request runs on its own thread so that the caller can give up while it waits.
        std::thread::Builder::new()
            .name("mcp-http".into())
            .spawn(move || {
                let answer = request
                    .send(body.as_bytes())
                    .map_err(|error| {
                        McpError::Transport(format!("Could not reach the server: {error}"))
                    })
                    .and_then(|response| {
                        let status = response.status().as_u16();
                        if let Some(id) = response
                            .headers()
                            .get("mcp-session-id")
                            .and_then(|value| value.to_str().ok())
                        {
                            lock(&session).id = Some(id.to_owned());
                        }
                        let event_stream = response
                            .headers()
                            .get("content-type")
                            .and_then(|value| value.to_str().ok())
                            .is_some_and(|value| value.starts_with("text/event-stream"));
                        let mut body = response.into_body();
                        if !(200..300).contains(&status) {
                            let text = body.read_to_string().unwrap_or_default();
                            return Err(status_error(status, &text));
                        }
                        read_answer(id, event_stream, body.as_reader())
                    });
                let _ = sender.send(answer);
            })
            .map_err(|error| McpError::Transport(error.to_string()))?;
        let deadline = Instant::now() + wait.timeout;
        loop {
            match receiver.recv_timeout(POLL) {
                Ok(answer) => return answer,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(McpError::Transport("The request failed".into()));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if (wait.cancelled)() {
                return Err(McpError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(McpError::Timeout);
            }
        }
    }

    fn notify(&self, message: &Value) -> Result<(), McpError> {
        let response = self
            .post()
            .send(message.to_string().as_bytes())
            .map_err(|error| McpError::Transport(format!("Could not reach the server: {error}")))?;
        let status = response.status().as_u16();
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(status_error(status, ""))
        }
    }

    fn set_version(&self, version: &str) {
        lock(&self.session).version = Some(version.to_owned());
    }

    fn close(&self) {
        let id = lock(&self.session).id.take();
        if let Some(id) = id {
            let mut request = self.agent.delete(&self.url).header("Mcp-Session-Id", &id);
            for (name, value) in &self.headers {
                request = request.header(name, value);
            }
            let _ = request.call();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_come_as_json_or_in_an_event_stream() {
        let json = br#"{"jsonrpc":"2.0","id":3,"result":{"ok":true}}"#;
        assert_eq!(
            read_answer(3, false, &json[..]).expect("answer"),
            serde_json::json!({ "ok": true })
        );
        let stream = b"event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\n\
            id: 1\ndata: {\"jsonrpc\":\"2.0\",\"id\":4,\r\ndata: \"error\":{\"code\":-32602,\"message\":\"bad\"}}\n\n";
        let error = read_answer(4, true, &stream[..]).expect_err("an error");
        assert!(matches!(error, McpError::Rpc(error) if error.message == "bad"));
        assert!(read_answer(5, true, &b"data: {}\n\n"[..]).is_err());
    }
}
