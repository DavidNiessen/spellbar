use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use spellbar_core::protocol::{Accessory, Icon, View};
use spellbar_core::{ActionContext, ActionOutcome, Outcome, Provider, ViewController};
use spellbar_platform::menus::{MenuItem, MenuShortcut};
use spellbar_platform::window::geometry::{Display, Rect};
use spellbar_platform::window::{WindowApp, WindowId, WindowInfo, WindowState};
use spellbar_platform::{Error as PlatformError, Permission};

use super::*;
use crate::window::{AppLook, WindowHost, WindowManager, WindowSystem};

const EDITOR: WindowId = WindowId::from_raw(7);

struct Windows {
    focused: Mutex<Vec<WindowId>>,
}

impl WindowSystem for Windows {
    fn front_window(&self) -> spellbar_platform::Result<Option<WindowId>> {
        Ok(Some(EDITOR))
    }

    fn windows(&self) -> spellbar_platform::Result<Vec<WindowInfo>> {
        Ok(vec![WindowInfo {
            id: EDITOR,
            title: "notes.txt".into(),
            app: WindowApp {
                name: "Editor".into(),
                id: "org.example.Editor".into(),
                instance: None,
                pid: Some(42),
                path: None,
            },
            minimized: false,
            other_desktop: None,
        }])
    }

    fn state(&self, _window: WindowId) -> spellbar_platform::Result<WindowState> {
        Ok(WindowState {
            frame: Rect::new(0, 0, 100, 100),
            maximized: false,
            fullscreen: false,
            minimized: false,
        })
    }

    fn set_frame(&self, _window: WindowId, _frame: Rect) -> spellbar_platform::Result<()> {
        Ok(())
    }

    fn displays(&self) -> spellbar_platform::Result<Vec<Display>> {
        Ok(Vec::new())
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
        self.focused.lock().expect("focused").push(window);
        Ok(())
    }

    fn quit_app(&self, _window: WindowId) -> spellbar_platform::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Host {
    hidden: Mutex<u32>,
    failures: Mutex<Vec<String>>,
}

impl WindowHost for Host {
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

#[derive(Default)]
struct Menus {
    reads: Mutex<u32>,
    pressed: Mutex<Vec<(WindowId, String)>>,
    failure: Mutex<Option<fn() -> PlatformError>>,
}

fn item(path: &[&str], enabled: bool, shortcut: Option<&str>) -> MenuItem {
    MenuItem {
        path: path.iter().map(|part| (*part).to_owned()).collect(),
        enabled,
        checked: path.last() == Some(&"Word Wrap"),
        shortcut: shortcut.and_then(MenuShortcut::parse),
        id: path.join("/"),
    }
}

impl MenuSystem for Menus {
    fn menu_items(&self, _window: WindowId) -> spellbar_platform::Result<Vec<MenuItem>> {
        *self.reads.lock().expect("reads") += 1;
        if let Some(failure) = *self.failure.lock().expect("failure") {
            return Err(failure());
        }
        Ok(vec![
            item(&["File", "Open…"], true, Some("Ctrl+O")),
            item(&["File", "Export", "PDF"], true, Some("Ctrl+Shift+E")),
            item(&["File", "Print"], false, None),
            item(&["View", "Word Wrap"], true, None),
        ])
    }

