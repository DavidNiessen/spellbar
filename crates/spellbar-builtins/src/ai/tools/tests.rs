use std::sync::Mutex;

use serde_json::json;
use spellbar_ai::agent::testing::{Reply, ScriptedBackend};
use spellbar_ai::agent::{Agent, AgentEvent, Request};
use spellbar_ai::ipc::{Message, Role};

use super::builtin::{BuiltinTools, tool};
use super::*;

/// Answers every card with a fixed choice and keeps the cards.
struct Answers {
    choice: Choice,
    cards: Mutex<Vec<ToolCard>>,
}

impl Approver for Answers {
    fn ask(&self, card: &ToolCard, _cancel: &CancelToken) -> Choice {
        self.cards.lock().expect("lock").push(card.clone());
        self.choice
    }
}

#[derive(Default)]
struct Recorded(Mutex<Vec<(String, bool, Option<bool>)>>);

impl ToolAudit for Recorded {
    fn record(&self, tool: &Tool, _call: &ToolCall, allowed: bool, ok: Option<bool>) {
        self.0
            .lock()
            .expect("lock")
            .push((tool.key.clone(), allowed, ok));
    }
}

fn echo(id: &str, name: &str, policy: Policy) -> Tool {
    tool(
        id,
        name,
        "Echo",
        "Says it back",
        json!({"type": "object", "properties": {"text": {"type": "string"}}}),
        |arguments: &Value, _: &CancelToken| {
            Ok(arguments["text"].as_str().unwrap_or("").to_owned())
        },
    )
    .with_policy(policy)
}

fn hub(tools: Vec<Tool>) -> (ToolHub, Arc<Recorded>) {
    let hub = ToolHub::new(None);
    hub.add_provider(Arc::new(BuiltinTools(tools)));
    let audit = Arc::new(Recorded::default());
    hub.set_audit(audit.clone());
    (hub, audit)
}

