//! The sidecar run by the app's supervisor: real llama.cpp inference on a tiny random model,
//! scripted models, cancelling, crashes and idle shutdown.
//!
//! `SPELLBAR_AI_TEST_MODEL=/path/to/model.gguf` also runs a real instruction model (any GGUF
//! with a chat template), which must answer a simple question sensibly.

#[path = "support/tiny_gguf.rs"]
mod tiny_gguf;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use spellbar_ai::ipc::{
    Constraint, FinishReason, GenerateRequest, Message, ModelSpec, Outcome, Role, Sampling,
    ToolSpec,
};
use spellbar_ai::{AiHost, HostConfig, StreamEvent};

fn host() -> AiHost {
    let mut config = HostConfig::new(env!("CARGO_BIN_EXE_spellbar-ai-host"));
    config.env.push(("SPELLBAR_AI_SCRIPTED".into(), "1".into()));
    config.backoff_min = Duration::from_millis(10);
    AiHost::new(config)
}

fn request(path: &Path, question: &str, max_tokens: u32) -> GenerateRequest {
    GenerateRequest {
        model: ModelSpec {
            path: path.to_owned(),
            context_length: 1024,
            threads: 2,
            gpu: false,
        },
        messages: vec![
            Message::new(Role::System, "You are a helpful assistant."),
            Message::new(Role::User, question),
        ],
        max_tokens,
        sampling: Sampling::default(),
        tools: Vec::new(),
        constraint: None,
    }
}

/// Starts a call and returns its events.
fn start(host: &AiHost, request: GenerateRequest) -> (u64, Receiver<StreamEvent>) {
    let (events, received) = mpsc::channel();
    let call = host
        .generate(
            request,
            Box::new(move |event| {
                let _ = events.send(event);
            }),
        )
        .expect("started");
    (call, received)
}

/// How long a test waits for the sidecar before calling it hung. Calls start the sidecar
/// when none runs, so the first event of a call waits for the process to start and set up
/// its inference backends: on macOS that is Metal, which on a shared CI machine with several
/// sidecars starting at once takes tens of seconds.
const PATIENCE: Duration = Duration::from_mins(2);

/// Waits for the first token of a call.
fn first_token(events: &Receiver<StreamEvent>) {
    match events.recv_timeout(PATIENCE).expect("a token") {
        StreamEvent::Token(_) => {}
        StreamEvent::Done(outcome) => panic!("expected a token first, got {outcome:?}"),
    }
}

/// Waits for the end of a call: the text and the outcome.
fn collect(events: &Receiver<StreamEvent>) -> (String, Outcome) {
    let mut text = String::new();
    loop {
        match events.recv_timeout(PATIENCE).expect("an event") {
            StreamEvent::Token(token) => text.push_str(&token),
            StreamEvent::Done(outcome) => return (text, outcome),
        }
    }
}

fn tiny_model(dir: &Path) -> PathBuf {
    let path = dir.join("tiny.gguf");
    tiny_gguf::write(&path).expect("model written");
    path
}

#[test]
fn llama_cpp_streams_an_answer_from_a_gguf_model() {
    let dir = tempfile::tempdir().expect("temp dir");
    let model = tiny_model(dir.path());
    let host = host();
    let (_, events) = start(&host, request(&model, "Write a line.", 24));
    let (text, outcome) = collect(&events);
    let Outcome::Finished { reason, usage, .. } = outcome else {
        panic!("failed: {outcome:?}");
    };
    assert!(!text.is_empty());
    assert!(matches!(reason, FinishReason::Stop | FinishReason::Length));
    assert!(usage.prompt_tokens > 10, "{usage:?}");
    assert!(usage.completion_tokens <= 24);
    assert!(usage.load_ms > 0 || usage.prompt_tokens > 0);
    assert!(host.backends().iter().any(|backend| backend == "cpu"));

    // The model stays loaded for the next call.
    let (_, events) = start(&host, request(&model, "Another.", 8));
    let (_, outcome) = collect(&events);
    let Outcome::Finished { usage, .. } = outcome else {
        panic!("failed: {outcome:?}");
    };
    assert_eq!(usage.load_ms, 0);
    assert_eq!(host.starts(), 1);
}

