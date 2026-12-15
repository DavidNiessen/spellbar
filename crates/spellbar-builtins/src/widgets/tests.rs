use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use spellbar_config::{ConfigDocument, ConfigStore, UserFile};
use spellbar_core::protocol::widget::{
    StatBody, WidgetBody, WidgetContent, WidgetInfo, WidgetPlacement, WidgetSize,
};
use spellbar_core::{ActionOutcome, Icon, ItemId, Outcome};

use super::*;

/// A source whose widgets count their renders.
#[derive(Default)]
struct Counting {
    renders: AtomicUsize,
    released: Mutex<Vec<String>>,
}

impl WidgetSource for Counting {
    fn prefix(&self) -> &'static str {
        "test:"
    }

    fn catalog(&self) -> Vec<WidgetInfo> {
        ["count", "fast"]
            .iter()
            .map(|name| WidgetInfo {
                id: format!("test:{name}"),
                title: (*name).into(),
                description: None,
                source: "Test".into(),
                sizes: vec![WidgetSize::Small, WidgetSize::Medium],
                icon: Icon::None,
                canvas: false,
            })
            .collect()
    }

    fn interval(&self, widget: &str) -> Option<Duration> {
        // Asks for a second; it gets the visible minimum.
        (widget == "fast").then_some(Duration::from_secs(1))
    }

    fn render(
        &self,
        _instance: &str,
        widget: &str,
        size: WidgetSize,
        options: &BTreeMap<String, String>,
        fresh: bool,
    ) -> WidgetContent {
        let count = self.renders.fetch_add(1, Ordering::SeqCst) + 1;
        WidgetContent::new(StatBody {
            value: count.to_string(),
            label: Some(format!(
                "{widget} {} {} {fresh}",
                size.as_str(),
                options.get("note").map_or("", String::as_str)
            )),
            ..StatBody::default()
        })
    }

    fn action(
        &self,
        _instance: &str,
        _widget: &str,
        row: &str,
        action: &str,
    ) -> Option<WidgetOutcome> {
        match action {
            "open" => Some(WidgetOutcome::RunItem(ItemId::from(format!("test:{row}")))),
            "copy" => Some(WidgetOutcome::Outcome(Outcome::Action(
                ActionOutcome::CopyText { text: row.into() },
            ))),
            _ => None,
        }
    }

    fn release(&self, instance: &str) {
        self.released.lock().expect("lock").push(instance.into());
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    path: std::path::PathBuf,
    source: Arc<Counting>,
    widgets: Widgets,
    events: mpsc::Receiver<WidgetsEvent>,
}

fn fixture(text: &str) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(WIDGETS_FILE);
    std::fs::write(&path, text).expect("write");
    let store = Arc::new(ConfigStore::open(UserFile::new(&path)));
    let source = Arc::new(Counting::default());
    let widgets = Widgets::new(store, vec![Arc::clone(&source) as Arc<dyn WidgetSource>]);
    let (sender, events) = mpsc::channel();
    let sender = Mutex::new(sender);
    widgets.on_change(move |event| {
        let _ = sender.lock().expect("lock").send(event.clone());
    });
    Fixture {
        _dir: dir,
        path,
        source,
        widgets,
        events,
    }
}

impl Fixture {
    /// The first content of `instance`. The render thread starts with the widgets, before
    /// the fixture listens, so the first render may be done (and its event gone) already.
    fn first_render(&self, instance: &str) -> WidgetContent {
        let cached = self.widgets.contents(&[instance.to_owned()]);
        match cached.into_iter().next().and_then(|cached| cached.content) {
            Some(content) => content,
            None => self.rendered(instance),
        }
    }

    /// Waits for new content of `instance`.
    fn rendered(&self, instance: &str) -> WidgetContent {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(WidgetsEvent::Contents(instances))
                    if instances.iter().any(|i| i == instance) =>
                {
                    let contents = self.widgets.contents(&[instance.to_owned()]);
                    return contents[0].content.clone().expect("rendered");
                }
                Ok(_) => {}
                Err(error) => panic!("{instance} did not render: {error}"),
            }
        }
    }
}