fn answer(hub: &ToolHub, chat: i64, approver: &dyn Approver, calls: usize) -> Vec<AgentEvent> {
    let backend = ScriptedBackend::new(
        std::iter::repeat_n(
            Reply::Calls(
                String::new(),
                vec![("echo".into(), r#"{"text":"hi"}"#.into())],
            ),
            calls,
        )
        .chain([Reply::Text("Done.".into())]),
    );
    let toolbox = hub.toolbox(chat, hub.offered(None), approver);
    let request = Request {
        tools: toolbox.specs(),
        ..Request::new(vec![Message::new(Role::User, "Echo hi")], 1)
    };
    let mut events = Vec::new();
    Agent::default().run(
        &backend,
        request,
        &toolbox,
        &CancelToken::default(),
        &mut |event| {
            events.push(event);
        },
    );
    events
}

fn results(events: &[AgentEvent]) -> Vec<Result<String, String>> {
    events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::Result { result, .. } => Some(result.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn allowed_tools_run_without_asking() {
    let (hub, audit) = hub(vec![echo("echo", "echo", Policy::Allow)]);
    let approver = Answers {
        choice: Choice::Deny,
        cards: Mutex::default(),
    };
    let events = answer(&hub, 1, &approver, 1);
    assert_eq!(results(&events), vec![Ok("hi".into())]);
    assert!(approver.cards.lock().expect("lock").is_empty());
    assert_eq!(
        *audit.0.lock().expect("lock"),
        vec![("spellbar:echo".into(), true, Some(true))]
    );
}

#[test]
fn ask_once_asks_the_first_time_in_each_chat() {
    let (hub, _) = hub(vec![echo("echo", "echo", Policy::AskOnce)]);
    let approver = Answers {
        choice: Choice::Allow,
        cards: Mutex::default(),
    };
    answer(&hub, 1, &approver, 2);
    assert_eq!(approver.cards.lock().expect("lock").len(), 1);
    let card = approver.cards.lock().expect("lock")[0].clone();
    assert_eq!(card.arguments, "{\n  \"text\": \"hi\"\n}");
    assert_eq!(card.source, "Spellbar");
    answer(&hub, 2, &approver, 1);
    assert_eq!(approver.cards.lock().expect("lock").len(), 2);
    hub.end_session(1);
    answer(&hub, 1, &approver, 1);
    assert_eq!(approver.cards.lock().expect("lock").len(), 3);
}

#[test]
fn denied_calls_do_not_run_and_always_allow_sticks() {
    let (hub, audit) = hub(vec![echo("echo", "echo", Policy::Ask)]);
    let deny = Answers {
        choice: Choice::Deny,
        cards: Mutex::default(),
    };
    let events = answer(&hub, 1, &deny, 1);
    assert_eq!(
        results(&events),
        vec![Err("The user denied this call.".into())]
    );
    assert!(!audit.0.lock().expect("lock")[0].1);

    let always = Answers {
        choice: Choice::AlwaysAllow,
        cards: Mutex::default(),
    };
    answer(&hub, 1, &always, 2);
    assert_eq!(always.cards.lock().expect("lock").len(), 1);
    assert_eq!(hub.policy("spellbar:echo", Policy::Ask), Policy::Allow);
}

#[test]
fn tools_turned_off_are_not_offered_and_names_stay_unique() {
    let (hub, _) = hub(vec![
        echo("a", "echo", Policy::Allow),
        echo("b", "echo", Policy::Allow),
        echo("c", "has space!", Policy::Off),
    ]);
    let names: Vec<String> = hub.all().into_iter().map(|tool| tool.spec.name).collect();
    assert_eq!(names, vec!["echo", "echo_2", "has_space_"]);
    assert_eq!(hub.offered(None).len(), 2);
    let keys = vec!["spellbar:b".to_owned()];
    assert_eq!(hub.offered(Some(&keys))[0].key, "spellbar:b");
    hub.set_policy("spellbar:a", Some(Policy::Off))
        .expect("set");
    assert_eq!(hub.offered(None).len(), 1);
    hub.set_policy("spellbar:a", None).expect("set");
    assert_eq!(hub.infos()[0].policy, Policy::Allow);
}

#[test]
fn policies_are_kept_in_the_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("ai-tools.json");
    let hub = ToolHub::new(Some(UserFile::new(&path)));
    hub.set_policy("spellbar:echo", Some(Policy::Off))
        .expect("set");
    let again = ToolHub::new(Some(UserFile::new(&path)));
    assert_eq!(again.policy("spellbar:echo", Policy::Allow), Policy::Off);
}

#[test]
fn the_clock_answers() {
    let clock = builtin::current_time();
    let text = clock
        .runner
        .run(&json!({}), &CancelToken::default())
        .expect("time");
    assert!(text.contains("time zone"), "{text}");
}

#[derive(Default)]
struct FakeServices {
    snippets: Mutex<Vec<(String, String, String)>>,
    opened: Mutex<Vec<(String, Vec<String>)>>,
}

impl builtin::Services for FakeServices {
    fn search_files(&self, query: &str, limit: usize) -> Result<Vec<String>, String> {
        Ok((1..=limit.min(2))
            .map(|n| format!("/home/ada/{query}-{n}.md"))
            .collect())
    }

    fn clipboard_history(&self, count: usize) -> Result<Vec<String>, String> {
        Ok(["latest", "older", "oldest"]
            .into_iter()
            .take(count)
            .map(str::to_owned)
            .collect())
    }

    fn calendar_today(&self) -> Result<Vec<String>, String> {
        Err("Calendars are off in Settings › Contacts & Calendar.".into())
    }

    fn quicklinks(&self) -> Vec<(String, String)> {
        vec![("Docs".into(), "https://docs.example.com?q={Query}".into())]
    }

    fn open_quicklink(&self, name: &str, arguments: &[String]) -> Result<String, String> {
        self.opened
            .lock()
            .expect("lock")
            .push((name.to_owned(), arguments.to_vec()));
        Ok(format!("Opened {name}"))
    }

    fn create_snippet(&self, name: &str, text: &str, keyword: &str) -> Result<String, String> {
        self.snippets
            .lock()
            .expect("lock")
            .push((name.into(), text.into(), keyword.into()));
        Ok(name.to_owned())
    }

    fn timers(&self) -> Vec<String> {
        Vec::new()
    }

    fn start_timer(&self, request: &str) -> Result<String, String> {
        if request.contains("minutes") {
            Ok("Tea ends at 15:10".into())
        } else {
            Err("Name a duration or a time".into())
        }
    }
}

fn run(tools: &[Tool], name: &str, arguments: &Value) -> Result<String, String> {
    let tool = tools
        .iter()
        .find(|tool| tool.spec.name == name)
        .expect("a tool");
    spellbar_ai::agent::check_arguments(&tool.spec, &arguments.to_string())?;
    tool.runner.run(arguments, &CancelToken::default())
}

#[test]
fn spellbar_tools_reach_the_app_through_services() {
    let fake = Arc::new(FakeServices::default());
    let services: Arc<dyn builtin::Services> = fake.clone();
    let tools = builtin::SpellbarTools(services).tools();
    let names: Vec<&str> = tools.iter().map(|tool| tool.spec.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "current_time",
            "search_files",
            "read_clipboard_history",
            "calendar_today",
            "open_quicklink",
            "create_snippet",
            "list_timers",
            "start_timer"
        ]
    );
    let policy = |name: &str| {
        tools
            .iter()
            .find(|tool| tool.spec.name == name)
            .map(|tool| tool.default_policy)
    };
    assert_eq!(policy("search_files"), Some(Policy::Allow));
    assert_eq!(policy("read_clipboard_history"), Some(Policy::Ask));
    assert_eq!(policy("create_snippet"), Some(Policy::AskOnce));

    assert_eq!(
        run(
            &tools,
            "search_files",
            &json!({"query": "notes", "limit": 5})
        ),
        Ok("/home/ada/notes-1.md\n/home/ada/notes-2.md".into())
    );
    assert!(run(&tools, "search_files", &json!({})).is_err());
    assert_eq!(
        run(&tools, "read_clipboard_history", &json!({"count": 2})),
        Ok("1. latest\n2. older".into())
    );
    assert!(
        run(&tools, "calendar_today", &json!({}))
            .expect_err("off")
            .contains("Settings")
    );
    let open = tools
        .iter()
        .find(|tool| tool.spec.name == "open_quicklink")
        .expect("tool");
    assert!(open.spec.description.contains("Quicklinks: Docs."));
    run(
        &tools,
        "open_quicklink",
        &json!({"name": "Docs", "arguments": ["tauri"]}),
    )
    .expect("opened");
    assert_eq!(
        fake.opened.lock().expect("lock")[0],
        ("Docs".into(), vec!["tauri".into()])
    );
    assert_eq!(
        run(
            &tools,
            "create_snippet",
            &json!({"name": "Sig", "text": "Best, Ada", "keyword": ";sig"})
        ),
        Ok("Saved the snippet “Sig”.".into())
    );
    assert_eq!(
        run(&tools, "list_timers", &json!({})),
        Ok("No timers.".into())
    );
    assert_eq!(
        run(&tools, "start_timer", &json!({"request": "10 minutes tea"})),
        Ok("Tea ends at 15:10".into())
    );
}

/// Services that have nothing, for looking at Spellbar's tools.
struct NoServices;

impl builtin::Services for NoServices {
    fn search_files(&self, _query: &str, _limit: usize) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    fn clipboard_history(&self, _count: usize) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    fn calendar_today(&self) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    fn quicklinks(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    fn open_quicklink(&self, _name: &str, _arguments: &[String]) -> Result<String, String> {
        Ok(String::new())
    }
    fn create_snippet(&self, name: &str, _text: &str, _keyword: &str) -> Result<String, String> {
        Ok(name.to_owned())
    }
    fn timers(&self) -> Vec<String> {
        Vec::new()
    }
    fn start_timer(&self, _request: &str) -> Result<String, String> {
        Ok(String::new())
    }
}

#[test]
fn settings_show_what_a_tool_does_for_people_and_the_model_keeps_its_own_text() {
    let services: Arc<dyn builtin::Services> = Arc::new(NoServices);
    let tools = builtin::spellbar_tools(&services);
    let (hub, _audit) = hub(tools);
    let infos = hub.infos();
    assert!(!infos.is_empty());
    for info in &infos {
        assert!(
            !info.description.contains("the user"),
            "{} speaks of the user in Settings: {}",
            info.key,
            info.description
        );
    }
    let offered = hub.offered(None);
    let calendar = offered
        .iter()
        .find(|tool| tool.key == "spellbar:calendar-today")
        .expect("offered");
    assert!(calendar.spec.description.contains("the user's calendars"));

    let (hub, _audit) = hub_of_echo();
    assert_eq!(hub.infos()[0].description, "Says it back");
}

fn hub_of_echo() -> (ToolHub, Arc<Recorded>) {
    hub(vec![echo("echo", "echo", Policy::Allow)])
}
