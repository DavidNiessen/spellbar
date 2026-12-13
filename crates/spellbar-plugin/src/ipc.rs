//! The protocol between the app and the plugin host sidecar (architecture, section 6.1).
//!
//! The app starts `spellbar-plugin-host` with piped standard input and output. Both directions
//! carry **frames**: a 4-byte big-endian length followed by that many bytes of UTF-8 JSON, one
//! message each, at most [`MAX_FRAME_BYTES`]. Standard error is the host's own log.
//!
//! The first frame each way is a `hello` with [`PROTOCOL_VERSION`]; a host that answers with
//! another version is stopped. After that the app sends requests with a call number of its
//! choosing and the host answers each with a [`ToApp::Result`] carrying the same number, in
//! any order. While a request runs, plugin code calls host APIs: the host sends
//! [`ToApp::Api`] with a number of *its* choosing and the app answers with
//! [`ToHost::ApiReply`]. Nothing the host sends is trusted: the app checks every API call
//! against the plugin's capabilities and every view against the protocol's limits.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::manifest::{CommandMode, PluginId};

/// Version of this protocol; both sides must use the same. Version 3 added the `widget`
/// run mode.
pub const PROTOCOL_VERSION: u32 = 4;

/// The largest frame either side accepts.
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Resource limits of one plugin's runtime (extensions spec, section 4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    /// Heap of the plugin's runtime, in bytes.
    pub memory_bytes: u64,
    /// JavaScript stack, in bytes.
    pub stack_bytes: u64,
    /// Continuous CPU time before the script is interrupted, in milliseconds. Time spent
    /// waiting for host APIs does not count.
    pub slice_ms: u64,
    /// Time a whole call (a command run or an action) may take, in milliseconds.
    pub timeout_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_bytes: 64 * 1024 * 1024,
            stack_bytes: 1024 * 1024,
            slice_ms: 200,
            timeout_ms: 10_000,
        }
    }
}

/// How a run renders: a command's mode, or a widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunMode {
    /// A `view` command: renders a view, which stays mounted until released.
    View,
    /// A `no-view` command: runs and returns.
    NoView,
    /// A `background` command: runs and returns, without UI.
    Background,
    /// A `tray` command: renders a `<Tray>`, which stays mounted.
    Tray,
    /// A template widget: renders a `<Widget>`, which stays mounted and re-renders on its own.
    Widget,
    /// A tool the model called: the module's `defineTool` runs with the input (the launch
    /// arguments) and its result comes back as [`RunOutcome::Value`].
    Tool,
}

impl RunMode {
    /// Whether the run mounts a component whose first rendering is its result.
    pub fn renders(self) -> bool {
        matches!(self, Self::View | Self::Tray | Self::Widget)
    }

    /// The protocol spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::NoView => "no-view",
            Self::Background => "background",
            Self::Tray => "tray",
            Self::Widget => "widget",
            Self::Tool => "tool",
        }
    }
}

impl From<CommandMode> for RunMode {
    fn from(mode: CommandMode) -> Self {
        match mode {
            CommandMode::View => Self::View,
            CommandMode::NoView => Self::NoView,
            CommandMode::Background => Self::Background,
            CommandMode::Tray => Self::Tray,
        }
    }
}

/// What a command runs with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Launch {
    /// Values of the command's arguments, by name.
    pub arguments: serde_json::Map<String, Value>,
}

/// A message from the app to the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ToHost {
    /// The first message.
    Hello {
        /// [`PROTOCOL_VERSION`].
        protocol: u32,
    },
    /// Runs a command: evaluates its module (once per source) in the plugin's runtime,
    /// creating the runtime with `limits` if needed, and calls the module's default export
    /// with the launch properties.
    Run {
        /// Call number, echoed in the result.
        call: u64,
        /// The plugin.
        plugin: PluginId,
        /// The command's name.
        command: String,
        /// How the command runs; a `view`, `tray` or `widget` run must return a view.
        mode: RunMode,
        /// The command's module.
        source: String,
        /// Limits for the plugin's runtime.
        limits: Limits,
        /// Arguments and context.
        launch: Launch,
    },
    /// Runs a callback of a view: an action's handler, or a handler such as
    /// `onSearchTextChange` with the arguments it takes.
    Action {
        /// Call number, echoed in the result.
        call: u64,
        /// The plugin.
        plugin: PluginId,
        /// The view, from [`RunOutcome::View`], an update or a push.
        view: u64,
        /// The handler's number in the view.
        handler: u64,
        /// The handler's arguments: the search text, the selected row's ID, a form's values.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<Value>,
    },
    /// The app closed a view: the host forgets its handlers.
    Release {
        /// The plugin.
        plugin: PluginId,
        /// The view.
        view: u64,
    },
    /// Drops a plugin's runtime and everything in it.
    Unload {
        /// The plugin.
        plugin: PluginId,
    },
    /// The answer to a [`ToApp::Api`] call.
    ApiReply {
        /// The host's call number.
        call: u64,
        /// The value, or why the call failed.
        result: Result<Value, ApiError>,
    },
    /// Asks the host to exit.
    Shutdown,
}

