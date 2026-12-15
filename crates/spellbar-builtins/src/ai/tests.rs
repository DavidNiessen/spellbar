use std::sync::Mutex;
use std::time::Duration;

use spellbar_ai::ipc::{Outcome as AiOutcome, Role, Usage};
use spellbar_core::protocol::View;
use spellbar_core::ranking::Weights;
use spellbar_core::{ViewHost, ViewId};

use super::*;
use crate::testing::known_glyphs;

/// Answers every request with a fixed reply, at once or when told to.
#[derive(Default)]
struct FakeAssistant {
    reply: String,
    /// Keep the sinks instead of answering, to stream by hand.
    hold: bool,
    held: Mutex<Vec<(u64, Sink)>>,
    requests: Mutex<Vec<Request>>,
    cancelled: Mutex<Vec<u64>>,
    unavailable: Option<String>,
}

impl FakeAssistant {
    fn replying(reply: &str) -> Self {
        Self {
            reply: reply.into(),
            ..Self::default()
        }
    }

    fn stream(&self, event: &StreamEvent) {
        let mut held = self.held.lock().expect("lock");
        for (_, sink) in held.iter_mut() {
            sink(event.clone());
        }
    }
}

impl Backend for FakeAssistant {
    fn generate(&self, request: Request, mut sink: Sink) -> Result<u64, String> {
        if let Some(error) = &self.unavailable {
            return Err(error.clone());
        }
        let mut requests = self.requests.lock().expect("lock");
        requests.push(request);
        let call = requests.len() as u64;
        if self.hold {
            self.held.lock().expect("lock").push((call, sink));
        } else {
            sink(StreamEvent::Token(self.reply.clone()));
            sink(StreamEvent::Done(AiOutcome::Finished {
                reason: FinishReason::Stop,
                usage: Usage {
                    tokens_per_second: 12.5,
                    ..Usage::default()
                },
                tool_calls: Vec::new(),
            }));
        }
        Ok(call)
    }

    fn cancel(&self, call: u64) {
        self.cancelled.lock().expect("lock").push(call);
    }
}

impl Assistant for FakeAssistant {
    fn model_name(&self, _feature: &str, _preset: Option<&str>) -> Option<String> {
        Some("Test Model".into())
    }
}

#[derive(Default)]
struct FakeHost {
    selection: Option<String>,
    clipboard: Option<String>,
    events: Mutex<Vec<String>>,
    presented: Mutex<Vec<Box<dyn ViewController>>>,
    chats: Mutex<Vec<(Vec<Message>, Option<String>)>>,
}

impl FakeHost {
    fn log(&self, event: impl Into<String>) {
        self.events.lock().expect("lock").push(event.into());
    }

