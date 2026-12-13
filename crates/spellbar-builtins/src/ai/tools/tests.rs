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
