use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use spellbar_core::protocol::{Icon, ListView, View};
use spellbar_core::{ActionContext, ActionOutcome, Outcome, ToastStyle, ViewController};
use spellbar_platform::apps::{AppEntry, AppId, AppKind, IconRef};
use spellbar_platform::processes::{Listener, ProcessInfo};

use super::view::descendants;
use super::*;

fn process(pid: u32, parent: Option<u32>, name: &str, exe: &str) -> ProcessInfo {
    ProcessInfo {
        pid,
        parent,
        name: name.into(),
        exe: (!exe.is_empty()).then(|| PathBuf::from(exe)),
        command: vec![exe.into(), "--flag".into()],
        cpu: 0.0,
        memory: 1_000_000,
        started: 1_700_000_000,
    }
}

#[derive(Default)]
struct FakeSource {
    processes: Mutex<Vec<ProcessInfo>>,
    ended: Mutex<Vec<(u32, bool)>>,
}

impl ProcessSource for FakeSource {
    fn sample(&self) -> Vec<ProcessInfo> {
        self.processes.lock().expect("lock").clone()
    }

    fn ports(&self) -> BTreeMap<u32, Vec<Listener>> {
        BTreeMap::from([(
            30,
            vec![Listener {
                port: 3000,
                address: "127.0.0.1".into(),
            }],
        )])
    }

    fn end(&self, pid: u32, force: bool) -> Result<(), String> {
        self.ended.lock().expect("lock").push((pid, force));
        if pid == 99 {
            return Err("Operation not permitted".into());
        }
        Ok(())
    }
}

#[derive(Default)]
struct FakeHost {
    revealed: Mutex<Vec<PathBuf>>,
    asked: Mutex<u32>,
}

impl ProcessHost for FakeHost {
    fn app_for(&self, process: &ProcessInfo) -> Option<ProcessApp> {
        *self.asked.lock().expect("lock") += 1;
        (process.name == "firefox").then(|| ProcessApp {
            id: "firefox.desktop".into(),
            name: "Firefox".into(),
            icon: Icon::App {
                app_id: "firefox.desktop".into(),
            },
        })
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        self.revealed.lock().expect("lock").push(path.to_path_buf());
        Ok(())
    }
}

/// Firefox with a content process, a terminal running a shell running node, and init.
fn sample() -> Vec<ProcessInfo> {
    let mut firefox = process(10, Some(1), "firefox", "/usr/lib/firefox/firefox");
    firefox.cpu = 12.5;
    firefox.memory = 400_000_000;
    let mut content = process(11, Some(10), "Isolated Web Co", "/usr/lib/firefox/firefox");
    content.cpu = 30.0;
    content.memory = 200_000_000;
    let mut node = process(30, Some(20), "node", "/usr/bin/node");
    node.cpu = 50.0;
    node.memory = 50_000_000;
    vec![
        process(1, None, "systemd", "/usr/lib/systemd/systemd"),
        firefox,
        content,
        process(20, Some(1), "bash", "/usr/bin/bash"),
        node,
        process(31, Some(30), "esbuild", "/usr/lib/node_modules/esbuild"),
    ]
}

fn monitor() -> (Arc<Monitor>, Arc<FakeSource>, Arc<FakeHost>) {
    let source = Arc::new(FakeSource::default());
    *source.processes.lock().expect("lock") = sample();
    let host = Arc::new(FakeHost::default());
    let monitor = Monitor::new(source.clone(), host.clone());
    monitor.refresh();
    monitor.refresh();
    (monitor, source, host)
}

fn list(view: &mut dyn ViewController, query: &str) -> ListView {
    match view.render(query) {
        View::List(list) => *list,
        other => panic!("expected a list, got {other:?}"),
    }
}