    fn wait_for(&self, count: usize) -> Vec<String> {
        for _ in 0..300 {
            let events = self.events.lock().expect("lock").clone();
            if events.len() >= count {
                return events;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.events.lock().expect("lock").clone()
    }
}

impl AiCommandHost for FakeHost {
    fn hide_bar(&self) {
        self.log("hide");
    }
    fn selection(&self) -> Option<String> {
        self.selection.clone()
    }
    fn clipboard_text(&self) -> Option<String> {
        self.clipboard.clone()
    }
    fn present(&self, view: Box<dyn ViewController>) {
        self.log(format!("present {}", view.title()));
        self.presented.lock().expect("lock").push(view);
    }
    fn paste(&self, text: &str) -> Result<(), String> {
        self.log(format!("paste {text}"));
        Ok(())
    }
    fn copy(&self, text: &str) -> Result<(), String> {
        self.log(format!("copy {text}"));
        Ok(())
    }
    fn show_hud(&self, message: &str) {
        self.log(format!("hud {message}"));
    }
    fn show_failure(&self, message: &str) {
        self.log(format!("failure {message}"));
    }
    fn open_chat(&self, messages: Vec<Message>, preset: Option<String>) {
        self.log("chat");
        self.chats.lock().expect("lock").push((messages, preset));
    }
    fn open_translator(&self, text: Option<String>, target: Option<String>) {
        self.log(format!(
            "translator {} {}",
            text.unwrap_or_default(),
            target.unwrap_or_default()
        ));
    }
    fn open_settings(&self) {
        self.log("settings");
    }
}

fn ai(
    assistant: FakeAssistant,
    host: FakeHost,
    file: &str,
) -> (Arc<Ai>, Arc<FakeAssistant>, Arc<FakeHost>) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("ai-commands.toml");
    std::fs::write(&path, file).expect("written");
    let store = Arc::new(AiCommandStore::open(spellbar_config::UserFile::new(path)));
    // Keep the folder for the test's length.
    std::mem::forget(dir);
    let assistant = Arc::new(assistant);
    let host = Arc::new(host);
    let ai = Ai::new(
        Arc::clone(&assistant) as Arc<dyn Assistant>,
        Arc::clone(&host) as Arc<dyn AiCommandHost>,
        store,
        PlaceholderSources::default(),
    );
    (ai, assistant, host)
}

fn detail(view: &View) -> &spellbar_core::protocol::DetailView {
    match view {
        View::Detail(detail) => detail,
        other => panic!("not a detail view: {other:?}"),
    }
}

fn action_ids(view: &View) -> Vec<String> {
    detail(view).actions.iter().map(|a| a.id.clone()).collect()
}

#[test]
fn quick_ai_streams_into_the_view_and_stops_when_closed() {
    let assistant = FakeAssistant {
        hold: true,
        ..FakeAssistant::default()
    };
    let (ai, assistant, _host) = ai(assistant, FakeHost::default(), "");
    let views = ViewHost::new(Weights::default());
    let changed = Arc::new(Mutex::new(Vec::<ViewId>::new()));
    let seen = Arc::clone(&changed);
    views.set_change_listener(move |id| seen.lock().expect("lock").push(id));
    let handle = views.open(Box::new(ai.ask("What is the capital of France?")));
    assert_eq!(handle.title, "What is the capital of France?");
    let first = detail(&handle.view);
    assert!(first.loading);
    assert_eq!(first.markdown, "_Thinking…_");
    let request = assistant.requests.lock().expect("lock")[0].clone();
    assert_eq!(request.messages[0].role, Role::System);
    assert_eq!(
        request.messages[1].content,
        "What is the capital of France?"
    );

    assistant.stream(&StreamEvent::Token("**Paris**".into()));
    assert!(!changed.lock().expect("lock").is_empty());
    let view = views.search(handle.id, "").expect("rendered");
    assert_eq!(detail(&view).markdown, "**Paris**");
    assert!(action_ids(&view).contains(&"stop".to_owned()));
    assert_eq!(action_ids(&view)[0], "chat");

    views.close(handle.id);
    assert_eq!(*assistant.cancelled.lock().expect("lock"), vec![1]);
}

#[test]
fn quick_ai_continues_in_chat_and_copies() {
    let (ai, _, host) = ai(FakeAssistant::replying("Paris."), FakeHost::default(), "");
    let views = ViewHost::new(Weights::default());
    let handle = views.open(Box::new(ai.ask("Capital of France?")));
    let view = views.search(handle.id, "").expect("rendered");
    assert!(!detail(&view).loading);
    assert!(detail(&view)
        .metadata
        .iter()
        .any(|m| matches!(m, spellbar_core::protocol::Metadata::Label { text, .. } if text == "12.5 tokens/s")));
    let copied = views
        .perform(handle.id, "", "copy", &ActionContext::default())
        .expect("copied");
    assert_eq!(
        copied,
        ActionOutcome::CopyText {
            text: "Paris.".into()
        }
    );
    views
        .perform(handle.id, "", "chat", &ActionContext::default())
        .expect("chat");
    let chats = host.chats.lock().expect("lock").clone();
    assert_eq!(chats[0].0.len(), 3);
    assert_eq!(chats[0].0[2], Message::new(Role::Assistant, "Paris."));
    assert_eq!(chats[0].1, None, "the default assistant");
}

#[test]
fn a_missing_model_offers_the_settings() {
    let assistant = FakeAssistant {
        unavailable: Some("Download a model in Settings › AI first".into()),
        ..FakeAssistant::default()
    };
    let (ai, _, host) = ai(assistant, FakeHost::default(), "");
    let views = ViewHost::new(Weights::default());
    let handle = views.open(Box::new(ai.ask("Hi")));
    let view = detail(&handle.view);
    assert!(
        view.markdown.contains("Download a model"),
        "{}",
        view.markdown
    );
    assert_eq!(view.actions[0].id, "settings");
    views
        .perform(handle.id, "", "settings", &ActionContext::default())
        .expect("opened");
    assert_eq!(host.wait_for(1), ["settings"]);
}

#[test]
fn writing_tools_rewrite_the_selection_and_show_the_changes() {
    let host = FakeHost {
        selection: Some("Their is a speling error.".into()),
        ..FakeHost::default()
    };
    let (ai, assistant, host) = ai(
        FakeAssistant::replying("There is a spelling error."),
        host,
        "",
    );
    let provider = commands(&ai);
    let item = provider
        .items()
        .iter()
        .find(|item| item.id.as_ref() == "ai:fix-grammar")
        .cloned()
        .expect("listed");
    let outcome = provider
        .perform(&item, "open", &ActionContext::default())
        .expect("ran");
    assert!(matches!(outcome.into_action(), Some(ActionOutcome::Close)));
    let events = host.wait_for(2);
    assert_eq!(events, ["hide", "present Fix Spelling and Grammar"]);
    let mut view = host
        .presented
        .lock()
        .expect("lock")
        .pop()
        .expect("presented");
    let views = ViewHost::new(Weights::default());
    let _ = &mut view;
    let handle = views.open(view);
    let rendered = detail(&handle.view);
    assert!(rendered.markdown.starts_with("There is a spelling error."));
    assert!(
        rendered.markdown.contains("~~Their~~**There**"),
        "{}",
        rendered.markdown
    );
    assert_eq!(rendered.actions[0].id, "replace");
    assert!(
        assistant.requests.lock().expect("lock")[0].messages[1]
            .content
            .contains("Their is a speling error.")
    );
    let replaced = views
        .perform(handle.id, "", "replace", &ActionContext::default())
        .expect("replaced");
    assert_eq!(
        replaced,
        ActionOutcome::PasteText {
            text: "There is a spelling error.".into()
        }
    );
}

#[test]
fn writing_tools_need_some_text() {
    let (ai, _, host) = ai(FakeAssistant::replying("x"), FakeHost::default(), "");
    let provider = commands(&ai);
    let item = provider
        .items()
        .iter()
        .find(|item| item.id.as_ref() == "ai:summarize")
        .cloned()
        .expect("listed");
    provider
        .perform(&item, "open", &ActionContext::default())
        .expect("ran");
    let events = host.wait_for(2);
    assert!(
        events[1].starts_with("failure Select some text"),
        "{events:?}"
    );
}

const USER_COMMANDS: &str = r#"
[[commands]]
name = "Haiku"
prompt = "Write a haiku about {argument name=Topic}."

[[commands]]
name = "Reply Politely"
prompt = "Reply politely to: {selection}"
output = "replace"
system = "You write in British English."
icon = "✉️"
"#;

#[test]
fn user_commands_are_items_with_their_arguments() {
    let (ai, assistant, _) = ai(
        FakeAssistant::replying("Leaves fall"),
        FakeHost::default(),
        USER_COMMANDS,
    );
    let provider = AiCommandsProvider::new(&ai);
    let items = provider.items();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].id.as_ref(), "ai-commands:haiku");
    assert_eq!(items[0].arguments.len(), 1);
    assert!(matches!(items[1].icon, Icon::Emoji { .. }));
    let outcome = provider
        .perform(
            &items[0],
            "run",
            &ActionContext {
                arguments: vec!["autumn".into()],
                ..ActionContext::default()
            },
        )
        .expect("ran");
    assert!(matches!(outcome, Outcome::Push(_)));
    let request = assistant.requests.lock().expect("lock");
    assert_eq!(
        request.len(),
        0,
        "the view starts the request when it opens"
    );
    drop(request);
    let Outcome::Push(view) = outcome else {
        unreachable!()
    };
    let views = ViewHost::new(Weights::default());
    views.open(view);
    let request = assistant.requests.lock().expect("lock")[0].clone();
    assert_eq!(request.messages[1].content, "Write a haiku about autumn.");
    assert_eq!(request.messages[0].content, builtin::ASSISTANT_SYSTEM);
}

