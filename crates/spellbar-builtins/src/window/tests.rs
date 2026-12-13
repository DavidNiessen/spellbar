use std::sync::{Arc, Mutex};
use std::time::Instant;

use spellbar_core::protocol::{Accessory, Icon, View};
use spellbar_core::{ActionContext, ActionError, ActionOutcome, Outcome, Provider, ViewController};
use spellbar_platform::window::geometry::{Direction, Display, Layout, Rect};
use spellbar_platform::window::{WindowApp, WindowId, WindowInfo, WindowState};
use spellbar_platform::{Error as PlatformError, Permission};

use super::*;

const LEFT_SCREEN: Rect = Rect::new(0, 0, 1920, 1080);
const RIGHT_SCREEN: Rect = Rect::new(1920, 0, 2560, 1440);
const START: Rect = Rect::new(100, 100, 800, 600);

#[derive(Debug, Clone, PartialEq)]
enum Call {
    SetFrame(WindowId, Rect),
    Minimize(WindowId),
    Fullscreen(WindowId),
    Close(WindowId),
    Focus(WindowId),
    Quit(WindowId),
}

/// A desktop with two displays (the left one with a menu bar) and windows that go where
/// they are told.
struct FakeSystem {
    front: Option<WindowId>,
    frames: Mutex<Vec<(WindowId, Rect)>>,
    displays: Vec<Display>,
    calls: Mutex<Vec<Call>>,
    failure: Mutex<Option<fn() -> PlatformError>>,
}

impl FakeSystem {
    fn new() -> Self {
        Self {
            front: Some(window(1)),
            frames: Mutex::new(vec![(window(1), START), (window(2), START)]),
            displays: vec![
                Display {
                    frame: LEFT_SCREEN,
                    work_area: Rect::new(0, 25, 1920, 1055),
                },
                Display {
                    frame: RIGHT_SCREEN,
                    work_area: RIGHT_SCREEN,
                },
            ],
            calls: Mutex::new(Vec::new()),
            failure: Mutex::new(None),
        }
    }

    fn frame(&self, id: WindowId) -> Rect {
        self.frames
            .lock()
            .expect("frames")
            .iter()
            .find(|(window, _)| *window == id)
            .map(|(_, frame)| *frame)
            .expect("known window")
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().expect("calls").clone()
    }

    fn fail_with(&self, failure: fn() -> PlatformError) {
        *self.failure.lock().expect("failure") = Some(failure);
    }

    fn check(&self) -> spellbar_platform::Result<()> {
        match *self.failure.lock().expect("failure") {
            Some(failure) => Err(failure()),
            None => Ok(()),
        }
    }

    fn record(&self, call: Call) -> spellbar_platform::Result<()> {
        self.check()?;
        self.calls.lock().expect("calls").push(call);
        Ok(())
    }
}

impl WindowSystem for FakeSystem {
    fn front_window(&self) -> spellbar_platform::Result<Option<WindowId>> {
        Ok(self.front)
    }

    fn windows(&self) -> spellbar_platform::Result<Vec<WindowInfo>> {
        self.check()?;
        let app = |name: &str, pid| WindowApp {
            name: name.into(),
            id: format!("org.example.{name}"),
            instance: None,
            pid: Some(pid),
            path: None,
        };
        Ok(vec![
            WindowInfo {
                id: window(1),
                title: "Notes — Shopping".into(),
                app: app("Notes", 10),
                minimized: false,
                other_desktop: None,
            },
            WindowInfo {
                id: window(2),
                title: String::new(),
                app: app("Terminal", 20),
                minimized: true,
                other_desktop: Some("Desktop 2".into()),
            },
            WindowInfo {
                id: window(3),
                title: "Notes — Ideas".into(),
                app: app("Notes", 10),
                minimized: false,
                other_desktop: None,
            },
        ])
    }

    fn state(&self, window: WindowId) -> spellbar_platform::Result<WindowState> {
        self.check()?;
        Ok(WindowState {
            frame: self.frame(window),
            maximized: false,
            fullscreen: false,
            minimized: false,
        })
    }

    fn set_frame(&self, window: WindowId, frame: Rect) -> spellbar_platform::Result<()> {
        self.record(Call::SetFrame(window, frame))?;
        for (id, current) in self.frames.lock().expect("frames").iter_mut() {
            if *id == window {
                *current = frame;
            }
        }
        Ok(())
    }

    fn displays(&self) -> spellbar_platform::Result<Vec<Display>> {
        Ok(self.displays.clone())
    }

    fn minimize(&self, window: WindowId) -> spellbar_platform::Result<()> {
        self.record(Call::Minimize(window))
    }