#[test]
fn grammars_hold_a_random_model_to_a_json_schema() {
    let dir = tempfile::tempdir().expect("temp dir");
    let model = tiny_model(dir.path());
    let host = host();
    let mut json = request(&model, "Answer in JSON.", 200);
    json.sampling.temperature = 0.0;
    json.constraint = Some(Constraint::Json {
        schema: serde_json::json!({
            "type": "object",
            "properties": { "language": { "enum": ["de", "fr"] } },
            "required": ["language"],
            "additionalProperties": false,
        }),
    });
    let (_, events) = start(&host, json);
    let (text, outcome) = collect(&events);
    assert!(
        matches!(
            outcome,
            Outcome::Finished {
                reason: FinishReason::Stop,
                ..
            }
        ),
        "{outcome:?}: {text}"
    );
    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert!(["de", "fr"].contains(&value["language"].as_str().expect("a language")));

    // With tools, a call that starts follows the tool's schema; the random model may not
    // call one, but whatever it writes ends.
    let mut tools = request(&model, "Call a tool.", 64);
    tools.tools = vec![ToolSpec {
        name: "now".into(),
        description: "The time".into(),
        input_schema: serde_json::json!({"type": "object", "properties": {}}),
    }];
    let (_, events) = start(&host, tools);
    let (_, outcome) = collect(&events);
    assert!(matches!(outcome, Outcome::Finished { .. }), "{outcome:?}");
}

#[test]
fn a_missing_or_broken_model_fails_the_call_only() {
    let dir = tempfile::tempdir().expect("temp dir");
    let host = host();
    let (_, events) = start(&host, request(&dir.path().join("gone.gguf"), "Hi", 8));
    let (_, outcome) = collect(&events);
    assert!(
        matches!(&outcome, Outcome::Failed { error } if error.contains("missing")),
        "{outcome:?}"
    );
    let broken = dir.path().join("broken.gguf");
    std::fs::write(&broken, b"GGUF but not really").expect("written");
    let (_, events) = start(&host, request(&broken, "Hi", 8));
    let (_, outcome) = collect(&events);
    assert!(matches!(outcome, Outcome::Failed { .. }), "{outcome:?}");
    assert_eq!(host.starts(), 1);
}

fn scripted(dir: &Path, delay_ms: u64) -> PathBuf {
    let path = dir.join("test.scripted.json");
    std::fs::write(
        &path,
        format!(
            r#"{{"contextLength": 2048, "delayMs": {delay_ms},
                "replies": {{"capital": "**Paris** is the capital of France.", "*": "Hello there, this is a longer answer that takes a while."}}}}"#
        ),
    )
    .expect("written");
    path
}

#[test]
fn scripted_models_answer_and_can_be_cancelled() {
    let dir = tempfile::tempdir().expect("temp dir");
    let model = scripted(dir.path(), 30);
    let host = host();
    let (_, events) = start(&host, request(&model, "The capital of France?", 100));
    let (text, outcome) = collect(&events);
    assert_eq!(text, "**Paris** is the capital of France.");
    assert!(matches!(
        outcome,
        Outcome::Finished {
            reason: FinishReason::Stop,
            ..
        }
    ));

    let (call, events) = start(&host, request(&model, "Talk", 100));
    first_token(&events);
    host.cancel(call);
    let (text, outcome) = collect(&events);
    assert!(text.len() < "Hello there, this is a longer answer that takes a while.".len());
    assert!(
        matches!(
            outcome,
            Outcome::Finished {
                reason: FinishReason::Cancelled,
                ..
            }
        ),
        "{outcome:?}"
    );
}

