use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use spellbar_core::protocol::{ListView, View};
use spellbar_core::{ActionContext, ActionOutcome, Provider, ViewController};

use super::*;

#[derive(Default)]
struct FakeHost {
    opened: Mutex<Vec<(Option<Browser>, String)>>,
}

impl BrowserHost for FakeHost {
    fn app(&self, browser: Browser) -> Option<BrowserApp> {
        (browser == Browser::Firefox).then(|| BrowserApp {
            name: "Firefox".into(),
            icon: Icon::App {
                app_id: "firefox.desktop".into(),
            },
        })
    }

    fn open(&self, browser: Option<Browser>, url: &str) -> Result<(), String> {
        self.opened
            .lock()
            .expect("opened")
            .push((browser, url.into()));
        Ok(())
    }

    fn can_list_tabs(&self) -> bool {
        false
    }

    fn tabs(&self) -> Result<Vec<Tab>, String> {
        Err("not here".into())
    }

    fn focus_tab(&self, _tab: &Tab) -> Result<(), String> {
        Ok(())
    }
}

const CHROME_BOOKMARKS: &str = r#"{
  "roots": {
    "bookmark_bar": {"name": "Bookmarks bar", "type": "folder", "children": [
      {"type": "url", "name": "Spellbar", "url": "https://spellbar.example/", "date_added": "13300000000000000"},
      {"type": "folder", "name": "Work", "children": [
        {"type": "url", "name": "Tracker", "url": "https://tracker.example/board"}
      ]}
    ]},
    "other": {"name": "Other bookmarks", "type": "folder", "children": [
      {"type": "url", "name": "Shared", "url": "https://shared.example/"}
    ]},
    "synced": {"name": "Mobile bookmarks", "type": "folder", "children": []}
  }
}"#;

/// A Firefox profile with a `places.sqlite` in WAL mode, the last rows only in the log.
fn firefox_profile(dir: &Path) {
    fs::create_dir_all(dir).expect("profile");
    let connection = rusqlite::Connection::open(dir.join("places.sqlite")).expect("db");
    connection
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA wal_autocheckpoint = 0;
             CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT, title TEXT,
                 visit_count INTEGER, hidden INTEGER DEFAULT 0, last_visit_date INTEGER);
             CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER,
                 parent INTEGER, position INTEGER, title TEXT, guid TEXT, dateAdded INTEGER);
             INSERT INTO moz_bookmarks VALUES (1, 2, NULL, 0, 0, '', 'root________', 0);
             INSERT INTO moz_bookmarks VALUES (2, 2, NULL, 1, 0, 'toolbar', 'toolbar_____', 0);
             INSERT INTO moz_bookmarks VALUES (3, 2, NULL, 2, 0, 'Recipes', 'abcdefghijkl', 0);
             INSERT INTO moz_places VALUES (10, 'https://soup.example/', 'Soup', 3, 0, 1700000000000000);
             INSERT INTO moz_places VALUES (11, 'https://shared.example/', 'Shared', 1, 0, 1700000100000000);
             INSERT INTO moz_places VALUES (12, 'place:sort=8', 'Recent', 0, 0, NULL);
             INSERT INTO moz_places VALUES (13, 'https://hidden.example/', 'Hidden', 1, 1, 1700000200000000);
             INSERT INTO moz_bookmarks VALUES (20, 1, 10, 3, 0, 'Soup', 'b1', 1690000000000000);
             INSERT INTO moz_bookmarks VALUES (21, 1, 11, 2, 1, 'Shared', 'b2', 0);
             INSERT INTO moz_bookmarks VALUES (22, 1, 12, 2, 2, 'Recent', 'b3', 0);",
        )
        .expect("fixture");
    // Kept open on purpose: the rows stay in the write-ahead log, as with a running browser.
    std::mem::forget(connection);
}

/// A home with Chrome (two profiles) and Firefox, as on Linux.
fn home() -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("home");
    let chrome = home.path().join(".config/google-chrome");
    fs::create_dir_all(chrome.join("Default")).expect("default");
    fs::create_dir_all(chrome.join("Profile 1")).expect("profile 1");
    fs::write(
        chrome.join("Local State"),
        r#"{"profile": {"info_cache": {"Default": {"name": "Personal"}, "Profile 1": {"name": "Work"}, "Profile 9": {"name": "Gone"}}}}"#,
    )
    .expect("local state");
    fs::write(chrome.join("Default/Bookmarks"), CHROME_BOOKMARKS).expect("bookmarks");
    let firefox = home.path().join(".mozilla/firefox");
    firefox_profile(&firefox.join("abcd.default-release"));
    fs::write(
        firefox.join("profiles.ini"),
        "[General]\nStartWithLastProfile=1\n\n[Profile0]\nName=default-release\nIsRelative=1\nPath=abcd.default-release\nDefault=1\n\n[Profile1]\nName=missing\nIsRelative=1\nPath=nothing-here\n",
    )
    .expect("profiles.ini");
    home
}

