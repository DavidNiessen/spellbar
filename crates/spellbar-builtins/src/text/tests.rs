use std::sync::Mutex;

use spellbar_core::protocol::{FormValues, View};
use spellbar_core::{Item, Provider};

use super::*;
use crate::testing::known_glyphs;

/// Records what the commands ask of the app.
#[derive(Default)]
struct FakeHost {
    selection: Option<String>,
    clipboard: Option<String>,
    events: Mutex<Vec<String>>,
    presented: Mutex<Vec<String>>,
}

impl FakeHost {
    fn log(&self, event: String) {
        self.events.lock().expect("unpoisoned").push(event);
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().expect("unpoisoned").clone()
    }

    /// Waits for the background thread to finish with `count` events.
    fn wait_for(&self, count: usize) -> Vec<String> {
        for _ in 0..200 {
            let events = self.events();
            if events.len() >= count {
                return events;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.events()
    }
}

impl TextHost for FakeHost {
    fn hide_bar(&self) {
        self.log("hide".into());
    }

    fn selection(&self) -> Option<String> {
        self.selection.clone()
    }

    fn clipboard_text(&self) -> Option<String> {
        self.clipboard.clone()
    }

    fn present(&self, mut view: Box<dyn ViewController>) {
        let rendered = view.render("");
        let summary = match rendered {
            View::List(list) => list.sections[0].title.clone().unwrap_or_default(),
            View::Detail(detail) => detail.markdown,
            _ => String::new(),
        };
        self.presented.lock().expect("unpoisoned").push(summary);
        self.log(format!("present {}", view.title()));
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
}

fn setup(selection: Option<&str>, clipboard: Option<&str>) -> (Arc<FakeHost>, CommandsProvider) {
    let host = Arc::new(FakeHost {
        selection: selection.map(Into::into),
        clipboard: clipboard.map(Into::into),
        ..FakeHost::default()
    });
    let tools = TextTools::new(host.clone());
    (host, commands(&tools))
}

fn item(provider: &CommandsProvider, name: &str) -> Item {
    provider
        .items()
        .iter()
        .find(|item| item.id.key() == name)
        .cloned()
        .unwrap_or_else(|| panic!("no command {name}"))
}

fn run(provider: &CommandsProvider, name: &str, action: &str, arguments: &[&str]) -> Outcome {
    let context = ActionContext {
        arguments: arguments.iter().map(|&a| a.to_owned()).collect(),
        ..ActionContext::default()
    };
    provider
        .perform(&item(provider, name), action, &context)
        .expect("runs")
}

fn list(view: View) -> spellbar_core::protocol::ListView {
    match view {
        View::List(list) => *list,
        other => panic!("expected a list, got {other:?}"),
    }
}

#[test]
fn every_command_has_a_known_glyph() {
    let (_, provider) = setup(None, None);
    let glyphs = known_glyphs();
    for item in provider.items().iter() {
        if let Icon::Glyph { name } = &item.icon {
            assert!(
                glyphs.contains(name),
                "{} uses unknown glyph {name}",
                item.id
            );
        }
    }
    assert!(provider.items().len() > Transform::ALL.len());
}

#[test]
fn typed_text_opens_the_transforms_at_once() {
    let (host, provider) = setup(Some("ignored"), None);
    let Outcome::Push(mut view) = run(&provider, "transform", "open", &["Hello World"]) else {
        panic!("expected a view");
    };
    assert!(host.events().is_empty(), "the bar stays open");
    let view = list(view.render(""));
    assert!(view.show_detail);
    assert!(view.search.filtering);
    assert_eq!(
        view.sections[0].title.as_deref(),
        Some("From the typed text")
    );
    let upper = view
        .sections
        .iter()
        .flat_map(|s| &s.items)
        .find(|row| row.id == "upper")
        .expect("upper row");
    assert_eq!(upper.subtitle.as_deref(), Some("HELLO WORLD"));
    assert_eq!(upper.actions[0].title, "Paste Result");
    let titles: Vec<_> = view
        .sections
        .iter()
        .filter_map(|s| s.title.clone())
        .collect();
    assert_eq!(titles.len(), 1 + Group::ALL.len());
}

#[test]
fn the_view_pastes_copies_and_explains_what_does_not_apply() {
    let mut view = TransformView::new(Input {
        text: "not json".into(),
        source: Source::Selection,
    });
    let rendered = list(view.render(""));
    let rows: Vec<_> = rendered.sections.iter().flat_map(|s| &s.items).collect();
    let json = rows
        .iter()
        .find(|r| r.id == "json-format")
        .expect("json row");
    assert!(json.actions.is_empty());
    assert!(
        json.subtitle
            .as_deref()
            .is_some_and(|s| s.starts_with("Not valid JSON"))
    );
    let kebab = rows.iter().find(|r| r.id == "kebab").expect("kebab row");
    assert_eq!(kebab.actions[0].title, "Replace Selection");

    let context = ActionContext::default();
    assert_eq!(
        view.perform("kebab", "paste", &context)
            .expect("pastes")
            .into_action(),
        Some(ActionOutcome::PasteText {
            text: "not-json".into()
        })
    );
    assert_eq!(
        view.perform("upper", "copy", &context)
            .expect("copies")
            .into_action(),
        Some(ActionOutcome::CopyText {
            text: "NOT JSON".into()
        })
    );
    assert!(matches!(
        view.perform("json-format", "copy", &context),
        Err(ActionError::Failed(_))
    ));
    assert_eq!(
        view.perform("stats", "copy-words", &context)
            .expect("copies")
            .into_action(),
        Some(ActionOutcome::CopyText { text: "2".into() })
    );
}

#[test]
fn without_typed_text_the_selection_is_read_after_the_bar_hides() {
    let (host, provider) = setup(Some("selected words"), Some("clip"));
    let outcome = run(&provider, "transform", "open", &[""]);
    assert_eq!(outcome.into_action(), Some(ActionOutcome::Close));
    let events = host.wait_for(2);
    assert_eq!(events, ["hide", "present Transform Text"]);
    assert_eq!(
        host.presented.lock().expect("unpoisoned")[0],
        "From the selection"
    );
}

#[test]
fn the_clipboard_is_used_when_nothing_is_selected() {
    let (host, provider) = setup(Some(""), Some("from clipboard"));
    run(&provider, "count", "open", &[]);
    let events = host.wait_for(2);
    assert_eq!(events, ["hide", "present Count Text"]);
    assert!(host.presented.lock().expect("unpoisoned")[0].starts_with("# 2 words"));
}

#[test]
fn a_transform_command_replaces_the_selection() {
    let (host, provider) = setup(Some("make me loud"), Some("clip"));
    run(&provider, "upper", "run", &[]);
    assert_eq!(host.wait_for(2), ["hide", "paste MAKE ME LOUD"]);
}

#[test]
fn a_transform_command_copies_the_transformed_clipboard() {
    let (host, provider) = setup(None, Some("a b"));
    run(&provider, "snake", "run", &[]);
    assert_eq!(
        host.wait_for(3),
        ["hide", "copy a_b", "hud Copied Snake Case Text"]
    );
}

#[test]
fn failures_show_in_the_hud() {
    let (host, provider) = setup(None, None);
    run(&provider, "upper", "run", &[]);
    assert_eq!(
        host.wait_for(2),
        ["hide", "failure No text is selected or on the clipboard"]
    );
    let (host, provider) = setup(Some("{"), None);
    run(&provider, "validate-json", "run", &[]);
    let events = host.wait_for(2);
    assert!(
        events[1].starts_with("failure Not valid JSON"),
        "{events:?}"
    );
    let (host, provider) = setup(Some("{}"), None);
    run(&provider, "validate-json", "run", &[]);
    assert_eq!(host.wait_for(2), ["hide", "hud Valid JSON"]);
}

#[test]
fn generators_copy_and_paste() {
    let (_, provider) = setup(None, None);
    let Some(ActionOutcome::CopyText { text }) =
        run(&provider, "uuid", "copy-v4", &[]).into_action()
    else {
        panic!("expected a copy");
    };
    assert_eq!(text.len(), 36);
    let Some(ActionOutcome::PasteText { text }) =
        run(&provider, "uuid", "paste-ulid", &[]).into_action()
    else {
        panic!("expected a paste");
    };
    assert_eq!(text.len(), 26);
    let Some(ActionOutcome::CopyText { text }) =
        run(&provider, "lorem", "copy", &["4", "words"]).into_action()
    else {
        panic!("expected a copy");
    };
    assert_eq!(text, "Lorem ipsum dolor sit");
    let Some(ActionOutcome::CopyText { text }) =
        run(&provider, "random-number", "copy", &["5-5"]).into_action()
    else {
        panic!("expected a copy");
    };
    assert_eq!(text, "5");
    assert!(matches!(
        run(&provider, "random-number", "copy", &["dice"]).into_action(),
        Some(ActionOutcome::Toast { .. })
    ));
    assert!(matches!(
        run(&provider, "lorem", "copy", &["0"]).into_action(),
        Some(ActionOutcome::Toast { .. })
    ));
}

#[test]
fn the_password_form_checks_the_length() {
    let mut form = PasswordForm::default();
    let View::Form(rendered) = form.render("") else {
        panic!("expected a form");
    };
    assert_eq!(rendered.inputs().count(), 5);
    let values = |length: &str| ActionContext {
        form: Some(
            FormValues::new()
                .with("length", length)
                .with("uppercase", false)
                .with("digits", true)
                .with("symbols", false)
                .with("avoid-ambiguous", false),
        ),
        ..ActionContext::default()
    };
    let outcome = form
        .perform("", "copy", &values("3"))
        .expect("answers")
        .into_action();
    assert!(matches!(outcome, Some(ActionOutcome::Invalid { .. })));
    let Some(ActionOutcome::CopyText { text }) = form
        .perform("", "copy", &values("12"))
        .expect("answers")
        .into_action()
    else {
        panic!("expected a copy");
    };
    assert_eq!(text.len(), 12);
    assert!(
        text.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    );
    // The next rendering keeps the options.
    let View::Form(rendered) = form.render("") else {
        panic!("expected a form");
    };
    assert!(format!("{:?}", rendered.fields[0]).contains("\"12\""));
}
