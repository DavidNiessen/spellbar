use std::sync::Mutex;
use std::time::Duration;

use super::*;

/// Records what a run asks of the app.
/// A command the host was asked to run: ID, action, arguments.
type CommandCall = (String, Option<String>, Vec<String>);

#[derive(Default)]
struct TestHost {
    effects: Mutex<Vec<Effect>>,
    commands: Mutex<Vec<CommandCall>>,
    scripts: Mutex<Vec<ScriptCall>>,
    prompts: Mutex<Vec<AiCall>>,
    clipboard: Option<String>,
    /// A step that blocks until cancelled.
    slow_ai: bool,
}

impl Host for TestHost {
    fn command(
        &self,
        command: &str,
        action: Option<&str>,
        arguments: &[String],
        _cancel: &Cancel,
        _timeout: Duration,
    ) -> Result<String, String> {
        self.commands.lock().expect("not poisoned").push((
            command.to_owned(),
            action.map(ToOwned::to_owned),
            arguments.to_vec(),
        ));
        if command == "missing:command" {
            return Err("No such command".into());
        }
        Ok(format!("ran {command} with {}", arguments.join(",")))
    }

    fn script(
        &self,
        call: &ScriptCall,
        _cancel: &Cancel,
        _timeout: Duration,
    ) -> Result<String, String> {
        self.scripts
            .lock()
            .expect("not poisoned")
            .push(call.clone());
        Ok(call.input.to_uppercase())
    }

    fn ai(&self, call: &AiCall, cancel: &Cancel, timeout: Duration) -> Result<String, String> {
        self.prompts
            .lock()
            .expect("not poisoned")
            .push(call.clone());
        if self.slow_ai {
            let started = std::time::Instant::now();
            while !cancel.is_cancelled() && started.elapsed() < timeout {
                std::thread::sleep(Duration::from_millis(5));
            }
            return Err("stopped".into());
        }
        Ok(format!("AI: {}", call.prompt))
    }

    fn clipboard(&self) -> Option<String> {
        self.clipboard.clone()
    }

    fn effect(&self, effect: Effect) -> Result<(), String> {
        self.effects.lock().expect("not poisoned").push(effect);
        Ok(())
    }
}

fn plan(toml: &str) -> Plan {
    let spec = spec::parse(toml).expect("parsed");
    let (plan, problems) = compile(&spec);
    assert!(
        problems
            .iter()
            .all(|problem| problem.severity == Severity::Warning),
        "{problems:?}"
    );
    plan.expect("a plan")
}

fn run_plan(plan: &Plan, start: &Start, host: &TestHost) -> Outcome {
    run("test", plan, start, host, &NoObserver, &Cancel::new())
}

#[test]
fn steps_pass_their_output_on_and_actions_see_it() {
    let plan = plan(
        r#"
name = "Shout"

[[triggers]]
type = "keyword"
keyword = "shout"
arguments = [{ name = "who", placeholder = "Name" }]

[[steps]]
type = "template"
id = "greeting"
text = "hello {{arguments.who}} from {{workflow.name}}"

[[steps]]
type = "text"
op = "upper"

[[steps]]
type = "regex"
pattern = "HELLO (\\w+)"
mode = "replace"
replace = "HI $1"

[[steps]]
type = "copy"

[[steps]]
type = "show"
view = "detail"
text = "{{steps.greeting}} -> {{output}}"
"#,
    );
    let host = TestHost::default();
    let start = Start {
        trigger: Some(TriggerType::Keyword),
        input: "ada".into(),
        arguments: [("who".to_owned(), "ada".to_owned())].into(),
        ..Start::default()
    };
    let outcome = run_plan(&plan, &start, &host);
    assert_eq!(
        outcome.record.status,
        RunStatus::Succeeded,
        "{:?}",
        outcome.record
    );
    assert_eq!(outcome.output, "HI ADA FROM SHOUT");
    let effects = host.effects.lock().expect("not poisoned").clone();
    assert_eq!(
        effects,
        [
            Effect::Copy("HI ADA FROM SHOUT".into()),
            Effect::Show(Shown {
                title: "Shout".into(),
                list: false,
                text: "hello ada from Shout -> HI ADA FROM SHOUT".into(),
            }),
        ]
    );
    assert_eq!(outcome.record.steps.len(), 5);
    assert_eq!(outcome.record.steps[0].id, "greeting");
    assert_eq!(outcome.record.steps[1].id, "step2");
    assert_eq!(outcome.record.steps[0].label, "greeting");
    assert_eq!(outcome.record.steps[1].label, "Step 2");
    assert_eq!(outcome.record.steps[1].output_chars, 20);
}

