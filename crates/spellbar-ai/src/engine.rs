//! The generation loop of the sidecar, written against a [`Model`] so that fitting the
//! conversation into the context window, streaming whole characters, cancelling and the
//! answer's limits are tested without a real model.

use std::time::Instant;

use serde_json::Value;

use crate::ipc::{
    Constraint, FinishReason, GenerateRequest, Message, Outcome, Role, ToolCall, Usage,
};
use crate::tools::{self, CallParser};

/// What shape the model's answer must have while it is sampled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape<'a> {
    /// Any text.
    Free,
    /// Any text, but a tool call (from [`tools::CALL_OPEN`] on) must follow this JSON
    /// Schema ([`tools::call_schema`]).
    ToolCalls(&'a Value),
    /// The whole answer is JSON that follows this schema.
    Json(&'a Value),
}

/// A loaded model as the loop uses it.
pub trait Model {
    /// The context window of the loaded model, in tokens.
    fn context_length(&self) -> u32;

    /// How many tokens `messages` take once the chat template is applied (with the opening
    /// of the assistant's turn).
    ///
    /// # Errors
    ///
    /// A message for the user, when the template cannot be applied.
    fn count_tokens(&mut self, messages: &[Message]) -> Result<u32, String>;

    /// Reads `messages` (with the chat template applied), forgetting any earlier
    /// conversation, so that [`next`](Self::next) continues it.
    ///
    /// # Errors
    ///
    /// A message for the user.
    fn start(
        &mut self,
        messages: &[Message],
        sampling: crate::ipc::Sampling,
        shape: Shape<'_>,
    ) -> Result<(), String>;

    /// Picks the next token and returns its bytes, or `None` when the model ended its turn.
    /// The bytes may end inside a UTF-8 character that the next token completes.
    ///
    /// # Errors
    ///
    /// A message for the user.
    fn next(&mut self) -> Result<Option<Vec<u8>>, String>;
}

impl<M: Model + ?Sized> Model for &mut M {
    fn context_length(&self) -> u32 {
        (**self).context_length()
    }

    fn count_tokens(&mut self, messages: &[Message]) -> Result<u32, String> {
        (**self).count_tokens(messages)
    }

    fn start(
        &mut self,
        messages: &[Message],
        sampling: crate::ipc::Sampling,
        shape: Shape<'_>,
    ) -> Result<(), String> {
        (**self).start(messages, sampling, shape)
    }

    fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
        (**self).next()
    }
}

/// Joins token bytes into whole UTF-8 characters.
#[derive(Debug, Default)]
pub struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    /// Adds bytes and returns the text that is complete now. Bytes that can never be valid
    /// UTF-8 become U+FFFD.
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(text) => {
                    out.push_str(text);
                    self.pending.clear();
                    return out;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    out.push_str(&String::from_utf8_lossy(&self.pending[..valid]));
                    // An incomplete character at the end: wait for more.
                    let Some(length) = error.error_len() else {
                        self.pending.drain(..valid);
                        return out;
                    };
                    // An invalid sequence: replace it and go on.
                    out.push(char::REPLACEMENT_CHARACTER);
                    self.pending.drain(..valid + length);
                }
            }
        }
    }

    /// What is left at the end, as replacement characters.
    pub fn finish(&mut self) -> String {
        let rest = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        rest
    }
}

/// The conversation that fits into `context_length` tokens with room for an answer, and how
/// many messages were left out.
///
/// The system message (when first) and the last message always stay; messages after the
/// system message are dropped oldest first, a user message together with the answer after
/// it, until the rest fits with `reserve` tokens to spare for the answer.
///
/// # Errors
///
/// A message for the user when even the system message and the last message do not fit.
pub fn fit_messages(
    messages: &[Message],
    context_length: u32,
    reserve: u32,
    mut count: impl FnMut(&[Message]) -> Result<u32, String>,
) -> Result<(Vec<Message>, u32), String> {
    let budget = context_length.saturating_sub(reserve).max(1);
    let mut kept = messages.to_vec();
    let mut dropped = 0;
    loop {
        let tokens = count(&kept)?;
        if tokens <= budget {
            return Ok((kept, dropped));
        }
        let first = usize::from(kept.first().is_some_and(|m| m.role == Role::System));
        // Keep the last message (the question) and the system message.
        if kept.len() <= first + 1 {
            return Err(format!(
                "The text is too long for the model: {tokens} tokens, and this model reads at \
                 most {budget} next to its answer. Shorten it, or raise the context length in \
                 Settings › AI."
            ));
        }
        kept.remove(first);
        dropped += 1;
        // Never start the history with an answer.
        if kept.len() > first + 1 && kept[first].role == Role::Assistant {
            kept.remove(first);
            dropped += 1;
        }
    }
}

