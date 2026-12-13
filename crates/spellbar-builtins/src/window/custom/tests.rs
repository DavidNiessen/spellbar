use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use spellbar_config::UserFile;
use spellbar_core::protocol::Icon;
use spellbar_core::{ActionContext, ActionOutcome, Outcome, Provider};
use spellbar_platform::apps::{AppEntry, AppId, AppKind, IconRef};
use spellbar_platform::window::geometry::{Display, Layout, Rect};
use spellbar_platform::window::{Length, Region, WindowApp, WindowId, WindowInfo, WindowState};

use super::*;
use crate::window::{AppLook, WindowHost, WindowManager, WindowPreferences, WindowSystem};

const PRIMARY: Rect = Rect::new(0, 0, 2000, 1000);
const SECOND: Rect = Rect::new(2000, 0, 1000, 1000);

/// A desktop with two displays whose windows go where they are told, and a host whose
/// launches and opened links make windows appear.
struct Desk {
    windows: Mutex<Vec<(WindowInfo, Rect)>>,
    front: Mutex<Option<WindowId>>,
    focused: Mutex<Vec<WindowId>>,
    next: Mutex<u64>,
}

impl Desk {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            windows: Mutex::new(Vec::new()),
            front: Mutex::new(None),
            focused: Mutex::new(Vec::new()),
            next: Mutex::new(1),
        })
    }

    fn add(&self, app: &str, title: &str) -> WindowId {
        let mut next = self.next.lock().expect("next");
        let id = WindowId::from_raw(*next);
        *next += 1;
        self.windows.lock().expect("windows").push((
            WindowInfo {
                id,
                title: title.into(),
                app: WindowApp {
                    name: app.into(),
                    id: format!("{app}.desktop"),
                    instance: None,
                    pid: Some(u32::try_from(id.raw()).expect("small")),
                    path: None,
                },
                minimized: false,
                other_desktop: None,
            },
            Rect::new(100, 100, 400, 300),
        ));
        *self.front.lock().expect("front") = Some(id);
        id
    }

    fn frame(&self, id: WindowId) -> Rect {
        self.windows
            .lock()
            .expect("windows")
            .iter()
            .find(|(window, _)| window.id == id)
            .map(|(_, frame)| *frame)
            .expect("known window")
    }

    fn set_title(&self, id: WindowId, title: &str) {
        for (window, _) in self.windows.lock().expect("windows").iter_mut() {
            if window.id == id {
                window.title = title.into();
            }
        }
    }
}

struct System(Arc<Desk>);

impl WindowSystem for System {
    fn front_window(&self) -> spellbar_platform::Result<Option<WindowId>> {
        Ok(*self.0.front.lock().expect("front"))
    }

    fn windows(&self) -> spellbar_platform::Result<Vec<WindowInfo>> {
        Ok(self
            .0
            .windows
            .lock()
            .expect("windows")
            .iter()
            .map(|(window, _)| window.clone())
            .collect())
    }

    fn state(&self, window: WindowId) -> spellbar_platform::Result<WindowState> {
        Ok(WindowState {
            frame: self.0.frame(window),
            maximized: false,
            fullscreen: false,
            minimized: false,
        })
    }

    fn set_frame(&self, window: WindowId, frame: Rect) -> spellbar_platform::Result<()> {
        for (info, current) in self.0.windows.lock().expect("windows").iter_mut() {
            if info.id == window {
                *current = frame;
            }
        }
        Ok(())
    }

    fn displays(&self) -> spellbar_platform::Result<Vec<Display>> {
        Ok(vec![
            Display {
                frame: PRIMARY,
                work_area: PRIMARY,
            },
            Display {
                frame: SECOND,
                work_area: SECOND,
            },
        ])
    }

    fn minimize(&self, _window: WindowId) -> spellbar_platform::Result<()> {
        Ok(())
    }

    fn toggle_fullscreen(&self, _window: WindowId) -> spellbar_platform::Result<()> {
        Ok(())
    }

    fn close(&self, _window: WindowId) -> spellbar_platform::Result<()> {
        Ok(())
    }

    fn focus(&self, window: WindowId) -> spellbar_platform::Result<()> {
        self.0.focused.lock().expect("focused").push(window);
        *self.0.front.lock().expect("front") = Some(window);
        Ok(())
    }

    fn quit_app(&self, _window: WindowId) -> spellbar_platform::Result<()> {
        Ok(())
    }
}

struct Host {
    desk: Arc<Desk>,
    apps: Vec<AppEntry>,
    launched: Mutex<Vec<String>>,
    opened: Mutex<Vec<String>>,
    failures: Mutex<Vec<String>>,
    /// Whether opening a URL makes a new window, or loads it in the browser window in front.
    urls_open_windows: bool,
}

