use std::fs;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use spellbar_core::protocol::{ListView, TextRange, View};
use spellbar_core::providers::ApplicationsProvider;
use spellbar_core::{ActionOutcome, RankingSettings, SearchEngine, ViewController};
use spellbar_index::{FileIndex, IndexPhase, IndexPreferences};
use spellbar_platform::files::recent::RecentFile;
use spellbar_store::Store;

use super::*;

#[derive(Default)]
struct Clipboard {
    copied: Mutex<Vec<PathBuf>>,
}

impl FileClipboard for Clipboard {
    fn copy_files(&self, paths: &[PathBuf]) -> Result<(), String> {
        self.copied
            .lock()
            .expect("not poisoned")
            .extend_from_slice(paths);
        Ok(())
    }
}

pub(crate) struct Fixture {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) service: Arc<FileSearch>,
    recent: Arc<RecentFiles>,
    pub(crate) engine: SearchEngine,
    clipboard: Arc<Clipboard>,
}

impl Fixture {
    /// The path of `name` (`/`-separated) in the folder, with the system's separators.
    pub(crate) fn path(&self, name: &str) -> PathBuf {
        name.split('/')
            .fold(self.dir.path().to_path_buf(), |path, part| path.join(part))
    }
}

/// An index over a temporary folder, crawled, with `recent` as the system's recent files.
pub(crate) fn fixture(recent: &[&str]) -> Fixture {
    fixture_with(recent, FileServices::default())
}

fn fixture_with(recent: &[&str], services: FileServices) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    for name in [
        "Budget 2026.xlsx",
        "budget-notes.md",
        "Reports/budget review.pdf",
        "Reports/old.txt",
        "Photos/budget.png",
    ] {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(&path, "contents").expect("write");
    }
    let prefs = IndexPreferences {
        roots: vec![dir.path().to_path_buf()],
        excluded: Vec::new(),
        excluded_names: Vec::new(),
        include_hidden: false,
        max_entries: 1000,
    };
    let index = Arc::new(FileIndex::new(&prefs, "", None));
    index.start().expect("start");
    let deadline = Instant::now() + Duration::from_secs(20);
    while index.status().phase != IndexPhase::Ready {
        assert!(Instant::now() < deadline, "the crawl takes too long");
        std::thread::sleep(Duration::from_millis(10));
    }
    let store = Store::open_in_memory().expect("store");
    let clipboard = Arc::new(Clipboard::default());
    let os: Vec<RecentFile> = recent
        .iter()
        .map(|name| RecentFile {
            path: dir.path().join(name),
            used_at: 1_800_000_000_000,
            mime_type: None,
            applications: Vec::new(),
        })
        .collect();
    let recent = RecentFiles::with_source(
        store.clone(),
        clipboard.clone(),
        FileServices::default(),
        Box::new(move || Ok(os.clone())),
        Some(dir.path().to_path_buf()),
    );
    recent.refresh();
    let service = FileSearch::with_home(
        index,
        Arc::clone(&recent),
        clipboard.clone(),
        services,
        Some(dir.path().to_path_buf()),
    );
    let engine = SearchEngine::new(store, RankingSettings::default());
    engine.register(service.clone());
    engine.register(recent.clone());
    Fixture {
        dir,
        service,
        recent,
        engine,
        clipboard,
    }
}

fn files(engine: &SearchEngine, query: &str) -> Vec<(String, String)> {
    engine
        .search(query, 8)
        .sections
        .iter()
        .filter(|section| matches!(section.kind, SectionKind::Files | SectionKind::TopResult))
        .flat_map(|section| {
            section
                .items
                .iter()
                .map(|r| (r.item.id.provider().to_owned(), r.item.title.clone()))
        })
        .collect()
}

fn list(view: &mut SearchFilesView, query: &str) -> ListView {
    match view.render(query) {
        View::List(list) => *list,
        other => panic!("expected a list, got {other:?}"),
    }
}

fn titles(list: &ListView) -> Vec<&str> {
    list.sections
        .iter()
        .flat_map(|section| section.items.iter().map(|item| item.title.as_str()))
        .collect()
}

