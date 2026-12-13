//! Server-sent events, as both provider APIs stream answers.

use std::io::{BufRead, Read};

/// The longest line read, in bytes: a guard against a server that never ends one.
const MAX_LINE: usize = 4 * 1024 * 1024;

/// One event of a stream.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Event {
    /// Its `event:` name, when it has one.
    pub event: Option<String>,
    /// Its `data:` lines, joined with newlines.
    pub data: String,
}

/// Reads events from `reader` until it ends.
#[derive(Debug)]
pub struct Events<R> {
    reader: R,
    line: Vec<u8>,
}

impl<R: BufRead> Events<R> {
    /// Events from `reader`.
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            line: Vec::new(),
        }
    }

    /// The next event; `None` at the end of the stream.
    ///
    /// # Errors
    ///
    /// Reading failed, or a line is too long.
    pub fn next_event(&mut self) -> std::io::Result<Option<Event>> {
        let mut event = Event::default();
        let mut has_data = false;
        loop {
            self.line.clear();
            let mut limited = <&mut R as Read>::take(&mut self.reader, MAX_LINE as u64);
            let read = limited.read_until(b'\n', &mut self.line)?;
            if read == 0 {
                return Ok(has_data.then_some(event));
            }
            if read >= MAX_LINE && !self.line.ends_with(b"\n") {
                return Err(std::io::Error::other("an event line is too long"));
            }
            let text = String::from_utf8_lossy(&self.line);
            let text = text.trim_end_matches(['\n', '\r']);
            if text.is_empty() {
                if has_data {
                    return Ok(Some(event));
                }
                event.event = None;
                continue;
            }
            if text.starts_with(':') {
                continue;
            }
            let (field, value) = text.split_once(':').unwrap_or((text, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => event.event = Some(value.to_owned()),
                "data" => {
                    if has_data {
                        event.data.push('\n');
                    }
                    event.data.push_str(value);
                    has_data = true;
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Vec<Event> {
        let mut events = Events::new(text.as_bytes());
        let mut out = Vec::new();
        while let Some(event) = events.next_event().expect("read") {
            out.push(event);
        }
        out
    }

    #[test]
    fn reads_named_and_unnamed_events() {
        let events =
            all(": comment\n\nevent: ping\ndata: {}\n\ndata: a\ndata: b\r\n\r\ndata: [DONE]\n");
        assert_eq!(
            events,
            vec![
                Event {
                    event: Some("ping".into()),
                    data: "{}".into()
                },
                Event {
                    event: None,
                    data: "a\nb".into()
                },
                Event {
                    event: None,
                    data: "[DONE]".into()
                },
            ]
        );
    }
}