fn entry(id: &str, name: &str) -> AppEntry {
    AppEntry {
        id: AppId::new(id),
        name: name.into(),
        keywords: Vec::new(),
        path: PathBuf::from(format!("/usr/share/applications/{id}")),
        kind: AppKind::DesktopEntry,
        description: None,
        icon: IconRef::None,
    }
}

impl WindowHost for Host {
    fn hide_bar(&self) {}

    fn show_failure(&self, message: &str) {
        self.failures
            .lock()
            .expect("failures")
            .push(message.to_owned());
    }

    fn present_app(&self, app: &WindowApp) -> AppLook {
        AppLook {
            name: app.name.clone(),
            icon: Icon::Glyph { name: "app".into() },
        }
    }

    fn open_settings(&self) {}

    fn installed_app(&self, app: &WindowApp) -> Option<AppEntry> {
        self.apps
            .iter()
            .find(|entry| is_installed_app(entry, app))
            .cloned()
    }

    fn find_app(&self, name: &str) -> Option<AppEntry> {
        self.apps
            .iter()
            .find(|entry| entry.id.as_str() == name || entry.name.eq_ignore_ascii_case(name))
            .cloned()
    }

    fn launch_app(&self, app: &AppEntry) -> Result<(), String> {
        self.launched
            .lock()
            .expect("launched")
            .push(app.id.as_str().to_owned());
        let stem = app.id.as_str().trim_end_matches(".desktop").to_owned();
        self.desk.add(&stem, &app.name);
        Ok(())
    }

    fn open_path(&self, path: &Path) -> Result<(), String> {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        self.opened
            .lock()
            .expect("opened")
            .push(path.display().to_string());
        self.desk.add("editor", &format!("{name} — Editor"));
        Ok(())
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        self.opened.lock().expect("opened").push(url.to_owned());
        if self.urls_open_windows {
            self.desk.add("browser", url);
        } else {
            // The browser loads it in its window and comes to the front.
            let browser = self
                .desk
                .windows
                .lock()
                .expect("windows")
                .iter()
                .find(|(window, _)| window.app.name == "browser")
                .map(|(window, _)| window.id);
            if let Some(browser) = browser {
                self.desk.set_title(browser, url);
                *self.desk.front.lock().expect("front") = Some(browser);
            }
        }
        Ok(())
    }
}

struct Fixture {
    desk: Arc<Desk>,
    host: Arc<Host>,
    custom: Arc<CustomWindows>,
    _dir: tempfile::TempDir,
}

fn fixture(text: &str, urls_open_windows: bool) -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("window-layouts.toml");
    std::fs::write(&path, text).expect("write file");
    let desk = Desk::new();
    let host = Arc::new(Host {
        desk: Arc::clone(&desk),
        apps: vec![
            entry("org.example.Terminal.desktop", "Terminal"),
            entry("code.desktop", "Code"),
        ],
        launched: Mutex::new(Vec::new()),
        opened: Mutex::new(Vec::new()),
        failures: Mutex::new(Vec::new()),
        urls_open_windows,
    });
    let manager = WindowManager::new(Arc::new(System(Arc::clone(&desk))), host.clone());
    let store = Arc::new(WindowLayoutStore::open(UserFile::new(path)));
    let custom = CustomWindows::with_timing(
        store,
        manager,
        Timing {
            launch: Duration::from_millis(400),
            settle: Duration::from_millis(60),
            poll: Duration::from_millis(10),
        },
    );
    Fixture {
        desk,
        host,
        custom,
        _dir: dir,
    }
}

const FILE: &str = r#"
# my layouts
[[commands]]
name = "Left 60%"
width = "60%"

[[commands]]
name = "Right Half on Two"   # keep me
position = "right-half"
display = 2
gap = 10

[[commands]]
name = "Broken"
width = "160%"

[[layouts]]
name = "Coding"

[[layouts.slots]]
app = "code.desktop"
position = "left-half"

[[layouts.slots]]
app = "Terminal"
display = 2
x = 0
y = "50%"
width = 1.0
height = "50%"

[[layouts]]
name = "Empty"
"#;