#[test]
fn replace_commands_paste_over_the_selection_without_a_view() {
    let host = FakeHost {
        selection: Some("can u send it".into()),
        ..FakeHost::default()
    };
    let (ai, assistant, host) = ai(
        FakeAssistant::replying("Could you send it, please?"),
        host,
        USER_COMMANDS,
    );
    let provider = AiCommandsProvider::new(&ai);
    let item = provider.items()[1].clone();
    provider
        .perform(&item, "run", &ActionContext::default())
        .expect("ran");
    let events = host.wait_for(3);
    assert_eq!(events[0], "hide");
    assert!(
        events.contains(&"paste Could you send it, please?".to_owned()),
        "{events:?}"
    );
    let request = assistant.requests.lock().expect("lock")[0].clone();
    assert_eq!(request.messages[0].content, "You write in British English.");
    assert_eq!(
        request.messages[1].content,
        "Reply politely to: can u send it"
    );
}

#[test]
fn every_glyph_is_known() {
    let known = known_glyphs();
    for builtin in builtin::BUILTINS {
        assert!(known.contains(builtin.icon), "{}", builtin.icon);
    }
    for name in ["sparkles", "chat", "settings"] {
        assert!(known.contains(name), "{name}");
    }
}

#[test]
fn translations_answer_json_and_show_the_translation_alone() {
    let reply = r#"{"detected":"English","translation":"Guten Morgen"}"#;
    let (ai, assistant, host) = ai(FakeAssistant::replying(reply), FakeHost::default(), "");
    ai.set_translate_to("German");
    let provider = TranslateProvider::new(&ai);
    assert!(provider.answer("translate this").is_none());
    let item = provider
        .answer("translate good morning to Japanese")
        .expect("an answer");
    assert_eq!(item.title, "Translate to Japanese");
    assert_eq!(item.subtitle.as_deref(), Some("good morning"));
    let Outcome::Push(view) = provider
        .perform(&item, "translate", &ActionContext::default())
        .expect("pushed")
    else {
        panic!("a view");
    };
    assert_eq!(view.title(), "Translate to Japanese");

    let views = ViewHost::new(Weights::default());
    let handle = views.open(Box::new(
        ai.translate("good morning", None, Source::Typed)
            .expect("a view"),
    ));
    assert_eq!(handle.title, "Translate to German");
    let view = views.search(handle.id, "").expect("rendered");
    assert_eq!(detail(&view).markdown, "Guten Morgen");
    let labels: Vec<String> = detail(&view)
        .metadata
        .iter()
        .filter_map(|m| match m {
            spellbar_core::protocol::Metadata::Label { title, text } => {
                Some(format!("{title}: {text}"))
            }
            _ => None,
        })
        .collect();
    assert!(labels.contains(&"From: English".to_owned()), "{labels:?}");
    assert!(labels.contains(&"To: German".to_owned()));
    assert_eq!(action_ids(&view)[0], "copy");
    let copied = views
        .perform(handle.id, "", "copy", &ActionContext::default())
        .expect("copied");
    assert_eq!(
        copied,
        ActionOutcome::CopyText {
            text: "Guten Morgen".into()
        }
    );
    let request = assistant
        .requests
        .lock()
        .expect("lock")
        .last()
        .cloned()
        .expect("asked");
    assert_eq!(request.feature.as_deref(), Some("translate"));
    assert!(matches!(
        request.constraint,
        Some(spellbar_ai::ipc::Constraint::Json { .. })
    ));
    assert!(request.messages[1].content.contains("into German"));
    assert!(ai.translate("x", Some("Klingon"), Source::Typed).is_err());

    // The translator window takes over with the same text and language.
    assert!(action_ids(&view).contains(&"translator".to_owned()));
    views
        .perform(handle.id, "", "translator", &ActionContext::default())
        .expect("opened");
    assert_eq!(host.wait_for(1), ["translator good morning German"]);
}

