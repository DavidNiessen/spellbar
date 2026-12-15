use std::sync::atomic::AtomicUsize;
use std::time::Instant;

use spellbar_core::protocol::View;
use spellbar_core::{RankingSettings, SearchEngine};
use spellbar_store::Store;

use super::*;

/// Records what workflows ask of the app.
#[derive(Default)]
struct TestApp {
    copied: Mutex<Vec<String>>,
    huds: Mutex<Vec<String>>,
    failures: Mutex<Vec<String>>,
    presented: AtomicUsize,
    edited: Mutex<Vec<Option<String>>>,
    runs: Mutex<Vec<RunRecord>>,
    audit: Mutex<Vec<spellbar_broker::AuditEntry>>,
}

impl WorkflowApp for TestApp {
    fn ai(&self, call: &AiCall, _cancel: &Cancel, _timeout: Duration) -> Result<String, String> {
        Ok(format!("ai({})", call.prompt))
    }

    fn clipboard_text(&self) -> Option<String> {
        Some("clipboard".into())
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        lock(&self.copied).push(text.to_owned());
        Ok(())
    }

    fn paste(&self, text: &str) -> Result<(), String> {
        self.copy(text)
    }

    fn notify(&self, title: &str, body: &str) {
        lock(&self.huds).push(format!("{title}: {body}"));
    }

    fn hud(&self, message: &str) {
        lock(&self.huds).push(message.to_owned());
    }

    fn failure(&self, message: &str) {
        lock(&self.failures).push(message.to_owned());
    }

    fn present(&self, _view: Box<dyn ViewController>) {
        self.presented.fetch_add(1, Ordering::SeqCst);
    }

    fn edit(&self, workflow: Option<&str>) {
        lock(&self.edited).push(workflow.map(ToOwned::to_owned));
    }

    fn changed(&self) {}

    fn ran(&self, record: &RunRecord, audit: Vec<spellbar_broker::AuditEntry>) {
        lock(&self.runs).push(record.clone());
        lock(&self.audit).extend(audit);
    }
}

