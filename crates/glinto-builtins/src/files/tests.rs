use std::fs;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use glinto_core::protocol::{ListView, TextRange, View};
use glinto_core::{ActionOutcome, RankingSettings, SearchEngine, ViewController};
use glinto_index::{FileIndex, IndexPhase, IndexPreferences};
use glinto_platform::files::recent::RecentFile;
use glinto_store::Store;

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

struct Fixture {
    dir: tempfile::TempDir,
    service: Arc<FileSearch>,
    recent: Arc<RecentFiles>,
    engine: SearchEngine,
    clipboard: Arc<Clipboard>,
}

impl Fixture {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
}

/// An index over a temporary folder, crawled, with `recent` as the system's recent files.
fn fixture(recent: &[&str]) -> Fixture {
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
        Box::new(move || Ok(os.clone())),
        Some(dir.path().to_path_buf()),
    );
    recent.refresh();
    let service = FileSearch::with_home(
        index,
        Arc::clone(&recent),
        clipboard.clone(),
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