#[test]
fn root_search_shows_good_matches_once() {
    let fixture = fixture(&["budget-notes.md"]);
    let found = files(&fixture.engine, "budget");
    assert!(
        found.contains(&("files".into(), "budget.png".into())),
        "{found:?}"
    );
    assert!(found.contains(&("files".into(), "Budget 2026.xlsx".into())));
    assert!(
        found.contains(&("recent".into(), "budget-notes.md".into())),
        "recent files keep their own"
    );
    assert!(
        !found.contains(&("files".into(), "budget-notes.md".into())),
        "nothing is listed twice: {found:?}"
    );
    assert!(
        files(&fixture.engine, "bu")
            .iter()
            .all(|(p, _)| p != "files"),
        "too short"
    );
    assert_eq!(
        files(&fixture.engine, "reports"),
        [("files".to_owned(), "Reports".to_owned())],
        "the folder matches, not everything in it"
    );

    let item = fixture
        .engine
        .search("budget 2026", 8)
        .items()
        .find(|r| r.item.id.provider() == PROVIDER)
        .expect("a file")
        .item
        .clone();
    assert_eq!(item.subtitle.as_deref(), Some("~"));
    let outcome = fixture
        .engine
        .perform(
            &item.id,
            COPY_PATH,
            &ActionContext::with_query("budget 2026"),
        )
        .expect("copies the path");
    assert_eq!(
        outcome,
        ActionOutcome::CopyText {
            text: fixture
                .path("Budget 2026.xlsx")
                .to_string_lossy()
                .into_owned()
        }
    );
    let outcome = fixture
        .engine
        .perform(&item.id, PREVIEW, &ActionContext::default())
        .expect("previews");
    assert!(matches!(outcome, ActionOutcome::Push { .. }));
}

#[test]
fn opening_adds_files_to_the_recent_history() {
    let fixture = fixture(&[]);
    let path = fixture.path("Reports/old.txt");
    assert!(!fixture.recent.offers(&path));
    FileHost::opened(&*fixture.service, &path, "old", Place::Root);
    assert!(fixture.recent.offers(&path));
    assert!(
        files(&fixture.engine, "old.txt")
            .iter()
            .all(|(provider, _)| provider == "recent"),
        "now recent files offer it"
    );
}

#[test]
fn the_view_searches_filters_and_acts() {
    let fixture = fixture(&["Reports/old.txt"]);
    let mut view = SearchFilesView::new(Arc::clone(&fixture.service));

    let empty = list(&mut view, "");
    assert_eq!(titles(&empty), ["old.txt"], "recent files before typing");
    assert_eq!(empty.sections[0].title.as_deref(), Some("Recent Files"));

    let found = list(&mut view, "budget");
    assert_eq!(found.sections[0].title.as_deref(), Some("4 Matches"));
    assert_eq!(titles(&found)[0], "budget.png");
    let review = list(&mut view, "reports budget");
    assert_eq!(titles(&review), ["budget review.pdf"]);
    let row = &review.sections[0].items[0];
    assert_eq!(
        row.subtitle.as_deref(),
        Some(&*format!("~{}Reports", std::path::MAIN_SEPARATOR))
    );
    assert_eq!(row.match_ranges, [TextRange { start: 0, end: 6 }]);
    assert!(
        row.detail
            .as_ref()
            .is_some_and(|detail| !detail.metadata.is_empty())
    );

    view.set_dropdown("images");
    let images = list(&mut view, "budget");
    assert_eq!(titles(&images), ["budget.png"]);
    let detail = images.sections[0].items[0].detail.clone().expect("detail");
    assert!(
        detail
            .markdown
            .is_some_and(|markdown| markdown.starts_with("![Preview](media:file/")),
        "images are previewed"
    );
    view.set_dropdown("all");

    let none = list(&mut view, "nothing like this");
    assert!(none.sections.is_empty());
    assert_eq!(none.empty.expect("empty view").title, "No Matching Files");

    let found = list(&mut view, "budget review");
    let id = found.sections[0].items[0].id.clone();
    let context = ActionContext::default();
    assert!(matches!(
        view.perform(&id, COPY_NAME, &context),
        Ok(Outcome::Action(ActionOutcome::CopyText { text })) if text == "budget review.pdf"
    ));
    assert!(matches!(
        view.perform(&id, COPY_FILE, &context),
        Ok(Outcome::Action(ActionOutcome::Hud { .. }))
    ));
    assert_eq!(
        *fixture.clipboard.copied.lock().expect("not poisoned"),
        [fixture.path("Reports/budget review.pdf")]
    );
    assert!(matches!(
        view.perform(&id, TRASH, &context),
        Ok(Outcome::Action(ActionOutcome::Confirm { confirmation })) if confirmation.destructive
    ));
    assert!(matches!(
        view.perform("/elsewhere", OPEN, &context),
        Err(ActionError::ItemNotFound(_))
    ));
}