    fn toggle_fullscreen(&self, window: WindowId) -> spellbar_platform::Result<()> {
        self.record(Call::Fullscreen(window))
    }

    fn close(&self, window: WindowId) -> spellbar_platform::Result<()> {
        self.record(Call::Close(window))
    }

    fn focus(&self, window: WindowId) -> spellbar_platform::Result<()> {
        self.record(Call::Focus(window))
    }

    fn quit_app(&self, window: WindowId) -> spellbar_platform::Result<()> {
        self.record(Call::Quit(window))
    }
}

#[derive(Default)]
struct FakeHost {
    hidden: Mutex<u32>,
    failures: Mutex<Vec<String>>,
}

impl WindowHost for FakeHost {
    fn hide_bar(&self) {
        *self.hidden.lock().expect("hidden") += 1;
    }

    fn show_failure(&self, message: &str) {
        self.failures
            .lock()
            .expect("failures")
            .push(message.to_owned());
    }

    fn present_app(&self, app: &WindowApp) -> AppLook {
        AppLook {
            name: app.name.clone(),
            icon: Icon::App {
                app_id: app.id.clone(),
            },
        }
    }

    fn open_settings(&self) {}
}

fn window(raw: u64) -> WindowId {
    WindowId::from_raw(raw)
}

fn setup() -> (Arc<WindowManager>, Arc<FakeSystem>, Arc<FakeHost>) {
    let system = Arc::new(FakeSystem::new());
    let host = Arc::new(FakeHost::default());
    let manager = WindowManager::new(system.clone(), host.clone());
    manager.note_front_window();
    (manager, system, host)
}

#[test]
fn layouts_use_the_work_area_of_the_window_display() {
    let (manager, system, _) = setup();
    manager
        .apply(window(1), WindowAction::Layout(Layout::LeftHalf))
        .expect("moved");
    assert_eq!(system.frame(window(1)), Rect::new(0, 25, 960, 1055));
    // On the right display, which the window now overlaps most.
    system
        .set_frame(window(1), Rect::new(2000, 100, 800, 600))
        .expect("moved by hand");
    manager
        .apply(window(1), WindowAction::Layout(Layout::RightHalf))
        .expect("moved");
    assert_eq!(
        system.frame(window(1)),
        Rect::new(1920 + 1280, 0, 1280, 1440)
    );
}

#[test]
fn the_gap_applies_to_every_layout() {
    let (manager, system, _) = setup();
    manager.set_preferences(WindowPreferences { gap: 10 });
    assert_eq!(manager.preferences().gap, 10);
    manager
        .apply(window(1), WindowAction::Layout(Layout::Maximize))
        .expect("moved");
    assert_eq!(system.frame(window(1)), Rect::new(10, 35, 1900, 1035));
}

#[test]
fn restore_returns_to_the_frame_before_the_run() {
    let (manager, system, _) = setup();
    for layout in [Layout::LeftHalf, Layout::TopRightQuarter, Layout::Center] {
        manager
            .apply(window(1), WindowAction::Layout(layout))
            .expect("moved");
    }
    manager
        .apply(window(1), WindowAction::Restore)
        .expect("restored");
    assert_eq!(system.frame(window(1)), START);
    assert_eq!(
        manager.apply(window(1), WindowAction::Restore),
        Err(Failure("Nothing to Restore".into())),
        "restored once"
    );
}

#[test]
fn moving_between_displays_wraps_around() {
    let (manager, system, _) = setup();
    manager
        .apply(window(1), WindowAction::MoveToDisplay(Direction::Next))
        .expect("moved");
    let moved = system.frame(window(1));
    assert!(
        RIGHT_SCREEN.intersection(&moved) == Some(moved),
        "{moved:?} on the right display"
    );
    manager
        .apply(window(1), WindowAction::MoveToDisplay(Direction::Next))
        .expect("moved back");
    let back = system.frame(window(1));
    assert!(LEFT_SCREEN.intersection(&back) == Some(back), "{back:?}");
    manager
        .apply(window(1), WindowAction::Restore)
        .expect("restored");
    assert_eq!(system.frame(window(1)), START);
}

#[test]
fn a_single_display_has_no_neighbour() {
    let system = Arc::new(FakeSystem {
        displays: vec![Display {
            frame: LEFT_SCREEN,
            work_area: LEFT_SCREEN,
        }],
        ..FakeSystem::new()
    });
    let manager = WindowManager::new(system.clone(), Arc::new(FakeHost::default()));
    assert_eq!(
        manager.apply(window(1), WindowAction::MoveToDisplay(Direction::Previous)),
        Err(Failure("There Is No Other Display".into()))
    );
    assert!(system.calls().is_empty());
}

