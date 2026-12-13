//! The evaluation harness (AI spec §7): task suites run against a model, each answer checked
//! by rules, with pass rates and speed per suite.
//!
//! A suite is a JSON file (`crates/spellbar-builtins/evals/*.json`): tasks with a prompt, the
//! tools the model may call, an optional JSON Schema the answer must follow, and checks. A
//! prompt names what builds it (a writing tool, a translation, a question) or gives the
//! messages; [`Prompts`] turns it into the request the feature would send, so the app's own
//! prompt templates are what is measured. [`Answerer`] is the model: the sidecar with a GGUF
//! file, an external provider, or a script in tests.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::Request;
use crate::ipc::{
    Constraint, GenerateRequest, Message, ModelSpec, Outcome, Role, Sampling, ToolCall, ToolSpec,
};
use crate::providers::{self, Provider};
use crate::{AiHost, StreamEvent};

/// A suite: tasks of one kind.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Suite {
    /// Its name, such as `writing`.
    pub suite: String,
    /// What it measures.
    #[serde(default)]
    pub description: String,
    /// Tools every task of the suite offers, unless a task has its own.
    #[serde(default)]
    pub tools: Vec<ToolSpec>,
    /// The tasks.
    pub tasks: Vec<Task>,
}

impl Suite {
    /// Reads a suite file's text.
    ///
    /// # Errors
    ///
    /// The text is not a valid suite.
    pub fn parse(text: &str) -> Result<Self, String> {
        let suite: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        let mut seen = std::collections::HashSet::new();
        for task in &suite.tasks {
            if !seen.insert(task.id.as_str()) {
                return Err(format!("task {} is there twice", task.id));
            }
            if task.checks.is_empty() {
                return Err(format!("task {} has no checks", task.id));
            }
        }
        Ok(suite)
    }
}

/// One task.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Task {
    /// Its ID within the suite.
    pub id: String,
    /// What is asked.
    pub prompt: Prompt,
    /// The tools offered; the suite's when `None`, none with an empty list.
    #[serde(default)]
    pub tools: Option<Vec<ToolSpec>>,
    /// What the answer must satisfy, all of it.
    pub checks: Vec<Check>,
}

/// What a task asks, as a feature would ask it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", untagged)]
pub enum Prompt {
    /// A writing tool (`fix-grammar`, `summarize`, …) on `input`.
    Writing {
        /// The writing tool's ID.
        writing: String,
        /// The text it works on.
        input: String,
        /// Its argument, such as the tone.
        #[serde(default)]
        argument: Option<String>,
    },
    /// A translation of `text` into `target`, with the translation's JSON Schema.
    Translate {
        /// The text.
        translate: String,
        /// The language to write.
        target: String,
    },
    /// A question, as Quick AI and the chat ask it.
    Question {
        /// The question.
        question: String,
    },
    /// The messages themselves.
    Messages {
        /// The conversation, the system message first.
        messages: Vec<Message>,
        /// A JSON Schema the answer must follow.
        #[serde(default)]
        schema: Option<Value>,
    },
}

/// Builds the requests of prompts.
pub trait Prompts {
    /// The messages and constraint `prompt` sends.
    ///
    /// # Errors
    ///
    /// The prompt names something unknown.
    fn build(&self, prompt: &Prompt) -> Result<(Vec<Message>, Option<Constraint>), String>;
}

/// Prompts given as messages, and questions with a plain system message; nothing else.
#[derive(Debug, Default, Clone, Copy)]
pub struct PlainPrompts;

impl Prompts for PlainPrompts {
    fn build(&self, prompt: &Prompt) -> Result<(Vec<Message>, Option<Constraint>), String> {
        match prompt {
            Prompt::Messages { messages, schema } => Ok((
                messages.clone(),
                schema.clone().map(|schema| Constraint::Json { schema }),
            )),
            Prompt::Question { question } => Ok((
                vec![
                    Message::new(Role::System, "You are a helpful assistant."),
                    Message::new(Role::User, question.clone()),
                ],
                None,
            )),
            other => Err(format!("cannot build {other:?} here")),
        }
    }
}