fn browsers(home: &Path, host: Arc<FakeHost>) -> Arc<Browsers> {
    Browsers::new(
        host,
        Os::Linux,
        Folders {
            home: Some(home.to_path_buf()),
            ..Folders::default()
        },
    )
}

#[test]
fn finds_profiles_per_system() {
    let folders = Folders {
        home: Some("/Users/ada".into()),
        local_app_data: Some("C:/Users/ada/AppData/Local".into()),
        app_data: Some("C:/Users/ada/AppData/Roaming".into()),
    };
    assert_eq!(
        Browser::Brave.roots(Os::MacOs, &folders),
        vec![Path::new(
            "/Users/ada/Library/Application Support/BraveSoftware/Brave-Browser"
        )]
    );
    assert_eq!(
        Browser::Edge.roots(Os::Windows, &folders),
        vec![Path::new(
            "C:/Users/ada/AppData/Local/Microsoft/Edge/User Data"
        )]
    );
    assert_eq!(
        Browser::Firefox.roots(Os::Windows, &folders)[0],
        Path::new("C:/Users/ada/AppData/Roaming/Mozilla/Firefox")
    );
    assert!(Browser::Safari.roots(Os::Linux, &folders).is_empty());
    assert_eq!(Browser::Firefox.roots(Os::Linux, &folders).len(), 3);

    let home = home();
    let found: Vec<(Browser, String)> = locations::profiles(
        Os::Linux,
        &Folders {
            home: Some(home.path().to_path_buf()),
            ..Folders::default()
        },
    )
    .into_iter()
    .map(|profile| (profile.browser, profile.name))
    .collect();
    assert_eq!(
        found,
        vec![
            (Browser::Chrome, "Personal".into()),
            (Browser::Chrome, "Work".into()),
            (Browser::Firefox, "default-release".into()),
        ]
    );
}

#[test]
fn reads_chromium_bookmarks_with_their_folders() {
    let bookmarks = chromium::bookmarks(CHROME_BOOKMARKS);
    let read: Vec<(&str, &str)> = bookmarks
        .iter()
        .map(|b| (b.title.as_str(), b.folder.as_str()))
        .collect();
    assert_eq!(
        read,
        vec![
            ("Spellbar", "Bookmarks bar"),
            ("Tracker", "Bookmarks bar › Work"),
            ("Shared", "Other bookmarks"),
        ]
    );
    // 13300000000000000 µs after 1601 is 2022-06-14.
    assert_eq!(bookmarks[0].added_ms, 1_655_526_400_000);
    assert!(chromium::bookmarks("not json").is_empty());
}

#[test]
fn reads_firefox_bookmarks_and_history_from_a_locked_database() {
    let home = home();
    let profile = home.path().join(".mozilla/firefox/abcd.default-release");
    let bookmarks = firefox::bookmarks(&profile).expect("bookmarks");
    let read: Vec<(&str, &str, &str)> = bookmarks
        .iter()
        .map(|b| (b.title.as_str(), b.url.as_str(), b.folder.as_str()))
        .collect();
    assert_eq!(
        read,
        vec![
            ("Shared", "https://shared.example/", "Bookmarks Toolbar"),
            (
                "Soup",
                "https://soup.example/",
                "Bookmarks Toolbar › Recipes"
            ),
        ]
    );
    assert_eq!(bookmarks[1].added_ms, 1_690_000_000_000);
    let history = firefox::history(&profile, 10).expect("history");
    let urls: Vec<&str> = history.iter().map(|v| v.url.as_str()).collect();
    assert_eq!(
        urls,
        vec!["https://shared.example/", "https://soup.example/"]
    );
    assert_eq!(history[1].visits, 3);
    assert_eq!(history[1].last_visit_ms, 1_700_000_000_000);
}