/// A message from the host to the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ToApp {
    /// The first message.
    Hello {
        /// [`PROTOCOL_VERSION`].
        protocol: u32,
        /// The host's version, for logs.
        version: String,
    },
    /// The answer to a [`ToHost::Run`] or [`ToHost::Action`].
    Result {
        /// The app's call number.
        call: u64,
        /// What happened.
        outcome: RunOutcome,
    },
    /// Plugin code calls a host API.
    Api {
        /// The host's call number, echoed in the reply.
        call: u64,
        /// The calling plugin; the app only trusts this because each plugin has its own
        /// runtime in the host.
        plugin: PluginId,
        /// The API, such as `clipboard.copy`.
        method: String,
        /// Its parameters.
        params: Value,
    },
    /// A view the app knows changed: the plugin rendered it again, after a state change of
    /// its own (data loaded, a timer) or during a callback. Sent before the callback's result.
    Update {
        /// The plugin.
        plugin: PluginId,
        /// The view.
        view: u64,
        /// The whole view as the plugin's renderer serialised it.
        content: Value,
    },
    /// Something the plugin logged with `console`.
    Log {
        /// The plugin.
        plugin: PluginId,
        /// `log`, `info`, `warn`, `error` or `debug`.
        level: String,
        /// The message.
        message: String,
    },
}

/// How a run or an action ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RunOutcome {
    /// Finished without a view.
    Done,
    /// Finished with a view: the plugin's JSON, with every action handler replaced by a
    /// number (`"onAction": () => …` becomes `"onAction": 3`) for [`ToHost::Action`].
    View {
        /// Identifies the view for actions and release.
        view: u64,
        /// The view as the plugin described it; checked and converted by the app.
        content: Value,
    },
    /// A tool's result.
    Value {
        /// What the tool returned, as JSON (`null` for nothing).
        value: Value,
    },
    /// The plugin failed.
    Failed {
        /// Why.
        error: RunError,
    },
}

/// Why plugin code failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{message}")]
pub struct RunError {
    /// The kind of failure.
    pub kind: RunErrorKind,
    /// Details, such as the exception's message and stack.
    pub message: String,
}

impl RunError {
    /// A failure of a kind with a message.
    pub fn new(kind: RunErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// The kind of a [`RunError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunErrorKind {
    /// The script threw, or a promise it returned was rejected.
    Exception,
    /// The script ran longer than its CPU slice without waiting, and was stopped.
    Interrupted,
    /// The call took longer than its timeout.
    TimedOut,
    /// The runtime ran out of its memory limit; it is dropped.
    OutOfMemory,
    /// The script nested calls deeper than its stack limit.
    StackOverflow,
    /// The module has no default export function, or a view command returned no view.
    InvalidModule,
    /// The view or handler is not known (closed, or the runtime was dropped).
    Unknown,
}

/// Why a host API call failed; the plugin sees it as a rejected promise with `code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{message}")]
pub struct ApiError {
    /// `PermissionDenied`, `InvalidArgument`, `Unsupported` or `Failed`.
    pub code: ApiErrorCode,
    /// For the plugin's developer.
    pub message: String,
}

impl ApiError {
    /// An error with a code and message.
    pub fn new(code: ApiErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// The code of an [`ApiError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ApiErrorCode {
    /// The plugin lacks the capability, or the user revoked it.
    PermissionDenied,
    /// The parameters are wrong.
    InvalidArgument,
    /// No such API, or not on this platform.
    Unsupported,
    /// The API failed.
    Failed,
}

/// Writes one frame.
pub fn write_frame<M: Serialize>(writer: &mut impl Write, message: &M) -> io::Result<()> {
    let body = serde_json::to_vec(message).map_err(io::Error::other)?;
    if body.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("message of {} bytes is larger than a frame", body.len()),
        ));
    }
    let length = u32::try_from(body.len()).map_err(io::Error::other)?;
    writer.write_all(&length.to_be_bytes())?;
    writer.write_all(&body)?;
    writer.flush()
}