struct Fixture {
    // Kept for its lifetime: dropping it deletes the folder. Only the Unix file tests read it.
    #[cfg_attr(
        not(unix),
        expect(dead_code, reason = "kept alive, read by the Unix tests")
    )]
    dir: tempfile::TempDir,
    app: Arc<TestApp>,
    engine: Arc<SearchEngine>,
    workflows: Arc<Workflows>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let engine = Arc::new(SearchEngine::new(
            Store::open_in_memory().expect("store"),
            RankingSettings::default(),
        ));
        let app = Arc::new(TestApp::default());
        let library = Library::open(dir.path().join(FOLDER));
        let workflows = Workflows::new(
            library,
            &dir.path().join(HISTORY_FILE),
            Arc::clone(&app) as Arc<dyn WorkflowApp>,
            &engine,
        );
        engine.register(Arc::new(WorkflowsProvider::new(&workflows)));
        engine.register(Arc::new(commands(&workflows)));
        engine.register(Arc::new(CommandsProvider::new(
            "test",
            SectionKind::Commands,
            vec![
                Command::new("shout", "Shout", |_: &str, context: &ActionContext| {
                    Ok(ActionOutcome::CopyText {
                        text: context.arguments.join(" ").to_uppercase(),
                    }
                    .into())
                })
                .with_argument(InlineArgument::text("text", "Text"))
                .with_action(Action::new("run", "Run")),
            ],
        )));
        Self {
            dir,
            app,
            engine,
            workflows,
        }
    }

    fn write(&self, id: &str, text: &str) {
        std::fs::write(
            self.workflows.library.folder().join(format!("{id}.toml")),
            text,
        )
        .expect("written");
        self.workflows.library.reload();
    }

    fn wait_for_runs(&self, count: usize) -> Vec<RunRecord> {
        let started = Instant::now();
        loop {
            let runs = lock(&self.app.runs).clone();
            if runs.len() >= count {
                return runs;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "timed out: {runs:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

const KEYWORD: &str = r#"
name = "Shout It"
icon = "📣"

[[triggers]]
type = "keyword"
keyword = "shout"
arguments = [{ name = "text", placeholder = "Text" }]

[[triggers]]
type = "hotkey"
hotkey = "mod+shift+y"

[[steps]]
type = "command"
command = "test:shout"
arguments = ["{{arguments.text}}"]

[[steps]]
type = "copy"
"#;

#[test]
fn keyword_workflows_are_commands_with_arguments_and_hotkeys() {
    let fixture = Fixture::new();
    fixture.write("shout", KEYWORD);
    let item = fixture
        .engine
        .item(&item_id("shout"))
        .expect("an item in root search");
    assert_eq!(item.title, "Shout It");
    assert_eq!(item.arguments.len(), 1);
    assert!(item.keywords.contains(&"shout".to_owned()));
    assert_eq!(
        fixture.workflows.hotkeys(),
        [(
            item_id("shout"),
            spellbar_flows::hotkey("mod+shift+y").expect("a hotkey")
        )]
    );

    let outcome = fixture
        .engine
        .perform(
            &item.id,
            RUN,
            &ActionContext {
                arguments: vec!["hello".into()],
                ..ActionContext::default()
            },
        )
        .expect("ran");
    assert_eq!(outcome, ActionOutcome::Close);
    let runs = fixture.wait_for_runs(1);
    assert_eq!(runs[0].status, RunStatus::Succeeded, "{:?}", runs[0]);
    assert_eq!(runs[0].trigger, Some(TriggerType::Keyword));
    assert_eq!(*lock(&fixture.app.copied), ["HELLO"]);
    assert_eq!(fixture.workflows.history().runs(Some("shout"), 5).len(), 1);
}

#[test]
fn workflows_that_show_something_follow_the_run_in_the_bar() {
    let fixture = Fixture::new();
    fixture.write(
        "show",
        r#"
name = "Show"
[[triggers]]
type = "keyword"
[[steps]]
type = "ai"
prompt = "list {{clipboard}}"
[[steps]]
type = "show"
view = "list"
text = "one\ntwo\n{{output}}"
"#,
    );
    let outcome = fixture
        .workflows
        .perform("show", RUN, &ActionContext::default())
        .expect("ran");
    let Outcome::Push(mut view) = outcome else {
        panic!("expected a view");
    };
    let started = Instant::now();
    let rows = loop {
        if let View::List(list) = view.render("") {
            break list.sections[0]
                .items
                .iter()
                .map(|item| item.title.clone())
                .collect::<Vec<_>>();
        }
        assert!(started.elapsed() < Duration::from_secs(10), "no list");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(rows, ["one", "two", "ai(list clipboard)"]);
    let copied = view
        .perform("#1", "0:copy", &ActionContext::default())
        .expect("copied");
    assert!(matches!(copied, Outcome::Action(ActionOutcome::CopyText { text }) if text == "two"));
    assert_eq!(fixture.app.presented.load(Ordering::SeqCst), 0);
}

#[test]
fn a_shown_detail_keeps_its_own_title() {
    let fixture = Fixture::new();
    fixture.write(
        "answer",
        r#"
name = "Answer"
[[triggers]]
type = "keyword"
[[steps]]
type = "show"
title = "German"
text = "Hallo"
"#,
    );
    let Outcome::Push(mut view) = fixture
        .workflows
        .perform("answer", RUN, &ActionContext::default())
        .expect("ran")
    else {
        panic!("expected a view");
    };
    let started = Instant::now();
    let markdown = loop {
        if let View::Detail(detail) = view.render("")
            && detail.markdown.contains("Hallo")
        {
            break detail.markdown;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "nothing shown");
        std::thread::sleep(Duration::from_millis(20));
    };
    // The bar's title stays the workflow's, so the step's title heads the text.
    assert_eq!(view.title(), "Answer");
    assert_eq!(markdown, "## German\n\nHallo");
}

#[test]
fn clipboard_workflows_fire_on_matching_copies_but_not_on_their_own() {
    let fixture = Fixture::new();
    fixture.write(
        "links",
        r#"
name = "Links"
[[triggers]]
type = "clipboard"
pattern = "^https://"
[[steps]]
type = "text"
op = "upper"
[[steps]]
type = "copy"
"#,
    );
    assert!(fixture.workflows.watches_clipboard());
    fixture.workflows.clipboard_changed("not a link");
    fixture.workflows.clipboard_changed("https://example.com");
    let runs = fixture.wait_for_runs(1);
    assert_eq!(runs[0].trigger, Some(TriggerType::Clipboard));
    assert_eq!(*lock(&fixture.app.copied), ["HTTPS://EXAMPLE.COM"]);
    // The copy the workflow made does not start it again.
    fixture.workflows.clipboard_changed("HTTPS://EXAMPLE.COM");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(lock(&fixture.app.runs).len(), 1);
}

#[cfg(unix)]
#[test]
fn file_workflows_fire_for_matching_files_and_scripts_get_the_input() {
    let fixture = Fixture::new();
    let watched = fixture.dir.path().join("inbox");
    std::fs::create_dir_all(&watched).expect("made");
    fixture.write(
        "files",
        &format!(
            r#"
name = "Files"
[[triggers]]
type = "file"
folder = "{}"
pattern = "*.txt"
[[steps]]
type = "script"
shell = "tr a-z A-Z"
input = "{{{{trigger.event}}}} {{{{trigger.path}}}}"
[[steps]]
type = "copy"
"#,
            watched.display()
        ),
    );
    std::fs::write(watched.join("ignored.pdf"), "x").expect("written");
    std::fs::write(watched.join("note.txt"), "x").expect("written");
    let runs = fixture.wait_for_runs(1);
    assert_eq!(runs[0].status, RunStatus::Succeeded, "{:?}", runs[0]);
    let copied = lock(&fixture.app.copied).clone();
    assert_eq!(copied.len(), 1);
    assert!(copied[0].starts_with("CREATED "), "{copied:?}");
    assert!(copied[0].ends_with("NOTE.TXT"), "{copied:?}");
    // The script and the copy are in the audit log, under the workflow, without the text.
    let audit = lock(&fixture.app.audit).clone();
    let kinds: Vec<(&str, &str)> = audit
        .iter()
        .map(|entry| (entry.plugin.as_str(), entry.capability.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("workflow:files", "workflow.script"),
            ("workflow:files", "clipboard")
        ]
    );
    assert!(audit.iter().all(|entry| !entry.detail.contains("NOTE")));
}

#[test]
fn hotkeys_run_workflows_with_their_trigger() {
    let fixture = Fixture::new();
    fixture.write(
        "greet",
        r#"
name = "Greet"
[[triggers]]
type = "hotkey"
hotkey = "ctrl+alt+g"
[[steps]]
type = "template"
text = "hi from {{trigger.type}}"
[[steps]]
type = "copy"
"#,
    );
    assert_eq!(
        fixture.workflows.hotkeys(),
        [(item_id("greet"), "Ctrl+Alt+G".to_owned())]
    );
    fixture.workflows.run_by_hotkey("greet").expect("started");
    let runs = fixture.wait_for_runs(1);
    assert_eq!(runs[0].trigger, Some(TriggerType::Hotkey));
    assert_eq!(*lock(&fixture.app.copied), ["hi from hotkey"]);
}

#[test]
fn failures_show_in_the_hud_and_the_history() {
    let fixture = Fixture::new();
    fixture.write(
        "broken",
        r#"
name = "Broken"
[[triggers]]
type = "keyword"
[[steps]]
type = "command"
command = "test:missing"
"#,
    );
    fixture
        .workflows
        .perform("broken", RUN, &ActionContext::default())
        .expect("started");
    let runs = fixture.wait_for_runs(1);
    assert_eq!(runs[0].status, RunStatus::Failed);
    let failures = lock(&fixture.app.failures).clone();
    assert_eq!(
        failures,
        ["Broken: Step 1: There is no command “test:missing”"]
    );
}

#[test]
fn schedules_know_their_next_time_and_tests_do_not_perform_effects() {
    let fixture = Fixture::new();
    fixture.write(
        "daily",
        r#"
name = "Daily"
[[triggers]]
type = "schedule"
cron = "0 9 * * *"
[[steps]]
type = "template"
text = "good morning"
[[steps]]
type = "copy"
"#,
    );
    assert!(fixture.workflows.next_runs().contains_key("daily"));
    // Not in root search: it has neither keyword nor hotkey.
    assert!(fixture.engine.item(&item_id("daily")).is_none());

    let workflow = fixture.workflows.library.get("daily").expect("listed");
    let plan = workflow.plan.as_ref().expect("valid").as_ref().clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let effects = Arc::clone(&seen);
    let (sender, receiver) = std::sync::mpsc::channel();
    fixture.workflows.test(
        "daily",
        TestRun {
            plan,
            start: Start::default(),
            perform: false,
            observer: Arc::new(NoObserver),
            effects: Arc::new(move |effect: &Effect| lock(&effects).push(effect.clone())),
        },
        move |outcome| {
            let _ = sender.send(outcome.record.clone());
        },
    );
    let record = receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("the test ended");
    assert!(record.test);
    assert_eq!(record.status, RunStatus::Succeeded);
    assert_eq!(*lock(&seen), [Effect::Copy("good morning".into())]);
    assert!(lock(&fixture.app.copied).is_empty());
    // Only reported, so not in the audit log either.
    assert!(lock(&fixture.app.audit).is_empty());
}

#[test]
fn the_workflows_command_lists_them_and_opens_the_editor() {
    let fixture = Fixture::new();
    fixture.write("shout", KEYWORD);
    fixture.write("bad", "name = [");
    let mut view = WorkflowsView::new(Arc::clone(&fixture.workflows));
    let View::List(list) = view.render("") else {
        panic!("a list");
    };
    let titles: Vec<&str> = list.sections[0]
        .items
        .iter()
        .map(|item| item.title.as_str())
        .collect();
    assert_eq!(titles, ["bad", "Shout It"]);
    let bad = &list.sections[0].items[0];
    assert!(bad.accessories.contains(&Accessory::Tag {
        text: "Error".into()
    }));
    view.perform("shout", EDIT, &ActionContext::default())
        .expect("opened");
    assert_eq!(*lock(&fixture.app.edited), [Some("shout".to_owned())]);
}

use spellbar_core::Accessory;

#[test]
fn the_history_puts_a_steps_problem_on_a_line_of_its_own() {
    let step = |error: Option<&str>| spellbar_flows::StepRecord {
        id: "ask".into(),
        label: "Step 1".into(),
        kind: StepType::Ai,
        status: if error.is_some() {
            StepStatus::Failed
        } else {
            StepStatus::Succeeded
        },
        error: error.map(str::to_owned),
        millis: 2,
        output_chars: if error.is_some() { 0 } else { 12 },
        target: None,
    };
    assert_eq!(
        view::step_line(&step(None)),
        "- **Step 1** (ai) Succeeded in 2 ms, 12 characters\n"
    );
    assert_eq!(
        view::step_line(&step(Some("The provider answered 500"))),
        "- **Step 1** (ai) Failed in 2 ms\\\n  The provider answered 500\n"
    );
}
