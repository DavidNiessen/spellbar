//! A client for one MCP server: connect, list its tools and call them.

mod http;
mod stdio;

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::config::{ServerConfig, Transport};
use crate::jsonrpc::{self, METHOD_NOT_FOUND, RpcError};
use crate::{PROTOCOL_VERSION, STATELESS_VERSION, SUPPORTED_VERSIONS};

/// Why a request failed.
#[derive(Debug, Clone, PartialEq)]
pub enum McpError {
    /// The server answered with an error.
    Rpc(RpcError),
    /// The server could not be reached or answered something that is not MCP.
    Transport(String),
    /// No answer in time.
    Timeout,
    /// The caller gave up.
    Cancelled,
}

impl fmt::Display for McpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rpc(error) => write!(f, "{} ({})", error.message, error.code),
            Self::Transport(message) => f.write_str(message),
            Self::Timeout => f.write_str("The server did not answer in time"),
            Self::Cancelled => f.write_str("Cancelled"),
        }
    }
}

impl std::error::Error for McpError {}

/// Called with the method of each notification the server sends, such as
/// `notifications/tools/list_changed`.
pub type NotificationListener = Arc<dyn Fn(&str) + Send + Sync>;

/// How to connect.
#[derive(Clone)]
pub struct ConnectOptions {
    /// The client's name and version in `initialize`.
    pub client_name: String,
    /// Its version.
    pub client_version: String,
    /// How long one request may take.
    pub timeout: Duration,
    /// Hears the server's notifications: on stdio, and on Streamable HTTP in the streams
    /// that answer requests and in the server's own stream.
    pub on_notification: Option<NotificationListener>,
}

impl fmt::Debug for ConnectOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectOptions")
            .field("client_name", &self.client_name)
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl Default for ConnectOptions {
    fn default() -> Self {
        Self {
            client_name: "spellbar".into(),
            client_version: env!("CARGO_PKG_VERSION").into(),
            timeout: Duration::from_mins(1),
            on_notification: None,
        }
    }
}

/// What a request waits for: its deadline and whether the caller gave up.
pub(crate) struct Wait<'a> {
    pub timeout: Duration,
    pub cancelled: &'a dyn Fn() -> bool,
}

/// One way of exchanging messages with a server.
pub(crate) trait Channel: Send + Sync {
    /// Sends request `id` and waits for its result.
    fn request(&self, id: u64, message: &Value, wait: &Wait<'_>) -> Result<Value, McpError>;
    /// Sends a notification.
    fn notify(&self, message: &Value) -> Result<(), McpError>;
    /// The protocol version agreed on, for transports that send it along.
    fn set_version(&self, _version: &str) {}
    /// The handshake is done: the transport may open what it listens on.
    fn ready(&self) {}
    /// Whether the server ended the session since the last call, so that a new one must
    /// start with `initialize`.
    fn take_expired(&self) -> bool {
        false
    }
    /// Ends the session.
    fn close(&self) {}
}

/// A tool of a server.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteTool {
    /// Its name on the server.
    pub name: String,
    /// Its title for people, if it has one.
    pub title: Option<String>,
    /// What it does.
    pub description: String,
    /// The JSON Schema of its input.
    pub input_schema: Value,
    /// The server says it changes nothing.
    pub read_only: bool,
}

/// What a tool call answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallResult {
    /// Its content as text.
    pub text: String,
    /// The tool reported a failure.
    pub is_error: bool,
}

/// A connection to one server.
pub struct Client {
    channel: Box<dyn Channel>,
    /// What `initialize` sends, also when a new session starts.
    init_params: Value,
    next_id: AtomicU64,
    version: String,
    server_name: String,
    instructions: Option<String>,
    timeout: Duration,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("server", &self.server_name)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

fn never() -> bool {
    false
}

impl Client {
    /// Connects to `config`'s server and agrees on a protocol version.
    ///
    /// # Errors
    ///
    /// When the server cannot be started or reached, or speaks no version this client knows.
    pub fn connect(config: &ServerConfig, options: &ConnectOptions) -> Result<Self, McpError> {
        let channel: Box<dyn Channel> = match &config.transport {
            Transport::Stdio { command, args, env } => Box::new(stdio::StdioChannel::start(
                command,
                args,
                env,
                options.on_notification.clone(),
            )?),
            Transport::Http { url, headers } => {
                if let Some(problem) = config.problem() {
                    return Err(McpError::Transport(problem));
                }
                Box::new(http::HttpChannel::new(
                    url,
                    headers,
                    options.timeout,
                    options.on_notification.clone(),
                ))
            }
        };
        Self::over(channel, options)
    }

