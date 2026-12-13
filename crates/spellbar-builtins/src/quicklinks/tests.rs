use std::path::PathBuf;
use std::sync::Mutex;

use spellbar_config::UserFile;
use spellbar_core::ViewController;
use spellbar_core::protocol::{Accessory, FormValues, View};
use spellbar_platform::apps::{AppId, AppKind, IconRef};

use super::*;

/// Records what would be opened.
#[derive(Default)]
struct FakeHost {
    opened: Mutex<Vec<(String, Option<String>)>>,
    failures: Mutex<Vec<String>>,
    hidden: Mutex<usize>,
}

impl QuicklinkHost for FakeHost {
    fn hide_bar(&self) {
        *self.hidden.lock().expect("unpoisoned") += 1;
    }

    fn show_failure(&self, message: &str) {
        self.failures
            .lock()
            .expect("unpoisoned")
            .push(message.to_owned());
    }

    fn selection(&self) -> Option<String> {
        Some("picked text".into())
    }

    fn open(&self, target: OpenTarget<'_>, app: Option<&AppEntry>) -> Result<(), String> {
        let target = match target {
            OpenTarget::Url(url) => url.to_owned(),
            OpenTarget::Path(path) => path.display().to_string(),
        };
        self.opened
            .lock()
            .expect("unpoisoned")
            .push((target, app.map(|app| app.id.to_string())));
        Ok(())
    }
}