#[test]
fn the_file_reads_commands_layouts_and_problems() {
    let file = WindowLayoutsFile::parse(FILE).expect("parses");
    let commands: Vec<_> = file.commands().collect();
    assert_eq!(commands.len(), 2);
    assert_eq!(commands[0].id, "left-60");
    assert_eq!(
        commands[0].placement,
        Placement::Region(Region {
            width: Length::Fraction(0.6),
            ..Region::default()
        })
    );
    assert_eq!(commands[0].display, DisplayChoice::Current);
    assert_eq!(commands[1].placement, Placement::Layout(Layout::RightHalf));
    assert_eq!(commands[1].display, DisplayChoice::Number(2));
    assert_eq!(commands[1].gap, Some(10));

    let layouts: Vec<_> = file.layouts().collect();
    assert_eq!(layouts.len(), 1);
    assert_eq!(layouts[0].slots.len(), 2);
    assert_eq!(layouts[0].slots[0].display, DisplayChoice::PRIMARY);
    assert_eq!(
        layouts[0].slots[1].placement,
        Placement::Region(Region {
            x: Length::Pixels(0),
            y: Length::Fraction(0.5),
            width: Length::Fraction(1.0),
            height: Length::Fraction(0.5),
        })
    );

    let problems: Vec<String> = file.problems().iter().map(ToString::to_string).collect();
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].starts_with("“Broken”: `width`"), "{problems:?}");
    assert_eq!(problems[1], "“Empty”: has no [[layouts.slots]]");
}

#[test]
fn slots_need_exactly_one_target() {
    let text = "[[layouts]]\nname = \"A\"\n[[layouts.slots]]\napp = \"x\"\nurl = \"https://a\"\n\
                [[layouts]]\nname = \"B\"\n[[layouts.slots]]\ntitle = \"x\"\n";
    let file = WindowLayoutsFile::parse(text).expect("parses");
    let problems: Vec<String> = file.problems().iter().map(ToString::to_string).collect();
    assert_eq!(
        problems,
        [
            "“A”: slot 1: names more than one of `app`, `file` and `url`",
            "“B”: slot 1: needs an `app`, a `file` or a `url`",
        ]
    );
}

#[test]
fn editing_keeps_comments_and_round_trips() {
    let mut file = WindowLayoutsFile::parse(FILE).expect("parses");
    let mut fields = CommandFields::from(file.commands().nth(1).expect("second"));
    fields.display = "current".into();
    fields.gap = None;
    let saved = file.save_command(&fields).expect("saved");
    assert_eq!(saved.display, DisplayChoice::Current);
    let text = file.to_text();
    assert!(text.contains("# my layouts"));
    assert!(text.contains("# keep me"), "{text}");
    assert!(!text.contains("gap = 10"));

    let new = file
        .save_command(&CommandFields {
            name: "Center 80%".into(),
            display: "primary".into(),
            region: RegionFields {
                x: "10%".into(),
                y: "10%".into(),
                width: "80%".into(),
                height: "80%".into(),
            },
            ..CommandFields::default()
        })
        .expect("added");
    assert_eq!(new.id, "center-80");
    assert_eq!(new.display, DisplayChoice::PRIMARY);

    let layout = file
        .save_layout(&LayoutFields {
            id: String::new(),
            name: "Reading".into(),
            slots: vec![
                SlotFields {
                    kind: "url".into(),
                    target: "https://example.com".into(),
                    title: "Example".into(),
                    display: "current".into(),
                    position: "maximize".into(),
                    region: RegionFields::default(),
                },
                SlotFields {
                    kind: "file".into(),
                    target: "~/notes.md".into(),
                    title: String::new(),
                    display: "2".into(),
                    position: String::new(),
                    region: RegionFields::default(),
                },
            ],
        })
        .expect("added");
    let again = WindowLayoutsFile::parse(&file.to_text()).expect("parses again");
    let read = again
        .layouts()
        .find(|other| other.id == layout.id)
        .expect("kept");
    assert_eq!(read, &layout);
    assert_eq!(read.slots[0].display, DisplayChoice::Current);
    assert_eq!(read.slots[1].display, DisplayChoice::Number(2));
    assert_eq!(
        again.commands().find(|command| command.id == "center-80"),
        Some(&new)
    );

    file.remove_layout(&layout.id).expect("removed");
    file.remove_command("center-80").expect("removed");
    assert!(file.remove_command("center-80").is_err());
    assert_eq!(file.layouts().count(), 1);
}

