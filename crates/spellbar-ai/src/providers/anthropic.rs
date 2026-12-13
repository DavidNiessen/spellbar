//! The Anthropic-compatible messages API.

use serde_json::{Value, json};

use super::sse::Event;
use super::{Ended, Wire};
use crate::agent::Request;
use crate::ipc::{Constraint, FinishReason, Message, Role, ToolCall};

/// The API version sent in `anthropic-version`.
pub const VERSION: &str = "2023-06-01";

/// The request body for `request`. The temperature is left out: current models refuse it.
pub fn body(model: &str, request: &Request, max_tokens: u32) -> Value {
    let system: Vec<&str> = request
        .messages
        .iter()
        .filter(|message| message.role == Role::System)
        .map(|message| message.content.as_str())
        .collect();
    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "stream": true,
        "messages": messages(&request.messages),
    });
    if !system.is_empty() {
        body["system"] = json!(system.join("\n\n"));
    }
    if !request.tools.is_empty() {
        body["tools"] = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.input_schema,
                })
            })
            .collect();
    }
    if let Some(Constraint::Json { schema }) = &request.constraint {
        body["output_config"] = json!({ "format": { "type": "json_schema", "schema": schema } });
    }
    body
}

/// The conversation as alternating user and assistant turns; tool results are the user's.
fn messages(messages: &[Message]) -> Vec<Value> {
    let mut turns: Vec<(&'static str, Vec<Value>)> = Vec::new();
    for message in messages {
        let (role, blocks) = match message.role {
            Role::System => continue,
            Role::User => ("user", vec![text(&message.content)]),
            Role::Tool => (
                "user",
                vec![json!({
                    "type": "tool_result",
                    "tool_use_id": message.tool_call_id.clone().unwrap_or_default(),
                    "content": message.content,
                })],
            ),
            Role::Assistant => {
                let mut blocks = Vec::new();
                if !message.content.trim().is_empty() {
                    blocks.push(text(&message.content));
                }
                for call in &message.tool_calls {
                    let input = serde_json::from_str::<Value>(&call.arguments)
                        .ok()
                        .filter(Value::is_object)
                        .unwrap_or_else(|| json!({}));
                    blocks.push(json!({
                        "type": "tool_use", "id": call.id, "name": call.name, "input": input,
                    }));
                }
                ("assistant", blocks)
            }
        };
        if blocks.is_empty() {
            continue;
        }
        match turns.last_mut() {
            Some((last, existing)) if *last == role => existing.extend(blocks),
            _ => turns.push((role, blocks)),
        }
    }
    turns
        .into_iter()
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect()
}

fn text(content: &str) -> Value {
    json!({ "type": "text", "text": content })
}

/// A content block as it arrives.
#[derive(Debug)]
enum Block {
    Text,
    Tool {
        id: String,
        name: String,
        input: String,
    },
    Other,
}

/// Reads a streamed answer.
#[derive(Debug, Default)]
pub struct Stream {
    blocks: Vec<Block>,
    reason: Option<String>,
    prompt_tokens: u32,
    completion_tokens: u32,
}

fn tokens(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|count| u32::try_from(count).ok())
}

