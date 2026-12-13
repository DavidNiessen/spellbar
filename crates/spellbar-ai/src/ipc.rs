//! The protocol between the app and the AI sidecar, `spellbar-ai-host` (architecture,
//! section 6.7).
//!
//! The app starts the sidecar with piped standard input and output. Both directions carry
//! **frames**: a 4-byte big-endian length followed by that many bytes of UTF-8 JSON, one
//! message each, at most [`MAX_FRAME_BYTES`]. Standard error is the sidecar's own log.
//!
//! The first frame each way is a `hello` with [`PROTOCOL_VERSION`]; a sidecar that answers
//! with another version is stopped. The app then sends [`ToHost::Generate`] requests with a
//! call number of its choosing. The sidecar streams [`ToApp::Token`]s for that call and ends
//! it with exactly one [`ToApp::Done`]. Requests run one at a time in the order they came;
//! [`ToHost::Cancel`] ends a running or waiting one early (its `Done` says
//! [`FinishReason::Cancelled`]). Nothing the sidecar sends is trusted beyond being text.

use std::io::{self, Read, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Version of this protocol; both sides must use the same.
pub const PROTOCOL_VERSION: u32 = 2;

/// The largest frame either side accepts.
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Who wrote a message of a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum Role {
    /// Instructions for the model.
    System,
    /// The person.
    User,
    /// The model.
    Assistant,
    /// The result of a tool the model called.
    Tool,
}

impl Role {
    /// The name chat templates use.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
        }
    }
}

/// One message of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Message {
    /// Who wrote it.
    pub role: Role,
    /// What it says.
    pub content: String,
    /// The tools an answer calls (assistant messages only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// The call a tool result answers (tool messages only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl Message {
    /// A message from `role`.
    pub fn new(role: Role, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    /// An answer that calls `calls`, after `content`.
    pub fn calling(content: impl Into<String>, calls: Vec<ToolCall>) -> Self {
        Self {
            tool_calls: calls,
            ..Self::new(Role::Assistant, content)
        }
    }

    /// The result of the tool call `id`.
    pub fn tool_result(id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            tool_call_id: Some(id.into()),
            ..Self::new(Role::Tool, content)
        }
    }
}

/// A call of a tool the model asked for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ToolCall {
    /// Its ID within the conversation, such as `call_1`.
    pub id: String,
    /// The tool's name, as the model saw it.
    pub name: String,
    /// The arguments: JSON text, an object when the model followed the schema.
    pub arguments: String,
}

/// A tool the model may call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSpec {
    /// Name: letters, digits, `_` and `-`, at most 64 characters.
    pub name: String,
    /// What it does, for the model.
    pub description: String,
    /// JSON Schema of its arguments (an object).
    pub input_schema: serde_json::Value,
}

/// What an answer must look like.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Constraint {
    /// A JSON value that follows `schema`, and nothing else.
    Json {
        /// JSON Schema of the answer.
        schema: serde_json::Value,
    },
}

/// The model a request runs on and how it is loaded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    /// The model's first GGUF file; the other parts of a split model sit next to it.
    pub path: PathBuf,
    /// Context window in tokens: the prompt and the answer together. Smaller windows use
    /// less memory.
    pub context_length: u32,
    /// Threads for inference; 0 lets the sidecar choose.
    pub threads: u32,
    /// Whether layers may be offloaded to the GPU, when the sidecar has a GPU backend.
    pub gpu: bool,
}

/// Sampling settings of a request.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sampling {
    /// 0 picks the likeliest token every time.
    pub temperature: f32,
    /// Nucleus sampling threshold.
    pub top_p: f32,
    /// Seed of the random choice, for reproducible answers.
    pub seed: u32,
}

impl Default for Sampling {
    fn default() -> Self {
        Self {
            temperature: 0.7,
            top_p: 0.9,
            seed: 0x5eed,
        }
    }
}

/// One request: a conversation for the model to continue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateRequest {
    /// The model.
    pub model: ModelSpec,
    /// The conversation, oldest first. When it does not fit into the context window next to
    /// the answer, the oldest messages after the system message are left out (see
    /// [`crate::engine::fit_messages`]).
    pub messages: Vec<Message>,
    /// Longest answer, in tokens.
    pub max_tokens: u32,
    /// How tokens are picked.
    pub sampling: Sampling,
    /// Tools the model may call; its calls end the answer with
    /// [`FinishReason::ToolCalls`]. A call's arguments are held to the tool's schema.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolSpec>,
    /// A shape the whole answer must have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constraint: Option<Constraint>,
}

/// App → sidecar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ToHost {
    /// The first message.
    Hello {
        /// [`PROTOCOL_VERSION`].
        protocol: u32,
    },
    /// Continue a conversation; answered with tokens and one `done`.
    Generate {
        /// The app's number for this call.
        call: u64,
        /// What to do.
        request: Box<GenerateRequest>,
    },
    /// Stop a call early.
    Cancel {
        /// The call.
        call: u64,
    },
    /// Free the loaded model now (the sidecar keeps running).
    Unload,
    /// Exit.
    Shutdown,
}