#[test]
fn invalid_fields_are_refused() {
    let mut file = WindowLayoutsFile::default();
    let refuse = |fields: CommandFields| {
        WindowLayoutsFile::default()
            .save_command(&fields)
            .expect_err("refused")
            .to_string()
    };
    let valid = CommandFields {
        name: "A".into(),
        display: "current".into(),
        ..CommandFields::default()
    };
    assert_eq!(
        refuse(CommandFields {
            name: " ".into(),
            ..valid.clone()
        }),
        "Give the command a name"
    );
    assert!(
        refuse(CommandFields {
            position: "upside-down".into(),
            ..valid.clone()
        })
        .contains("not a built-in position")
    );
    assert!(
        refuse(CommandFields {
            display: "0".into(),
            ..valid.clone()
        })
        .contains("not a display")
    );
    assert!(
        refuse(CommandFields {
            gap: Some(65),
            ..valid.clone()
        })
        .contains("gap")
    );
    assert!(
        refuse(CommandFields {
            region: RegionFields {
                width: "abc".into(),
                ..RegionFields::default()
            },
            ..valid.clone()
        })
        .starts_with("Width:")
    );
    assert!(file.save_command(&valid).is_ok());
    let error = file
        .save_layout(&LayoutFields {
            name: "L".into(),
            ..LayoutFields::default()
        })
        .expect_err("no slots");
    assert_eq!(error.to_string(), "Add at least one window");
    let error = file
        .save_layout(&LayoutFields {
            name: "L".into(),
            slots: vec![SlotFields {
                kind: "url".into(),
                target: "example.com".into(),
                display: "1".into(),
                ..SlotFields::default()
            }],
            ..LayoutFields::default()
        })
        .expect_err("not a URL");
    assert!(error.to_string().starts_with("Window 1: Enter a whole URL"));
}

#[test]
fn custom_commands_place_the_front_window_on_their_display() {
    let fixture = fixture(FILE, true);
    let window = fixture.desk.add("notes", "Notes");
    fixture.custom.manager.note_front_window();
    let commands = fixture.custom.commands();

    fixture.custom.run_command(&commands[0]).expect("runs");
    wait_until(|| fixture.desk.frame(window) == Rect::new(0, 0, 1200, 1000));

    // The right half of display 2, with its own gap of 10.
    fixture.custom.run_command(&commands[1]).expect("runs");
    wait_until(|| fixture.desk.frame(window) == Rect::new(2505, 10, 485, 980));
}

#[test]
fn a_command_for_a_missing_display_says_so() {
    let fixture = fixture(
        "[[commands]]\nname = \"Third\"\ndisplay = 3\nposition = \"maximize\"\n",
        true,
    );
    fixture.desk.add("notes", "Notes");
    fixture.custom.manager.note_front_window();
    let command = &fixture.custom.commands()[0];
    fixture.custom.run_command(command).expect("runs");
    wait_until(|| {
        fixture.host.failures.lock().expect("failures").as_slice() == ["Display 3 Is Not Connected"]
    });
}

#[test]
fn layouts_use_open_windows_and_launch_the_rest() {
    let fixture = fixture(FILE, true);
    let code = fixture.desk.add("code", "main.rs — Code");
    fixture
        .custom
        .manager
        .set_preferences(WindowPreferences { gap: 0 });
    let layout = fixture.custom.layouts()[0].clone();
    fixture.custom.arrange(&layout).expect("arranged");

    assert_eq!(
        fixture.host.launched.lock().expect("launched").as_slice(),
        ["org.example.Terminal.desktop"],
        "Code was open; only Terminal is started"
    );
    assert_eq!(fixture.desk.frame(code), Rect::new(0, 0, 1000, 1000));
    let terminal = fixture
        .desk
        .windows
        .lock()
        .expect("windows")
        .iter()
        .find(|(window, _)| window.app.name == "org.example.Terminal")
        .map(|(window, _)| window.id)
        .expect("terminal opened");
    assert_eq!(
        fixture.desk.frame(terminal),
        Rect::new(2000, 500, 1000, 500)
    );
    assert_eq!(
        fixture.desk.focused.lock().expect("focused").last(),
        Some(&code),
        "the first slot ends up in front"
    );
}

#[test]
fn files_and_urls_find_their_windows() {
    let dir = tempfile::tempdir().expect("temp dir");
    let notes = dir.path().join("notes.md");
    std::fs::write(&notes, "hi").expect("write");
    let text = format!(
        "[[layouts]]\nname = \"Read\"\n\
         [[layouts.slots]]\nfile = '{}'\nposition = \"left-half\"\n\
         [[layouts.slots]]\nurl = \"https://example.com\"\nposition = \"right-half\"\n",
        notes.display()
    );
    let fixture = fixture(&text, false);
    // The browser is open: the URL loads in its window, which is in front.
    let browser = fixture.desk.add("browser", "Start Page");
    let layout = fixture.custom.layouts()[0].clone();
    fixture.custom.arrange(&layout).expect("arranged");
    let editor = fixture
        .desk
        .windows
        .lock()
        .expect("windows")
        .iter()
        .find(|(window, _)| window.title.starts_with("notes.md"))
        .map(|(window, _)| window.id)
        .expect("editor opened");
    assert_eq!(fixture.desk.frame(editor), Rect::new(0, 0, 1000, 1000));
    assert_eq!(fixture.desk.frame(browser), Rect::new(1000, 0, 1000, 1000));

    // Run again: the file's window is known by its title, so nothing opens twice; the URL
    // has no title to look for, so it opens again.
    fixture.host.opened.lock().expect("opened").clear();
    fixture.custom.arrange(&layout).expect("arranged");
    assert_eq!(
        fixture.host.opened.lock().expect("opened").as_slice(),
        ["https://example.com"]
    );
}

