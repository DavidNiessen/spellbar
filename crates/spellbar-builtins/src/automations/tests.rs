use std::time::Instant;

use spellbar_core::protocol::{Accessory, FormValues, View};
use spellbar_core::{StaticProvider, ViewController};

use super::*;
use crate::testing::known_glyphs;

const ID: &str = "8C2F7B1E-1A2B-4C3D-9E8F-0123456789AB";

/// A Shortcuts app with two shortcuts that answers runs with a fixed output.
struct FakeApp {
    output: String,
    runs: Mutex<Vec<(String, Option<String>)>>,
}

impl ShortcutsApp for FakeApp {
    fn list(&self) -> Result<Vec<Shortcut>, String> {
        Ok(vec![
            Shortcut {
                name: "Translate".into(),
                id: Some(ID.into()),
                folder: Some("Work".into()),
            },
            Shortcut {
                name: "Make GIF".into(),
                id: None,
                folder: None,
            },
        ])
    }

    fn run(&self, reference: &str, input: Option<&str>) -> Result<String, String> {
        lock(&self.runs).push((reference.to_owned(), input.map(str::to_owned)));
        if reference == "Make GIF" {
            return Err("The shortcut needs a video".into());
        }
        Ok(self.output.clone())
    }

    fn open(&self, reference: &str) -> Result<(), String> {
        lock(&self.runs).push((format!("open {reference}"), None));
        Ok(())
    }
}

#[derive(Default)]
struct Host {
    log: Mutex<Vec<String>>,
}

impl Host {
    fn entries(&self) -> Vec<String> {
        lock(&self.log).clone()
    }