#[test]
fn commands_scripts_and_ai_go_through_the_host() {
    let plan = plan(
        r#"
name = "Pipeline"
[[steps]]
type = "command"
command = "text:upper"
action = "copy"
arguments = ["{{input}}", "two"]

[[steps]]
type = "script"
shell = "tr a-z A-Z"
input = "{{output}} and {{clipboard}}"

[[steps]]
type = "ai"
prompt = "Explain {{output}}"
preset = "brief"
"#,
    );
    let host = TestHost {
        clipboard: Some("clip".into()),
        ..TestHost::default()
    };
    let outcome = run_plan(
        &plan,
        &Start {
            input: "x".into(),
            ..Start::default()
        },
        &host,
    );
    assert_eq!(outcome.record.status, RunStatus::Succeeded);
    assert_eq!(
        host.commands.lock().expect("not poisoned")[0],
        (
            "text:upper".into(),
            Some("copy".into()),
            vec!["x".into(), "two".into()]
        )
    );
    let script = host.scripts.lock().expect("not poisoned")[0].clone();
    assert_eq!(script.shell.as_deref(), Some("tr a-z A-Z"));
    assert_eq!(script.input, "ran text:upper with x,two and clip");
    assert_eq!(
        host.prompts.lock().expect("not poisoned")[0]
            .preset
            .as_deref(),
        Some("brief")
    );
    assert_eq!(
        outcome.output,
        "AI: Explain RAN TEXT:UPPER WITH X,TWO AND CLIP"
    );
    let targets: Vec<Option<String>> = outcome
        .record
        .steps
        .iter()
        .map(|step| step.target.clone())
        .collect();
    assert_eq!(
        targets,
        [
            Some("text:upper".into()),
            Some("tr a-z A-Z".into()),
            Some("brief".into())
        ]
    );
}

#[test]
fn conditions_stop_or_fail_and_when_skips() {
    let plan = plan(
        r#"
name = "Links only"
[[steps]]
type = "condition"
condition = { op = "matches", operand = "^https?://" }

[[steps]]
type = "hud"
when = { op = "contains", operand = "example" }
text = "example!"

[[steps]]
type = "template"
text = "link: {{input}}"
"#,
    );
    let host = TestHost::default();
    let stopped = run_plan(
        &plan,
        &Start {
            input: "not a link".into(),
            ..Start::default()
        },
        &host,
    );
    assert_eq!(stopped.record.status, RunStatus::Stopped);
    assert_eq!(stopped.record.steps.len(), 1);
    assert_eq!(stopped.record.steps[0].status, StepStatus::Stopped);

    let passed = run_plan(
        &plan,
        &Start {
            input: "https://spellbar.dev".into(),
            ..Start::default()
        },
        &host,
    );
    assert_eq!(passed.record.status, RunStatus::Succeeded);
    assert_eq!(passed.record.steps[1].status, StepStatus::Skipped);
    assert_eq!(passed.output, "link: https://spellbar.dev");
    assert!(host.effects.lock().expect("not poisoned").is_empty());

    let failing = plan_with_fail();
    let failed = run_plan(&failing, &Start::default(), &host);
    assert_eq!(failed.record.status, RunStatus::Failed);
    assert_eq!(
        failed.record.error.as_deref(),
        Some("check: Nothing was copied")
    );
}