#[test]
fn layouts_report_what_did_not_open() {
    let fixture = fixture(
        "[[layouts]]\nname = \"L\"\n[[layouts.slots]]\napp = \"Nonexistent\"\n\
         [[layouts.slots]]\nfile = \"/no/such/file.txt\"\n",
        true,
    );
    let layout = fixture.custom.layouts()[0].clone();
    let Err(Failure(message)) = fixture.custom.arrange(&layout) else {
        panic!("should fail");
    };
    assert_eq!(message, "2 Windows of “L” Could Not Be Arranged");
}

#[test]
fn the_arrangement_is_saved_as_a_layout() {
    let fixture = fixture("", true);
    let code = fixture.desk.add("code", "Code");
    let terminal = fixture.desk.add("org.example.Terminal", "Terminal");
    let system = System(Arc::clone(&fixture.desk));
    system
        .set_frame(code, Rect::new(0, 0, 1200, 1000))
        .expect("moved");
    system
        .set_frame(terminal, Rect::new(2000, 0, 1000, 500))
        .expect("moved");
    let outcome = commands(&fixture.custom)[0]
        .clone()
        .pipe_run(&["Work"])
        .expect("saved");
    assert!(matches!(
        outcome,
        Outcome::Action(ActionOutcome::Toast { ref message, .. }) if message == "Saved “Work” with 2 windows"
    ));
    let layout = fixture.custom.layouts()[0].clone();
    assert_eq!(layout.name, "Work");
    assert_eq!(
        layout.slots[0].target,
        SlotTarget::App("code.desktop".into()),
        "the installed app's ID"
    );
    assert_eq!(layout.slots[0].display, DisplayChoice::PRIMARY);
    assert_eq!(
        layout.slots[0].placement,
        Placement::Region(Region {
            width: Length::Fraction(0.6),
            ..Region::default()
        })
    );
    assert_eq!(layout.slots[1].display, DisplayChoice::Number(2));
    assert_eq!(
        layout.slots[1].placement,
        Placement::Region(Region {
            height: Length::Fraction(0.5),
            ..Region::default()
        })
    );
}

#[test]
fn entries_are_items_with_stable_ids() {
    let fixture = fixture(FILE, true);
    let provider = CustomWindowsProvider::new(&fixture.custom);
    let items = provider.items();
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "window-custom:command/left-60",
            "window-custom:command/right-half-on-two",
            "window-custom:layout/coding",
        ]
    );
    assert_eq!(
        items[1].subtitle.as_deref(),
        Some("Window Management · Right Half · Display 2")
    );
    assert_eq!(
        items[2].subtitle.as_deref(),
        Some("Window Layout · 2 windows")
    );
    assert!(Arc::ptr_eq(&items, &provider.items()), "cached");

    let outcome = provider
        .perform(&items[2], DELETE, &ActionContext::default())
        .expect("asks");
    assert!(matches!(
        outcome,
        Outcome::Action(ActionOutcome::Confirm { .. })
    ));
    let context = ActionContext {
        confirmed: true,
        ..ActionContext::default()
    };
    provider
        .perform(&items[2], DELETE, &context)
        .expect("deletes");
    assert_eq!(provider.items().len(), 2);
}

/// Runs a command with `arguments`, as the bar does.
trait PipeRun {
    fn pipe_run(self, arguments: &[&str]) -> Result<Outcome, ActionError>;
}

impl PipeRun for Command {
    fn pipe_run(self, arguments: &[&str]) -> Result<Outcome, ActionError> {
        let provider = spellbar_core::providers::CommandsProvider::new(
            "test",
            SectionKind::Commands,
            vec![self],
        );
        let item = provider.items()[0].clone();
        let context = ActionContext {
            arguments: arguments.iter().map(|value| (*value).to_owned()).collect(),
            ..ActionContext::default()
        };
        provider.perform(&item, "run", &context)
    }
}

fn wait_until(done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "timed out waiting"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