#[test]
fn reads_profiles_ini() {
    let profiles = firefox::parse_profiles_ini(
        "[Install4F96D1932A9F858E]\nDefault=x.default\n[Profile0]\nName=work\nIsRelative=0\nPath=C:\\Firefox\\work\n[Profile1]\nPath=y.dev\n",
    );
    assert_eq!(
        profiles,
        vec![
            ("work".into(), "C:/Firefox/work".into(), false),
            ("y.dev".into(), "y.dev".into(), true),
        ]
    );
}

#[test]
fn reads_safari_bookmarks() {
    let dir = tempfile::tempdir().expect("dir");
    let leaf = |title: &str, url: &str| {
        let mut uri = plist::Dictionary::new();
        uri.insert("title".into(), title.into());
        let mut leaf = plist::Dictionary::new();
        leaf.insert("WebBookmarkType".into(), "WebBookmarkTypeLeaf".into());
        leaf.insert("URLString".into(), url.into());
        leaf.insert("URIDictionary".into(), plist::Value::Dictionary(uri));
        plist::Value::Dictionary(leaf)
    };
    let list = |title: &str, children: Vec<plist::Value>| {
        let mut list = plist::Dictionary::new();
        list.insert("WebBookmarkType".into(), "WebBookmarkTypeList".into());
        list.insert("Title".into(), title.into());
        list.insert("Children".into(), plist::Value::Array(children));
        plist::Value::Dictionary(list)
    };
    let root = list(
        "",
        vec![
            list(
                "BookmarksBar",
                vec![leaf("Apple", "https://apple.example/")],
            ),
            list(
                "com.apple.ReadingList",
                vec![leaf("Article", "https://read.example/")],
            ),
        ],
    );
    let file = dir.path().join("Bookmarks.plist");
    root.to_file_binary(&file).expect("plist");
    let bookmarks = safari::bookmarks(&file).expect("bookmarks");
    let read: Vec<(&str, &str)> = bookmarks
        .iter()
        .map(|b| (b.title.as_str(), b.folder.as_str()))
        .collect();
    assert_eq!(
        read,
        vec![("Apple", "Favorites"), ("Article", "Reading List")]
    );
}

#[test]
fn bookmarks_show_in_root_search_once_each_and_open_in_their_browser() {
    let home = home();
    let host = Arc::new(FakeHost::default());
    let browsers = browsers(home.path(), host.clone());
    browsers.reload();
    let provider = BrowsersProvider::new(&browsers);
    let items = provider.items();
    let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
    // "Shared" is in Chrome and Firefox; Chrome comes first.
    assert_eq!(titles, vec!["Spellbar", "Tracker", "Shared", "Soup"]);
    let soup = &items[3];
    assert_eq!(
        soup.subtitle.as_deref(),
        Some("soup.example · Bookmarks Toolbar › Recipes")
    );
    assert_eq!(soup.actions[0].title, "Open in Firefox");
    let shared = &items[2];
    assert_eq!(shared.actions[0].title, "Open in Google Chrome");
    provider
        .perform(soup, "open", &ActionContext::default())
        .expect("open");
    provider
        .perform(shared, "open-default", &ActionContext::default())
        .expect("open");
    assert_eq!(
        *host.opened.lock().expect("opened"),
        vec![
            (Some(Browser::Firefox), "https://soup.example/".into()),
            (None, "https://shared.example/".into()),
        ]
    );
    let markdown = provider
        .perform(soup, "copy-markdown", &ActionContext::default())
        .expect("copy")
        .into_action();
    assert_eq!(
        markdown,
        Some(ActionOutcome::CopyText {
            text: "[Soup](https://soup.example/)".into()
        })
    );

    let sources = browsers.sources();
    assert_eq!(
        sources
            .iter()
            .map(|source| (source.profile.as_str(), source.bookmarks))
            .collect::<Vec<_>>(),
        vec![("Personal", 3), ("Work", 0), ("", 2)]
    );

    browsers.set_preferences(BrowserPreferences {
        bookmarks_in_root: false,
        history_in_root: false,
    });
    assert!(provider.items().is_empty());
}

#[test]
fn history_stays_out_of_root_search_unless_wanted() {
    let home = home();
    let browsers = browsers(home.path(), Arc::new(FakeHost::default()));
    let provider = BrowsersProvider::new(&browsers);
    assert!(!browsers.preferences().history_in_root);
    browsers.read_history();
    assert!(provider.query_items("soup").is_empty());
    browsers.set_preferences(BrowserPreferences {
        bookmarks_in_root: true,
        history_in_root: true,
    });
    browsers.read_history();
    let found = provider.query_items("soup");
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].subtitle.as_deref(),
        Some("soup.example · History in Firefox")
    );
}

