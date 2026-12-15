use std::sync::atomic::{AtomicI64, Ordering};

use jiff::tz::TimeZone;
use spellbar_core::ViewController;
use spellbar_core::protocol::View;

use super::*;
use crate::testing::known_glyphs;

/// 2025-12-12 09:00:00 UTC.
const START: i64 = 1_765_530_000_000;
const MINUTE: i64 = 60_000;

struct FakeClock(AtomicI64);

impl FakeClock {
    fn advance(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }

    fn time_zone(&self) -> TimeZone {
        TimeZone::UTC
    }
}

#[derive(Default)]
struct FakeHost {
    front: Mutex<Option<FrontWindow>>,
    minimized: Mutex<Vec<u64>>,
    quit: Mutex<Vec<u64>>,
    nudges: Mutex<Vec<Nudge>>,
    started: Mutex<Vec<String>>,
    ended: Mutex<Vec<(String, bool)>>,
    changes: Mutex<u32>,
}

impl FocusHost for FakeHost {
    fn front(&self) -> Option<FrontWindow> {
        lock(&self.front).clone()
    }

    fn minimize(&self, window: u64) -> Result<(), String> {
        lock(&self.minimized).push(window);
        Ok(())
    }

    fn quit(&self, window: u64) -> Result<(), String> {
        lock(&self.quit).push(window);
        Ok(())
    }

    fn changed(&self, _session: Option<&Session>) {
        *lock(&self.changes) += 1;
    }

    fn nudge(&self, nudge: &Nudge) {
        lock(&self.nudges).push(nudge.clone());
    }

    fn started(&self, session: &Session) {
        lock(&self.started).push(session.title());
    }

    fn ended(&self, session: &Session) {
        lock(&self.ended).push((session.title(), session.completed));
    }

    fn open_settings(&self) {}
}

struct Setup {
    focus: Arc<Focus>,
    host: Arc<FakeHost>,
    clock: Arc<FakeClock>,
    dir: tempfile::TempDir,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().expect("temp dir");
    let host = Arc::new(FakeHost::default());
    let clock = Arc::new(FakeClock(AtomicI64::new(START)));
    let focus = Focus::new(
        host.clone(),
        clock.clone(),
        Some(UserFile::new(dir.path().join("focus.json"))),
        Some(UserFile::new(dir.path().join("focus-presets.json"))),
        Options::default(),
    );
    Setup {
        focus,
        host,
        clock,
        dir,
    }
}

fn app(name: &str, id: &str) -> FrontWindow {
    FrontWindow {
        window: 7,
        app_name: name.into(),
        app_id: id.into(),
        title: format!("{name} window"),
        ..FrontWindow::default()
    }
}

fn browser(title: &str, host: Option<&str>) -> FrontWindow {
    FrontWindow {
        window: 9,
        app_name: "Firefox".into(),
        app_id: "firefox".into(),
        title: title.into(),
        browser: true,
        host: host.map(str::to_owned),
        ..FrontWindow::default()
    }
}

#[test]
fn sessions_count_down_pause_extend_and_complete() {
    let setup = setup();
    let session = setup
        .focus
        .start("Write the report", Some(30 * 60_000), None)
        .expect("start");
    assert_eq!(session.preset_name.as_deref(), Some("Deep Work"));
    assert_eq!(*lock(&setup.host.started), ["Write the report"]);

    setup.clock.advance(10 * MINUTE);
    setup.focus.pause();
    setup.clock.advance(5 * MINUTE);
    let current = setup.focus.current().expect("current");
    assert_eq!(current.focused_ms(setup.focus.now()), 10 * 60_000);
    assert!(current.is_paused());
    setup.focus.tick();
    assert!(
        setup.focus.current().is_some(),
        "paused sessions do not end"
    );

    setup.focus.resume();
    setup.focus.extend(None);
    let current = setup.focus.current().expect("current");
    assert_eq!(current.remaining_ms(setup.focus.now()), 25 * 60_000);

    setup.clock.advance(25 * MINUTE);
    setup.focus.tick();
    assert!(setup.focus.current().is_none());
    assert_eq!(
        *lock(&setup.host.ended),
        [("Write the report".to_owned(), true)]
    );
    let history = setup.focus.history();
    assert_eq!(history.len(), 1);
    assert!(history[0].completed);
    assert_eq!(history[0].focused_ms(setup.focus.now()), 35 * 60_000);
    assert_eq!(history[0].paused_ms, 5 * 60_000);
}