    fn press(&self, window: WindowId, id: &str) -> spellbar_platform::Result<()> {
        self.pressed
            .lock()
            .expect("pressed")
            .push((window, id.to_owned()));
        Ok(())
    }
}

struct Fixture {
    windows: Arc<Windows>,
    host: Arc<Host>,
    menus: Arc<Menus>,
    search: Arc<MenuSearch>,
}

fn fixture() -> Fixture {
    let windows = Arc::new(Windows {
        focused: Mutex::new(Vec::new()),
    });
    let host = Arc::new(Host::default());
    let manager = WindowManager::new(windows.clone(), host.clone());
    manager.note_front_window();
    let menus = Arc::new(Menus::default());
    let search = MenuSearch::new(manager, menus.clone());
    Fixture {
        windows,
        host,
        menus,
        search,
    }
}

fn wait_until(done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(5), "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Opens the view and waits until it read the menus.
fn opened(search: &Arc<MenuSearch>) -> MenuSearchView {
    let view = MenuSearchView::new(Arc::clone(search));
    view.load();
    wait_until(|| matches!(view.state(), State::Ready(_)));
    view
}

fn rows(view: &mut MenuSearchView) -> Vec<ListItem> {
    let View::List(list) = view.render("") else {
        panic!("a list");
    };
    list.sections
        .into_iter()
        .flat_map(|section| section.items)
        .collect()
}

#[test]
fn menu_items_are_listed_with_paths_shortcuts_and_states() {
    let fixture = fixture();
    let mut view = opened(&fixture.search);
    let rows = rows(&mut view);
    let titles: Vec<&str> = rows.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "File › Open…",
            "File › Export › PDF",
            "File › Print",
            "View › Word Wrap"
        ]
    );
    let label = if cfg!(target_os = "macos") {
        "⌃⇧E"
    } else {
        "Ctrl+Shift+E"
    };
    assert_eq!(
        rows[1].accessories,
        [Accessory::Text { text: label.into() }]
    );
    assert_eq!(
        rows[2].accessories,
        [Accessory::Tag {
            text: "Disabled".into()
        }]
    );
    assert_eq!(rows[3].accessories, [Accessory::Tag { text: "✓".into() }]);
    assert_eq!(
        rows[0].icon,
        Icon::App {
            app_id: "org.example.Editor".into()
        }
    );
}

#[test]
fn choosing_an_item_returns_to_the_app_first() {
    let fixture = fixture();
    let mut view = opened(&fixture.search);
    let outcome = view
        .perform("File/Export/PDF", CHOOSE, &ActionContext::default())
        .expect("chosen");
    assert!(matches!(outcome, Outcome::Action(ActionOutcome::Close)));
    assert_eq!(*fixture.host.hidden.lock().expect("hidden"), 1);
    wait_until(|| !fixture.menus.pressed.lock().expect("pressed").is_empty());
    assert_eq!(
        fixture.menus.pressed.lock().expect("pressed").as_slice(),
        [(EDITOR, "File/Export/PDF".to_owned())]
    );
    assert_eq!(
        fixture.windows.focused.lock().expect("focused").as_slice(),
        [EDITOR]
    );

    let error = view
        .perform("File/Print", CHOOSE, &ActionContext::default())
        .expect_err("disabled");
    assert_eq!(error.to_string(), "“Print” is not available right now");
}

#[test]
fn menus_are_kept_per_app_and_read_again() {
    let fixture = fixture();
    let _ = opened(&fixture.search);
    // The next view shows the kept menus at once, while it reads them again.
    let mut view = MenuSearchView::new(Arc::clone(&fixture.search));
    assert!(matches!(view.state(), State::Loading(Some(_))));
    assert_eq!(rows(&mut view).len(), 4);
    view.load();
    wait_until(|| *fixture.menus.reads.lock().expect("reads") == 2);
}

#[test]
fn missing_permission_offers_to_allow_it() {
    let fixture = fixture();
    *fixture.menus.failure.lock().expect("failure") =
        Some(|| PlatformError::PermissionDenied(Permission::Accessibility));
    let mut view = opened(&fixture.search);
    let rows = rows(&mut view);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Allow Accessibility Access");

    *fixture.menus.failure.lock().expect("failure") =
        Some(|| PlatformError::Unsupported("wayland does not allow it".into()));
    let mut view = opened(&fixture.search);
    let View::List(list) = view.render("") else {
        panic!("a list");
    };
    let empty = list.empty.expect("an empty view");
    assert_eq!(empty.title, "Menus Can't Be Read Here");
    assert_eq!(
        empty.description.as_deref(),
        Some("Wayland does not allow it.")
    );
}

#[test]
fn root_search_shows_kept_items_only_when_asked() {
    let fixture = fixture();
    let provider = MenuItemsProvider::new(&fixture.search);
    fixture.search.follow_front_window();
    fixture.search.manager.note_front_window();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        *fixture.menus.reads.lock().expect("reads"),
        0,
        "nothing is read while menu items are not in root search"
    );
    assert!(provider.query_items("pdf").is_empty());

    fixture.search.set_in_root(true);
    fixture.search.manager.note_front_window();
    wait_until(|| !provider.query_items("export").is_empty());
    let items = provider.query_items("export pdf");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "PDF");
    assert_eq!(
        items[0].subtitle.as_deref(),
        Some("Editor · File › Export › PDF")
    );
    assert!(
        provider.query_items("print").is_empty(),
        "disabled items stay out of root search"
    );
    provider
        .perform(&items[0], CHOOSE, &ActionContext::default())
        .expect("chosen");
    wait_until(|| !fixture.menus.pressed.lock().expect("pressed").is_empty());

    // Opening the bar again soon after does not read the menus again.
    let reads = *fixture.menus.reads.lock().expect("reads");
    fixture.search.manager.note_front_window();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(*fixture.menus.reads.lock().expect("reads"), reads);
    assert!(fixture.host.failures.lock().expect("failures").is_empty());
}
