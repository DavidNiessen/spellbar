//! The tool loop (AI-5): asks the model, runs the tools it calls once the user allowed them,
//! sends their results back and asks again, until the model answers in text, the step limit
//! is reached or the user stops it.
//!
//! The loop is the same for every provider: anything that implements [`Backend`] (the AI
//! sidecar, an external endpoint, a scripted model in tests). It blocks the thread it runs
//! on; the app runs it on a thread of its own per answer.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use crate::ipc::{Constraint, FinishReason, Message, Outcome, ToolCall, ToolSpec, Usage};
use crate::{Sink, StreamEvent};

/// The most model calls one answer makes by default: the last one is offered no tools, so it
/// has to answer in text.
pub const DEFAULT_MAX_STEPS: usize = 6;

/// The longest tool result the model reads, in characters; longer ones are cut.
pub const MAX_RESULT_CHARS: usize = 12_000;

/// How often a waiting loop looks at its cancel flag.
const POLL: Duration = Duration::from_millis(50);

/// One request to a model, whichever provider runs it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Request {
    /// The conversation to continue, the system message first.
    pub messages: Vec<Message>,
    /// Seed of the random choice; Regenerate changes it.
    pub seed: u32,
    /// Tools the model may call.
    pub tools: Vec<ToolSpec>,
    /// Sampling temperature; the provider's default when `None`.
    pub temperature: Option<f32>,
    /// A shape the answer must have.
    pub constraint: Option<Constraint>,
    /// The preset whose model and provider answer; the default ones when `None`.
    pub preset: Option<String>,
    /// The feature asking, for the per-feature provider choice: `chat`, `quick-ai`,
    /// `commands`, `translate`, `extensions`.
    pub feature: Option<String>,
}

impl Request {
    /// A request for `messages` with the default settings.
    pub fn new(messages: Vec<Message>, seed: u32) -> Self {
        Self {
            messages,
            seed,
            ..Self::default()
        }
    }
}

/// Something that answers requests: the sidecar, an external provider, a test model.
pub trait Backend: Send + Sync {
    /// Starts an answer; its text and end go to `sink`. Answers a number for
    /// [`cancel`](Self::cancel).
    ///
    /// # Errors
    ///
    /// A message for the user when no answer can start, such as when no model is installed.
    fn generate(&self, request: Request, sink: Sink) -> Result<u64, String>;

    /// Stops an answer early; its sink still gets its end.
    fn cancel(&self, call: u64);
}

/// What the user decided about a tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Run it.
    Allow,
    /// Do not; the model is told why.
    Deny(String),
}

/// Runs the tools of one answer.
pub trait Toolbox {
    /// Decides whether `call` of `tool` may run, asking the user when its policy says so.
    /// Blocks until decided; answers [`Decision::Deny`] when `cancel` is set meanwhile.
    fn decide(&self, tool: &ToolSpec, call: &ToolCall, cancel: &CancelToken) -> Decision;

    /// Runs an allowed call; answers its result as text for the model.
    ///
    /// # Errors
    ///
    /// What went wrong, which the model reads as the result.
    fn run(&self, tool: &ToolSpec, call: &ToolCall, cancel: &CancelToken)
    -> Result<String, String>;
}

/// Stops an answer from another thread.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// Asks the answer to stop.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether it was asked to stop.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// What happens during an answer, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentEvent {
    /// A model call started (`step` counts from 1).
    Step(usize),
    /// The text of the current step so far.
    Text(String),
    /// The model calls a tool; the decision follows.
    Call(ToolCall),
    /// The user (or the tool's policy) decided about a call.
    Decided {
        /// The call.
        id: String,
        /// Whether it runs.
        allowed: bool,
    },
    /// A call ran, or was refused: what the model reads.
    Result {
        /// The call.
        id: String,
        /// The result, or why there is none.
        result: Result<String, String>,
    },
    /// A message of the conversation is complete: an answer (with its calls) or a tool's
    /// result. Keep these to continue the conversation later.
    Message(Message),
}