#[test]
fn ending_early_and_restarting_keep_history() {
    let setup = setup();
    setup
        .focus
        .start("One", None, Some(NO_PRESET))
        .expect("start");
    setup.clock.advance(3 * MINUTE);
    // A new session ends the one running.
    setup.focus.start("Two", Some(60_000), None).expect("start");
    let ended = setup.focus.end().expect("end");
    assert!(!ended.completed);
    let titles: Vec<String> = setup.focus.history().iter().map(Session::title).collect();
    assert_eq!(titles, ["Two", "One"]);
    assert!(setup.focus.end().is_none());

    // Sessions survive a restart.
    let again = Focus::new(
        setup.host.clone(),
        setup.clock.clone(),
        Some(UserFile::new(setup.dir.path().join("focus.json"))),
        None,
        Options::default(),
    );
    assert_eq!(again.history().len(), 2);
    assert!(again.forget(ended.id));
    assert_eq!(again.history().len(), 1);
}

#[test]
fn a_running_session_survives_a_restart_and_ends_when_due() {
    let setup = setup();
    setup
        .focus
        .start("Long", Some(10 * 60_000), None)
        .expect("start");
    let again = Focus::new(
        setup.host.clone(),
        setup.clock.clone(),
        Some(UserFile::new(setup.dir.path().join("focus.json"))),
        None,
        Options::default(),
    );
    assert_eq!(again.current().map(|s| s.title()).as_deref(), Some("Long"));
    setup.clock.advance(11 * MINUTE);
    again.tick();
    assert!(again.current().is_none());
    assert!(again.history()[0].completed);
}

#[test]
fn unknown_presets_and_bad_lengths_are_refused() {
    let setup = setup();
    assert!(setup.focus.start("x", None, Some("nope")).is_err());
    assert!(setup.focus.start("x", Some(0), None).is_err());
    assert!(setup.focus.start("x", Some(13 * 3_600_000), None).is_err());
    // A default preset that was removed blocks nothing.
    setup.focus.remove_preset("deep-work").expect("remove");
    let session = setup.focus.start("x", None, None).expect("start");
    assert_eq!(session.preset, None);
    assert_eq!(session.planned_ms, 25 * 60_000);
}

#[test]
fn blocked_apps_are_minimized_once_counted_and_can_be_allowed() {
    let setup = setup();
    setup
        .focus
        .start("Code", None, Some("no-chat"))
        .expect("start");
    *lock(&setup.host.front) = Some(app("Slack", "com.tinyspeck.slackmacgap"));
    setup.focus.tick();
    setup.focus.tick();
    assert_eq!(*lock(&setup.host.minimized), [7, 7]);
    let nudges = lock(&setup.host.nudges).clone();
    assert_eq!(nudges.len(), 1, "one note per visit");
    assert_eq!(nudges[0].name, "Slack");
    assert_eq!(nudges[0].done, "minimized");
    assert_eq!(nudges[0].goal, "Code");
    assert_eq!(setup.focus.current().expect("current").distractions, 1);

    // Back after a while: noted again, counted once more after leaving.
    setup.clock.advance(2 * MINUTE);
    setup.focus.tick();
    assert_eq!(lock(&setup.host.nudges).len(), 2);
    *lock(&setup.host.front) = Some(app("Editor", "dev.editor"));
    setup.focus.tick();
    *lock(&setup.host.front) = Some(app("Slack", "com.tinyspeck.slackmacgap"));
    setup.focus.tick();
    assert_eq!(setup.focus.current().expect("current").distractions, 2);

    setup.focus.allow_app("com.tinyspeck.slackmacgap");
    lock(&setup.host.minimized).clear();
    setup.focus.tick();
    assert!(lock(&setup.host.minimized).is_empty());
}