fn plan_with_fail() -> Plan {
    plan(
        r#"
name = "Fail"
[[steps]]
type = "condition"
id = "check"
otherwise = "fail"
message = "Nothing was copied"
"#,
    )
}

#[test]
fn failures_end_the_run_unless_the_step_carries_on() {
    let plan = plan(
        r#"
name = "Errors"
[[steps]]
type = "command"
command = "missing:command"
continue-on-error = true

[[steps]]
type = "json"
query = "$.a"
input = "{\"a\": \"found\"}"

[[steps]]
type = "json"
query = "$.a"
input = "not json"

[[steps]]
type = "hud"
"#,
    );
    let host = TestHost::default();
    let outcome = run_plan(&plan, &Start::default(), &host);
    assert_eq!(outcome.record.status, RunStatus::Failed);
    let statuses: Vec<StepStatus> = outcome.record.steps.iter().map(|s| s.status).collect();
    assert_eq!(
        statuses,
        [
            StepStatus::Failed,
            StepStatus::Succeeded,
            StepStatus::Failed
        ]
    );
    assert!(
        outcome
            .record
            .error
            .as_deref()
            .is_some_and(|error| error.starts_with("Step 3: Not JSON")),
        "{:?}",
        outcome.record.error
    );
    assert!(host.effects.lock().expect("not poisoned").is_empty());
}

#[test]
fn runs_can_be_cancelled_and_time_out() {
    let plan = plan(
        r#"
name = "Slow"
timeout = "1s"
[[steps]]
type = "ai"
prompt = "think"
[[steps]]
type = "hud"
"#,
    );
    let host = TestHost {
        slow_ai: true,
        ..TestHost::default()
    };
    let outcome = run_plan(&plan, &Start::default(), &host);
    assert_eq!(outcome.record.status, RunStatus::TimedOut);
    assert!(
        outcome
            .record
            .error
            .unwrap_or_default()
            .contains("longer than 1s")
    );

    let cancel = Cancel::new();
    let canceller = cancel.clone();
    let thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        canceller.cancel();
    });
    let outcome = run(
        "slow",
        &plan,
        &Start::default(),
        &host,
        &NoObserver,
        &cancel,
    );
    thread.join().expect("joined");
    assert_eq!(outcome.record.status, RunStatus::Cancelled);
    assert_eq!(outcome.record.steps.len(), 1);
}

#[test]
fn files_are_written_and_appended() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("out/log.txt");
    let plan = plan(&format!(
        r#"
name = "Log"
[[steps]]
type = "write-file"
path = "{}"
append = true
text = "line {{{{input}}}}"
"#,
        path.display().to_string().replace('\\', "/")
    ));
    let host = TestHost::default();
    for input in ["one", "two"] {
        let outcome = run_plan(
            &plan,
            &Start {
                input: input.into(),
                ..Start::default()
            },
            &host,
        );
        assert_eq!(
            outcome.record.status,
            RunStatus::Succeeded,
            "{:?}",
            outcome.record
        );
    }
    assert_eq!(
        std::fs::read_to_string(&path).expect("written"),
        "line one\nline two\n"
    );
}

