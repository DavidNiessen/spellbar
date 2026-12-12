use std::sync::Mutex;

use spellbar_core::ViewController;
use spellbar_core::protocol::{GridContent, View};

use super::*;
use crate::testing::known_glyphs;

#[derive(Default)]
struct FakeHost {
    picks: Mutex<Vec<Result<Option<Color>, String>>>,
    events: Mutex<Vec<String>>,
}

impl FakeHost {
    fn log(&self, event: String) {
        self.events.lock().expect("unpoisoned").push(event);
    }

    fn wait_for(&self, count: usize) -> Vec<String> {
        for _ in 0..200 {
            let events = self.events.lock().expect("unpoisoned").clone();
            if events.len() >= count {
                return events;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.events.lock().expect("unpoisoned").clone()
    }
}

impl ColorHost for FakeHost {
    fn hide_bar(&self) {
        self.log("hide".into());
    }

    fn pick(&self) -> Result<Option<Color>, String> {
        self.picks.lock().expect("unpoisoned").remove(0)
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

fn setup(
    picks: Vec<Result<Option<Color>, String>>,
) -> (Arc<FakeHost>, Arc<Colors>, ColorsProvider) {
    let host = Arc::new(FakeHost {
        picks: Mutex::new(picks),
        ..FakeHost::default()
    });
    let colors = Colors::new(host.clone(), None);
    let provider = ColorsProvider::new(&colors);
    (host, colors, provider)
}

fn command(provider: &ColorsProvider, name: &str) -> Item {
    provider
        .items()
        .iter()
        .find(|item| item.id.key() == name)
        .cloned()
        .expect("command")
}

#[test]
fn commands_use_known_glyphs() {
    let (_, _, provider) = setup(Vec::new());
    let glyphs = known_glyphs();
    for item in provider.items().iter() {
        if let Icon::Glyph { name } = &item.icon {
            assert!(glyphs.contains(name), "{name}");
        }
    }
}

#[test]
fn picking_copies_and_keeps_the_color() {
    let orange = Color::rgb(255, 136, 0);
    let (host, colors, provider) = setup(vec![Ok(Some(orange)), Ok(None), Err("no screen".into())]);
    let pick = command(&provider, "pick");
    let run = || {
        provider
            .perform(&pick, "run", &ActionContext::default())
            .expect("runs")
            .into_action()
    };
    assert_eq!(run(), Some(ActionOutcome::Close));
    assert_eq!(
        host.wait_for(3),
        ["hide", "copy #ff8800", "hud Copied #ff8800"]
    );
    assert_eq!(colors.history().entries()[0].hex, "#ff8800");
    run();
    run();
    let events = host.wait_for(6);
    assert_eq!(events[3..], ["hide", "hide", "failure no screen"]);
    assert_eq!(colors.history().entries().len(), 1);
}

#[test]
fn typed_colors_are_answered_in_every_format() {
    let (_, _, provider) = setup(Vec::new());
    assert!(provider.answer("teal").is_none(), "a bare name is a search");
    assert!(provider.answer("#12").is_none());
    let answer = provider.answer("color teal").expect("named with color");
    assert_eq!(answer.title, "#008080");
    let hex = provider.answer(" #F80 ").expect("an answer");
    assert_eq!(hex.title, "rgb(255, 136, 0)");
    assert_eq!(hex.subtitle.as_deref(), Some("#F80"));
    assert_eq!(hex.actions[0].id, "copy-rgb");
    let answer = provider.answer("rgb(255 136 0)").expect("an answer");
    assert_eq!(answer.title, "#ff8800");
    assert_eq!(answer.subtitle.as_deref(), Some("rgb(255 136 0)"));
    assert_eq!(answer.actions[0].id, "copy-hex");
    assert_eq!(
        answer.icon,
        Icon::Color {
            color: "#ff8800".into()
        }
    );
    let copy = |action: &str| {
        provider
            .perform(&answer, action, &ActionContext::default())
            .expect("runs")
            .into_action()
    };
    assert_eq!(
        copy("copy-swiftui"),
        Some(ActionOutcome::CopyText {
            text: "Color(red: 1.000, green: 0.533, blue: 0.000)".into()
        })
    );
    assert!(matches!(
        provider.perform(&answer, "details", &ActionContext::default()),
        Ok(Outcome::Push(_))
    ));
}

#[test]
fn convert_color_lists_formats_with_contrast() {
    let (_, colors, provider) = setup(Vec::new());
    let context = ActionContext {
        arguments: vec!["navy".into()],
        ..ActionContext::default()
    };
    let Ok(Outcome::Push(mut view)) =
        provider.perform(&command(&provider, "convert"), "run", &context)
    else {
        panic!("expected a view");
    };
    let View::List(list) = view.render("") else {
        panic!("expected a list")
    };
    let rows = &list.sections[0].items;
    assert_eq!(rows.len(), Format::ALL.len());
    assert_eq!(rows[1].title, "rgb(0, 0, 128)");
    let detail = rows[0].detail.as_ref().expect("detail");
    assert_eq!(
        detail.markdown.as_deref(),
        Some("![#000080](media:color/000080)")
    );
    assert!(
        format!("{:?}", detail.metadata).contains("16."),
        "contrast on white"
    );
    assert_eq!(
        view.perform("hsl", "paste", &ActionContext::default())
            .expect("pastes")
            .into_action(),
        Some(ActionOutcome::PasteText {
            text: "hsl(240, 100%, 25.1%)".into()
        })
    );
    view.perform("hex", "save", &ActionContext::default())
        .expect("saves");
    assert_eq!(colors.history().entries()[0].hex, "#000080");
    let bad = ActionContext {
        arguments: vec!["bluish".into()],
        ..ActionContext::default()
    };
    assert!(matches!(
        provider
            .perform(&command(&provider, "convert"), "run", &bad)
            .expect("answers")
            .into_action(),
        Some(ActionOutcome::Toast { .. })
    ));
}

#[test]
fn the_history_grid_copies_deletes_and_clears() {
    let (_, colors, _) = setup(Vec::new());
    colors.history().add(Color::rgb(255, 0, 0), 1);
    colors.history().add(Color::rgb(0, 0, 255), 2);
    let mut view = ColorHistoryView::new(Arc::clone(&colors));
    let View::Grid(grid) = view.render("") else {
        panic!("expected a grid")
    };
    assert_eq!(grid.sections[0].items[0].id, "pick");
    let tiles = &grid.sections[1].items;
    assert_eq!(tiles.len(), 2);
    assert_eq!(
        tiles[0].content,
        GridContent::Color {
            color: "#0000ff".into()
        }
    );
    assert!(tiles[0].keywords.contains(&"blue".to_owned()));
    let context = ActionContext::default();
    assert_eq!(
        view.perform("#0000ff", "copy-rgb", &context)
            .expect("copies")
            .into_action(),
        Some(ActionOutcome::CopyText {
            text: "rgb(0, 0, 255)".into()
        })
    );
    assert!(matches!(
        view.perform("#0000ff", "delete", &context),
        Ok(Outcome::Refresh)
    ));
    assert!(matches!(
        view.perform("#ff0000", "clear", &context)
            .expect("asks")
            .into_action(),
        Some(ActionOutcome::Confirm { .. })
    ));
    let confirmed = ActionContext {
        confirmed: true,
        ..ActionContext::default()
    };
    view.perform("#ff0000", "clear", &confirmed)
        .expect("clears");
    assert!(colors.history().entries().is_empty());
    let View::Grid(grid) = view.render("") else {
        panic!("expected a grid")
    };
    assert_eq!(grid.sections.len(), 1, "only Pick Color is left");
}