#[test]
fn translate_selection_reads_the_selection() {
    let host = FakeHost {
        selection: Some("Bonjour".into()),
        ..FakeHost::default()
    };
    let reply = r#"{"detected":"French","translation":"Hello"}"#;
    let (ai, _, host) = ai(FakeAssistant::replying(reply), host, "");
    let provider = commands(&ai);
    let item = provider
        .items()
        .iter()
        .find(|item| item.id.as_str() == "ai:translate")
        .cloned()
        .expect("Translate Selection");
    assert_eq!(item.title, "Translate Selection");
    let context = ActionContext {
        arguments: vec!["English".into()],
        ..ActionContext::default()
    };
    provider.perform(&item, "open", &context).expect("ran");
    assert_eq!(host.wait_for(2), ["hide", "present Translate to English"]);
}

#[test]
fn a_preset_is_a_command_that_answers_with_its_instructions() {
    let (ai, assistant, host) = ai(FakeAssistant::replying("Arr."), FakeHost::default(), "");
    ai.set_presets(vec![spellbar_ai::presets::Preset {
        id: "pirate".into(),
        name: "Pirate".into(),
        instructions: "Answer like a pirate.".into(),
        model: None,
        provider: None,
        temperature: Some(0.9),
        tools: None,
    }]);
    let provider = PresetsProvider::new(&ai);
    let items = provider.items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "Ask Pirate");
    assert_eq!(items[0].arguments.len(), 1);
    let context = ActionContext {
        arguments: vec!["Where is the treasure?".into()],
        ..ActionContext::default()
    };
    let outcome = provider.perform(&items[0], "ask", &context).expect("asked");
    let Outcome::Push(view) = outcome else {
        panic!("not a view");
    };
    let views = ViewHost::new(Weights::default());
    let handle = views.open(view);
    let request = assistant.requests.lock().expect("lock")[0].clone();
    assert_eq!(request.preset.as_deref(), Some("pirate"));
    assert_eq!(request.feature.as_deref(), Some("quick-ai"));
    assert_eq!(request.messages[0].content, "Answer like a pirate.");
    assert_eq!(request.messages[1].content, "Where is the treasure?");
    // The answer names the preset that gave it.
    let view = views.search(handle.id, "").expect("rendered");
    assert!(matches!(
        detail(&view).metadata.first(),
        Some(spellbar_core::protocol::Metadata::Label { title, text, .. })
            if title == "Preset" && text == "Pirate"
    ));
    assert!(
        provider
            .perform(&items[0], "ask", &ActionContext::default())
            .is_err()
    );

    // Continue in Chat keeps the preset: the chat answers with it from then on.
    views
        .perform(handle.id, "", "chat", &ActionContext::default())
        .expect("chat");
    let chats = host.chats.lock().expect("lock").clone();
    assert_eq!(chats[0].1.as_deref(), Some("pirate"));
    assert_eq!(chats[0].0[2], Message::new(Role::Assistant, "Arr."));
}