#[test]
fn problems_are_reported_where_they_are() {
    let spec = spec::parse(
        r#"
name = ""
timeout = "soon"

[[triggers]]
type = "schedule"
every = "5m"
cron = "* * * * *"

[[triggers]]
type = "file"

[[triggers]]
type = "clipboard"
pattern = "("

[[steps]]
type = "text"
op = "shout"

[[steps]]
type = "regex"

[[steps]]
type = "template"
id = "step1"
text = "{{steps.later}} {{nope}} {{arguments.missing}}"

[[steps]]
type = "script"
"#,
    )
    .expect("parsed");
    let (plan, problems) = compile(&spec);
    assert!(plan.is_none());
    let messages: Vec<String> = problems.iter().map(ToString::to_string).collect();
    let expected = [
        "Give the workflow a name",
        "timeout: “soon” is not a duration; write it like 30s, 5m, 1h30m or 1d; ignored",
        "Trigger 1: A schedule needs exactly one of “every”, “at” or “cron”",
        "Trigger 2: A file trigger needs a folder",
        "Step 1: Unknown text operation “shout”",
        "Step 2: A regex step needs “pattern”",
        "Step 3: Another step has the ID “step1”",
        "Step 3: {{steps.later}} names no earlier step; it will be empty",
        "Step 3: {{nope}} is not a known variable; it will be empty",
        "Step 3: {{arguments.missing}} is not a known variable; it will be empty",
        "Step 4: A script step needs either “path” (a script file) or “shell” (a command line)",
    ];
    for message in expected {
        assert!(
            messages.iter().any(|m| m.starts_with(message)),
            "missing {message:?} in {messages:#?}"
        );
    }
    assert!(
        messages
            .iter()
            .any(|m| m.starts_with("Trigger 3: The pattern is not a regular expression"))
    );
    assert!(spec::parse("name = [").is_err());
}

#[test]
fn files_round_trip_through_the_editor_format() {
    let mut spec = WorkflowSpec::new("Round Trip");
    spec.icon = "🔁".into();
    spec.triggers.push(TriggerSpec {
        kind: TriggerType::Hotkey,
        hotkey: "mod+shift+r".into(),
        ..TriggerSpec::default()
    });
    let mut step = StepSpec::new(StepType::Regex);
    step.pattern = "a\"b\\d".into();
    step.when = Some(ConditionSpec {
        op: "contains".into(),
        operand: "x".into(),
        ..ConditionSpec::default()
    });
    spec.steps.push(step);
    let text = spec::to_toml(&spec).expect("written");
    assert!(!text.contains("enabled"), "{text}");
    assert!(text.contains("[[steps]]"), "{text}");
    assert_eq!(spec::parse(&text).expect("read back"), spec);

    spec.enabled = false;
    let text = spec::to_toml(&spec).expect("written");
    assert!(text.contains("enabled = false"));
    assert_eq!(spec::parse(&text).expect("read back"), spec);
    // A file without the key is on.
    assert!(spec::parse("name = \"x\"").expect("read").enabled);
}

#[test]
fn the_library_follows_its_folder() {
    let dir = tempfile::tempdir().expect("tempdir");
    let library = Library::open(dir.path().join("workflows"));
    assert!(library.workflows().is_empty());
    let created = library.create("Daily Report").expect("created");
    assert_eq!(created.id, "daily-report");
    assert!(created.is_active(), "{:?}", created.problems);
    let again = library.create("Daily Report!").expect("created");
    assert_eq!(again.id, "daily-report-2");

    std::fs::write(library.folder().join("broken.toml"), "name = [").expect("written");
    std::fs::write(library.folder().join(".hidden.toml"), "name = \"x\"").expect("written");
    std::fs::write(library.folder().join("notes.txt"), "x").expect("written");
    library.reload();
    let ids: Vec<String> = library.workflows().iter().map(|w| w.id.clone()).collect();
    // By name: “Daily Report” before “Daily Report!”.
    assert_eq!(ids, ["broken", "daily-report", "daily-report-2"]);
    let broken = library.get("broken").expect("listed");
    assert!(!broken.is_active());
    assert_eq!(broken.problems[0].severity, Severity::Error);

    let mut spec = created.spec.clone().expect("a spec");
    spec.name = "Renamed".into();
    let saved = library.save("daily-report", &spec).expect("saved");
    assert_eq!(saved.name(), "Renamed");
    assert!(
        library
            .source("daily-report")
            .expect("read")
            .contains("Renamed")
    );
    assert!(matches!(
        library.save("../escape", &spec),
        Err(EditError::BadId(_))
    ));
    library.delete("daily-report-2").expect("deleted");
    assert!(library.get("daily-report-2").is_none());
}

