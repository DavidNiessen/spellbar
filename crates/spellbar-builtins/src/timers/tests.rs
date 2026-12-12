use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};

use spellbar_core::ViewController;
use spellbar_core::protocol::View;

use super::*;
use crate::testing::known_glyphs;

/// 2025-12-12 09:00:00 UTC.
const START: i64 = 1_765_530_000_000;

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
    started: Mutex<Vec<String>>,
    finished: Mutex<Vec<(String, String)>>,
    status: Mutex<Vec<Option<TrayStatus>>>,
}

impl TimerHost for FakeHost {
    fn countdown_started(&self, timer: &Timer) {
        lock(&self.started).push(timer.title());
    }

    fn finished(&self, timer: &Timer, message: &str) {
        lock(&self.finished).push((timer.title(), message.to_owned()));
    }

    fn set_status(&self, status: Option<&TrayStatus>) {
        lock(&self.status).push(status.cloned());
    }
}

struct Setup {
    timers: Arc<Timers>,
    host: Arc<FakeHost>,
    clock: Arc<FakeClock>,
    dir: PathBuf,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn setup(name: &str) -> Setup {
    let dir = std::env::temp_dir().join(format!("spellbar-timers-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    reopen(dir, START)
}

fn reopen(dir: PathBuf, now: i64) -> Setup {
    let host = Arc::new(FakeHost::default());
    let clock = Arc::new(FakeClock(AtomicI64::new(now)));
    let timers = Timers::new(
        host.clone(),
        clock.clone(),
        Some(UserFile::new(dir.join("timers.json"))),
    );
    Setup {
        timers,
        host,
        clock,
        dir,
    }
}

fn request(text: &str) -> Request {
    parse::parse(text).expect("parses")
}

fn last_status(setup: &Setup) -> Option<TrayStatus> {
    lock(&setup.host.status).last().cloned().flatten()
}

#[test]
fn a_countdown_finishes_once_and_tells_the_host() {
    let setup = setup("finish");
    let timer = setup.timers.start(&request("5m tea")).expect("starts");
    assert_eq!(timer.title(), "tea");
    assert_eq!(
        last_status(&setup),
        Some(TrayStatus {
            title: "05:00".into(),
            tooltip: "tea: 05:00".into()
        })
    );
    setup.clock.advance(61_000);
    setup.timers.tick();
    assert_eq!(last_status(&setup).map(|s| s.title), Some("03:59".into()));
    setup.clock.advance(240_000);
    setup.timers.tick();
    setup.timers.tick();
    assert_eq!(
        *lock(&setup.host.finished),
        [("tea".to_owned(), "5 min is up.".to_owned())]
    );
    assert_eq!(lock(&setup.host.status).last(), Some(&None));
    assert_eq!(setup.timers.list()[0].status(), Status::Finished);
}

#[test]
fn the_host_hears_of_countdowns_starting_but_not_of_stopwatches() {
    let setup = setup("started");
    setup.timers.start(&request("5m tea")).expect("starts");
    setup.timers.start_stopwatch("run");
    setup.timers.start_pomodoro(Pomodoro::Focus);
    assert_eq!(*lock(&setup.host.started), ["tea", "Focus"]);
}

#[test]
fn timers_survive_a_restart_and_report_what_ended_meanwhile() {
    let setup = setup("restart");
    setup.timers.start(&request("10m")).expect("starts");
    setup.timers.start_stopwatch("run");
    let dir = setup.dir.clone();
    // The app quits; nothing must delete the folder before it opens again.
    let reopened = reopen(dir.clone(), START + 3_600_000);
    std::mem::forget(setup);
    let list = reopened.timers.list();
    assert_eq!(list.len(), 2);
    reopened.timers.tick();
    let finished = lock(&reopened.host.finished).clone();
    assert_eq!(finished.len(), 1);
    assert!(
        finished[0].1.starts_with("10 min is up. It ended at "),
        "{finished:?}"
    );
    let watch = reopened
        .timers
        .list()
        .into_iter()
        .find(Timer::is_stopwatch)
        .expect("stopwatch");
    assert_eq!(watch.elapsed_ms(reopened.clock.now_ms()), 3_600_000);
}

#[test]
fn a_damaged_file_starts_empty() {
    let setup = setup("damaged");
    std::fs::create_dir_all(&setup.dir).expect("dir");
    std::fs::write(setup.dir.join("timers.json"), "{ not json").expect("write");
    let dir = setup.dir.clone();
    let reopened = reopen(dir, START);
    assert!(reopened.timers.list().is_empty());
}

#[test]
fn times_of_day_end_at_their_next_occurrence() {
    let setup = setup("at");
    let later = setup.timers.start(&request("at 9:30")).expect("starts");
    assert_eq!(later.total_ms, Some(30 * 60_000));
    let tomorrow = setup.timers.start(&request("at 8:00")).expect("starts");
    assert_eq!(tomorrow.total_ms, Some(23 * 3_600_000));
}

#[test]
fn the_list_pauses_resumes_restarts_and_cancels() {
    let setup = setup("view");
    let timer = setup.timers.start(&request("1m")).expect("starts");
    let mut view = TimersView::new(Arc::clone(&setup.timers));
    let id = timer.id.to_string();
    let context = ActionContext::default();

    let View::List(list) = view.render("") else {
        panic!("expected a list")
    };
    assert_eq!(list.sections[0].title.as_deref(), Some("Running"));
    let row = &list.sections[0].items[0];
    assert_eq!(row.actions[0].title, "Pause");

    setup.clock.advance(10_000);
    assert!(matches!(
        view.perform(&id, "toggle", &context),
        Ok(Outcome::Refresh)
    ));
    setup.clock.advance(100_000);
    let View::List(list) = view.render("") else {
        panic!("expected a list")
    };
    assert_eq!(list.sections[0].title.as_deref(), Some("Paused"));
    assert!(
        list.sections[0].items[0]
            .accessories
            .contains(&Accessory::Text {
                text: "00:50".into()
            })
    );
    assert_eq!(
        last_status(&setup).map(|s| s.tooltip),
        Some("1 min Timer: 00:50 (paused)".into())
    );
    view.perform(&id, "toggle", &context).expect("resumes");
    view.perform(&id, "restart", &context).expect("restarts");
    assert_eq!(
        setup.timers.list()[0].remaining_ms(setup.clock.now_ms()),
        Some(60_000)
    );
    view.perform(&id, "cancel", &context).expect("cancels");
    assert!(setup.timers.list().is_empty());
    assert!(view.perform(&id, "cancel", &context).is_err());
}

#[test]
fn typing_a_duration_in_the_list_offers_to_start_it() {
    let setup = setup("typed");
    setup.timers.start_stopwatch("walk");
    let mut view = TimersView::new(Arc::clone(&setup.timers));
    let View::List(list) = view.render("2m eggs") else {
        panic!("expected a list")
    };
    assert_eq!(list.sections[0].items[0].title, "Start 2 min Timer");
    assert_eq!(list.sections[0].items[0].subtitle.as_deref(), Some("eggs"));
    let outcome = view
        .perform("new", "start", &ActionContext::with_query("2m eggs"))
        .expect("starts")
        .into_action();
    assert!(
        matches!(outcome, Some(ActionOutcome::Hud { ref message }) if message.starts_with("eggs Started: 2 min")),
        "{outcome:?}"
    );
    let View::List(list) = view.render("walk") else {
        panic!("expected a list")
    };
    assert_eq!(list.sections.len(), 1);
    assert_eq!(list.sections[0].items[0].title, "walk");
}

#[test]
fn root_search_answers_timer_queries() {
    let setup = setup("answer");
    let provider = TimersProvider::new(&setup.timers);
    assert!(provider.answer("10m").is_none());
    let answer = provider.answer("timer 10m tea").expect("an answer");
    assert!(answer.title.starts_with("Ends at "), "{}", answer.title);
    assert_eq!(answer.subtitle.as_deref(), Some("10 min Timer · tea"));
    let at = provider.answer("timer at 9:30").expect("an answer");
    assert_eq!(at.title, "Ends in 30 min");
    assert_eq!(at.subtitle.as_deref(), Some("Timer until 09:30"));
    let outcome = provider
        .perform(&answer, "start", &ActionContext::default())
        .expect("starts")
        .into_action();
    assert!(matches!(outcome, Some(ActionOutcome::Hud { .. })));
    assert_eq!(setup.timers.list()[0].label, "tea");
}

#[test]
fn commands_start_timers_stopwatches_and_pomodoros() {
    let setup = setup("commands");
    let provider = TimersProvider::new(&setup.timers);
    let glyphs = known_glyphs();
    let items = provider.items();
    for item in items.iter() {
        if let Icon::Glyph { name } = &item.icon {
            assert!(glyphs.contains(name), "{name}");
        }
    }
    let run = |name: &str, arguments: &[&str]| {
        let item = items
            .iter()
            .find(|item| item.id.key() == name)
            .expect("command");
        let context = ActionContext {
            arguments: arguments.iter().map(|&a| a.to_owned()).collect(),
            ..ActionContext::default()
        };
        provider
            .perform(item, "run", &context)
            .expect("runs")
            .into_action()
    };
    assert!(matches!(
        run("start", &["soon", ""]),
        Some(ActionOutcome::Toast { .. })
    ));
    run("start", &["90s", "Eggs"]);
    run("stopwatch", &[""]);
    run("pomodoro", &["short-break"]);
    let list = setup.timers.list();
    assert_eq!(list.len(), 3);
    let pomodoro = list.iter().find(|t| t.pomodoro).expect("pomodoro");
    assert_eq!(pomodoro.label, "Short Break");
    assert_eq!(pomodoro.total_ms, Some(300_000));
    assert!(
        list.iter()
            .any(|t| t.label == "Eggs" && t.total_ms == Some(90_000))
    );
    // The tray shows the countdown that ends first, not the stopwatch.
    assert_eq!(last_status(&setup).map(|s| s.title), Some("01:30".into()));
}
