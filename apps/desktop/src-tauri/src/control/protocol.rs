//! The messages of the control socket: one JSON object per line, one exchange per connection.
//!
//! ```text
//! client → app   {"version":1,"message":{"type":"request","request":{"type":"toggle"},"origin":"commandLine"}}
//! app → client   {"type":"done"}
//!
//! client → app   {"version":1,"message":{"type":"choose","choices":["a","b"],"prompt":null,"multi":false}}
//! app → client   {"type":"chosen","lines":["b"]}   or   {"type":"cancelled"}
//! ```
//!
//! The client closing the connection before the answer cancels a choice.
//!
//! `develop` is a session rather than one exchange: `spellbar dev` keeps the connection open
//! while it watches a plugin folder. The app loads the plugin and answers with its status,
//! then sends what the plugin logs as it happens; each `reload` line of the client loads the
//! plugin again and is answered with the new status. Closing the connection unloads it.
//!
//! ```text
//! client → app   {"version":1,"message":{"type":"develop","folder":"/home/me/todo"}}
//! app → client   {"type":"status","status":{"plugin":{"id":"acme.todo",…},"problems":[],…}}
//! app → client   {"type":"log","log":{"plugin":"acme.todo","level":"log","message":"hi"}}
//! client → app   {"type":"reload"}
//! app → client   {"type":"status","status":{…,"rendered":1,"closed":0}}
//! ```

use std::io::{self, BufRead, Write};

use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use spellbar_builtins::plugins::{DevStatus, PluginLog};

use crate::links::{Origin, Request};

/// Version of these messages. A client and an app of different versions refuse each other
/// with a message rather than misunderstand each other.
pub const VERSION: u32 = 1;

/// Longest line either side accepts, in bytes: room for a large list of choices.
pub const MAX_LINE: u64 = 32 * 1024 * 1024;

/// What the command line sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    /// [`VERSION`] of the sender.
    pub version: u32,
    /// The message.
    pub message: ClientMessage,
}

impl Envelope {
    /// A message of this version.
    pub fn new(message: ClientMessage) -> Self {
        Self {
            version: VERSION,
            message,
        }
    }
}

/// A request from the command line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ClientMessage {
    /// Do something and answer when it is under way.
    Request {
        /// What to do.
        request: Request,
        /// Who asks.
        origin: Origin,
    },
    /// Let the user choose among `choices`; answer with the choice.
    Choose {
        /// The lines to choose from.
        choices: Vec<String>,
        /// Title of the list.
        prompt: Option<String>,
        /// Several lines may be chosen.
        multi: bool,
    },
    /// Load the plugin in `folder` until the connection closes, reload it on request and
    /// send what it logs.
    Develop {
        /// An absolute path to a folder with a manifest.
        folder: PathBuf,
    },
}

/// What the client sends during a `develop` session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DevelopMessage {
    /// The plugin changed: load it again.
    Reload,
}

/// The app's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ServerMessage {
    /// The request was carried out.
    Done,
    /// The request failed; the message is for the user.
    Failed {
        /// What went wrong.
        message: String,
    },
    /// The user chose these lines.
    Chosen {
        /// The lines, in input order.
        lines: Vec<String>,
    },
    /// The user left without choosing.
    Cancelled,
    /// A development plugin loaded, or loaded again.
    Status {
        /// The plugin, its problems and what happened to its open views.
        status: DevStatus,
    },
    /// A development plugin logged a line or failed.
    Log {
        /// The line.
        log: PluginLog,
    },
}

/// Writes one message as a line and flushes it.
pub fn write<T: Serialize>(mut writer: impl Write, message: &T) -> io::Result<()> {
    let mut line = serde_json::to_vec(message).map_err(io::Error::other)?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()
}

/// Reads one message line. A connection closed before a full line is
/// [`io::ErrorKind::UnexpectedEof`]; a line over [`MAX_LINE`] or that is not the expected
/// message is [`io::ErrorKind::InvalidData`].
pub fn read<T: DeserializeOwned>(reader: impl BufRead) -> io::Result<T> {
    let mut line = Vec::new();
    let read = reader.take(MAX_LINE + 1).read_until(b'\n', &mut line)?;
    if read == 0 || line.last() != Some(&b'\n') {
        if line.len() as u64 > MAX_LINE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "message too long",
            ));
        }
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    serde_json::from_slice(&line).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use spellbar_core::ItemId;

    use super::*;
    use crate::links::ArgumentValue;

    #[test]
    fn messages_round_trip_as_lines() {
        let messages = [
            Envelope::new(ClientMessage::Request {
                request: Request::Run {
                    item: ItemId::from("web:search"),
                    arguments: vec![ArgumentValue::at(0, "a\nb"), ArgumentValue::named("x", "y")],
                },
                origin: Origin::Link,
            }),
            Envelope::new(ClientMessage::Choose {
                choices: vec!["one".into(), "two words".into()],
                prompt: Some("Pick".into()),
                multi: true,
            }),
        ];
        let mut buffer = Vec::new();
        for message in &messages {
            write(&mut buffer, message).expect("write");
        }
        // One line per message, even with newlines in values.
        assert_eq!(String::from_utf8_lossy(&buffer).lines().count(), 2);
        let mut reader = Cursor::new(buffer);
        for message in &messages {
            assert_eq!(&read::<Envelope>(&mut reader).expect("read"), message);
        }
        assert_eq!(
            read::<Envelope>(&mut reader).expect_err("end").kind(),
            io::ErrorKind::UnexpectedEof
        );
    }

    #[test]
    fn wire_format_is_stable() {
        let toggle = Envelope::new(ClientMessage::Request {
            request: Request::Toggle,
            origin: Origin::CommandLine,
        });
        assert_eq!(
            serde_json::to_string(&toggle).expect("json"),
            r#"{"version":1,"message":{"type":"request","request":{"type":"toggle"},"origin":"commandLine"}}"#
        );
        assert_eq!(
            serde_json::to_string(&ServerMessage::Chosen {
                lines: vec!["b".into()]
            })
            .expect("json"),
            r#"{"type":"chosen","lines":["b"]}"#
        );
        assert_eq!(
            serde_json::to_string(&ServerMessage::Failed {
                message: "no".into()
            })
            .expect("json"),
            r#"{"type":"failed","message":"no"}"#
        );
    }

    #[test]
    fn rejects_partial_and_garbled_lines() {
        let partial = read::<ServerMessage>(Cursor::new(br#"{"type":"done"}"#.to_vec()));
        assert_eq!(
            partial.expect_err("partial").kind(),
            io::ErrorKind::UnexpectedEof
        );
        let garbled = read::<ServerMessage>(Cursor::new(b"{\"type\":\"maybe\"}\n".to_vec()));
        assert_eq!(
            garbled.expect_err("garbled").kind(),
            io::ErrorKind::InvalidData
        );
    }
}