#[test]
fn quitting_and_warning_follow_the_setting() {
    let setup = setup();
    setup.focus.set_options(Options {
        blocked_apps: BlockedApps::Quit,
        ..Options::default()
    });
    setup
        .focus
        .start("Code", None, Some("no-chat"))
        .expect("start");
    *lock(&setup.host.front) = Some(app("Discord", "discord"));
    setup.focus.tick();
    setup.focus.tick();
    assert_eq!(*lock(&setup.host.quit), [7], "asked once");
    assert_eq!(lock(&setup.host.nudges)[0].done, "quit");

    setup.focus.set_options(Options {
        blocked_apps: BlockedApps::Warn,
        ..Options::default()
    });
    *lock(&setup.host.front) = Some(app("Telegram", "org.telegram.desktop"));
    setup.focus.tick();
    assert!(lock(&setup.host.minimized).is_empty());
    assert_eq!(lock(&setup.host.nudges).last().expect("nudge").done, "none");
}

#[test]
fn blocked_sites_get_a_note_but_the_browser_stays() {
    let setup = setup();
    setup.focus.start("Read paper", None, None).expect("start");
    *lock(&setup.host.front) = Some(browser("Cats - YouTube — Mozilla Firefox", None));
    setup.focus.tick();
    assert!(lock(&setup.host.minimized).is_empty());
    let nudge = lock(&setup.host.nudges).last().cloned().expect("nudge");
    assert!(nudge.site);
    assert_eq!(nudge.name, "youtube.com");

    // Paused sessions block nothing.
    setup.focus.pause();
    lock(&setup.host.nudges).clear();
    setup.clock.advance(2 * MINUTE);
    setup.focus.tick();
    assert!(lock(&setup.host.nudges).is_empty());
}

#[test]
fn rules_match_apps_and_sites() {
    let block = Rules::of(&Preset {
        id: "p".into(),
        name: "P".into(),
        mode: Mode::Block,
        categories: vec!["social".into()],
        apps: vec!["steam".into(), "org.gnome.Lollypop.desktop".into()],
        sites: vec!["https://www.Example.org/path".into()],
    });
    let allowed = Verdict::Allowed;
    assert!(
        matches!(
            block.judge(&app("Lollypop", "org.gnome.Lollypop"), &[]),
            Verdict::App { .. }
        ),
        "a launcher entry names the app without .desktop"
    );
    assert!(matches!(
        block.judge(&app("Steam", "com.valvesoftware.steam"), &[]),
        Verdict::App { .. }
    ));
    let mut exe = app("Steam Client", r"C:\Program Files\Steam\steam.exe");
    exe.path = Some(r"C:\Program Files\Steam\steam.exe".into());
    assert!(matches!(block.judge(&exe, &[]), Verdict::App { .. }));
    assert_eq!(
        block.judge(&app("Finder", "com.apple.finder"), &[]),
        allowed
    );
    let site = |title: &str, host: Option<&str>| block.judge(&browser(title, host), &[]);
    assert_eq!(
        site("anything", Some("old.reddit.com")),
        Verdict::Site {
            domain: "reddit.com".into()
        }
    );
    assert_eq!(site("anything", Some("notreddit.com")), allowed);
    assert_eq!(
        site("Home / X — Firefox", None),
        Verdict::Site {
            domain: "x.com".into()
        }
    );
    assert_eq!(
        site("example.org - docs", None),
        Verdict::Site {
            domain: "example.org".into()
        }
    );
    assert_eq!(
        site("Instagrammable ideas", None),
        allowed,
        "whole words only"
    );
    assert_eq!(site("Rust docs", None), allowed);

    let allow = Rules::of(&Preset {
        id: "a".into(),
        name: "A".into(),
        mode: Mode::Allow,
        categories: Vec::new(),
        apps: vec!["Code".into()],
        sites: vec!["docs.rs".into()],
    });
    assert_eq!(
        allow.judge(&app("Code", "com.microsoft.VSCode"), &[]),
        allowed
    );
    assert!(matches!(
        allow.judge(&app("Mail", "com.apple.mail"), &[]),
        Verdict::App { .. }
    ));
    assert_eq!(
        allow.judge(&app("Mail", "com.apple.mail"), &["com.apple.mail".into()]),
        allowed
    );
    assert_eq!(
        allow.judge(&browser("serde - Rust", Some("docs.rs")), &[]),
        allowed
    );
    assert_eq!(
        allow.judge(&browser("News", Some("www.news.example")), &[]),
        Verdict::Site {
            domain: "news.example".into()
        }
    );
    assert_eq!(allow.judge(&browser("New Tab", None), &[]), allowed);
}