/// Runs `request` on `model`, sending text with `emit` as it comes. `cancelled` is asked
/// between tokens.
pub fn generate(
    model: &mut dyn Model,
    request: &GenerateRequest,
    load_ms: u64,
    cancelled: &dyn Fn() -> bool,
    emit: &mut dyn FnMut(&str),
) -> Outcome {
    match run(model, request, load_ms, cancelled, emit) {
        Ok((reason, usage, tool_calls)) => Outcome::Finished {
            reason,
            usage,
            tool_calls,
        },
        Err(error) => Outcome::Failed { error },
    }
}

fn run(
    model: &mut dyn Model,
    request: &GenerateRequest,
    load_ms: u64,
    cancelled: &dyn Fn() -> bool,
    emit: &mut dyn FnMut(&str),
) -> Result<(FinishReason, Usage, Vec<ToolCall>), String> {
    let context = model.context_length();
    let max_tokens = request.max_tokens.max(1);
    // Room for the answer while fitting: what was asked, but never more than half the window,
    // so a long answer limit does not push out the whole history.
    let reserve = max_tokens.min(context / 2);
    let prepared = tools::prepare(&request.messages, &request.tools);
    let (messages, dropped) = fit_messages(&prepared, context, reserve, |messages| {
        model.count_tokens(messages)
    })?;
    let prompt_tokens = model.count_tokens(&messages)?;
    if cancelled() {
        return Ok((
            FinishReason::Cancelled,
            Usage {
                prompt_tokens,
                dropped_messages: dropped,
                load_ms,
                ..Usage::default()
            },
            Vec::new(),
        ));
    }
    let call_schema = (!request.tools.is_empty()).then(|| tools::call_schema(&request.tools));
    let shape = match (&request.constraint, &call_schema) {
        (Some(Constraint::Json { schema }), _) => Shape::Json(schema),
        (None, Some(schema)) => Shape::ToolCalls(schema),
        (None, None) => Shape::Free,
    };
    model.start(&messages, request.sampling, shape)?;
    let mut parser = call_schema.is_some().then(CallParser::default);
    let started = Instant::now();
    let room = context.saturating_sub(prompt_tokens);
    let limit = max_tokens.min(room);
    let mut stream = Utf8Stream::default();
    let mut produced = 0u32;
    let reason = loop {
        if cancelled() {
            break FinishReason::Cancelled;
        }
        if produced >= limit {
            break FinishReason::Length;
        }
        let Some(bytes) = model.next()? else {
            break FinishReason::Stop;
        };
        produced += 1;
        let mut text = stream.push(&bytes);
        if let Some(parser) = &mut parser {
            text = parser.push(&text);
        }
        if !text.is_empty() {
            emit(&text);
        }
    };
    let mut rest = stream.finish();
    let mut calls = Vec::new();
    if let Some(mut parser) = parser {
        let shown = parser.push(&rest);
        let (tail, found) = parser.finish();
        rest = shown + &tail;
        calls = found;
    }
    if !rest.is_empty() {
        emit(&rest);
    }
    let reason = if !calls.is_empty() && reason != FinishReason::Cancelled {
        FinishReason::ToolCalls
    } else {
        reason
    };
    let seconds = started.elapsed().as_secs_f32();
    #[expect(clippy::cast_precision_loss, reason = "token counts are small")]
    let tokens_per_second = if seconds > 0.0 {
        produced as f32 / seconds
    } else {
        0.0
    };
    Ok((
        reason,
        Usage {
            prompt_tokens,
            completion_tokens: produced,
            dropped_messages: dropped,
            load_ms,
            tokens_per_second,
        },
        calls,
    ))
}

/// A model that answers from a script, for tests and for working on the UI without a model
/// file: the sidecar runs one for a model file ending in [`Scripted::EXTENSION`] when
/// `SPELLBAR_AI_SCRIPTED` is set.
///
/// It counts one token per four bytes of text, and answers with the reply whose key the last
/// user message contains (the `"*"` reply otherwise), a few characters per token.
#[derive(Debug, Clone, Default)]
pub struct Scripted {
    /// Context window.
    pub context_length: u32,
    /// Replies by a word the question contains; `"*"` answers anything else.
    pub replies: Vec<(String, String)>,
    /// Milliseconds to wait before each token, to look like a model.
    pub delay_ms: u64,
    answer: Vec<u8>,
    at: usize,
}