/// How an answer ended.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentOutcome {
    /// Why the last model call ended; `None` when it failed.
    pub reason: Option<FinishReason>,
    /// Why it failed.
    pub error: Option<String>,
    /// Model calls made.
    pub steps: usize,
    /// Counts of the last model call.
    pub usage: Usage,
}

/// The tool loop's settings.
#[derive(Debug, Clone, Copy)]
pub struct Agent {
    /// The most model calls per answer.
    pub max_steps: usize,
}

impl Default for Agent {
    fn default() -> Self {
        Self {
            max_steps: DEFAULT_MAX_STEPS,
        }
    }
}

impl Agent {
    /// Answers `request`, calling tools through `toolbox`, and reports everything to `on`.
    pub fn run(
        &self,
        backend: &dyn Backend,
        mut request: Request,
        toolbox: &dyn Toolbox,
        cancel: &CancelToken,
        on: &mut dyn FnMut(AgentEvent),
    ) -> AgentOutcome {
        let tools = std::mem::take(&mut request.tools);
        let mut steps = 0;
        loop {
            steps += 1;
            on(AgentEvent::Step(steps));
            let last_step = steps >= self.max_steps.max(1);
            let mut step = request.clone();
            if !last_step {
                step.tools.clone_from(&tools);
            }
            let (text, outcome) = generate_blocking(backend, step, cancel, on);
            let (reason, usage, calls) = match outcome {
                Outcome::Finished {
                    reason,
                    usage,
                    tool_calls,
                } => (reason, usage, tool_calls),
                Outcome::Failed { error } => {
                    if !text.trim().is_empty() {
                        on(AgentEvent::Message(Message::new(
                            crate::ipc::Role::Assistant,
                            text.trim(),
                        )));
                    }
                    return AgentOutcome {
                        reason: None,
                        error: Some(error),
                        steps,
                        usage: Usage::default(),
                    };
                }
            };
            // A model that calls tools when offered none is not given another step.
            let (reason, calls) = if last_step && reason == FinishReason::ToolCalls {
                (FinishReason::Stop, Vec::new())
            } else {
                (reason, calls)
            };
            let answer = Message::calling(text.trim(), calls.clone());
            if !answer.content.is_empty() || !calls.is_empty() {
                on(AgentEvent::Message(answer.clone()));
            }
            request.messages.push(answer);
            if calls.is_empty() || reason != FinishReason::ToolCalls || cancel.is_cancelled() {
                return AgentOutcome {
                    reason: Some(if cancel.is_cancelled() {
                        FinishReason::Cancelled
                    } else {
                        reason
                    }),
                    error: None,
                    steps,
                    usage,
                };
            }
            for call in calls {
                on(AgentEvent::Call(call.clone()));
                let result = call_tool(&tools, &call, toolbox, cancel, on);
                on(AgentEvent::Result {
                    id: call.id.clone(),
                    result: result.clone(),
                });
                let text = match result {
                    Ok(text) => text,
                    Err(error) => format!("Error: {error}"),
                };
                let message = Message::tool_result(call.id, cut(&text));
                on(AgentEvent::Message(message.clone()));
                request.messages.push(message);
            }
            if cancel.is_cancelled() {
                return AgentOutcome {
                    reason: Some(FinishReason::Cancelled),
                    error: None,
                    steps,
                    usage,
                };
            }
        }
    }
}

/// Checks, decides and runs one call.
fn call_tool(
    tools: &[ToolSpec],
    call: &ToolCall,
    toolbox: &dyn Toolbox,
    cancel: &CancelToken,
    on: &mut dyn FnMut(AgentEvent),
) -> Result<String, String> {
    let Some(tool) = tools.iter().find(|tool| tool.name == call.name) else {
        on(AgentEvent::Decided {
            id: call.id.clone(),
            allowed: false,
        });
        return Err(format!("There is no tool named {:?}.", call.name));
    };
    if let Err(error) = check_arguments(tool, &call.arguments) {
        on(AgentEvent::Decided {
            id: call.id.clone(),
            allowed: false,
        });
        return Err(error);
    }
    let decision = if cancel.is_cancelled() {
        Decision::Deny("The user stopped the answer.".into())
    } else {
        toolbox.decide(tool, call, cancel)
    };
    on(AgentEvent::Decided {
        id: call.id.clone(),
        allowed: decision == Decision::Allow,
    });
    match decision {
        Decision::Allow => toolbox.run(tool, call, cancel),
        Decision::Deny(reason) => Err(reason),
    }
}