fn titles(list: &ListView) -> Vec<(Option<String>, Vec<String>)> {
    list.sections
        .iter()
        .map(|section| {
            (
                section.title.clone(),
                section
                    .items
                    .iter()
                    .map(|item| item.title.clone())
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn helpers_join_their_app_but_programs_started_from_a_shell_do_not() {
    let processes = sample();
    let firefox = ProcessApp {
        id: "firefox".into(),
        name: "Firefox".into(),
        icon: Icon::None,
    };
    let assigned = group::assign(&processes, |process| {
        (process.name == "firefox").then_some(&firefox)
    });
    let names: Vec<bool> = assigned.iter().map(Option::is_some).collect();
    assert_eq!(names, vec![false, true, true, false, false, false]);
}

#[test]
fn a_parent_loop_does_not_hang() {
    let processes = vec![
        process(5, Some(6), "a", "/opt/x/a"),
        process(6, Some(5), "b", "/opt/x/b"),
    ];
    let assigned = group::assign(&processes, |_| None);
    assert_eq!(assigned, vec![None, None]);
}

fn entry(id: &str, name: &str, path: &str, keywords: &[&str]) -> AppEntry {
    AppEntry {
        id: AppId::new(id),
        name: name.into(),
        keywords: keywords.iter().map(|k| (*k).to_owned()).collect(),
        path: PathBuf::from(path),
        kind: AppKind::DesktopEntry,
        description: None,
        icon: IconRef::None,
    }
}

#[test]
fn processes_match_installed_apps() {
    let code = entry(
        "code.desktop",
        "Visual Studio Code",
        "/usr/share/applications/code.desktop",
        &[],
    );
    assert!(is_app_process(
        &code,
        &process(1, None, "code", "/usr/share/code/code")
    ));
    let chrome = entry(
        "google-chrome.desktop",
        "Google Chrome",
        "/usr/share/applications/google-chrome.desktop",
        &["google-chrome-stable"],
    );
    assert!(is_app_process(
        &chrome,
        &process(1, None, "chrome", "/usr/bin/google-chrome-stable")
    ));
    assert!(!is_app_process(
        &chrome,
        &process(1, None, "bash", "/usr/bin/bash")
    ));
    let bundle = entry(
        "com.example.Editor",
        "Editor",
        "/Applications/Editor.app",
        &[],
    );
    assert!(is_app_process(
        &bundle,
        &process(
            1,
            None,
            "Editor Helper",
            "/Applications/Editor.app/Contents/Frameworks/Editor Helper.app/Contents/MacOS/Editor Helper"
        )
    ));
    assert!(!is_app_process(
        &bundle,
        &process(1, None, "Editor", "/usr/local/bin/Editor")
    ));
    let windows = entry(
        "C:/ProgramData/Notepad.lnk",
        "Notepad",
        "C:/ProgramData/Notepad.lnk",
        &["notepad"],
    );
    assert!(is_app_process(
        &windows,
        &process(1, None, "Notepad.exe", "")
    ));
}

#[test]
fn lists_apps_with_their_processes_added_up_then_the_rest() {
    let (monitor, _, host) = monitor();
    let mut view = ProcessesView::new(monitor);
    let rendered = list(&mut view, "");
    assert!(!rendered.loading);
    assert_eq!(
        titles(&rendered),
        vec![
            (Some("Applications".into()), vec!["Firefox".into()]),
            (
                Some("Processes".into()),
                vec![
                    "node".into(),
                    "bash".into(),
                    "esbuild".into(),
                    "systemd".into()
                ]
            ),
        ]
    );
    let firefox = &rendered.sections[0].items[0];
    assert_eq!(firefox.subtitle.as_deref(), Some("2 processes"));
    assert_eq!(
        firefox.accessories,
        vec![
            spellbar_core::protocol::Accessory::Text { text: "42%".into() },
            spellbar_core::protocol::Accessory::Text {
                text: "600 MB".into()
            },
        ]
    );
    let node = &rendered.sections[1].items[0];
    assert_eq!(node.subtitle.as_deref(), Some("PID 30 · :3000"));
    // Each executable is looked up once, however often the list refreshes.
    assert_eq!(*host.asked.lock().expect("lock"), 6);
}

#[test]
fn cpu_is_left_out_until_it_was_measured() {
    let source = Arc::new(FakeSource::default());
    *source.processes.lock().expect("lock") = sample();
    let monitor = Monitor::new(source, Arc::new(FakeHost::default()));
    monitor.refresh();
    let mut view = ProcessesView::new(monitor);
    let rendered = list(&mut view, "");
    assert!(rendered.loading);
    assert_eq!(rendered.sections[1].items[0].accessories.len(), 1);
}

#[test]
fn sorts_and_filters() {
    let (monitor, _, _) = monitor();
    let mut view = ProcessesView::new(monitor);
    view.set_dropdown("name");
    let rendered = list(&mut view, "");
    assert_eq!(
        titles(&rendered)[1].1,
        vec!["bash", "esbuild", "node", "systemd"]
    );
    view.set_dropdown("memory");
    assert_eq!(titles(&list(&mut view, ""))[1].1[0], "node");
    // By port, PID or name; a matching helper keeps its app listed.
    assert_eq!(
        titles(&list(&mut view, ":3000")),
        vec![(Some("Processes".into()), vec!["node".into()])]
    );
    assert_eq!(
        titles(&list(&mut view, "20")),
        vec![(Some("Processes".into()), vec!["bash".into()])]
    );
    assert_eq!(
        titles(&list(&mut view, "isolated")),
        vec![(Some("Applications".into()), vec!["Firefox".into()])]
    );
}

#[test]
fn an_app_opens_its_processes() {
    let (monitor, _, _) = monitor();
    let mut view = ProcessesView::new(monitor);
    let Outcome::Push(mut processes) = view
        .perform(
            "app:firefox.desktop",
            "show-processes",
            &ActionContext::default(),
        )
        .expect("ok")
    else {
        panic!("expected the app's processes");
    };
    assert_eq!(processes.title(), "Firefox");
    assert_eq!(
        titles(&list(processes.as_mut(), "")),
        vec![(None, vec!["Isolated Web Co".into(), "firefox".into()])]
    );
}

#[test]
fn quitting_asks_first() {
    let (monitor, source, _) = monitor();
    let mut view = ProcessesView::new(monitor);
    let outcome = view
        .perform("30", "quit", &ActionContext::default())
        .expect("ok")
        .into_action();
    let Some(ActionOutcome::Confirm { confirmation }) = outcome else {
        panic!("expected a question, got {outcome:?}");
    };
    assert_eq!(confirmation.title, "Quit “node”?");
    assert!(!confirmation.destructive);
    assert!(source.ended.lock().expect("lock").is_empty());

    let confirmed = ActionContext {
        confirmed: true,
        ..ActionContext::default()
    };
    let outcome = view
        .perform("30", "quit", &confirmed)
        .expect("ok")
        .into_action();
    assert_eq!(
        outcome,
        Some(ActionOutcome::Toast {
            style: ToastStyle::Success,
            message: "Asked node to Quit".into()
        })
    );
    assert_eq!(*source.ended.lock().expect("lock"), vec![(30, false)]);
}

#[test]
fn ends_a_process_tree_children_first() {
    let (monitor, source, _) = monitor();
    let snapshot = monitor.snapshot();
    assert_eq!(descendants(&snapshot, 20), vec![31, 30]);
    let mut view = ProcessesView::new(monitor);
    let outcome = view
        .perform("20", "force-quit-tree", &ActionContext::default())
        .expect("ok")
        .into_action();
    let Some(ActionOutcome::Confirm { confirmation }) = outcome else {
        panic!("expected a question");
    };
    assert!(confirmation.destructive);
    assert_eq!(
        confirmation.message.as_deref(),
        Some("2 child processes end at once too. Unsaved work in them is lost.")
    );
    let confirmed = ActionContext {
        confirmed: true,
        ..ActionContext::default()
    };
    view.perform("20", "force-quit-tree", &confirmed)
        .expect("outcome");
    assert_eq!(
        *source.ended.lock().expect("lock"),
        vec![(31, true), (30, true), (20, true)]
    );
}

#[test]
fn quitting_an_app_asks_its_main_process() {
    let (monitor, source, _) = monitor();
    let mut view = ProcessesView::new(monitor);
    let confirmed = ActionContext {
        confirmed: true,
        ..ActionContext::default()
    };
    view.perform("app:firefox.desktop", "quit", &confirmed)
        .expect("outcome");
    assert_eq!(*source.ended.lock().expect("lock"), vec![(10, false)]);
    view.perform("app:firefox.desktop", "force-quit", &confirmed)
        .expect("outcome");
    assert_eq!(source.ended.lock().expect("lock").len(), 3);
}

#[test]
fn a_refusal_is_reported() {
    let (monitor, source, _) = monitor();
    source
        .processes
        .lock()
        .expect("ok")
        .push(process(99, Some(1), "sshd", "/usr/sbin/sshd"));
    monitor.refresh();
    let mut view = ProcessesView::new(monitor);
    let confirmed = ActionContext {
        confirmed: true,
        ..ActionContext::default()
    };
    let outcome = view
        .perform("99", "force-quit", &confirmed)
        .expect("ok")
        .into_action();
    assert_eq!(
        outcome,
        Some(ActionOutcome::Toast {
            style: ToastStyle::Failure,
            message: "Could Not Quit sshd: Operation not permitted".into()
        })
    );
}

#[test]
fn copies_reveals_and_shows_details() {
    let (monitor, _, host) = monitor();
    let mut view = ProcessesView::new(monitor);
    let copy = |view: &mut ProcessesView, action: &str| {
        view.perform("30", action, &ActionContext::default())
            .expect("ok")
            .into_action()
    };
    assert_eq!(
        copy(&mut view, "copy-pid"),
        Some(ActionOutcome::CopyText { text: "30".into() })
    );
    assert_eq!(
        copy(&mut view, "copy-path"),
        Some(ActionOutcome::CopyText {
            text: "/usr/bin/node".into()
        })
    );
    assert_eq!(copy(&mut view, "reveal"), Some(ActionOutcome::Close));
    assert_eq!(
        *host.revealed.lock().expect("lock"),
        vec![PathBuf::from("/usr/bin/node")]
    );

    assert!(
        list(&mut view, "node").sections[0].items[0]
            .detail
            .is_none()
    );
    view.perform("30", "toggle-details", &ActionContext::default())
        .expect("outcome");
    let rendered = list(&mut view, "node");
    assert!(rendered.show_detail);
    let detail = rendered.sections[0].items[0]
        .detail
        .clone()
        .expect("outcome");
    assert_eq!(
        detail.markdown.as_deref(),
        Some("```\n/usr/bin/node --flag\n```")
    );
    assert!(
        detail
            .metadata
            .contains(&spellbar_core::protocol::Metadata::Tags {
                title: "Listening On".into(),
                tags: vec!["127.0.0.1:3000".into()],
            })
    );
}

#[test]
fn glyphs_are_known() {
    let known = crate::testing::known_glyphs();
    for name in ["activity", "cpu"] {
        assert!(known.contains(name), "{name}");
    }
}