/// A rule an answer must follow. Text comparisons ignore case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Check {
    /// The text contains this.
    Contains(String),
    /// The text does not contain this.
    NotContains(String),
    /// The text contains at least one of these.
    ContainsAny(Vec<String>),
    /// The text has at most this many words.
    MaxWords(usize),
    /// The text has at least this many words.
    MinWords(usize),
    /// The text is valid JSON whose value at `pointer` (RFC 6901) contains `contains`, or
    /// exists when `contains` is absent.
    Json {
        /// Where in the JSON.
        pointer: String,
        /// What it contains.
        #[serde(default)]
        contains: Option<String>,
    },
    /// The answer calls tool `name` first, with arguments that include `arguments` (strings
    /// compared by containment, other values exactly).
    ToolCall {
        /// The tool.
        name: String,
        /// Arguments it must include.
        #[serde(default)]
        arguments: BTreeMap<String, Value>,
    },
    /// The answer calls no tool.
    NoToolCall,
}

/// A model's answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Answer {
    /// The text.
    pub text: String,
    /// The tools it calls.
    pub tool_calls: Vec<ToolCall>,
    /// Answer tokens per second, when known.
    pub tokens_per_second: f32,
}

/// The model under test.
pub trait Answerer {
    /// What it is, for the report.
    fn name(&self) -> String;

    /// Answers `request`.
    ///
    /// # Errors
    ///
    /// The model could not answer.
    fn answer(&self, request: &Request) -> Result<Answer, String>;
}

fn words(text: &str) -> usize {
    text.split_whitespace().count()
}

fn contains(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

/// The JSON of an answer, also inside a Markdown code fence.
fn json_of(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    let inner = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .and_then(|rest| rest.strip_suffix("```"))
        .unwrap_or(trimmed);
    serde_json::from_str(inner.trim()).ok()
}

fn argument_matches(wanted: &Value, got: Option<&Value>) -> bool {
    match (wanted, got) {
        (Value::String(wanted), Some(Value::String(got))) => contains(got, wanted),
        (Value::Number(wanted), Some(Value::String(got))) => got.trim() == wanted.to_string(),
        (Value::Number(wanted), Some(Value::Number(got))) => wanted.as_f64() == got.as_f64(),
        (wanted, Some(got)) => wanted == got,
        (_, None) => false,
    }
}

impl Check {
    /// Why `answer` fails it, or `None` when it passes.
    pub fn failure(&self, answer: &Answer) -> Option<String> {
        let text = answer.text.as_str();
        match self {
            Self::Contains(needle) => {
                (!contains(text, needle)).then(|| format!("does not contain “{needle}”"))
            }
            Self::NotContains(needle) => {
                contains(text, needle).then(|| format!("contains “{needle}”"))
            }
            Self::ContainsAny(needles) => (!needles.iter().any(|needle| contains(text, needle)))
                .then(|| format!("contains none of {}", needles.join(", "))),
            Self::MaxWords(most) => {
                let count = words(text);
                (count > *most).then(|| format!("{count} words, more than {most}"))
            }
            Self::MinWords(least) => {
                let count = words(text);
                (count < *least).then(|| format!("{count} words, fewer than {least}"))
            }
            Self::Json {
                pointer,
                contains: needle,
            } => {
                let Some(value) = json_of(text) else {
                    return Some("is not JSON".into());
                };
                let Some(found) = value.pointer(pointer) else {
                    return Some(format!("has nothing at {pointer}"));
                };
                let found = found
                    .as_str()
                    .map_or_else(|| found.to_string(), str::to_owned);
                needle
                    .as_ref()
                    .filter(|needle| !contains(&found, needle))
                    .map(|needle| format!("{pointer} is “{found}”, without “{needle}”"))
            }
            Self::ToolCall { name, arguments } => {
                let Some(call) = answer.tool_calls.first() else {
                    return Some(format!("calls no tool, not {name}"));
                };
                if call.name != *name {
                    return Some(format!("calls {}, not {name}", call.name));
                }
                let given: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
                arguments.iter().find_map(|(key, wanted)| {
                    (!argument_matches(wanted, given.get(key))).then(|| {
                        format!(
                            "{name}'s {key} is {}, not {wanted}",
                            given.get(key).map_or("missing".into(), Value::to_string)
                        )
                    })
                })
            }
            Self::NoToolCall => answer
                .tool_calls
                .first()
                .map(|call| format!("calls {}", call.name)),
        }
    }
}

/// How one task went.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskResult {
    /// The task.
    pub id: String,
    /// Whether every check passed.
    pub passed: bool,
    /// Why it failed: failed checks, or the model's error.
    pub failures: Vec<String>,
    /// How long the answer took.
    pub millis: u64,
    /// The answer's text, for reading through failures.
    pub answer: String,
}