impl Scripted {
    /// The file extension of scripted models: a JSON object with `contextLength`, `delayMs`
    /// and `replies` (an object from words to answers).
    pub const EXTENSION: &'static str = "scripted.json";

    /// A scripted model with `replies`.
    pub fn new(context_length: u32, replies: &[(&str, &str)]) -> Self {
        Self {
            context_length,
            replies: replies
                .iter()
                .map(|(key, reply)| ((*key).to_owned(), (*reply).to_owned()))
                .collect(),
            ..Self::default()
        }
    }

    /// Reads a scripted model file.
    ///
    /// # Errors
    ///
    /// A message when it is not one.
    pub fn parse(json: &str) -> Result<Self, String> {
        let value: Value =
            serde_json::from_str(json).map_err(|error| format!("not a scripted model: {error}"))?;
        let context_length = value["contextLength"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(4096);
        let delay_ms = value["delayMs"].as_u64().unwrap_or(0);
        let replies = value["replies"]
            .as_object()
            .ok_or("a scripted model needs `replies`")?
            .iter()
            .map(|(key, reply)| (key.clone(), reply.as_str().unwrap_or_default().to_owned()))
            .collect();
        Ok(Self {
            context_length,
            replies,
            delay_ms,
            ..Self::default()
        })
    }

    fn count(messages: &[Message]) -> u32 {
        let bytes: usize = messages.iter().map(|m| m.content.len() + 8).sum();
        u32::try_from(bytes.div_ceil(4)).unwrap_or(u32::MAX)
    }
}

impl Model for Scripted {
    fn context_length(&self) -> u32 {
        self.context_length
    }

    fn count_tokens(&mut self, messages: &[Message]) -> Result<u32, String> {
        Ok(Self::count(messages))
    }

    fn start(
        &mut self,
        messages: &[Message],
        _sampling: crate::ipc::Sampling,
        _shape: Shape<'_>,
    ) -> Result<(), String> {
        let question = messages
            .iter()
            .rev()
            .find(|m| m.role == Role::User)
            .map(|m| m.content.to_lowercase())
            .unwrap_or_default();
        let reply = self
            .replies
            .iter()
            .find(|(key, _)| key != "*" && question.contains(&key.to_lowercase()))
            .or_else(|| self.replies.iter().find(|(key, _)| key == "*"))
            .map(|(_, reply)| reply.clone())
            .unwrap_or_default();
        self.answer = reply.into_bytes();
        self.at = 0;
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
        if self.at >= self.answer.len() {
            return Ok(None);
        }
        if self.delay_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(self.delay_ms));
        }
        // Three bytes per token, so characters are split between tokens now and then.
        let end = (self.at + 3).min(self.answer.len());
        let piece = self.answer[self.at..end].to_vec();
        self.at = end;
        Ok(Some(piece))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::ipc::{ModelSpec, Sampling};

    fn request(messages: Vec<Message>, max_tokens: u32) -> GenerateRequest {
        GenerateRequest {
            model: ModelSpec {
                path: "test".into(),
                context_length: 0,
                threads: 0,
                gpu: false,
            },
            messages,
            max_tokens,
            sampling: Sampling::default(),
            tools: Vec::new(),
            constraint: None,
        }
    }

