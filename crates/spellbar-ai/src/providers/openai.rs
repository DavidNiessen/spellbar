//! The OpenAI-compatible chat completions API, which many servers offer, local ones too.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::sse::Event;
use super::{Ended, Wire};
use crate::agent::Request;
use crate::ipc::{Constraint, FinishReason, Message, Role, ToolCall};

/// The request body for `request`.
pub fn body(model: &str, request: &Request, max_tokens: u32, legacy_max: bool) -> Value {
    let mut body = json!({
        "model": model,
        "messages": request.messages.iter().map(message).collect::<Vec<_>>(),
        "stream": true,
        "stream_options": { "include_usage": true },
        "seed": request.seed,
    });
    // Reasoning models refuse `max_tokens`; servers on this computer often know only it.
    let limit = if legacy_max {
        "max_tokens"
    } else {
        "max_completion_tokens"
    };
    body[limit] = json!(max_tokens);
    if let Some(temperature) = request.temperature {
        body["temperature"] = json!(temperature);
    }
    if !request.tools.is_empty() {
        body["tools"] = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.input_schema,
                    }
                })
            })
            .collect();
    }
    if let Some(Constraint::Json { schema }) = &request.constraint {
        body["response_format"] = json!({
            "type": "json_schema",
            "json_schema": { "name": "answer", "schema": schema, "strict": false },
        });
    }
    body
}

fn message(message: &Message) -> Value {
    match message.role {
        Role::Tool => json!({
            "role": "tool",
            "tool_call_id": message.tool_call_id.clone().unwrap_or_default(),
            "content": message.content,
        }),
        Role::Assistant if !message.tool_calls.is_empty() => json!({
            "role": "assistant",
            "content": if message.content.is_empty() { Value::Null } else { json!(message.content) },
            "tool_calls": message.tool_calls.iter().map(|call| json!({
                "id": call.id,
                "type": "function",
                "function": { "name": call.name, "arguments": call.arguments },
            })).collect::<Vec<_>>(),
        }),
        role => json!({ "role": role.as_str(), "content": message.content }),
    }
}

/// A tool call as its parts arrive.
#[derive(Debug, Default)]
struct PartialCall {
    id: String,
    name: String,
    arguments: String,
}

/// Reads a streamed answer.
#[derive(Debug, Default)]
pub struct Stream {
    calls: BTreeMap<u64, PartialCall>,
    reason: Option<FinishReason>,
    prompt_tokens: u32,
    completion_tokens: u32,
}

fn tokens(value: &Value) -> u32 {
    value
        .as_u64()
        .and_then(|count| u32::try_from(count).ok())
        .unwrap_or(0)
}