/// How a suite went.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuiteReport {
    /// The suite.
    pub suite: String,
    /// Tasks that passed.
    pub passed: usize,
    /// Tasks run.
    pub total: usize,
    /// `passed / total`, 0 to 1.
    pub pass_rate: f64,
    /// Mean time per answer.
    pub mean_millis: u64,
    /// Mean answer speed, in tokens per second, of the answers that reported one.
    pub tokens_per_second: f32,
    /// Each task.
    pub tasks: Vec<TaskResult>,
}

/// Runs `suite` against `answerer`, with prompts built by `prompts`. `progress` hears each
/// task's result as it ends.
pub fn run(
    suite: &Suite,
    answerer: &dyn Answerer,
    prompts: &dyn Prompts,
    seed: u32,
    progress: &mut dyn FnMut(&TaskResult),
) -> SuiteReport {
    let mut tasks = Vec::new();
    let mut speeds = Vec::new();
    for task in &suite.tasks {
        let started = Instant::now();
        let outcome = prompts
            .build(&task.prompt)
            .and_then(|(messages, constraint)| {
                let request = Request {
                    tools: task.tools.clone().unwrap_or_else(|| suite.tools.clone()),
                    constraint,
                    // Measured answers are repeatable: no randomness.
                    temperature: Some(0.0),
                    feature: Some(suite.suite.clone()),
                    ..Request::new(messages, seed)
                };
                answerer.answer(&request)
            });
        let millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let result = match outcome {
            Ok(answer) => {
                if answer.tokens_per_second > 0.0 {
                    speeds.push(answer.tokens_per_second);
                }
                let mut failures: Vec<String> = task
                    .checks
                    .iter()
                    .filter_map(|check| check.failure(&answer))
                    .collect();
                failures.dedup();
                TaskResult {
                    id: task.id.clone(),
                    passed: failures.is_empty(),
                    failures,
                    millis,
                    answer: answer.text,
                }
            }
            Err(error) => TaskResult {
                id: task.id.clone(),
                passed: false,
                failures: vec![format!("no answer: {error}")],
                millis,
                answer: String::new(),
            },
        };
        progress(&result);
        tasks.push(result);
    }
    let total = tasks.len();
    let passed = tasks.iter().filter(|task| task.passed).count();
    #[expect(clippy::cast_precision_loss, reason = "counts of tasks")]
    let pass_rate = if total == 0 {
        0.0
    } else {
        passed as f64 / total as f64
    };
    let mean_millis = if total == 0 {
        0
    } else {
        tasks.iter().map(|task| task.millis).sum::<u64>() / total as u64
    };
    #[expect(clippy::cast_precision_loss, reason = "a mean speed")]
    let tokens_per_second = if speeds.is_empty() {
        0.0
    } else {
        speeds.iter().sum::<f32>() / speeds.len() as f32
    };
    SuiteReport {
        suite: suite.suite.clone(),
        passed,
        total,
        pass_rate,
        mean_millis,
        tokens_per_second,
        tasks,
    }
}