/// Why an answer ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum FinishReason {
    /// The model ended its answer.
    Stop,
    /// The answer reached `max_tokens`, or the context window is full.
    Length,
    /// The app cancelled the call.
    Cancelled,
    /// The model called tools: run them and send their results in another request.
    ToolCalls,
}

/// Counts and speed of a finished answer.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Usage {
    /// Tokens of the prompt, as sent to the model after fitting.
    pub prompt_tokens: u32,
    /// Tokens of the answer.
    pub completion_tokens: u32,
    /// Messages of the conversation left out because they did not fit.
    pub dropped_messages: u32,
    /// Milliseconds spent loading the model for this call (0 when it was loaded).
    pub load_ms: u64,
    /// Answer tokens per second.
    pub tokens_per_second: f32,
}

/// How a call ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum Outcome {
    /// The answer is complete (or was cut short for `reason`).
    Finished {
        /// Why it ended.
        reason: FinishReason,
        /// Counts.
        usage: Usage,
        /// The tools the answer calls, when `reason` is [`FinishReason::ToolCalls`].
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tool_calls: Vec<ToolCall>,
    },
    /// The call failed: the model could not be loaded, the prompt cannot fit…
    Failed {
        /// A message for the user.
        error: String,
    },
}

/// Sidecar → app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ToApp {
    /// The answer to the app's `hello`.
    Hello {
        /// [`PROTOCOL_VERSION`].
        protocol: u32,
        /// The sidecar's version.
        version: String,
        /// The inference backends it was built with and found, such as `cpu`, `metal`,
        /// `vulkan`.
        backends: Vec<String>,
    },
    /// More text of a call's answer. Always whole UTF-8 characters.
    Token {
        /// The call.
        call: u64,
        /// The text.
        text: String,
    },
    /// A call ended; no more tokens follow for it.
    Done {
        /// The call.
        call: u64,
        /// How.
        outcome: Outcome,
    },
    /// A line for the app's log.
    Log {
        /// `error`, `warn`, `info` or `debug`.
        level: String,
        /// The line.
        message: String,
    },
}

/// Writes one frame.
pub fn write_frame(writer: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(message).map_err(io::Error::other)?;
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("a message of {} bytes is too large", bytes.len()),
        ));
    }
    let length = u32::try_from(bytes.len()).map_err(io::Error::other)?;
    writer.write_all(&length.to_be_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

/// Reads one frame; `None` at the end of the stream between frames.
pub fn read_frame<T: for<'de> Deserialize<'de>>(reader: &mut impl Read) -> io::Result<Option<T>> {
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
            format!("a frame of {length} bytes is too large"),
        ));
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let message = ToHost::Generate {
            call: 7,
            request: Box::new(GenerateRequest {
                model: ModelSpec {
                    path: "/models/a.gguf".into(),
                    context_length: 4096,
                    threads: 0,
                    gpu: true,
                },
                messages: vec![Message::new(Role::User, "Hi")],
                max_tokens: 64,
                sampling: Sampling::default(),
                tools: vec![ToolSpec {
                    name: "now".into(),
                    description: "The time".into(),
                    input_schema: serde_json::json!({"type": "object"}),
                }],
                constraint: None,
            }),
        };
        let mut buffer = Vec::new();
        write_frame(&mut buffer, &message).expect("written");
        write_frame(&mut buffer, &ToHost::Shutdown).expect("written");
        let mut reader = buffer.as_slice();
        assert_eq!(
            read_frame::<ToHost>(&mut reader).expect("read"),
            Some(message)
        );
        assert_eq!(
            read_frame::<ToHost>(&mut reader).expect("read"),
            Some(ToHost::Shutdown)
        );
        assert_eq!(read_frame::<ToHost>(&mut reader).expect("read"), None);
    }

    #[test]
    fn messages_are_tagged_in_camel_case() {
        let done = ToApp::Done {
            call: 1,
            outcome: Outcome::Finished {
                reason: FinishReason::Stop,
                usage: Usage::default(),
                tool_calls: Vec::new(),
            },
        };
        let json = serde_json::to_value(&done).expect("json");
        assert_eq!(json["type"], "done");
        assert_eq!(json["outcome"]["status"], "finished");
        assert_eq!(json["outcome"]["reason"], "stop");
        assert_eq!(json["outcome"]["usage"]["promptTokens"], 0);
    }

    #[test]
    fn oversized_frames_are_refused() {
        let mut bytes = u32::try_from(MAX_FRAME_BYTES + 1)
            .expect("fits")
            .to_be_bytes()
            .to_vec();
        bytes.extend_from_slice(b"{}");
        let error = read_frame::<ToApp>(&mut bytes.as_slice()).expect_err("too large");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