impl Wire for Stream {
    fn on_event(&mut self, event: &Event, emit: &mut dyn FnMut(String)) -> Result<bool, String> {
        let data = event.data.trim();
        if data == "[DONE]" {
            return Ok(true);
        }
        let chunk: Value = serde_json::from_str(data)
            .map_err(|error| format!("The provider sent something unreadable: {error}"))?;
        if let Some(error) = chunk.get("error") {
            return Err(super::error_text(error));
        }
        if let Some(usage) = chunk.get("usage").filter(|usage| usage.is_object()) {
            self.prompt_tokens = tokens(&usage["prompt_tokens"]);
            self.completion_tokens = tokens(&usage["completion_tokens"]);
        }
        let Some(choice) = chunk["choices"].get(0) else {
            return Ok(false);
        };
        let delta = &choice["delta"];
        if let Some(text) = delta["content"].as_str()
            && !text.is_empty()
        {
            emit(text.to_owned());
        }
        if let Some(calls) = delta["tool_calls"].as_array() {
            for (position, call) in calls.iter().enumerate() {
                let index = call["index"].as_u64().unwrap_or(position as u64);
                let partial = self.calls.entry(index).or_default();
                if let Some(id) = call["id"].as_str() {
                    id.clone_into(&mut partial.id);
                }
                if let Some(name) = call["function"]["name"].as_str() {
                    partial.name.push_str(name);
                }
                if let Some(arguments) = call["function"]["arguments"].as_str() {
                    partial.arguments.push_str(arguments);
                }
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.reason = Some(match reason {
                "length" => FinishReason::Length,
                "tool_calls" | "function_call" => FinishReason::ToolCalls,
                _ => FinishReason::Stop,
            });
        }
        Ok(false)
    }

    fn finish(self: Box<Self>) -> Ended {
        let tool_calls: Vec<ToolCall> = self
            .calls
            .into_values()
            .enumerate()
            .filter(|(_, call)| !call.name.is_empty())
            .map(|(number, call)| ToolCall {
                id: if call.id.is_empty() {
                    format!("call_{}", number + 1)
                } else {
                    call.id
                },
                name: call.name,
                arguments: if call.arguments.trim().is_empty() {
                    "{}".into()
                } else {
                    call.arguments
                },
            })
            .collect();
        // Some servers end a call with `stop`; the calls say what it is.
        let reason = if tool_calls.is_empty() {
            match self.reason {
                Some(FinishReason::ToolCalls) | None => FinishReason::Stop,
                Some(reason) => reason,
            }
        } else {
            FinishReason::ToolCalls
        };
        Ended {
            reason,
            tool_calls,
            prompt_tokens: self.prompt_tokens,
            completion_tokens: self.completion_tokens,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::ToolSpec;

    fn event(data: &str) -> Event {
        Event {
            event: None,
            data: data.into(),
        }
    }

    #[test]
    fn the_body_carries_tools_history_and_the_shape() {
        let mut request = Request::new(
            vec![
                Message::new(Role::System, "Be brief."),
                Message::new(Role::User, "Time?"),
                Message {
                    tool_calls: vec![ToolCall {
                        id: "c1".into(),
                        name: "now".into(),
                        arguments: "{}".into(),
                    }],
                    ..Message::new(Role::Assistant, "")
                },
                Message {
                    tool_call_id: Some("c1".into()),
                    ..Message::new(Role::Tool, "12:00")
                },
            ],
            7,
        );
        request.tools = vec![ToolSpec {
            name: "now".into(),
            description: "The time".into(),
            input_schema: json!({"type": "object"}),
        }];
        request.constraint = Some(Constraint::Json {
            schema: json!({"type": "object"}),
        });
        request.temperature = Some(0.2);
        let body = body("m", &request, 100, true);
        assert_eq!(body["max_tokens"], 100);
        assert!(body.get("max_completion_tokens").is_none());
        assert_eq!(body["messages"][2]["content"], Value::Null);
        assert_eq!(
            body["messages"][2]["tool_calls"][0]["function"]["name"],
            "now"
        );
        assert_eq!(body["messages"][3]["tool_call_id"], "c1");
        assert_eq!(body["tools"][0]["function"]["parameters"]["type"], "object");
        assert_eq!(body["response_format"]["type"], "json_schema");
        assert!((body["temperature"].as_f64().expect("temperature") - 0.2).abs() < 1e-6);
    }

    #[test]
    fn streams_text_and_assembles_tool_calls() {
        let mut stream = Box::new(Stream::default());
        let mut text = String::new();
        let mut emit = |token: String| text.push_str(&token);
        for data in [
            r#"{"choices":[{"delta":{"role":"assistant","content":"Hel"}}]}"#,
            r#"{"choices":[{"delta":{"content":"lo"}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"x","function":{"name":"now","arguments":"{\"a\""}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":":1}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":5}}"#,
        ] {
            assert!(!stream.on_event(&event(data), &mut emit).expect("chunk"));
        }
        assert!(stream.on_event(&event("[DONE]"), &mut emit).expect("done"));
        assert_eq!(text, "Hello");
        let ended = stream.finish();
        assert_eq!(ended.reason, FinishReason::ToolCalls);
        assert_eq!(ended.tool_calls[0].arguments, r#"{"a":1}"#);
        assert_eq!(ended.tool_calls[0].id, "x");
        assert_eq!((ended.prompt_tokens, ended.completion_tokens), (12, 5));
    }

    #[test]
    fn an_error_in_the_stream_fails() {
        let mut stream = Stream::default();
        let error = stream
            .on_event(
                &event(r#"{"error":{"message":"Rate limit reached"}}"#),
                &mut |_| {},
            )
            .expect_err("error");
        assert!(error.contains("Rate limit"), "{error}");
    }
}