fn list(view: &mut dyn ViewController, query: &str) -> ListView {
    match view.render(query) {
        View::List(list) => *list,
        other => panic!("expected a list, got {other:?}"),
    }
}

#[test]
fn the_bookmark_list_groups_by_browser_and_filters() {
    let home = home();
    let browsers = browsers(home.path(), Arc::new(FakeHost::default()));
    browsers.reload();
    let mut view = BookmarksView::new(Arc::clone(&browsers));
    let rendered = list(&mut view, "");
    let sections: Vec<String> = rendered
        .sections
        .iter()
        .filter_map(|section| section.title.clone())
        .collect();
    assert_eq!(sections, vec!["Google Chrome · Personal", "Firefox"]);
    assert!(rendered.search.dropdown.is_some());
    view.set_dropdown("firefox");
    let rendered = list(&mut view, "");
    assert_eq!(rendered.sections.len(), 1);
    assert_eq!(rendered.sections[0].items[1].title, "Soup");
    let id = rendered.sections[0].items[1].id.clone();
    let copied = view
        .perform(&id, "copy-url", &ActionContext::default())
        .expect("copy")
        .into_action();
    assert_eq!(
        copied,
        Some(ActionOutcome::CopyText {
            text: "https://soup.example/".into()
        })
    );
}

#[test]
fn the_history_list_loads_then_searches() {
    let home = home();
    let browsers = browsers(home.path(), Arc::new(FakeHost::default()));
    let mut view = HistoryView::new(Arc::clone(&browsers));
    assert!(list(&mut view, "").loading);
    browsers.read_history();
    let rendered = list(&mut view, "soup");
    assert!(!rendered.loading);
    assert_eq!(rendered.sections[0].items.len(), 1);
    assert_eq!(rendered.sections[0].items[0].title, "Soup");
    assert!(list(&mut view, "nothing like it").sections.is_empty());
}

#[test]
fn tabs_are_only_offered_where_they_can_be_listed() {
    let home = home();
    let browsers = browsers(home.path(), Arc::new(FakeHost::default()));
    let commands = commands(&browsers);
    let titles: Vec<String> = commands
        .items()
        .iter()
        .map(|item| item.title.clone())
        .collect();
    assert_eq!(titles, vec!["Search Bookmarks", "Search Browser History"]);
}

#[test]
fn hosts_are_shown_plainly() {
    assert_eq!(host_of("https://www.example.com/a?b"), "example.com");
    assert_eq!(host_of("http://user:pw@intranet:8080/x"), "intranet:8080");
    assert_eq!(host_of("about:blank"), "about:blank");
}

#[test]
fn glyphs_are_known() {
    let known = crate::testing::known_glyphs();
    for name in ["bookmark", "history", "panels", "warning"] {
        assert!(known.contains(name), "{name}");
    }
}

#[test]
fn only_browsers_made_for_a_system_are_listed_for_it() {
    use super::locations::{Browser, Folders, Os};
    let names = |os| Browser::on(os).map(Browser::name).collect::<Vec<_>>();
    assert!(names(Os::MacOs).contains(&"Safari"));
    assert!(names(Os::MacOs).contains(&"Arc"));
    assert!(!names(Os::Windows).contains(&"Safari"));
    assert!(names(Os::Windows).contains(&"Arc"));
    assert!(!names(Os::Linux).contains(&"Safari"));
    assert!(!names(Os::Linux).contains(&"Arc"));
    assert!(names(Os::Linux).contains(&"Firefox"));
    // A browser listed for a system has somewhere to look there, and one that is not has none.
    let folders = Folders {
        home: Some("/home/ada".into()),
        local_app_data: Some("C:/Users/ada/AppData/Local".into()),
        app_data: Some("C:/Users/ada/AppData/Roaming".into()),
    };
    for os in [Os::MacOs, Os::Windows, Os::Linux] {
        for browser in Browser::ALL {
            if (browser, os) == (Browser::Arc, Os::Windows) {
                continue; // Its folder is found by listing the installed packages.
            }
            assert_eq!(
                browser.exists_on(os),
                !browser.roots(os, &folders).is_empty(),
                "{browser:?} on {os:?}"
            );
        }
    }
}