    #[test]
    fn utf8_characters_split_between_tokens_arrive_whole() {
        let mut stream = Utf8Stream::default();
        let bytes = "Grüße 👋".as_bytes();
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let text = stream.push(chunk);
            assert!(!text.contains(char::REPLACEMENT_CHARACTER));
            out.push_str(&text);
        }
        out.push_str(&stream.finish());
        assert_eq!(out, "Grüße 👋");
    }

    #[test]
    fn invalid_bytes_become_replacement_characters() {
        let mut stream = Utf8Stream::default();
        assert_eq!(stream.push(b"a\xffb"), "a\u{fffd}b");
        assert_eq!(stream.push(b"\xe2\x82"), "");
        assert_eq!(stream.finish(), "\u{fffd}");
    }

    #[expect(clippy::unnecessary_wraps, reason = "the shape fit_messages takes")]
    fn words(messages: &[Message]) -> Result<u32, String> {
        Ok(messages
            .iter()
            .map(|m| u32::try_from(m.content.split_whitespace().count()).unwrap_or(0) + 1)
            .sum())
    }

    #[test]
    fn fitting_drops_the_oldest_turns_and_keeps_the_system_message() {
        let messages = vec![
            Message::new(Role::System, "be brief"),
            Message::new(Role::User, "one two three"),
            Message::new(Role::Assistant, "four five six"),
            Message::new(Role::User, "seven"),
        ];
        let (kept, dropped) = fit_messages(&messages, 12, 6, words).expect("fits");
        assert_eq!(dropped, 2);
        assert_eq!(kept, vec![messages[0].clone(), messages[3].clone()]);
        let (all, none) = fit_messages(&messages, 100, 10, words).expect("fits");
        assert_eq!((all.len(), none), (4, 0));
    }

    #[test]
    fn fitting_fails_when_the_question_alone_is_too_long() {
        let messages = vec![Message::new(Role::User, "a b c d e f g h")];
        let error = fit_messages(&messages, 8, 4, words).expect_err("too long");
        assert!(error.contains("too long"), "{error}");
    }

    #[test]
    fn generation_streams_the_answer_and_counts_it() {
        let mut model = Scripted::new(4096, &[("weather", "Sunny ☀️ all day."), ("*", "?")]);
        let mut out = String::new();
        let outcome = generate(
            &mut model,
            &request(vec![Message::new(Role::User, "The Weather?")], 100),
            5,
            &|| false,
            &mut |text| out.push_str(text),
        );
        assert_eq!(out, "Sunny ☀️ all day.");
        let Outcome::Finished { reason, usage, .. } = outcome else {
            panic!("failed: {outcome:?}");
        };
        assert_eq!(reason, FinishReason::Stop);
        assert_eq!(usage.completion_tokens, 7);
        assert_eq!(usage.load_ms, 5);
    }

    #[test]
    fn generation_stops_at_the_token_limit_and_when_cancelled() {
        let mut model = Scripted::new(4096, &[("*", "abcdefghijklmnop")]);
        let mut out = String::new();
        let outcome = generate(
            &mut model,
            &request(vec![Message::new(Role::User, "hi")], 2),
            0,
            &|| false,
            &mut |text| out.push_str(text),
        );
        assert_eq!(out, "abcdef");
        assert!(matches!(
            outcome,
            Outcome::Finished {
                reason: FinishReason::Length,
                ..
            }
        ));

        let calls = Cell::new(0);
        let mut out = String::new();
        let outcome = generate(
            &mut model,
            &request(vec![Message::new(Role::User, "hi")], 100),
            0,
            &|| {
                calls.set(calls.get() + 1);
                calls.get() > 3
            },
            &mut |text| out.push_str(text),
        );
        assert_eq!(out, "abcdef");
        assert!(matches!(
            outcome,
            Outcome::Finished {
                reason: FinishReason::Cancelled,
                ..
            }
        ));
    }

    #[test]
    fn tool_calls_end_the_answer() {
        let mut model = Scripted::new(
            4096,
            &[(
                "*",
                "One moment.<tool_call>{\"name\": \"now\", \"arguments\": {}}</tool_call>",
            )],
        );
        let mut request = request(vec![Message::new(Role::User, "What time is it?")], 100);
        request.tools = vec![crate::ipc::ToolSpec {
            name: "now".into(),
            description: "The time".into(),
            input_schema: serde_json::json!({"type": "object"}),
        }];
        let mut out = String::new();
        let outcome = generate(&mut model, &request, 0, &|| false, &mut |text| {
            out.push_str(text);
        });
        assert_eq!(out, "One moment.");
        let Outcome::Finished {
            reason, tool_calls, ..
        } = outcome
        else {
            panic!("failed: {outcome:?}");
        };
        assert_eq!(reason, FinishReason::ToolCalls);
        assert_eq!(tool_calls[0].name, "now");
        // Without tools the same text is only text.
        request.tools.clear();
        let mut out = String::new();
        generate(&mut model, &request, 0, &|| false, &mut |text| {
            out.push_str(text);
        });
        assert!(out.contains("<tool_call>"));
    }

    #[test]
    fn scripted_models_parse() {
        let model = Scripted::parse(r#"{"contextLength": 512, "replies": {"*": "Hello"}}"#)
            .expect("parses");
        assert_eq!(model.context_length, 512);
        assert!(Scripted::parse("{}").is_err());
    }
}