struct Setup {
    quicklinks: Arc<Quicklinks>,
    host: Arc<FakeHost>,
    dir: PathBuf,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn setup(name: &str, text: &str) -> Setup {
    let dir =
        std::env::temp_dir().join(format!("spellbar-quicklinks-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("quicklinks.toml");
    std::fs::write(&path, text).expect("written");
    let store = Arc::new(QuicklinkStore::open(UserFile::new(path)));
    let host = Arc::new(FakeHost::default());
    let apps = Arc::new(ApplicationsProvider::with_entries(vec![AppEntry {
        id: AppId::new("browser.desktop"),
        name: "Browser".into(),
        keywords: Vec::new(),
        path: dir.join("browser.desktop"),
        kind: AppKind::DesktopEntry,
        description: None,
        icon: IconRef::None,
    }]));
    let quicklinks = Quicklinks::new(
        store,
        Arc::clone(&host) as Arc<dyn QuicklinkHost>,
        PlaceholderSources::default(),
        apps,
    );
    Setup {
        quicklinks,
        host,
        dir,
    }
}

const FILE: &str = r#"
[[quicklinks]]
name = "Search Crates"
link = "https://crates.io/search?q={argument name=Crate}"

[[quicklinks]]
name = "Docs"
link = "https://docs.rs/"
open-with = "browser.desktop"

[[quicklinks]]
name = "Gone"
link = "https://example.com"
open-with = "missing.desktop"

[[quicklinks]]
name = "Many"
link = "https://e.com/{argument name=a}/{argument name=b}/{argument name=c}/{argument name=d}"

[[quicklinks]]
name = "Look Up"
link = "https://e.com/?q={selection}"
"#;

fn item(setup: &Setup, id: &str) -> Item {
    let provider = QuicklinksProvider::new(&setup.quicklinks);
    provider
        .items()
        .iter()
        .find(|item| item.id.as_str() == format!("quicklinks:{id}"))
        .cloned()
        .expect("an item")
}

fn run(setup: &Setup, id: &str, action: &str, arguments: &[&str]) -> Result<Outcome, ActionError> {
    let provider = QuicklinksProvider::new(&setup.quicklinks);
    let context = ActionContext {
        arguments: arguments.iter().map(|&a| a.to_owned()).collect(),
        ..ActionContext::default()
    };
    provider.perform(&item(setup, id), action, &context)
}

#[test]
fn items_ask_for_arguments_and_show_where_they_open() {
    let setup = setup("items", FILE);
    let crates = item(&setup, "search-crates");
    assert_eq!(crates.kind, ItemKind::Quicklink);
    assert_eq!(crates.arguments.len(), 1);
    assert_eq!(crates.arguments[0].name, "Crate");
    assert!(crates.keywords.contains(&"crates.io".to_owned()));
    assert_eq!(
        crates.icon,
        Icon::Glyph {
            name: "globe".into()
        }
    );
    let docs = item(&setup, "docs");
    assert_eq!(
        docs.icon,
        Icon::App {
            app_id: "browser.desktop".into()
        }
    );
    assert_eq!(docs.actions[0].title, "Open in Browser");
    assert!(item(&setup, "many").arguments.is_empty());
}

#[test]
fn opening_fills_in_and_encodes_arguments() {
    let setup = setup("open", FILE);
    let outcome = run(&setup, "search-crates", OPEN, &["serde json"]).expect("opened");
    assert!(matches!(outcome, Outcome::Action(ActionOutcome::Close)));
    run(&setup, "docs", OPEN, &[]).expect("opened");
    assert_eq!(
        *setup.host.opened.lock().expect("unpoisoned"),
        [
            ("https://crates.io/search?q=serde%20json".to_owned(), None),
            (
                "https://docs.rs/".to_owned(),
                Some("browser.desktop".to_owned())
            ),
        ]
    );
    let missing = run(&setup, "gone", OPEN, &[]);
    assert!(
        matches!(&missing, Err(ActionError::Failed(message)) if message.contains("not installed")),
        "{missing:?}"
    );
}

#[test]
fn many_arguments_are_asked_in_a_form() {
    let setup = setup("form", FILE);
    let Outcome::Push(mut form) = run(&setup, "many", OPEN, &[]).expect("a form") else {
        panic!("more than three arguments open a form");
    };
    let context = ActionContext {
        form: Some(
            FormValues::new()
                .with("argument-0", "1")
                .with("argument-1", "2")
                .with("argument-2", "3")
                .with("argument-3", "4 5"),
        ),
        ..ActionContext::default()
    };
    form.perform("", "submit", &context).expect("opened");
    assert_eq!(
        setup.host.opened.lock().expect("unpoisoned")[0].0,
        "https://e.com/1/2/3/4%205"
    );
}

#[test]
fn the_selection_is_read_after_the_bar_hides() {
    let setup = setup("selection", FILE);
    run(&setup, "look-up", OPEN, &[]).expect("opened");
    assert_eq!(*setup.host.hidden.lock().expect("unpoisoned"), 1);
    for _ in 0..100 {
        if !setup.host.opened.lock().expect("unpoisoned").is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        setup.host.opened.lock().expect("unpoisoned")[0].0,
        "https://e.com/?q=picked%20text"
    );
}

#[test]
fn copying_gives_the_filled_in_link() {
    let setup = setup("copy", FILE);
    let outcome = run(&setup, "search-crates", COPY, &["a/b"]).expect("copied");
    assert!(matches!(
        outcome,
        Outcome::Action(ActionOutcome::CopyText { text }) if text == "https://crates.io/search?q=a%2Fb"
    ));
}

#[test]
fn deleting_asks_first() {
    let setup = setup("delete", FILE);
    assert!(matches!(
        run(&setup, "docs", DELETE, &[]),
        Ok(Outcome::Action(ActionOutcome::Confirm { .. }))
    ));
    let provider = QuicklinksProvider::new(&setup.quicklinks);
    let context = ActionContext {
        confirmed: true,
        ..ActionContext::default()
    };
    provider
        .perform(&item(&setup, "docs"), DELETE, &context)
        .expect("deleted");
    assert!(setup.quicklinks.get("docs").is_none());
}

#[test]
fn the_form_saves_and_explains_mistakes() {
    let setup = setup("create", "");
    let mut form = QuicklinkForm::create(Arc::clone(&setup.quicklinks), QuicklinkFields::default());
    let submit = |form: &mut QuicklinkForm, name: &str, link: &str, app: &str| {
        let context = ActionContext {
            form: Some(
                FormValues::new()
                    .with("name", name)
                    .with("link", link)
                    .with("open-with", app)
                    .with("icon", ""),
            ),
            ..ActionContext::default()
        };
        match form
            .perform("", "save", &context)
            .expect("saves or explains")
        {
            Outcome::Action(outcome) => outcome,
            _ => panic!("forms answer with an action outcome"),
        }
    };
    let ActionOutcome::Invalid { errors } =
        submit(&mut form, "X", "https://e.com/{date format=%Y}", "@default")
    else {
        panic!("broken placeholders are refused");
    };
    assert_eq!(errors.fields[0].field, "link");
    assert!(matches!(
        submit(
            &mut form,
            "Mail Ada",
            "mailto:ada@example.com",
            "browser.desktop"
        ),
        ActionOutcome::Hud { .. }
    ));
    let saved = setup.quicklinks.get("mail-ada").expect("saved");
    assert_eq!(saved.open_with.as_deref(), Some("browser.desktop"));
    let mut edit = QuicklinkForm::edit(Arc::clone(&setup.quicklinks), &saved);
    assert!(matches!(
        submit(&mut edit, "Mail Ada", "mailto:ada@example.com", "@default"),
        ActionOutcome::Pop
    ));
    assert_eq!(
        setup.quicklinks.get("mail-ada").expect("kept").open_with,
        None
    );
}

#[test]
fn presets_are_added_once_and_marked() {
    let setup = setup("presets", "");
    let mut view = PresetsView::new(Arc::clone(&setup.quicklinks));
    let outcome = view
        .perform("preset-github", "add", &ActionContext::default())
        .expect("added");
    assert!(matches!(
        outcome,
        Outcome::Action(ActionOutcome::Hud { .. })
    ));
    let saved = setup.quicklinks.get("search-github").expect("saved");
    assert_eq!(
        saved.link,
        PRESETS
            .iter()
            .find(|p| p.id == "github")
            .expect("preset")
            .link
    );
    let View::List(list) = view.render("github") else {
        panic!("a list");
    };
    let row = &list.sections[0].items[0];
    assert!(row.accessories.contains(&Accessory::Tag {
        text: "Added".into()
    }));
}

#[test]
fn web_hosts_become_keywords() {
    assert_eq!(
        web_host("https://www.github.com/search?q={argument}").as_deref(),
        Some("github.com")
    );
    assert_eq!(web_host("https://{argument}.example.com"), None);
    assert_eq!(web_host("~/Documents"), None);
}

#[test]
fn quicklinks_open_by_name_without_the_bar() {
    let setup = setup("named", FILE);
    let opened = setup
        .quicklinks
        .open_named("search crates", &["serde".into()])
        .expect("opened");
    assert_eq!(opened, "Opened https://crates.io/search?q=serde.");
    assert_eq!(*setup.host.hidden.lock().expect("unpoisoned"), 0);
    let selection = setup.quicklinks.open_named("Look Up", &[]);
    assert!(selection.is_err_and(|error| error.contains("selected text")));
    assert!(setup.quicklinks.open_named("Nothing", &[]).is_err());
}

#[test]
fn an_empty_list_offers_to_create_a_quicklink_or_browse_presets() {
    let setup = setup("empty-view", "");
    let mut view = super::view::QuicklinksView::new(Arc::clone(&setup.quicklinks));
    for query in ["", "nothing like this"] {
        let View::List(list) = view.render(query) else {
            panic!("a list")
        };
        let rows: Vec<&str> = list.sections[0]
            .items
            .iter()
            .map(|item| item.title.as_str())
            .collect();
        assert_eq!(rows, ["Create Quicklink", "Browse Quicklink Presets"]);
        assert!(!list.show_detail, "nothing to preview");
        assert_eq!(
            list.sections[0].items[0].actions[0].shortcut.as_deref(),
            Some("mod+n")
        );
    }
    let context = ActionContext::default();
    assert!(matches!(
        view.perform("create", "create", &context),
        Ok(Outcome::Push(_))
    ));
    assert!(matches!(
        view.perform("browse-presets", "browse-presets", &context),
        Ok(Outcome::Push(_))
    ));
}