    pub(crate) fn over(
        channel: Box<dyn Channel>,
        options: &ConnectOptions,
    ) -> Result<Self, McpError> {
        let mut client = Self {
            channel,
            init_params: json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {
                    "name": options.client_name,
                    "title": "Spellbar",
                    "version": options.client_version,
                },
            }),
            next_id: AtomicU64::new(1),
            version: PROTOCOL_VERSION.into(),
            server_name: String::new(),
            instructions: None,
            timeout: options.timeout,
        };
        match client.initialize() {
            Ok(result) => {
                result["protocolVersion"]
                    .as_str()
                    .unwrap_or_default()
                    .clone_into(&mut client.version);
                result["serverInfo"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .clone_into(&mut client.server_name);
                client.instructions = result["instructions"].as_str().map(str::to_owned);
            }
            // The stateless revision has no handshake.
            Err(McpError::Rpc(error)) if error.code == METHOD_NOT_FOUND => {
                STATELESS_VERSION.clone_into(&mut client.version);
                client.channel.set_version(STATELESS_VERSION);
            }
            Err(error) => {
                client.channel.close();
                return Err(error);
            }
        }
        Ok(client)
    }

    /// The protocol version agreed on.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// The server's name for itself.
    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    /// What the server says about using it, if anything.
    pub fn instructions(&self) -> Option<&str> {
        self.instructions.as_deref()
    }

    /// The handshake: `initialize`, then `notifications/initialized`. Answers the server's
    /// result.
    fn initialize(&self) -> Result<Value, McpError> {
        let result = self.send_request("initialize", Some(self.init_params.clone()), &never)?;
        let version = result["protocolVersion"].as_str().unwrap_or_default();
        if !SUPPORTED_VERSIONS.contains(&version) {
            return Err(McpError::Transport(format!(
                "The server speaks MCP {version}, which Spellbar does not know"
            )));
        }
        self.channel.set_version(version);
        self.channel
            .notify(&jsonrpc::notification("notifications/initialized", None))?;
        self.channel.ready();
        Ok(result)
    }