#[test]
fn presets_are_saved_normalized_and_reloaded() {
    let setup = setup();
    assert_eq!(setup.focus.presets().presets.len(), 2, "defaults");
    let saved = setup
        .focus
        .save_preset(Preset {
            id: String::new(),
            name: "  Writing ".into(),
            mode: Mode::Allow,
            categories: Vec::new(),
            apps: vec!["Typora".into(), "typora".into(), " ".into()],
            sites: vec!["https://www.thesaurus.com/browse".into()],
        })
        .expect("save");
    assert_eq!(saved.id, "writing");
    assert_eq!(saved.name, "Writing");
    assert_eq!(saved.apps, ["Typora"]);
    assert_eq!(saved.sites, ["thesaurus.com"]);
    let text = std::fs::read_to_string(setup.dir.path().join("focus-presets.json")).expect("file");
    assert!(text.contains("\"writing\""));

    std::fs::write(
        setup.dir.path().join("focus-presets.json"),
        r#"{"presets":[{"name":"Mine","sites":["a.com"]},{"name":"Mine"}]}"#,
    )
    .expect("write");
    setup.focus.reload_presets();
    let ids: Vec<String> = setup
        .focus
        .presets()
        .presets
        .into_iter()
        .map(|preset| preset.id)
        .collect();
    assert_eq!(ids, ["mine", "mine-2"]);

    // A broken file keeps what was read last.
    std::fs::write(setup.dir.path().join("focus-presets.json"), "{").expect("write");
    setup.focus.reload_presets();
    assert_eq!(setup.focus.presets().presets.len(), 2);
}

#[test]
fn root_search_answers_and_session_commands_come_and_go() {
    let setup = setup();
    let provider = FocusProvider::new(&setup.focus);
    let titles = |provider: &FocusProvider| -> Vec<String> {
        provider
            .items()
            .iter()
            .map(|item| item.title.clone())
            .collect()
    };
    assert_eq!(
        titles(&provider),
        ["Start Focus Session", "Focus History", "Focus Presets"]
    );
    assert!(provider.answer("focus").is_none());
    assert!(provider.answer("focused work").is_none());
    // Typing a command's name opens the command rather than starting a session.
    assert!(provider.answer("focus hist").is_none());
    assert!(provider.answer("Focus History").is_none());
    assert!(provider.answer("focus presets").is_none());
    assert!(provider.answer("focus histology").is_some());
    let answer = provider
        .answer("focus 45m write the report")
        .expect("answer");
    assert!(answer.title.starts_with("Ends at "), "{}", answer.title);
    assert_eq!(
        answer.subtitle.as_deref(),
        Some("45 min Focus · write the report")
    );
    assert!(answer.accessories.contains(&Accessory::Tag {
        text: "Focus · Deep Work".into()
    }));
    let answer = provider.answer("focus on taxes").expect("answer");
    assert_eq!(answer.subtitle.as_deref(), Some("25 min Focus · taxes"));
    provider
        .perform(&answer, "start", &ActionContext::default())
        .expect("start");
    assert_eq!(setup.focus.current().expect("current").goal, "taxes");
    assert_eq!(
        titles(&provider),
        [
            "Start Focus Session",
            "End Focus Session",
            "Pause Focus Session",
            "Extend Focus Session",
            "Focus History",
            "Focus Presets"
        ]
    );
    let extend = provider
        .items()
        .iter()
        .find(|item| item.title == "Extend Focus Session")
        .cloned()
        .expect("extend");
    let outcome = provider
        .perform(
            &extend,
            "run",
            &ActionContext {
                arguments: vec!["soon".into()],
                ..ActionContext::default()
            },
        )
        .expect("extend");
    assert!(matches!(
        outcome.into_action(),
        Some(ActionOutcome::Toast {
            style: ToastStyle::Failure,
            ..
        })
    ));
    provider
        .perform(
            &extend,
            "run",
            &ActionContext {
                arguments: vec!["10m".into()],
                ..ActionContext::default()
            },
        )
        .expect("extend");
    assert_eq!(
        setup.focus.current().expect("current").planned_ms,
        35 * 60_000
    );
    let start = provider.items()[0].clone();
    provider
        .perform(
            &start,
            "open",
            &ActionContext {
                arguments: vec!["Inbox zero".into(), "50m".into(), NO_PRESET.into()],
                ..ActionContext::default()
            },
        )
        .expect("start");
    let current = setup.focus.current().expect("current");
    assert_eq!(current.goal, "Inbox zero");
    assert_eq!(current.planned_ms, 50 * 60_000);
    assert_eq!(current.preset, None);
}