/// The reports as a text table, with the failures under it.
pub fn summary(model: &str, reports: &[SuiteReport]) -> String {
    use std::fmt::Write as _;
    let mut text = format!("Model: {model}\n\n");
    let _ = writeln!(
        text,
        "{:<14} {:>7} {:>9} {:>10} {:>9}",
        "Suite", "Passed", "Pass rate", "Mean time", "Tokens/s"
    );
    for report in reports {
        let _ = writeln!(
            text,
            "{:<14} {:>7} {:>8.0}% {:>8.1} s {:>9.1}",
            report.suite,
            format!("{}/{}", report.passed, report.total),
            report.pass_rate * 100.0,
            Duration::from_millis(report.mean_millis).as_secs_f64(),
            report.tokens_per_second,
        );
    }
    for report in reports {
        for task in report.tasks.iter().filter(|task| !task.passed) {
            let _ = writeln!(
                text,
                "\nFAIL {}/{}: {}",
                report.suite,
                task.id,
                task.failures.join("; ")
            );
        }
    }
    text
}

/// The sidecar with a model file.
#[derive(Debug)]
pub struct HostAnswerer {
    host: AiHost,
    model: ModelSpec,
    max_tokens: u32,
    timeout: Duration,
}

impl HostAnswerer {
    /// Answers with `model` in `host`, at most `max_tokens` per answer.
    pub fn new(host: AiHost, model: ModelSpec, max_tokens: u32) -> Self {
        Self {
            host,
            model,
            max_tokens,
            timeout: Duration::from_mins(5),
        }
    }
}

impl Answerer for HostAnswerer {
    fn name(&self) -> String {
        self.model.path.display().to_string()
    }

    fn answer(&self, request: &Request) -> Result<Answer, String> {
        let (sender, events) = mpsc::channel();
        let defaults = Sampling::default();
        self.host
            .generate(
                GenerateRequest {
                    model: self.model.clone(),
                    messages: request.messages.clone(),
                    max_tokens: self.max_tokens,
                    sampling: Sampling {
                        seed: request.seed,
                        temperature: request.temperature.unwrap_or(defaults.temperature),
                        ..defaults
                    },
                    tools: request.tools.clone(),
                    constraint: request.constraint.clone(),
                },
                Box::new(move |event| {
                    let _ = sender.send(event);
                }),
            )
            .map_err(|error| error.to_string())?;
        collect(&events, self.timeout)
    }
}

/// Reads a call's events into an answer.
fn collect(events: &mpsc::Receiver<StreamEvent>, timeout: Duration) -> Result<Answer, String> {
    let deadline = Instant::now() + timeout;
    let mut text = String::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(StreamEvent::Token(token)) => text.push_str(&token),
            Ok(StreamEvent::Done(outcome)) => return finish(text, outcome),
            Err(_) => return Err("no answer in time".into()),
        }
    }
}

fn finish(text: String, outcome: Outcome) -> Result<Answer, String> {
    match outcome {
        Outcome::Finished {
            usage, tool_calls, ..
        } => Ok(Answer {
            text,
            tool_calls,
            tokens_per_second: usage.tokens_per_second,
        }),
        Outcome::Failed { error } => Err(error),
    }
}

/// An external provider.
#[derive(Debug)]
pub struct ProviderAnswerer {
    provider: Provider,
    key: Option<String>,
}

impl ProviderAnswerer {
    /// Answers with `provider`, sending `key`.
    pub fn new(provider: Provider, key: Option<String>) -> Self {
        Self { provider, key }
    }
}

impl Answerer for ProviderAnswerer {
    fn name(&self) -> String {
        format!("{} ({})", self.provider.model, self.provider.base_url)
    }