    /// Sends a request; when the server ended the session, starts a new one and sends it
    /// again.
    fn request(
        &self,
        method: &str,
        params: Option<Value>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Value, McpError> {
        let answer = self.send_request(method, params.clone(), cancelled);
        if answer.is_err() && self.channel.take_expired() && self.version != STATELESS_VERSION {
            log::info!(
                "MCP server {} ended the session; starting a new one",
                self.server_name
            );
            self.initialize()?;
            return self.send_request(method, params, cancelled);
        }
        answer
    }

    fn send_request(
        &self,
        method: &str,
        params: Option<Value>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Value, McpError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let message = jsonrpc::request(id, method, params);
        let wait = Wait {
            timeout: self.timeout,
            cancelled,
        };
        let answer = self.channel.request(id, &message, &wait);
        if matches!(answer, Err(McpError::Cancelled | McpError::Timeout)) {
            let reason = if matches!(answer, Err(McpError::Cancelled)) {
                "The user stopped the answer"
            } else {
                "Timed out"
            };
            let _ = self.channel.notify(&jsonrpc::notification(
                "notifications/cancelled",
                Some(json!({ "requestId": id, "reason": reason })),
            ));
        }
        answer
    }

    /// Checks the server is there.
    ///
    /// # Errors
    ///
    /// When it does not answer.
    pub fn ping(&self) -> Result<(), McpError> {
        self.request("ping", None, &never).map(|_| ())
    }

    /// Every tool of the server, all pages.
    ///
    /// # Errors
    ///
    /// When the server fails or answers something that is not a tool list.
    pub fn list_tools(&self) -> Result<Vec<RemoteTool>, McpError> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..100 {
            let params = cursor.as_ref().map(|cursor| json!({ "cursor": cursor }));
            let result = self.request("tools/list", params, &never)?;
            let Some(page) = result["tools"].as_array() else {
                return Err(McpError::Transport("The server listed no tools".into()));
            };
            tools.extend(page.iter().filter_map(remote_tool));
            cursor = result["nextCursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        Ok(tools)
    }

    /// Calls tool `name` with `arguments`; `cancelled` is asked while it waits.
    ///
    /// # Errors
    ///
    /// When the call cannot be made or the server answers with an error (a tool's own
    /// failure is a result with `is_error`).
    pub fn call_tool(
        &self,
        name: &str,
        arguments: &Value,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CallResult, McpError> {
        let result = self.request(
            "tools/call",
            Some(json!({ "name": name, "arguments": arguments })),
            cancelled,
        )?;
        Ok(CallResult {
            text: content_text(&result),
            is_error: result["isError"].as_bool().unwrap_or(false),
        })
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.channel.close();
    }
}

fn remote_tool(value: &Value) -> Option<RemoteTool> {
    let name = value["name"].as_str()?.to_owned();
    let annotations = &value["annotations"];
    Some(RemoteTool {
        title: value["title"]
            .as_str()
            .or_else(|| annotations["title"].as_str())
            .map(str::to_owned),
        description: value["description"].as_str().unwrap_or_default().to_owned(),
        input_schema: if value["inputSchema"].is_object() {
            value["inputSchema"].clone()
        } else {
            json!({ "type": "object" })
        },
        read_only: annotations["readOnlyHint"].as_bool().unwrap_or(false),
        name,
    })
}

/// A call result's content as text for the model: text as it is, other content named.
fn content_text(result: &Value) -> String {
    let parts: Vec<String> = result["content"]
        .as_array()
        .map(|content| {
            content
                .iter()
                .map(|item| match item["type"].as_str().unwrap_or_default() {
                    "text" => item["text"].as_str().unwrap_or_default().to_owned(),
                    "image" | "audio" => format!(
                        "[{} content: {}]",
                        item["type"].as_str().unwrap_or_default(),
                        item["mimeType"].as_str().unwrap_or("unknown type")
                    ),
                    "resource_link" => format!(
                        "[link: {} {}]",
                        item["name"].as_str().unwrap_or_default(),
                        item["uri"].as_str().unwrap_or_default()
                    ),
                    "resource" => item["resource"]["text"].as_str().map_or_else(
                        || {
                            format!(
                                "[resource: {}]",
                                item["resource"]["uri"].as_str().unwrap_or_default()
                            )
                        },
                        str::to_owned,
                    ),
                    other => format!("[{other} content]"),
                })
                .collect()
        })
        .unwrap_or_default();
    if parts.is_empty()
        && let Some(structured) = result.get("structuredContent")
    {
        return structured.to_string();
    }
    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_read_as_text() {
        let result = json!({
            "content": [
                { "type": "text", "text": "Found 2 files" },
                { "type": "image", "data": "…", "mimeType": "image/png" },
                { "type": "resource", "resource": { "uri": "file:///a", "text": "hello" } },
                { "type": "resource_link", "uri": "file:///b", "name": "b" }
            ]
        });
        assert_eq!(
            content_text(&result),
            "Found 2 files\n\n[image content: image/png]\n\nhello\n\n[link: b file:///b]"
        );
        assert_eq!(
            content_text(&json!({ "content": [], "structuredContent": { "n": 1 } })),
            r#"{"n":1}"#
        );
    }

    #[test]
    fn tools_read_their_annotations() {
        let tool = remote_tool(&json!({
            "name": "read",
            "description": "Reads",
            "annotations": { "title": "Read File", "readOnlyHint": true }
        }))
        .expect("a tool");
        assert_eq!(tool.title.as_deref(), Some("Read File"));
        assert!(tool.read_only);
        assert_eq!(tool.input_schema, json!({ "type": "object" }));
        assert!(remote_tool(&json!({ "description": "no name" })).is_none());
    }
}