/// Checks a call's arguments against the tool's schema.
///
/// # Errors
///
/// What is wrong, for the model to fix.
pub fn check_arguments(tool: &ToolSpec, arguments: &str) -> Result<serde_json::Value, String> {
    let value: serde_json::Value = serde_json::from_str(arguments)
        .map_err(|error| format!("The arguments are not JSON: {error}"))?;
    if !value.is_object() {
        return Err("The arguments must be a JSON object.".into());
    }
    if let Ok(validator) = jsonschema::validator_for(&tool.input_schema) {
        let problems: Vec<String> = validator
            .iter_errors(&value)
            .take(5)
            .map(|error| {
                let path = error.instance_path().to_string();
                if path.is_empty() {
                    error.to_string()
                } else {
                    format!("{path}: {error}")
                }
            })
            .collect();
        if !problems.is_empty() {
            return Err(format!(
                "The arguments do not match the tool's schema: {}",
                problems.join("; ")
            ));
        }
    }
    Ok(value)
}

/// `text`, cut to [`MAX_RESULT_CHARS`].
fn cut(text: &str) -> String {
    match text.char_indices().nth(MAX_RESULT_CHARS) {
        Some((at, _)) => format!("{}\n… (cut: the result was longer)", &text[..at]),
        None => text.to_owned(),
    }
}

/// Runs one model call to its end, reporting its text as it grows.
fn generate_blocking(
    backend: &dyn Backend,
    request: Request,
    cancel: &CancelToken,
    on: &mut dyn FnMut(AgentEvent),
) -> (String, Outcome) {
    let (send, receive) = mpsc::channel();
    let sink: Sink = Box::new(move |event| {
        let _ = send.send(event);
    });
    let call = match backend.generate(request, sink) {
        Ok(call) => call,
        Err(error) => return (String::new(), Outcome::Failed { error }),
    };
    let mut text = String::new();
    let mut cancelled = false;
    loop {
        if !cancelled && cancel.is_cancelled() {
            cancelled = true;
            backend.cancel(call);
        }
        match receive.recv_timeout(POLL) {
            Ok(StreamEvent::Token(token)) => {
                text.push_str(&token);
                on(AgentEvent::Text(text.clone()));
            }
            Ok(StreamEvent::Done(outcome)) => return (text, outcome),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return (
                    text,
                    Outcome::Failed {
                        error: "The answer ended without finishing".into(),
                    },
                );
            }
        }
    }
}

/// Test doubles for code that runs answers: a backend that answers from a script.
pub mod testing {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use super::{Backend, Request};
    use crate::ipc::{FinishReason, Outcome, ToolCall, Usage};
    use crate::{Sink, StreamEvent};

    /// One scripted answer.
    #[derive(Debug, Clone, PartialEq)]
    pub enum Reply {
        /// Text, then the end.
        Text(String),
        /// Text, then calls of tools: `(name, arguments JSON)`.
        Calls(String, Vec<(String, String)>),
        /// A failure.
        Fail(String),
    }

    /// A backend that answers each request with the next [`Reply`], and keeps the requests.
    #[derive(Debug, Default)]
    pub struct ScriptedBackend {
        replies: Mutex<VecDeque<Reply>>,
        /// The requests it got.
        pub requests: Mutex<Vec<Request>>,
    }

    impl ScriptedBackend {
        /// A backend with `replies`, in order; it answers "…" once they are used up.
        pub fn new(replies: impl IntoIterator<Item = Reply>) -> Self {
            Self {
                replies: Mutex::new(replies.into_iter().collect()),
                requests: Mutex::default(),
            }
        }
    }