#[test]
fn trashed_files_leave_the_index_at_once() {
    let fixture = fixture(&[]);
    let path = fixture.path("Budget 2026.xlsx");
    FileHost::trashed(&*fixture.service, &path);
    assert!(
        files(&fixture.engine, "budget 2026").is_empty(),
        "forgotten until the folder is read again"
    );
}

#[test]
fn folders_display_relative_to_home() {
    let home = Path::new("/home/u");
    assert_eq!(display_folder(Path::new("/home/u"), Some(home)), "~");
    assert_eq!(
        display_folder(Path::new("/home/u/docs"), Some(home)),
        format!("~{}docs", std::path::MAIN_SEPARATOR)
    );
    assert_eq!(display_folder(Path::new("/srv/x"), Some(home)), "/srv/x");
    assert_eq!(display_folder(Path::new("/srv/x"), None), "/srv/x");
}

#[test]
fn the_command_has_a_known_glyph() {
    let fixture = fixture(&[]);
    let provider = commands(&fixture.service);
    let glyphs = crate::testing::known_glyphs();
    for item in provider.items().iter() {
        match &item.icon {
            Icon::Glyph { name } => assert!(glyphs.contains(name), "{name}"),
            other => panic!("expected a glyph, got {other:?}"),
        }
    }
}

/// Quicklinks over a file in `dir`, for "Save as Quicklink".
fn quicklinks(dir: &Path) -> Arc<crate::quicklinks::Quicklinks> {
    use crate::quicklinks::{QuicklinkHost, QuicklinkStore, Quicklinks};

    struct Host;
    impl QuicklinkHost for Host {
        fn hide_bar(&self) {}
        fn show_failure(&self, _message: &str) {}
        fn selection(&self) -> Option<String> {
            None
        }
    }
    let store = Arc::new(QuicklinkStore::open(spellbar_config::UserFile::new(
        dir.join("quicklinks.toml"),
    )));
    Quicklinks::new(
        store,
        Arc::new(Host),
        crate::placeholders::PlaceholderSources::default(),
        Arc::new(ApplicationsProvider::new()),
    )
}

fn action_ids(actions: &[spellbar_core::ActionSpec]) -> Vec<(&str, Option<&str>)> {
    actions
        .iter()
        .map(|action| (action.id.as_str(), action.shortcut.as_deref()))
        .collect()
}

#[test]
fn open_with_and_save_as_quicklink_need_their_services() {
    let plain = actions(false, true, &FileServices::default());
    let without = action_ids(&plain)
        .into_iter()
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    assert_eq!(
        without,
        [
            OPEN, REVEAL, PREVIEW, COPY_FILE, COPY_PATH, COPY_NAME, TRASH
        ]
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let services = FileServices::default()
        .with_apps(Arc::new(ApplicationsProvider::new()))
        .with_quicklinks(quicklinks(dir.path()));
    let all = actions(true, false, &services);
    assert_eq!(
        action_ids(&all),
        [
            (OPEN, Some("Enter")),
            (OPEN_WITH, Some("mod+o")),
            (REVEAL, Some("mod+shift+f")),
            (COPY_FILE, Some("mod+alt+c")),
            (COPY_PATH, Some("mod+shift+c")),
            (COPY_NAME, Some("mod+shift+n")),
            (SAVE_QUICKLINK, Some("mod+shift+s")),
            (TRASH, Some("ctrl+x")),
        ]
    );
    assert_eq!(all[1].title, "Open With…");
    let shortcuts: Vec<_> = all.iter().filter_map(|a| a.shortcut.as_deref()).collect();
    let mut unique = shortcuts.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), shortcuts.len(), "shortcuts are unique");

    // Without the services the actions are refused.
    let fixture = fixture(&[]);
    let target = Target {
        path: fixture.path("budget-notes.md"),
        is_dir: false,
    };
    for action in [OPEN_WITH, SAVE_QUICKLINK] {
        assert!(matches!(
            fixture
                .service
                .act(&target, action, &ActionContext::default(), Place::Root),
            Err(ActionError::Unsupported { .. })
        ));
    }
}