#[test]
fn failures_become_hud_messages() {
    let (manager, system, _) = setup();
    for (failure, message) in [
        (
            (|| PlatformError::PermissionDenied(Permission::Accessibility))
                as fn() -> PlatformError,
            "Allow Spellbar in Accessibility Settings",
        ),
        (|| PlatformError::WindowNotFound, "The Window Has Closed"),
        (
            || PlatformError::Unsupported("Wayland".into()),
            "Window Management Is Not Available Here",
        ),
    ] {
        system.fail_with(failure);
        assert_eq!(
            manager.apply(window(1), WindowAction::Minimize),
            Err(Failure(message.into()))
        );
    }
}

#[test]
fn commands_hide_the_bar_and_act_on_the_window_that_was_in_front() {
    let (manager, system, host) = setup();
    assert_eq!(manager.target(), Some(window(1)));
    let outcome = manager.run(WindowAction::Minimize).expect("ran");
    assert!(matches!(outcome, Outcome::Action(ActionOutcome::Close)));
    assert_eq!(*host.hidden.lock().expect("hidden"), 1);
    let deadline = Instant::now() + Duration::from_secs(5);
    while system.calls().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(system.calls(), vec![Call::Minimize(window(1))]);
}

#[test]
fn a_failing_command_shows_a_failure_hud() {
    let (manager, system, host) = setup();
    system.fail_with(|| PlatformError::WindowNotFound);
    manager.run(WindowAction::Minimize).expect("ran");
    let deadline = Instant::now() + Duration::from_secs(5);
    while host.failures.lock().expect("failures").is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        *host.failures.lock().expect("failures"),
        ["The Window Has Closed"]
    );
}

#[test]
fn without_a_window_in_front_the_bar_says_so() {
    let system = Arc::new(FakeSystem {
        front: None,
        ..FakeSystem::new()
    });
    let host = Arc::new(FakeHost::default());
    let manager = WindowManager::new(system, host.clone());
    manager.note_front_window();
    assert!(matches!(
        manager.run(WindowAction::Layout(Layout::Maximize)),
        Err(ActionError::Failed(_))
    ));
    assert_eq!(
        *host.hidden.lock().expect("hidden"),
        0,
        "the bar stays open"
    );
}

#[test]
fn every_command_is_listed_once_with_a_known_glyph() {
    let (manager, _, _) = setup();
    let provider = commands(&manager, []);
    let items = provider.items();
    let mut ids = std::collections::HashSet::new();
    let glyphs = crate::testing::known_glyphs();
    for item in items.iter() {
        assert!(
            ids.insert(item.id.key().to_owned()),
            "{} twice",
            item.id.key()
        );
        let Icon::Glyph { name } = &item.icon else {
            panic!("{} has no glyph", item.id.key());
        };
        assert!(glyphs.contains(name.as_str()), "unknown glyph {name}");
    }
    let layouts = Layout::ALL.len();
    let extra = 5 + usize::from(spellbar_platform::window::FULLSCREEN_SUPPORTED);
    assert_eq!(items.len(), layouts + extra);
}

fn rows(view: &View) -> Vec<&spellbar_core::protocol::ListItem> {
    let View::List(list) = view else {
        panic!("a list: {view:?}");
    };
    list.sections
        .iter()
        .flat_map(|section| &section.items)
        .collect()
}

#[test]
fn the_switcher_lists_windows_with_their_app() {
    let (manager, _, _) = setup();
    let mut switcher = WindowSwitcher::new(manager);
    let view = switcher.render("");
    let rows = rows(&view);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].title, "Notes — Shopping");
    assert_eq!(
        rows[0].icon,
        Icon::App {
            app_id: "org.example.Notes".into()
        }
    );
    assert_eq!(
        rows[0].accessories,
        vec![Accessory::Text {
            text: "Notes".into()
        }]
    );
    // An untitled window is named after its app, and tagged.
    assert_eq!(rows[1].title, "Terminal");
    assert_eq!(
        rows[1].accessories,
        vec![
            Accessory::Tag {
                text: "Minimized".into()
            },
            Accessory::Tag {
                text: "Desktop 2".into()
            },
            Accessory::Text {
                text: "Terminal".into()
            },
        ]
    );
    assert!(rows[1].keywords.contains(&"Desktop 2".to_owned()));
    assert_eq!(rows[0].actions[0].id, "focus");
    assert_eq!(rows[0].actions[3].title, "Quit Notes");
}