/// Reads one frame; `Ok(None)` at the end of the stream between frames.
pub fn read_frame<M: for<'de> Deserialize<'de>>(reader: &mut impl Read) -> io::Result<Option<M>> {
    let mut length = [0; 4];
    match reader.read_exact(&mut length) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let length = u32::from_be_bytes(length) as usize;
    if length > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("frame of {length} bytes is larger than allowed"),
        ));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn round_trip<M>(message: &M) -> M
    where
        M: Serialize + for<'de> Deserialize<'de>,
    {
        let mut buffer = Vec::new();
        write_frame(&mut buffer, message).expect("write");
        let mut reader = buffer.as_slice();
        let back = read_frame(&mut reader).expect("read").expect("a frame");
        assert!(reader.is_empty(), "one frame, nothing left");
        back
    }

    fn plugin() -> PluginId {
        PluginId::parse("acme.hello").expect("id")
    }

    #[test]
    fn messages_round_trip() {
        let to_host = [
            ToHost::Hello {
                protocol: PROTOCOL_VERSION,
            },
            ToHost::Run {
                call: 7,
                plugin: plugin(),
                command: "say-hello".into(),
                mode: RunMode::NoView,
                source: "export default () => {}".into(),
                limits: Limits::default(),
                launch: Launch {
                    arguments: json!({ "name": "Ada" })
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                },
            },
            ToHost::Action {
                call: 8,
                plugin: plugin(),
                view: 1,
                handler: 2,
                args: vec![],
            },
            ToHost::Action {
                call: 9,
                plugin: plugin(),
                view: 1,
                handler: 3,
                args: vec![json!("search text")],
            },
            ToHost::Release {
                plugin: plugin(),
                view: 1,
            },
            ToHost::Unload { plugin: plugin() },
            ToHost::ApiReply {
                call: 3,
                result: Ok(json!({ "greeting": "Hi" })),
            },
            ToHost::ApiReply {
                call: 4,
                result: Err(ApiError::new(
                    ApiErrorCode::PermissionDenied,
                    "no clipboard",
                )),
            },
            ToHost::Shutdown,
        ];
        for message in &to_host {
            assert_eq!(&round_trip(message), message);
        }
        let to_app = [
            ToApp::Hello {
                protocol: PROTOCOL_VERSION,
                version: "0.0.0".into(),
            },
            ToApp::Result {
                call: 7,
                outcome: RunOutcome::View {
                    view: 1,
                    content: json!({ "type": "list", "items": [] }),
                },
            },
            ToApp::Result {
                call: 8,
                outcome: RunOutcome::Failed {
                    error: RunError::new(RunErrorKind::Interrupted, "interrupted"),
                },
            },
            ToApp::Api {
                call: 3,
                plugin: plugin(),
                method: "clipboard.copy".into(),
                params: json!({ "text": "hi" }),
            },
            ToApp::Update {
                plugin: plugin(),
                view: 1,
                content: json!({ "type": "detail", "props": {}, "children": [] }),
            },
            ToApp::Log {
                plugin: plugin(),
                level: "warn".into(),
                message: "careful".into(),
            },
        ];
        for message in &to_app {
            assert_eq!(&round_trip(message), message);
        }
    }

    #[test]
    fn wire_format_is_documented_json() {
        let mut buffer = Vec::new();
        write_frame(
            &mut buffer,
            &ToHost::Release {
                plugin: plugin(),
                view: 5,
            },
        )
        .expect("write");
        let body = br#"{"type":"release","plugin":"acme.hello","view":5}"#;
        assert_eq!(
            &buffer[..4],
            &u32::try_from(body.len()).expect("small").to_be_bytes()
        );
        assert_eq!(&buffer[4..], body);
    }

    #[test]
    fn rejects_bad_frames() {
        // End of stream between frames.
        assert!(
            read_frame::<ToHost>(&mut [].as_slice())
                .expect("eof")
                .is_none()
        );
        // Too large.
        let huge = (u32::try_from(MAX_FRAME_BYTES).expect("fits") + 1).to_be_bytes();
        let error = read_frame::<ToHost>(&mut huge.as_slice()).expect_err("too large");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        // Cut short.
        let mut short = 10u32.to_be_bytes().to_vec();
        short.extend_from_slice(b"{}");
        let error = read_frame::<ToHost>(&mut short.as_slice()).expect_err("short");
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        // Not a message.
        let mut buffer = Vec::new();
        write_frame(&mut buffer, &json!({ "type": "launchMissiles" })).expect("write");
        let error = read_frame::<ToHost>(&mut buffer.as_slice()).expect_err("unknown");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