    impl Backend for ScriptedBackend {
        fn generate(&self, request: Request, mut sink: Sink) -> Result<u64, String> {
            let mut requests = self.requests.lock().map_err(|_| "poisoned")?;
            requests.push(request);
            let call = requests.len() as u64;
            drop(requests);
            let reply = self
                .replies
                .lock()
                .map_err(|_| "poisoned")?
                .pop_front()
                .unwrap_or_else(|| Reply::Text("…".into()));
            let finished = |reason, tool_calls| Outcome::Finished {
                reason,
                usage: Usage::default(),
                tool_calls,
            };
            match reply {
                Reply::Text(text) => {
                    for word in text.split_inclusive(' ') {
                        sink(StreamEvent::Token(word.to_owned()));
                    }
                    sink(StreamEvent::Done(finished(FinishReason::Stop, Vec::new())));
                }
                Reply::Calls(text, calls) => {
                    if !text.is_empty() {
                        sink(StreamEvent::Token(text));
                    }
                    let calls = calls
                        .into_iter()
                        .enumerate()
                        .map(|(index, (name, arguments))| ToolCall {
                            id: format!("call_{}", index + 1),
                            name,
                            arguments,
                        })
                        .collect();
                    sink(StreamEvent::Done(finished(FinishReason::ToolCalls, calls)));
                }
                Reply::Fail(error) => sink(StreamEvent::Done(Outcome::Failed { error })),
            }
            Ok(call)
        }