#[test]
fn history_view_sums_up_sessions() {
    let setup = setup();
    setup
        .focus
        .start("A", Some(20 * 60_000), None)
        .expect("start");
    setup.clock.advance(20 * MINUTE);
    setup.focus.tick();
    setup
        .focus
        .start("B", Some(20 * 60_000), None)
        .expect("start");
    setup.clock.advance(5 * MINUTE);
    setup.focus.end();
    let mut view = FocusHistoryView::new(Arc::clone(&setup.focus));
    let View::List(list) = view.render("") else {
        panic!("not a list");
    };
    assert_eq!(list.sections[0].title.as_deref(), Some("Summary"));
    let today = &list.sections[0].items[0];
    assert_eq!(today.title, "Today");
    assert_eq!(
        today.accessories,
        [Accessory::Text {
            text: "25 min".into()
        }]
    );
    let detail = today.detail.as_ref().expect("summary detail");
    assert_eq!(detail.markdown.as_deref(), Some("## 25 min focused"));
    assert!(
        detail
            .metadata
            .contains(&spellbar_core::protocol::Metadata::Label {
                title: "Average Session".into(),
                text: "13 min".into()
            })
    );
    let rows = &list.sections[1].items;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].title, "B");
    let outcome = view
        .perform(&rows[0].id, "again", &ActionContext::default())
        .expect("again");
    assert!(matches!(
        outcome.into_action(),
        Some(ActionOutcome::Hud { .. })
    ));
    assert_eq!(setup.focus.current().expect("current").goal, "B");
    let View::List(list) = view.render("zzz") else {
        panic!("not a list");
    };
    assert!(list.sections.is_empty());
}

#[test]
fn window_ids_travel_as_strings() {
    let nudge = Nudge {
        name: "Slack".into(),
        site: false,
        app: Some("slack".into()),
        window: Some(u64::MAX),
        done: "minimized".into(),
        goal: "Code".into(),
    };
    let json = serde_json::to_string(&nudge).expect("json");
    assert!(json.contains("\"18446744073709551615\""));
    assert_eq!(serde_json::from_str::<Nudge>(&json).expect("back"), nudge);
}

#[test]
fn glyphs_exist() {
    let known = known_glyphs();
    let setup = setup();
    setup.focus.start("x", None, None).expect("start");
    for item in FocusProvider::new(&setup.focus).items().iter() {
        if let Icon::Glyph { name } = &item.icon {
            assert!(known.contains(name), "unknown glyph {name}");
        }
    }
}