fn label(content: &WidgetContent) -> String {
    match &content.body {
        WidgetBody::Stat(stat) => stat.label.clone().unwrap_or_default(),
        other => panic!("not a stat: {other:?}"),
    }
}

const ROW: &str = r#"
[[row]]
id = "a"
widget = "test:count"
options = { note = "hi" }

[[row]]
id = "b"
widget = "test:count"
size = "medium"
"#;

#[test]
fn placements_render_once_and_on_request() {
    let f = fixture(ROW);
    let first = f.widgets.contents(&["a".into(), "b".into()]);
    assert_eq!(first.len(), 2);
    assert_eq!(label(&f.first_render("a")), "count small hi false");
    f.widgets.refresh("a");
    // The first render's event may still be waiting; the fresh one follows it.
    while label(&f.rendered("a")) != "count small hi true" {}
    // Without an interval nothing renders on its own.
    let renders = f.source.renders.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(f.source.renders.load(Ordering::SeqCst), renders);
}

#[test]
fn customize_mode_saves_the_row_and_keeps_options() {
    let f = fixture(ROW);
    f.widgets
        .set_row(&[
            WidgetPlacement {
                instance: "b".into(),
                widget: "test:count".into(),
                size: WidgetSize::Small,
            },
            WidgetPlacement {
                instance: "a".into(),
                widget: "test:count".into(),
                size: WidgetSize::Medium,
            },
            WidgetPlacement {
                instance: String::new(),
                widget: "test:fast".into(),
                size: WidgetSize::Small,
            },
        ])
        .expect("saved");
    let row = f.widgets.row();
    let ids: Vec<&str> = row.iter().map(|p| p.instance.as_str()).collect();
    assert_eq!(ids, ["b", "a", "w1"]);
    // Persisted: the file read again has the same row, with the options.
    let text = std::fs::read_to_string(&f.path).expect("read");
    let file = WidgetsFile::parse(&text).expect("valid");
    assert_eq!(
        file.row[1].options.get("note").map(String::as_str),
        Some("hi")
    );
    assert_eq!(file.row[1].size, WidgetSize::Medium);
    // The resized placement renders at its new size.
    loop {
        let content = f.rendered("a");
        if label(&content).starts_with("count medium") {
            break;
        }
    }

    // Several new placements at once, before and after kept ones, get IDs of their own.
    let new = |widget: &str| WidgetPlacement {
        instance: String::new(),
        widget: widget.into(),
        size: WidgetSize::Small,
    };
    let kept = WidgetPlacement {
        instance: "w1".into(),
        widget: "test:fast".into(),
        size: WidgetSize::Small,
    };
    f.widgets
        .set_row(&[new("test:count"), kept, new("test:fast")])
        .expect("saved");
    let ids: Vec<String> = f.widgets.row().into_iter().map(|p| p.instance).collect();
    assert_eq!(ids, ["w2", "w1", "w3"]);

    let refused = [
        (
            vec![WidgetPlacement {
                instance: "x".into(),
                widget: "test:nope".into(),
                size: WidgetSize::Small,
            }],
            "There is no widget \"test:nope\"",
        ),
        (
            vec![WidgetPlacement {
                instance: "x".into(),
                widget: "test:count".into(),
                size: WidgetSize::Large,
            }],
            "count has no large size",
        ),
        (
            vec![
                WidgetPlacement {
                    instance: "x".into(),
                    widget: "test:count".into(),
                    size: WidgetSize::Small,
                };
                2
            ],
            "A widget is placed twice",
        ),
    ];
    for (row, message) in refused {
        assert_eq!(f.widgets.set_row(&row), Err(message.to_owned()));
    }
}

#[test]
fn removed_placements_are_released() {
    let f = fixture(ROW);
    f.first_render("b");
    f.widgets.remove("b").expect("removed");
    assert_eq!(f.widgets.row().len(), 1);
    assert_eq!(*f.source.released.lock().expect("lock"), ["b"]);
}