        fn cancel(&self, _call: u64) {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;

    use super::testing::{Reply, ScriptedBackend};
    use super::*;
    use crate::ipc::Role;

    struct Tools {
        allow: bool,
        ran: Mutex<Vec<String>>,
    }

    impl Toolbox for Tools {
        fn decide(&self, _tool: &ToolSpec, _call: &ToolCall, _cancel: &CancelToken) -> Decision {
            if self.allow {
                Decision::Allow
            } else {
                Decision::Deny("The user denied this call.".into())
            }
        }

        fn run(
            &self,
            tool: &ToolSpec,
            call: &ToolCall,
            _cancel: &CancelToken,
        ) -> Result<String, String> {
            self.ran
                .lock()
                .map_err(|_| "poisoned")?
                .push(format!("{}{}", tool.name, call.arguments));
            Ok("Sunny, 21 °C".into())
        }
    }

    fn weather() -> ToolSpec {
        ToolSpec {
            name: "get_weather".into(),
            description: "The weather".into(),
            input_schema: json!({
                "type": "object",
                "properties": { "city": { "type": "string" } },
                "required": ["city"],
            }),
        }
    }

    fn request() -> Request {
        Request {
            tools: vec![weather()],
            ..Request::new(
                vec![
                    Message::new(Role::System, "Be brief."),
                    Message::new(Role::User, "Weather in Paris?"),
                ],
                1,
            )
        }
    }

    fn calls(name: &str, arguments: &str) -> Reply {
        Reply::Calls(String::new(), vec![(name.into(), arguments.into())])
    }

    #[test]
    fn calls_run_and_their_results_go_back_to_the_model() {
        let backend = ScriptedBackend::new([
            calls("get_weather", r#"{"city":"Paris"}"#),
            Reply::Text("It is sunny.".into()),
        ]);
        let tools = Tools {
            allow: true,
            ran: Mutex::default(),
        };
        let mut events = Vec::new();
        let outcome = Agent::default().run(
            &backend,
            request(),
            &tools,
            &CancelToken::default(),
            &mut |event| events.push(event),
        );
        assert_eq!(outcome.reason, Some(FinishReason::Stop));
        assert_eq!(outcome.steps, 2);
        assert_eq!(
            *tools.ran.lock().expect("lock"),
            vec![r#"get_weather{"city":"Paris"}"#]
        );
        let requests = backend.requests.lock().expect("lock");
        let second = &requests[1].messages;
        assert_eq!(second[2].tool_calls[0].name, "get_weather");
        assert_eq!(second[3], Message::tool_result("call_1", "Sunny, 21 °C"));
        assert_eq!(requests[1].tools.len(), 1);
        let kept: Vec<&Message> = events
            .iter()
            .filter_map(|event| match event {
                AgentEvent::Message(message) => Some(message),
                _ => None,
            })
            .collect();
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[2].content, "It is sunny.");
        assert!(events.contains(&AgentEvent::Decided {
            id: "call_1".into(),
            allowed: true
        }));
    }

    #[test]
    fn denied_and_invalid_calls_tell_the_model_why() {
        let backend = ScriptedBackend::new([
            calls("get_weather", r#"{"town":"Paris"}"#),
            calls("get_weather", r#"{"city":"Paris"}"#),
            calls("launch_rockets", "{}"),
            Reply::Text("Sorry.".into()),
        ]);
        let tools = Tools {
            allow: false,
            ran: Mutex::default(),
        };
        let outcome = Agent::default().run(
            &backend,
            request(),
            &tools,
            &CancelToken::default(),
            &mut |_| {},
        );
        assert_eq!(outcome.reason, Some(FinishReason::Stop));
        assert!(tools.ran.lock().expect("lock").is_empty());
        let requests = backend.requests.lock().expect("lock");
        let results: Vec<&str> = requests[3]
            .messages
            .iter()
            .filter(|message| message.role == Role::Tool)
            .map(|message| message.content.as_str())
            .collect();
        assert!(results[0].contains("schema"), "{}", results[0]);
        assert_eq!(results[1], "Error: The user denied this call.");
        assert!(results[2].contains("no tool named"), "{}", results[2]);
    }

    #[test]
    fn the_last_step_offers_no_tools() {
        let backend = ScriptedBackend::new(
            std::iter::repeat_n(calls("get_weather", r#"{"city":"Paris"}"#), 5)
                .chain([Reply::Text("Done.".into())]),
        );
        let tools = Tools {
            allow: true,
            ran: Mutex::default(),
        };
        let outcome = Agent { max_steps: 3 }.run(
            &backend,
            request(),
            &tools,
            &CancelToken::default(),
            &mut |_| {},
        );
        assert_eq!(outcome.steps, 3);
        let requests = backend.requests.lock().expect("lock");
        assert!(requests[2].tools.is_empty());
        assert_eq!(tools.ran.lock().expect("lock").len(), 2);
    }

    struct Cancelling(CancelToken);

    impl Toolbox for Cancelling {
        fn decide(&self, _: &ToolSpec, _: &ToolCall, _: &CancelToken) -> Decision {
            self.0.cancel();
            Decision::Deny("The user stopped the answer.".into())
        }

        fn run(&self, _: &ToolSpec, _: &ToolCall, _: &CancelToken) -> Result<String, String> {
            Ok(String::new())
        }
    }

    #[test]
    fn cancelling_stops_before_the_next_step() {
        let backend = ScriptedBackend::new([
            calls("get_weather", r#"{"city":"Paris"}"#),
            Reply::Text("never".into()),
        ]);
        let cancel = CancelToken::default();
        let outcome = Agent::default().run(
            &backend,
            request(),
            &Cancelling(cancel.clone()),
            &cancel,
            &mut |_| {},
        );
        assert_eq!(outcome.reason, Some(FinishReason::Cancelled));
        assert_eq!(backend.requests.lock().expect("lock").len(), 1);
    }

    #[test]
    fn failures_end_the_answer() {
        let backend = ScriptedBackend::new([Reply::Fail("No model".into())]);
        let tools = Tools {
            allow: true,
            ran: Mutex::default(),
        };
        let outcome = Agent::default().run(
            &backend,
            request(),
            &tools,
            &CancelToken::default(),
            &mut |_| {},
        );
        assert_eq!(outcome.error.as_deref(), Some("No model"));
    }

    #[test]
    fn long_results_are_cut() {
        let text = "x".repeat(MAX_RESULT_CHARS + 10);
        assert!(cut(&text).ends_with("longer)"));
        assert_eq!(cut("short"), "short");
    }
}