#[test]
fn history_keeps_the_newest_runs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("runs.jsonl");
    let history = History::open(&path);
    let record = |workflow: &str, started: f64| RunRecord {
        workflow: workflow.into(),
        name: workflow.into(),
        trigger: None,
        started,
        millis: 1,
        status: RunStatus::Succeeded,
        error: None,
        steps: Vec::new(),
        test: false,
    };
    for index in 0..(history::MAX_RUNS + 150) {
        let workflow = if index % 2 == 0 { "a" } else { "b" };
        history
            .add(&record(
                workflow,
                f64::from(u32::try_from(index).expect("small")),
            ))
            .expect("added");
    }
    assert!(history.len() <= history::MAX_RUNS + history::MAX_RUNS / 5);
    let newest = history.runs(Some("b"), 2);
    assert_eq!(newest.len(), 2);
    assert!(newest[0].started > newest[1].started);
    let reopened = History::open(&path);
    assert_eq!(reopened.runs(None, 1), history.runs(None, 1));
    reopened.clear(Some("a")).expect("cleared");
    assert!(reopened.runs(Some("a"), 10).is_empty());
    reopened.clear(None).expect("cleared");
    assert!(reopened.is_empty());
    assert!(!path.exists());
}

#[test]
fn hotkeys_are_checked_and_mod_is_the_platform_key() {
    // Hotkeys are written in their canonical order, with Cmd for Super on macOS.
    let expected = if cfg!(target_os = "macos") {
        "Shift+Cmd+K"
    } else {
        "Ctrl+Shift+K"
    };
    assert_eq!(hotkey("mod+shift+k").expect("a hotkey"), expected);
    assert_eq!(hotkey(" Alt+ctrl+t ").expect("a hotkey"), "Ctrl+Alt+T");
    assert!(hotkey("k").is_err(), "a letter alone fires while typing");
    let (plan, problems) = compile(
        &spec::parse(
            "name = \"x\"\n[[triggers]]\ntype = \"hotkey\"\nhotkey = \"ctrl+nope\"\n\
             [[steps]]\ntype = \"hud\"\n",
        )
        .expect("read"),
    );
    assert!(plan.is_none());
    assert!(
        problems[0].message.contains("is not a hotkey"),
        "{problems:?}"
    );
}

#[test]
fn the_clean_links_example_drops_every_tracking_parameter() {
    let plan = plan(include_str!("../../../examples/workflows/clean-links.toml"));
    for (link, clean) in [
        (
            "https://example.com/post?id=42&utm_source=news&utm_medium=mail",
            "https://example.com/post?id=42",
        ),
        (
            "https://example.com/post?utm_source=news&id=42&gclid=abc#top",
            "https://example.com/post?id=42#top",
        ),
        (
            "https://example.com/?fbclid=abc&utm_campaign=x",
            "https://example.com/",
        ),
    ] {
        let start = Start {
            input: link.to_owned(),
            ..Start::default()
        };
        let outcome = run_plan(&plan, &start, &TestHost::default());
        assert_eq!(outcome.record.status, RunStatus::Succeeded, "{link}");
        assert_eq!(outcome.output, clean, "{link}");
    }
}

#[test]
fn input_is_the_previous_steps_output() {
    let plan = plan(
        r#"
name = "Ticket"
[[steps]]
type = "template"
text = "https://tickets.example.com/{{input}}"

[[steps]]
type = "template"
text = "{{input}} ({{trigger.text}})"
"#,
    );
    let outcome = run_plan(
        &plan,
        &Start {
            input: "TICKET-42".into(),
            ..Start::default()
        },
        &TestHost::default(),
    );
    assert_eq!(
        outcome.output,
        "https://tickets.example.com/TICKET-42 (TICKET-42)"
    );
}