impl Wire for Stream {
    fn on_event(&mut self, event: &Event, emit: &mut dyn FnMut(String)) -> Result<bool, String> {
        let data: Value = serde_json::from_str(event.data.trim())
            .map_err(|error| format!("The provider sent something unreadable: {error}"))?;
        let kind = data["type"]
            .as_str()
            .or(event.event.as_deref())
            .unwrap_or("");
        match kind {
            "message_start" => {
                let usage = &data["message"]["usage"];
                let cached = tokens(&usage["cache_read_input_tokens"]).unwrap_or(0)
                    + tokens(&usage["cache_creation_input_tokens"]).unwrap_or(0);
                self.prompt_tokens = tokens(&usage["input_tokens"]).unwrap_or(0) + cached;
            }
            "content_block_start" => {
                let block = &data["content_block"];
                self.blocks.push(match block["type"].as_str() {
                    Some("text") => {
                        if let Some(text) = block["text"].as_str().filter(|text| !text.is_empty()) {
                            emit(text.to_owned());
                        }
                        Block::Text
                    }
                    Some("tool_use") => Block::Tool {
                        id: block["id"].as_str().unwrap_or_default().to_owned(),
                        name: block["name"].as_str().unwrap_or_default().to_owned(),
                        input: String::new(),
                    },
                    _ => Block::Other,
                });
            }
            "content_block_delta" => {
                let delta = &data["delta"];
                match delta["type"].as_str() {
                    Some("text_delta") => {
                        if let Some(text) = delta["text"].as_str() {
                            emit(text.to_owned());
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(Block::Tool { input, .. }) = self.blocks.last_mut() {
                            input.push_str(delta["partial_json"].as_str().unwrap_or_default());
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(reason) = data["delta"]["stop_reason"].as_str() {
                    self.reason = Some(reason.to_owned());
                }
                if let Some(output) = tokens(&data["usage"]["output_tokens"]) {
                    self.completion_tokens = output;
                }
            }
            "message_stop" => return Ok(true),
            "error" => return Err(super::error_text(&data["error"])),
            _ => {}
        }
        Ok(false)
    }

    fn finish(self: Box<Self>) -> Ended {
        let tool_calls: Vec<ToolCall> = self
            .blocks
            .into_iter()
            .filter_map(|block| match block {
                Block::Tool { id, name, input } => Some(ToolCall {
                    id,
                    name,
                    arguments: if input.trim().is_empty() {
                        "{}".into()
                    } else {
                        input
                    },
                }),
                Block::Text | Block::Other => None,
            })
            .collect();
        let reason = match self.reason.as_deref() {
            Some("max_tokens" | "model_context_window_exceeded") => FinishReason::Length,
            Some("tool_use") if !tool_calls.is_empty() => FinishReason::ToolCalls,
            _ => FinishReason::Stop,
        };
        Ended {
            reason,
            tool_calls: if reason == FinishReason::ToolCalls {
                tool_calls
            } else {
                Vec::new()
            },
            prompt_tokens: self.prompt_tokens,
            completion_tokens: self.completion_tokens,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::ToolSpec;

    fn event(name: &str, data: &str) -> Event {
        Event {
            event: Some(name.into()),
            data: data.into(),
        }
    }

    #[test]
    fn the_body_has_a_system_prompt_and_merged_tool_results() {
        let mut request = Request::new(
            vec![
                Message::new(Role::System, "Be brief."),
                Message::new(Role::User, "Time and date?"),
                Message {
                    tool_calls: vec![
                        ToolCall {
                            id: "a".into(),
                            name: "time".into(),
                            arguments: "{}".into(),
                        },
                        ToolCall {
                            id: "b".into(),
                            name: "date".into(),
                            arguments: "not json".into(),
                        },
                    ],
                    ..Message::new(Role::Assistant, "Looking.")
                },
                Message {
                    tool_call_id: Some("a".into()),
                    ..Message::new(Role::Tool, "12:00")
                },
                Message {
                    tool_call_id: Some("b".into()),
                    ..Message::new(Role::Tool, "Monday")
                },
            ],
            1,
        );
        request.tools = vec![ToolSpec {
            name: "time".into(),
            description: "The time".into(),
            input_schema: json!({"type": "object"}),
        }];
        request.temperature = Some(0.5);
        let body = body("m", &request, 64);
        assert_eq!(body["system"], "Be brief.");
        assert!(body.get("temperature").is_none());
        let messages = body["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1]["content"][1]["type"], "tool_use");
        assert_eq!(messages[1]["content"][2]["input"], json!({}));
        assert_eq!(messages[2]["role"], "user");
        assert_eq!(messages[2]["content"].as_array().map(Vec::len), Some(2));
        assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
    }

    #[test]
    fn streams_text_and_tool_use() {
        let mut stream = Box::new(Stream::default());
        let mut text = String::new();
        let mut emit = |token: String| text.push_str(&token);
        for (name, data) in [
            (
                "message_start",
                r#"{"type":"message_start","message":{"usage":{"input_tokens":20,"output_tokens":1}}}"#,
            ),
            (
                "content_block_start",
                r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            ),
            ("ping", r#"{"type":"ping"}"#),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Let me look."}}"#,
            ),
            (
                "content_block_stop",
                r#"{"type":"content_block_stop","index":0}"#,
            ),
            (
                "content_block_start",
                r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"time","input":{}}}"#,
            ),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"zone\":"}}"#,
            ),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"UTC\"}"}}"#,
            ),
            (
                "message_delta",
                r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":9}}"#,
            ),
        ] {
            assert!(
                !stream
                    .on_event(&event(name, data), &mut emit)
                    .expect("event")
            );
        }
        assert!(
            stream
                .on_event(
                    &event("message_stop", r#"{"type":"message_stop"}"#),
                    &mut emit
                )
                .expect("stop")
        );
        assert_eq!(text, "Let me look.");
        let ended = stream.finish();
        assert_eq!(ended.reason, FinishReason::ToolCalls);
        assert_eq!(ended.tool_calls[0].arguments, r#"{"zone":"UTC"}"#);
        assert_eq!((ended.prompt_tokens, ended.completion_tokens), (20, 9));
    }

    #[test]
    fn an_error_event_fails() {
        let mut stream = Stream::default();
        let error = stream
            .on_event(
                &event(
                    "error",
                    r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
                ),
                &mut |_| {},
            )
            .expect_err("error");
        assert!(error.contains("Overloaded"), "{error}");
    }
}
