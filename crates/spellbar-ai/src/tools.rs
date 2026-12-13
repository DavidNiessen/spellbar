//! Tool calling with on-device models (AI-5).
//!
//! Spellbar's chat models (the Qwen family) were trained on one tool format, which this module
//! speaks whatever chat template the model file brings:
//!
//! - The tools are listed in the system message, one JSON object per line inside `<tools>`
//!   ([`prepare`]).
//! - The model calls one by answering `<tool_call>{"name": …, "arguments": {…}}</tool_call>`.
//!   While it writes a call, a grammar built from [`call_schema`] holds it to the names and
//!   argument schemas of the tools, so the call is always valid JSON of the right shape.
//! - A call it made is sent back the same way, and the tool's result as a user message inside
//!   `<tool_response>`.
//!
//! [`CallParser`] takes the calls out of the streamed answer, so the user sees the text
//! around them and never the markup.

use serde_json::{Value, json};

use crate::ipc::{Message, Role, ToolCall, ToolSpec};

/// The tag that opens a call.
pub const CALL_OPEN: &str = "<tool_call>";
/// The tag that ends a call.
pub const CALL_CLOSE: &str = "</tool_call>";

/// Whether `name` can be a tool's name: 1 to 64 letters, digits, `_` or `-`.
pub fn is_valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// The text added to the system message that tells the model about `tools`.
pub fn tools_prompt(tools: &[ToolSpec]) -> String {
    let mut out = String::from(
        "# Tools\n\nYou may call one or more functions to assist with the user query. Call a \
         function only when it helps; otherwise answer directly.\n\nYou are provided with \
         function signatures within <tools></tools> XML tags:\n<tools>",
    );
    for tool in tools {
        let line = json!({
            "type": "function",
            "function": {
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.input_schema,
            }
        });
        out.push('\n');
        out.push_str(&line.to_string());
    }
    out.push_str(
        "\n</tools>\n\nFor each function call, return a json object with function name and \
         arguments within <tool_call></tool_call> XML tags:\n<tool_call>\n{\"name\": \
         <function-name>, \"arguments\": <args-json-object>}\n</tool_call>",
    );
    out
}

/// A call as the model writes it.
pub fn call_text(call: &ToolCall) -> String {
    let arguments: Value = serde_json::from_str(&call.arguments)
        .unwrap_or_else(|_| Value::String(call.arguments.clone()));
    format!(
        "{CALL_OPEN}\n{}\n{CALL_CLOSE}",
        json!({ "name": call.name, "arguments": arguments })
    )
}

/// The conversation as a model without native tool support reads it: the tools in the system
/// message, calls in the answers' text and results as user messages. Without tools and tool
/// messages it is `messages` unchanged.
pub fn prepare(messages: &[Message], tools: &[ToolSpec]) -> Vec<Message> {
    let uses_tools = messages
        .iter()
        .any(|message| message.role == Role::Tool || !message.tool_calls.is_empty());
    if tools.is_empty() && !uses_tools {
        return messages.to_vec();
    }
    let mut out: Vec<Message> = Vec::with_capacity(messages.len() + 1);
    if !tools.is_empty() {
        let prompt = tools_prompt(tools);
        match messages.first() {
            Some(first) if first.role == Role::System => {
                out.push(Message::new(
                    Role::System,
                    format!("{}\n\n{prompt}", first.content.trim_end()),
                ));
            }
            _ => out.push(Message::new(Role::System, prompt)),
        }
    }
    let skip =
        usize::from(!tools.is_empty() && messages.first().is_some_and(|m| m.role == Role::System));
    for message in &messages[skip..] {
        match message.role {
            Role::Assistant if !message.tool_calls.is_empty() => {
                let mut content = message.content.trim().to_owned();
                for call in &message.tool_calls {
                    if !content.is_empty() {
                        content.push('\n');
                    }
                    content.push_str(&call_text(call));
                }
                out.push(Message::new(Role::Assistant, content));
            }
            Role::Tool => {
                let response = format!("<tool_response>\n{}\n</tool_response>", message.content);
                // Results of calls in one answer go into one user message.
                match out.last_mut() {
                    Some(last)
                        if last.role == Role::User
                            && last.content.ends_with("</tool_response>") =>
                    {
                        last.content.push('\n');
                        last.content.push_str(&response);
                    }
                    _ => out.push(Message::new(Role::User, response)),
                }
            }
            _ => out.push(Message::new(message.role, message.content.clone())),
        }
    }
    out
}