#[test]
fn row_widgets_render_on_their_interval_only_while_visible() {
    let f = fixture("[[row]]\nid = \"f\"\nwidget = \"test:fast\"\n");
    f.first_render("f");
    // Hidden: due or not, nothing renders.
    let renders = f.source.renders.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(f.source.renders.load(Ordering::SeqCst), renders);
    // Shown: what is fresher than the visible minimum stays.
    f.widgets.set_row_visible(true);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(f.source.renders.load(Ordering::SeqCst), renders);
    assert_eq!(f.widgets.interval("test:fast"), Some(VISIBLE_INTERVAL));
    assert_eq!(f.widgets.interval("test:count"), None);
}

#[test]
fn copies_go_to_other_surfaces() {
    let f = fixture(ROW);
    let desktop = f.widgets.copy_to("a", Surface::Desktop).expect("pinned");
    let dock = f.widgets.copy_to("b", Surface::Dock).expect("docked");
    let file = f.widgets.file();
    let pinned = file.desktop_widget(&desktop).expect("on the desktop");
    assert_eq!(
        pinned.placed.options.get("note").map(String::as_str),
        Some("hi")
    );
    assert!(file.dock.enabled);
    assert_eq!(file.dock.items[0].id, dock);
    assert_eq!(
        file.find(&dock).map(|(surface, _)| surface),
        Some(Surface::Dock)
    );
}

#[test]
fn actions_go_to_their_source() {
    let f = fixture(ROW);
    assert!(matches!(
        f.widgets.action("a", "row-1", "open"),
        Ok(WidgetOutcome::RunItem(item)) if item.to_string() == "test:row-1"
    ));
    assert!(matches!(
        f.widgets.action("a", "text", "copy"),
        Ok(WidgetOutcome::Outcome(Outcome::Action(
            ActionOutcome::CopyText { .. }
        )))
    ));
    assert!(matches!(
        f.widgets.action("a", "", "other"),
        Ok(WidgetOutcome::Changed)
    ));
    assert!(f.widgets.action("gone", "", "open").is_err());
}

#[test]
fn hand_edits_apply() {
    let f = fixture(ROW);
    f.widgets.watch_file().expect("watch");
    // The first layout event is the fixture's own start.
    while f.events.try_recv().is_ok() {}
    std::fs::write(&f.path, "[[row]]\nid = \"c\"\nwidget = \"test:count\"\n").expect("write");
    let deadline = Instant::now() + Duration::from_secs(10);
    let ids = loop {
        let ids: Vec<String> = f.widgets.row().into_iter().map(|p| p.instance).collect();
        if ids == ["c"] || Instant::now() > deadline {
            break ids;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(ids, ["c"], "the edit on disk was applied");
    assert!(
        f.events
            .try_iter()
            .any(|event| event == WidgetsEvent::Layout)
    );
}

#[test]
fn builtin_widgets_render_without_sources() {
    let builtin = BuiltinWidgets::new(BuiltinSources::default());
    let ids: Vec<String> = builtin.catalog().into_iter().map(|info| info.id).collect();
    assert_eq!(ids, ["builtin:clock", "builtin:world-clock"]);
    let clock = builtin.render("x", "clock", WidgetSize::Small, &BTreeMap::new(), true);
    assert!(matches!(clock.body, WidgetBody::Clock(ref c) if c.zones.len() == 1 && !c.seconds));
    let mut options = BTreeMap::new();
    options.insert(
        "zones".to_owned(),
        "Asia/Tokyo, Nowhere/City, Europe/Berlin".to_owned(),
    );
    let world = builtin.render("x", "world-clock", WidgetSize::Medium, &options, true);
    let WidgetBody::Clock(world) = world.body else {
        panic!("a clock");
    };
    let labels: Vec<&str> = world.zones.iter().map(|zone| zone.label.as_str()).collect();
    assert_eq!(labels, ["Tokyo", "Berlin"], "unknown zones are left out");
    let missing = builtin.render("x", "timers", WidgetSize::Small, &BTreeMap::new(), true);
    assert!(matches!(missing.body, WidgetBody::Empty(_)));
    assert!(matches!(
        builtin.action("x", "timers", "", "open:timers:list"),
        Some(WidgetOutcome::RunItem(item)) if item.to_string() == "timers:list"
    ));
}