    fn answer(&self, request: &Request) -> Result<Answer, String> {
        let mut text = String::new();
        let outcome = providers::generate(
            &self.provider,
            self.key.as_deref(),
            request,
            &AtomicBool::new(false),
            &mut |token| text.push_str(&token),
        );
        finish(text, outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Answers each task from a script, by the last message's text.
    struct Scripted(Vec<(&'static str, Answer)>);

    impl Answerer for Scripted {
        fn name(&self) -> String {
            "scripted".into()
        }

        fn answer(&self, request: &Request) -> Result<Answer, String> {
            let last = &request.messages.last().ok_or("no messages")?.content;
            self.0
                .iter()
                .find(|(question, _)| last.contains(question))
                .map(|(_, answer)| answer.clone())
                .ok_or_else(|| "the model crashed".into())
        }
    }

    fn text(text: &str) -> Answer {
        Answer {
            text: text.into(),
            ..Answer::default()
        }
    }

    const SUITE: &str = r#"{
        "suite": "mixed",
        "tools": [{"name": "start_timer", "description": "Starts a timer",
                   "inputSchema": {"type": "object"}}],
        "tasks": [
            {"id": "capital", "prompt": {"question": "Capital of France?"},
             "checks": [{"contains": "paris"}, {"maxWords": 5}, {"noToolCall": null}]},
            {"id": "timer", "prompt": {"question": "Timer for 25 minutes"},
             "checks": [{"toolCall": {"name": "start_timer", "arguments": {"minutes": 25, "name": "tea"}}}]},
            {"id": "json", "prompt": {"messages": [{"role": "user", "content": "Translate hi"}],
                                      "schema": {"type": "object"}},
             "checks": [{"json": {"pointer": "/translation", "contains": "hallo"}}]},
            {"id": "broken", "prompt": {"question": "Unscripted"}, "checks": [{"minWords": 1}]}
        ]
    }"#;

    #[test]
    fn runs_a_suite_and_reports_each_failure() {
        let suite = Suite::parse(SUITE).expect("suite");
        let answerer = Scripted(vec![
            ("Capital of France?", text("Paris.")),
            (
                "Timer for 25 minutes",
                Answer {
                    tool_calls: vec![ToolCall {
                        id: "c1".into(),
                        name: "start_timer".into(),
                        arguments: json!({"minutes": "25", "name": "Tea break"}).to_string(),
                    }],
                    ..Answer::default()
                },
            ),
            (
                "Translate hi",
                text("```json\n{\"detected\":\"English\",\"translation\":\"Hallo\"}\n```"),
            ),
        ]);
        let mut heard = Vec::new();
        let report = run(&suite, &answerer, &PlainPrompts, 1, &mut |task| {
            heard.push(task.id.clone());
        });
        assert_eq!(heard, ["capital", "timer", "json", "broken"]);
        assert_eq!((report.passed, report.total), (3, 4));
        assert!((report.pass_rate - 0.75).abs() < 1e-9);
        let broken = &report.tasks[3];
        assert!(
            broken.failures[0].contains("the model crashed"),
            "{broken:?}"
        );
        let table = summary("scripted", &[report]);
        assert!(table.contains("mixed"), "{table}");
        assert!(table.contains("3/4"), "{table}");
        assert!(table.contains("FAIL mixed/broken"), "{table}");
    }

    #[test]
    fn checks_say_what_went_wrong() {
        let answer = text("The quick brown fox");
        let failure = |check: Check| check.failure(&answer);
        assert_eq!(failure(Check::Contains("QUICK".into())), None);
        assert!(failure(Check::NotContains("fox".into())).is_some());
        assert!(
            failure(Check::MaxWords(3))
                .expect("too long")
                .contains("4 words")
        );
        assert!(failure(Check::ContainsAny(vec!["cat".into(), "dog".into()])).is_some());
        assert_eq!(
            failure(Check::Json {
                pointer: "/a".into(),
                contains: None
            }),
            Some("is not JSON".into())
        );
        let call = Check::ToolCall {
            name: "search_files".into(),
            arguments: BTreeMap::new(),
        };
        assert_eq!(
            failure(call),
            Some("calls no tool, not search_files".into())
        );
    }

    #[test]
    fn a_suite_needs_unique_tasks_with_checks() {
        let twice = r#"{"suite": "s", "tasks": [
            {"id": "a", "prompt": {"question": "q"}, "checks": [{"minWords": 1}]},
            {"id": "a", "prompt": {"question": "q"}, "checks": [{"minWords": 1}]}]}"#;
        assert!(Suite::parse(twice).expect_err("twice").contains("twice"));
        let unchecked =
            r#"{"suite": "s", "tasks": [{"id": "a", "prompt": {"question": "q"}, "checks": []}]}"#;
        assert!(Suite::parse(unchecked).is_err());
    }
}