/// The JSON Schema of one call of any of `tools`: `{"name": <one of them>, "arguments":
/// <its schema>}`. A grammar made from it holds the model to valid calls.
pub fn call_schema(tools: &[ToolSpec]) -> Value {
    let variants: Vec<Value> = tools
        .iter()
        .map(|tool| {
            let mut arguments = tool.input_schema.clone();
            if !arguments.is_object() {
                arguments = json!({ "type": "object" });
            }
            json!({
                "type": "object",
                "properties": {
                    "name": { "const": tool.name },
                    "arguments": arguments,
                },
                "required": ["name", "arguments"],
                "additionalProperties": false,
            })
        })
        .collect();
    match variants.len() {
        1 => variants.into_iter().next().unwrap_or_default(),
        _ => json!({ "oneOf": variants }),
    }
}

/// Takes tool calls out of a streamed answer.
///
/// [`push`](Self::push) answers the text to show; text that may be the start of
/// [`CALL_OPEN`] is held back until it is clear. Everything from an opening tag to its
/// closing tag is a call. [`finish`](Self::finish) answers what is left and the calls.
#[derive(Debug, Default)]
pub struct CallParser {
    /// Text not yet shown or parsed.
    pending: String,
    /// Inside a call.
    in_call: bool,
    calls: Vec<ToolCall>,
    /// Calls that were not JSON, shown as text instead.
    broken: Vec<String>,
}

impl CallParser {
    /// Adds streamed text; answers the text to show now.
    pub fn push(&mut self, text: &str) -> String {
        self.pending.push_str(text);
        let mut shown = String::new();
        loop {
            if self.in_call {
                let Some(end) = self.pending.find(CALL_CLOSE) else {
                    return shown;
                };
                let body: String = self.pending[..end].to_owned();
                self.pending.drain(..end + CALL_CLOSE.len());
                self.in_call = false;
                self.take_call(&body);
            } else if let Some(start) = self.pending.find(CALL_OPEN) {
                shown.push_str(&self.pending[..start]);
                self.pending.drain(..start + CALL_OPEN.len());
                self.in_call = true;
            } else {
                // Hold back a tail that could grow into the opening tag.
                let keep = (1..CALL_OPEN.len())
                    .rev()
                    .find(|&n| self.pending.ends_with(&CALL_OPEN[..n]))
                    .unwrap_or(0);
                let cut = self.pending.len() - keep;
                shown.push_str(&self.pending[..cut]);
                self.pending.drain(..cut);
                return shown;
            }
        }
    }

    fn take_call(&mut self, body: &str) {
        let index = self.calls.len() + 1;
        match parse_call(body, index) {
            Some(call) => self.calls.push(call),
            None => self.broken.push(body.trim().to_owned()),
        }
    }

    /// The end of the answer: the text still held back, and the calls.
    pub fn finish(mut self) -> (String, Vec<ToolCall>) {
        let mut rest = String::new();
        if self.in_call {
            // The answer ended inside a call (no closing tag): take what is there.
            let body = std::mem::take(&mut self.pending);
            self.take_call(&body);
        } else {
            rest = std::mem::take(&mut self.pending);
        }
        for broken in &self.broken {
            if !rest.is_empty() {
                rest.push('\n');
            }
            rest.push_str(broken);
        }
        (rest, self.calls)
    }
}