    fn wait_for(&self, count: usize) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let entries = self.entries();
            if entries.len() >= count {
                return entries;
            }
            assert!(Instant::now() < deadline, "only {entries:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl TextHost for Host {
    fn hide_bar(&self) {
        lock(&self.log).push("hide".into());
    }

    fn selection(&self) -> Option<String> {
        Some("selected words".into())
    }

    fn clipboard_text(&self) -> Option<String> {
        None
    }

    fn present(&self, mut view: Box<dyn ViewController>) {
        let View::Detail(detail) = view.render("") else {
            panic!("not a detail view");
        };
        lock(&self.log).push(format!("present {}: {}", view.title(), detail.markdown));
    }

    fn paste(&self, text: &str) -> Result<(), String> {
        lock(&self.log).push(format!("paste {text}"));
        Ok(())
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        lock(&self.log).push(format!("copy {text}"));
        Ok(())
    }

    fn show_hud(&self, message: &str) {
        lock(&self.log).push(format!("hud {message}"));
    }

    fn show_failure(&self, message: &str) {
        lock(&self.log).push(format!("failure {message}"));
    }
}

fn automations(output: &str) -> (Arc<Automations>, Arc<FakeApp>, Arc<Host>) {
    let app = Arc::new(FakeApp {
        output: output.to_owned(),
        runs: Mutex::new(Vec::new()),
    });
    let host = Arc::new(Host::default());
    let automations = Automations::new(Some(app.clone()), host.clone());
    automations.refresh();
    (automations, app, host)
}

#[test]
fn reports_fit_the_output() {
    assert_eq!(
        report("Clean", "  \n", OutputMode::Auto),
        Report::Hud("Ran “Clean”".into())
    );
    assert_eq!(
        report("Clean", " Done \n", OutputMode::Auto),
        Report::Hud("Done".into())
    );
    assert_eq!(
        report("Clean", "a\nb", OutputMode::Auto),
        Report::Show("a\nb".into())
    );
    assert_eq!(
        report("Clean", &"x".repeat(81), OutputMode::Auto),
        Report::Show("x".repeat(81))
    );
    assert_eq!(report("C", "x", OutputMode::Show), Report::Show("x".into()));
    assert_eq!(
        report("C", " x ", OutputMode::Copy),
        Report::Copy("x".into())
    );
    assert_eq!(
        RunMode::of_action(RUN_SELECTION),
        Some(RunMode {
            input: InputSource::Selection,
            output: OutputMode::Auto
        })
    );
    assert_eq!(RunMode::of_action(OPEN_APP), None);
}

#[test]
fn shortcuts_are_commands_with_optional_input() {
    let (automations, _, _) = automations("");
    let provider = ShortcutsProvider::new(&automations);
    let items = provider.items();
    assert_eq!(items.len(), 2);
    let translate = &items[0];
    assert_eq!(translate.id.to_string(), format!("shortcuts:{ID}"));
    assert_eq!(translate.subtitle.as_deref(), Some("Shortcut in Work"));
    assert_eq!(translate.arguments.len(), 1);
    assert!(!translate.arguments[0].required);
    assert!(translate.keywords.contains(&"Work".to_owned()));
    assert_eq!(items[1].id.to_string(), "shortcuts:Make GIF");
    let glyphs = known_glyphs();
    assert!(glyphs.contains("workflow"));
    assert!(glyphs.contains("file-text"));

    automations.set_in_root(false);
    assert!(provider.items().is_empty());
    assert_eq!(automations.shortcuts().len(), 2, "still on the page");
}

#[test]
fn runs_with_typed_input_and_reports() {
    let (automations, app, host) = automations("Hallo Welt");
    let provider = ShortcutsProvider::new(&automations);
    let item = provider.items()[0].clone();
    let context = ActionContext {
        arguments: vec!["hello world".into()],
        ..ActionContext::default()
    };
    let outcome = provider.perform(&item, RUN, &context).expect("runs");
    assert!(matches!(outcome.into_action(), Some(ActionOutcome::Close)));
    assert_eq!(host.wait_for(2), ["hide", "hud Hallo Welt"]);
    assert_eq!(
        lock(&app.runs).as_slice(),
        [(ID.to_owned(), Some("hello world".to_owned()))]
    );

    // An empty argument is no input.
    let context = ActionContext {
        arguments: vec![String::new()],
        ..ActionContext::default()
    };
    provider.perform(&item, RUN_COPY, &context).expect("runs");
    assert_eq!(&host.wait_for(4)[2..4], ["hide", "copy Hallo Welt"]);
    assert_eq!(host.wait_for(5)[4], "hud Output Copied");
    assert_eq!(lock(&app.runs)[1].1, None);
}

#[test]
fn input_from_the_selection_or_clipboard() {
    let (automations, app, host) = automations("Line one\nLine two");
    let provider = ShortcutsProvider::new(&automations);
    let item = provider.items()[0].clone();
    provider
        .perform(&item, RUN_SELECTION, &ActionContext::default())
        .expect("runs");
    let log = host.wait_for(2);
    assert_eq!(log[1], "present Translate: ```\nLine one\nLine two\n```");
    assert_eq!(lock(&app.runs)[0].1.as_deref(), Some("selected words"));

    provider
        .perform(&item, RUN_CLIPBOARD, &ActionContext::default())
        .expect("runs");
    assert_eq!(host.wait_for(4)[3], "failure The clipboard holds no text");
    assert_eq!(lock(&app.runs).len(), 1, "nothing to run with");
}

#[test]
fn failures_and_opening_the_app() {
    let (automations, app, host) = automations("");
    let provider = ShortcutsProvider::new(&automations);
    let gif = provider.items()[1].clone();
    provider
        .perform(&gif, RUN, &ActionContext::default())
        .expect("runs");
    assert_eq!(
        host.wait_for(2)[1],
        "failure “Make GIF” failed: The shortcut needs a video"
    );
    let outcome = provider
        .perform(&gif, OPEN_APP, &ActionContext::default())
        .expect("opens");
    assert!(matches!(outcome.into_action(), Some(ActionOutcome::Close)));
    assert_eq!(lock(&app.runs)[1].0, "open Make GIF");
    assert!(
        provider
            .perform(&gif, "nope", &ActionContext::default())
            .is_err()
    );
}

#[test]
fn the_page_lists_shortcuts_by_folder_and_scripts() {
    let (automations, app, host) = automations("ok");
    let mut script = Item::new("scripts:/s/greet.sh", "Greet").with_kind(ItemKind::Command);
    script.arguments = vec![InlineArgument::text("argument1", "Name")];
    script.actions = vec![Action::new(RUN, "Run Script")];
    let plain = Item::new("scripts:/s/plain.sh", "Plain").with_kind(ItemKind::Command);
    automations.set_scripts(Arc::new(StaticProvider::new(
        "scripts",
        SectionKind::Commands,
        vec![script, plain],
    )));
    let mut view = AutomationsView::new(Arc::clone(&automations));
    let View::List(list) = view.render("") else {
        panic!("not a list");
    };
    let titles: Vec<&str> = list
        .sections
        .iter()
        .map(|section| section.title.as_deref().unwrap_or_default())
        .collect();
    assert_eq!(titles, ["Shortcuts · Work", "Shortcuts", "Script Commands"]);
    assert!(list.search.filtering);
    let greet = &list.sections[2].items[0];
    assert!(greet.accessories.contains(&Accessory::Tag {
        text: "Input".into()
    }));

    // A script with arguments asks for them first.
    let outcome = view
        .perform(&greet.id, RUN, &ActionContext::default())
        .expect("form");
    let Outcome::Push(mut form) = outcome else {
        panic!("no form");
    };
    let View::Form(rendered) = form.render("") else {
        panic!("not a form");
    };
    assert_eq!(rendered.fields.len(), 1);
    // The static provider cannot run scripts: the form hands the values on.
    let values = FormValues::new().with("argument-0", "Ada");
    let context = ActionContext {
        form: Some(values),
        ..ActionContext::default()
    };
    assert!(form.perform("", "run", &context).is_err());

    // A shortcut asks for input in a form when wanted.
    let translate = &list.sections[0].items[0];
    let Outcome::Push(mut form) = view
        .perform(&translate.id, "run-with-input", &ActionContext::default())
        .expect("form")
    else {
        panic!("no form");
    };
    let values = FormValues::new().with("argument-0", "bonjour");
    let context = ActionContext {
        form: Some(values),
        ..ActionContext::default()
    };
    form.perform("", "run", &context).expect("runs");
    host.wait_for(2);
    assert_eq!(lock(&app.runs)[0].1.as_deref(), Some("bonjour"));
}

#[test]
fn without_the_app_only_scripts_are_listed() {
    let automations = Automations::new(None, Arc::new(Host::default()));
    automations.refresh();
    assert!(!automations.has_shortcuts_app());
    assert!(ShortcutsProvider::new(&automations).items().is_empty());
    let mut view = AutomationsView::new(Arc::clone(&automations));
    let View::List(list) = view.render("") else {
        panic!("not a list");
    };
    assert!(list.sections.is_empty());
    let empty = list.empty.expect("empty view");
    assert!(
        empty
            .description
            .unwrap_or_default()
            .contains("Create Script Command")
    );
    let commands = commands(&automations);
    assert_eq!(commands.items().len(), 1, "no Refresh Shortcuts");
}