#[test]
fn quicklink_links_are_relative_to_home() {
    let home = Path::new("/home/ada");
    assert_eq!(
        actions::quicklink_link(Path::new("/home/ada/Docs/a b.pdf"), Some(home)),
        "~/Docs/a b.pdf"
    );
    assert_eq!(actions::quicklink_link(home, Some(home)), "~");
    assert_eq!(
        actions::quicklink_link(Path::new("/srv/data"), Some(home)),
        "/srv/data"
    );
    assert_eq!(
        actions::quicklink_link(Path::new("/srv/data"), None),
        "/srv/data"
    );
    // Braces that would be placeholders stay literal.
    assert_eq!(
        actions::quicklink_link(Path::new("/home/ada/{date} notes.md"), Some(home)),
        "~/\\{date} notes.md"
    );
}

#[test]
fn save_as_quicklink_opens_a_filled_in_form() {
    let config = tempfile::tempdir().expect("tempdir");
    let quicklinks = quicklinks(config.path());
    let fixture = fixture_with(
        &[],
        FileServices::default().with_quicklinks(Arc::clone(&quicklinks)),
    );
    let target = Target {
        path: fixture.path("Reports/old.txt"),
        is_dir: false,
    };
    let outcome = fixture
        .service
        .act(
            &target,
            SAVE_QUICKLINK,
            &ActionContext::default(),
            Place::Root,
        )
        .expect("a form");
    let Outcome::Push(mut form) = outcome else {
        panic!("expected a form");
    };
    assert_eq!(form.title(), "Create Quicklink");
    let View::Form(view) = form.render("") else {
        panic!("expected a form");
    };
    let values: Vec<(&str, &str)> = view
        .fields
        .iter()
        .filter_map(|field| match field {
            spellbar_core::protocol::FormField::TextField(text) => {
                Some((text.id.as_str(), text.default_value.as_str()))
            }
            _ => None,
        })
        .collect();
    assert!(values.contains(&("name", "old.txt")), "{values:?}");
    assert!(
        values.contains(&("link", "~/Reports/old.txt")),
        "{values:?}"
    );

    let context = ActionContext {
        form: Some(
            spellbar_core::protocol::FormValues::new()
                .with("name", "old.txt")
                .with("link", "~/Reports/old.txt")
                .with("open-with", "@default")
                .with("icon", ""),
        ),
        ..ActionContext::default()
    };
    form.perform("", "save", &context).expect("saved");
    let saved = quicklinks.store().entries();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].link, "~/Reports/old.txt");
}

#[test]
fn operators_claim_root_search_and_filter_the_view() {
    let fixture = fixture(&[]);
    // Operators: only files, ranked by the words.
    let response = fixture.engine.search("budget kind:pdf", 8);
    let titles_found: Vec<&str> = response.items().map(|r| r.item.title.as_str()).collect();
    assert_eq!(titles_found, ["budget review.pdf"]);
    let mut found = files(&fixture.engine, "budget -in:reports -kind:image");
    found.sort();
    assert_eq!(
        found,
        [
            ("files".to_owned(), "Budget 2026.xlsx".to_owned()),
            ("files".to_owned(), "budget-notes.md".to_owned())
        ]
    );
    // Filters alone list what passes, newest first.
    let found = files(&fixture.engine, "ext:pdf,txt size:<1k modified:today");
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(files(&fixture.engine, "ext:pdf size:>1mb").is_empty());
    // The files scope finds short queries too.
    let scoped = fixture.engine.search("f bu", 8);
    assert!(scoped.items().any(|r| r.item.title == "budget.png"));

    let mut view = SearchFilesView::new(Arc::clone(&fixture.service));
    assert_eq!(
        titles(&list(&mut view, r#""budget review""#)),
        ["budget review.pdf"]
    );
    assert_eq!(titles(&list(&mut view, "in:photos")), ["budget.png"]);
}