/// Reads one call's JSON; `index` numbers its ID.
fn parse_call(body: &str, index: usize) -> Option<ToolCall> {
    let value: Value = serde_json::from_str(body.trim()).ok()?;
    let name = value.get("name")?.as_str()?.to_owned();
    let arguments = match value.get("arguments").or_else(|| value.get("parameters")) {
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
        None => "{}".into(),
    };
    Some(ToolCall {
        id: format!("call_{index}"),
        name,
        arguments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weather() -> ToolSpec {
        ToolSpec {
            name: "get_weather".into(),
            description: "The weather in a city".into(),
            input_schema: json!({
                "type": "object",
                "properties": { "city": { "type": "string" } },
                "required": ["city"],
            }),
        }
    }

    #[test]
    fn names_are_checked() {
        assert!(is_valid_name("search_files"));
        assert!(is_valid_name("mcp-files__read"));
        assert!(!is_valid_name(""));
        assert!(!is_valid_name("has space"));
        assert!(!is_valid_name(&"a".repeat(65)));
    }

    #[test]
    fn tools_go_into_the_system_message() {
        let messages = vec![
            Message::new(Role::System, "Be brief."),
            Message::new(Role::User, "Weather in Paris?"),
        ];
        let prepared = prepare(&messages, &[weather()]);
        assert_eq!(prepared.len(), 2);
        assert!(prepared[0].content.starts_with("Be brief.\n\n# Tools"));
        assert!(prepared[0].content.contains("\"name\":\"get_weather\""));
        assert_eq!(prepared[1], messages[1]);
        // Without tools nothing changes.
        assert_eq!(prepare(&messages, &[]), messages);
    }

    #[test]
    fn calls_and_results_become_text() {
        let call = ToolCall {
            id: "call_1".into(),
            name: "get_weather".into(),
            arguments: r#"{"city":"Paris"}"#.into(),
        };
        let messages = vec![
            Message::new(Role::User, "Weather in Paris and Rome?"),
            Message::calling("Let me check.", vec![call.clone(), call]),
            Message::tool_result("call_1", "Sunny"),
            Message::tool_result("call_2", "Rain"),
        ];
        let prepared = prepare(&messages, &[weather()]);
        assert_eq!(prepared.len(), 4);
        assert_eq!(prepared[0].role, Role::System);
        assert!(
            prepared[2]
                .content
                .starts_with("Let me check.\n<tool_call>\n{")
        );
        assert!(
            prepared[2]
                .content
                .contains(r#""arguments":{"city":"Paris"}"#)
        );
        assert_eq!(prepared[3].role, Role::User);
        assert_eq!(
            prepared[3].content,
            "<tool_response>\nSunny\n</tool_response>\n<tool_response>\nRain\n</tool_response>"
        );
    }

    #[test]
    fn the_call_schema_names_each_tool() {
        let schema = call_schema(&[weather()]);
        assert_eq!(schema["properties"]["name"]["const"], "get_weather");
        let mut other = weather();
        other.name = "now".into();
        other.input_schema = Value::Null;
        let schema = call_schema(&[weather(), other]);
        assert_eq!(schema["oneOf"].as_array().map(Vec::len), Some(2));
        assert_eq!(
            schema["oneOf"][1]["properties"]["arguments"]["type"],
            "object"
        );
    }

    #[test]
    fn calls_are_taken_out_of_the_stream() {
        let answer = "Checking. <tool_call>\n{\"name\": \"get_weather\", \"arguments\": {\"city\": \"Paris\"}}\n</tool_call>";
        let mut parser = CallParser::default();
        let mut shown = String::new();
        // Two bytes at a time, so tags are split everywhere.
        let mut rest = answer;
        while !rest.is_empty() {
            let cut = rest.char_indices().nth(2).map_or(rest.len(), |(i, _)| i);
            shown.push_str(&parser.push(&rest[..cut]));
            rest = &rest[cut..];
        }
        let (tail, calls) = parser.finish();
        assert_eq!(format!("{shown}{tail}"), "Checking. ");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "call_1");
        assert_eq!(calls[0].name, "get_weather");
        assert_eq!(calls[0].arguments, r#"{"city":"Paris"}"#);
    }

    #[test]
    fn text_that_only_looks_like_a_tag_is_shown() {
        let mut parser = CallParser::default();
        assert_eq!(parser.push("a <tool"), "a ");
        assert_eq!(parser.push("box> b"), "<toolbox> b");
        let (rest, calls) = parser.finish();
        assert!(rest.is_empty() && calls.is_empty());
    }

    #[test]
    fn unclosed_and_broken_calls() {
        let mut parser = CallParser::default();
        parser.push("<tool_call>{\"name\": \"now\"}");
        let (rest, calls) = parser.finish();
        assert_eq!(rest, "");
        assert_eq!(calls[0].arguments, "{}");

        let mut parser = CallParser::default();
        parser.push("<tool_call>not json</tool_call>");
        let (rest, calls) = parser.finish();
        assert_eq!(rest, "not json");
        assert!(calls.is_empty());
    }
}