#[test]
fn switching_hides_the_bar_first() {
    let (manager, system, host) = setup();
    let mut switcher = WindowSwitcher::new(manager);
    switcher.render("");
    let id = window(3).to_string();
    let outcome = switcher
        .perform(&id, "focus", &ActionContext::default())
        .expect("switched");
    assert!(matches!(outcome, Outcome::Action(ActionOutcome::Close)));
    assert_eq!(*host.hidden.lock().expect("hidden"), 1);
    let deadline = Instant::now() + Duration::from_secs(5);
    while system.calls().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(system.calls(), vec![Call::Focus(window(3))]);
}

#[test]
fn closed_windows_and_quit_apps_leave_the_list() {
    let (manager, system, _) = setup();
    let mut switcher = WindowSwitcher::new(manager);
    switcher.render("");
    let context = ActionContext::default();
    let outcome = switcher
        .perform(&window(2).to_string(), "close", &context)
        .expect("closed");
    assert!(matches!(outcome, Outcome::Refresh));
    assert_eq!(rows(&switcher.render("")).len(), 2);
    switcher
        .perform(&window(1).to_string(), "quit", &context)
        .expect("quit");
    assert!(rows(&switcher.render("")).is_empty(), "both Notes windows");
    switcher
        .perform(&window(1).to_string(), "minimize", &context)
        .expect_err("gone from the list");
    assert_eq!(
        system.calls(),
        vec![Call::Close(window(2)), Call::Quit(window(1))]
    );
}

#[test]
fn minimizing_shows_at_once() {
    let (manager, system, _) = setup();
    let mut switcher = WindowSwitcher::new(manager);
    switcher.render("");
    switcher
        .perform(
            &window(3).to_string(),
            "minimize",
            &ActionContext::default(),
        )
        .expect("minimized");
    let view = switcher.render("");
    assert!(rows(&view)[2].accessories.contains(&Accessory::Tag {
        text: "Minimized".into()
    }));
    assert_eq!(system.calls(), vec![Call::Minimize(window(3))]);
}

#[test]
fn the_switcher_explains_why_it_is_empty() {
    let (manager, system, _) = setup();
    system.fail_with(|| PlatformError::Unsupported("Wayland".into()));
    let mut switcher = WindowSwitcher::new(manager);
    let View::List(list) = switcher.render("") else {
        panic!("a list");
    };
    assert!(list.sections.iter().all(|section| section.items.is_empty()));
    assert_eq!(
        list.empty.expect("empty view").title,
        "Window Management Is Not Available Here"
    );
    assert!(matches!(
        switcher.perform("zz", "focus", &ActionContext::default()),
        Err(ActionError::ItemNotFound(_))
    ));
}

#[test]
fn windows_find_their_installed_app() {
    use spellbar_platform::apps::{AppEntry, AppId, AppKind, IconRef};
    let entry = |id: &str, name: &str, keywords: &[&str]| AppEntry {
        id: AppId::new(id),
        name: name.into(),
        keywords: keywords.iter().map(|&k| k.to_owned()).collect(),
        path: std::path::PathBuf::from(id),
        kind: AppKind::DesktopEntry,
        description: None,
        icon: IconRef::None,
    };
    let x11 = |class: &str, instance: &str, exe: &str| WindowApp {
        name: class.into(),
        id: class.into(),
        instance: Some(instance.into()),
        pid: Some(7),
        path: Some(std::path::PathBuf::from(exe)),
    };
    let files = entry("org.gnome.Nautilus.desktop", "Files", &["nautilus"]);
    assert!(is_installed_app(
        &files,
        &x11(
            "org.gnome.Nautilus",
            "org.gnome.Nautilus",
            "/usr/bin/nautilus"
        )
    ));
    let xterm = entry("debian-xterm.desktop", "XTerm", &["xterm"]);
    assert!(is_installed_app(
        &xterm,
        &x11("XTerm", "xterm", "/usr/bin/xterm")
    ));
    let firefox = entry("firefox.desktop", "Firefox Web Browser", &["firefox"]);
    assert!(is_installed_app(
        &firefox,
        &x11("firefox", "Navigator", "/usr/lib/firefox/firefox")
    ));
    assert!(!is_installed_app(
        &firefox,
        &x11("XTerm", "xterm", "/usr/bin/xterm")
    ));
    let safari = entry("com.apple.Safari", "Safari", &[]);
    let mac = WindowApp {
        name: "Safari".into(),
        id: "com.apple.Safari".into(),
        instance: None,
        pid: Some(9),
        path: None,
    };
    assert!(is_installed_app(&safari, &mac));
}