#[test]
fn a_crash_fails_the_call_in_flight_and_the_next_call_restarts() {
    let dir = tempfile::tempdir().expect("temp dir");
    let model = scripted(dir.path(), 50);
    let host = host();
    let (_, events) = start(&host, request(&model, "Talk", 100));
    first_token(&events);
    // What a crash in native code looks like from outside: the process is gone.
    host.stop();
    let (_, outcome) = collect(&events);
    assert!(matches!(outcome, Outcome::Failed { .. }), "{outcome:?}");
    assert!(!host.is_running());

    let (_, events) = start(&host, request(&model, "capital", 100));
    let (text, _) = collect(&events);
    assert!(text.contains("Paris"));
    assert_eq!(host.starts(), 2);
}

#[test]
fn the_sidecar_stops_when_idle() {
    let dir = tempfile::tempdir().expect("temp dir");
    let model = scripted(dir.path(), 0);
    let host = host();
    host.set_idle_after(Duration::from_millis(200));
    let (_, events) = start(&host, request(&model, "capital", 100));
    collect(&events);
    assert!(host.is_running());
    for _ in 0..40 {
        if !host.is_running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!host.is_running(), "still running after the idle time");
    let (_, events) = start(&host, request(&model, "capital", 100));
    assert!(collect(&events).0.contains("Paris"));
}

#[test]
fn scripted_models_need_the_environment() {
    let dir = tempfile::tempdir().expect("temp dir");
    let model = scripted(dir.path(), 0);
    let host = AiHost::new(HostConfig::new(env!("CARGO_BIN_EXE_spellbar-ai-host")));
    let (_, events) = start(&host, request(&model, "capital", 100));
    let (_, outcome) = collect(&events);
    assert!(matches!(outcome, Outcome::Failed { .. }), "{outcome:?}");
}

#[test]
fn a_real_model_answers_sensibly() {
    let Some(path) = std::env::var_os("SPELLBAR_AI_TEST_MODEL") else {
        eprintln!("SPELLBAR_AI_TEST_MODEL is not set; skipped");
        return;
    };
    let host = host();
    let mut request = request(
        Path::new(&path),
        "What is the capital of France? Answer with one word.",
        32,
    );
    request.sampling.temperature = 0.0;
    let (_, events) = start(&host, request);
    let (text, outcome) = collect(&events);
    assert!(matches!(outcome, Outcome::Finished { .. }), "{outcome:?}");
    assert!(text.to_lowercase().contains("paris"), "{text}");
}

/// The evaluation harness, end to end on the tiny random model: the model's answers are
/// nonsense, but a schema holds them to JSON, so that task passes and the rest is counted.
#[test]
fn the_eval_harness_runs_suites_on_the_sidecar() {
    use spellbar_ai::eval::{self, HostAnswerer, PlainPrompts, Suite};

    let dir = tempfile::tempdir().expect("temp dir");
    let model = tiny_model(dir.path());
    let suite = Suite::parse(
        r#"{
            "suite": "harness",
            "tasks": [
                {"id": "json", "prompt": {
                    "messages": [{"role": "user", "content": "Which language?"}],
                    "schema": {"type": "object",
                               "properties": {"language": {"enum": ["de", "fr"]}},
                               "required": ["language"], "additionalProperties": false}},
                 "checks": [{"json": {"pointer": "/language"}}]},
                {"id": "words", "prompt": {"question": "Say something."},
                 "checks": [{"maxWords": 1000}]},
                {"id": "unlikely", "prompt": {"question": "Name the capital of France."},
                 "checks": [{"contains": "a sentence no random model writes"}]}
            ]
        }"#,
    )
    .expect("suite");
    let answerer = HostAnswerer::new(
        host(),
        ModelSpec {
            path: model,
            context_length: 1024,
            threads: 2,
            gpu: false,
        },
        48,
    );
    let report = eval::run(&suite, &answerer, &PlainPrompts, 3, &mut |_| {});
    assert_eq!(report.total, 3);
    let passed: Vec<&str> = report
        .tasks
        .iter()
        .filter(|task| task.passed)
        .map(|task| task.id.as_str())
        .collect();
    assert_eq!(passed, ["json", "words"], "{report:#?}");
    assert!(report.tasks[2].failures[0].contains("does not contain"));
}
