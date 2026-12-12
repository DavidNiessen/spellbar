use std::sync::Mutex;
use std::time::Duration;

use spellbar_core::protocol::{ListView, Metadata, View};
use spellbar_core::{ActionOutcome, RankingSettings, SearchEngine, ViewController};
use spellbar_store::{ManualClock, StoreOptions};

use super::*;
use crate::files::{COPY_FILE, COPY_NAME, COPY_PATH, OPEN, PREVIEW, REVEAL, TRASH};

/// Records what was put on the clipboard.
#[derive(Default)]
struct Clipboard {
    copied: Mutex<Vec<Vec<PathBuf>>>,
}

impl FileClipboard for Clipboard {
    fn copy_files(&self, paths: &[PathBuf]) -> Result<(), String> {
        self.copied
            .lock()
            .expect("not poisoned")
            .push(paths.to_vec());
        Ok(())
    }
}

const NOW: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;

struct Fixture {
    dir: tempfile::TempDir,
    service: Arc<RecentFiles>,
    clipboard: Arc<Clipboard>,
    store: Store,
    clock: Arc<ManualClock>,
    os: Arc<Mutex<Vec<RecentFile>>>,
}

impl Fixture {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn set_os_list(&self, files: &[(&str, i64)]) {
        *self.os.lock().expect("not poisoned") = files
            .iter()
            .map(|(name, used_at)| RecentFile {
                path: self.path(name),
                used_at: *used_at,
                mime_type: None,
                applications: vec!["Editor".into()],
            })
            .collect();
        self.service.refresh();
    }

    fn names(&self) -> Vec<String> {
        self.service
            .state()
            .entries()
            .iter()
            .map(|entry| entry.name.clone())
            .collect()
    }
}

/// Files in a temporary folder that also serves as the home folder.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    for name in ["Q4 report.pdf", "holiday.png", "notes.txt", "main.rs"] {
        std::fs::write(dir.path().join(name), "contents").expect("written");
    }
    std::fs::create_dir(dir.path().join("Projects")).expect("created");
    let clock = Arc::new(ManualClock::new(NOW));
    let store = Store::open_in_memory_with(StoreOptions::default(), clock.clone()).expect("store");
    let clipboard = Arc::new(Clipboard::default());
    let os: Arc<Mutex<Vec<RecentFile>>> = Arc::default();
    let source = Arc::clone(&os);
    let service = RecentFiles::with_source(
        store.clone(),
        clipboard.clone(),
        FileServices::default(),
        Box::new(move || Ok(source.lock().expect("not poisoned").clone())),
        Some(dir.path().to_path_buf()),
    );
    Fixture {
        dir,
        service,
        clipboard,
        store,
        clock,
        os,
    }
}

fn list(view: &mut RecentFilesView, query: &str) -> ListView {
    match view.render(query) {
        View::List(list) => *list,
        other => panic!("expected a list, got {other:?}"),
    }
}

fn row_titles(list: &ListView) -> Vec<&str> {
    list.sections
        .iter()
        .flat_map(|section| section.items.iter().map(|item| item.title.as_str()))
        .collect()
}

#[test]
fn merges_the_os_list_newest_first_without_missing_files() {
    let fixture = fixture();
    fixture.set_os_list(&[
        ("notes.txt", NOW - 30 * MINUTE),
        ("gone.txt", NOW - MINUTE),
        ("Q4 report.pdf", NOW - 10 * MINUTE),
        ("Projects", NOW - 20 * MINUTE),
    ]);
    assert_eq!(fixture.names(), ["Q4 report.pdf", "Projects", "notes.txt"]);
    let state = fixture.service.state();
    let report = &state.entries()[0];
    assert_eq!(report.kind, FileKind::Document);
    assert_eq!(report.mime_type.as_deref(), Some("application/pdf"));
    assert_eq!(report.size, Some(8));
    assert_eq!(report.folder, "~");
    assert_eq!(state.entries()[1].kind, FileKind::Folder);
    assert_eq!(state.entries()[1].size, None);
}

#[test]
fn files_opened_in_spellbar_join_the_list() {
    let fixture = fixture();
    fixture.set_os_list(&[("notes.txt", NOW - 30 * MINUTE)]);
    // Opened from root search earlier: the engine recorded it under the item's ID.
    let id = ItemId::new(PROVIDER, &fixture.path("main.rs").to_string_lossy());
    fixture
        .store
        .record_selection("main", id.as_str())
        .expect("recorded");
    // Opened through Spellbar long ago and since deleted: not listed.
    let gone = ItemId::new(PROVIDER, &fixture.path("deleted.txt").to_string_lossy());
    fixture
        .store
        .record_selection("", gone.as_str())
        .expect("recorded");
    // A view merges in what root search learned.
    let mut view = RecentFilesView::new(Arc::clone(&fixture.service));
    assert_eq!(fixture.names(), ["main.rs", "notes.txt"]);
    let state = fixture.service.state();
    assert_eq!(state.entries()[0].opened_in_spellbar, 1);
    assert_eq!(state.entries()[0].kind, FileKind::Code);
    drop(state);

    // Opening again from the view moves an older file up.
    fixture.clock.advance(Duration::from_mins(1));
    let notes = fixture.service.state().entries()[1].clone();
    fixture.service.record_opened(&notes.path, "");
    assert_eq!(fixture.names(), ["notes.txt", "main.rs"]);
    let rendered = list(&mut view, "");
    let detail = rendered.sections[0].items[0]
        .detail
        .as_ref()
        .expect("a detail pane");
    assert!(detail.metadata.contains(&Metadata::Label {
        title: "Opened in Spellbar".into(),
        text: "Once".into(),
    }));
    assert!(detail.metadata.contains(&Metadata::Tags {
        title: "Opened With".into(),
        tags: vec!["Editor".into()],
    }));
}

#[test]
fn the_view_searches_names_and_folders_and_filters_by_kind() {
    let fixture = fixture();
    fixture.set_os_list(&[
        ("Q4 report.pdf", NOW - MINUTE),
        ("holiday.png", NOW - 2 * MINUTE),
        ("notes.txt", NOW - 3 * MINUTE),
        ("Projects", NOW - 4 * MINUTE),
    ]);
    let mut view = RecentFilesView::new(Arc::clone(&fixture.service));
    assert_eq!(
        row_titles(&list(&mut view, "")),
        ["Q4 report.pdf", "holiday.png", "notes.txt", "Projects"]
    );
    assert_eq!(row_titles(&list(&mut view, "REPORT q4")), ["Q4 report.pdf"]);
    // The folder is part of the path.
    let folder = fixture
        .dir
        .path()
        .file_name()
        .expect("a name")
        .to_string_lossy()
        .to_lowercase();
    assert_eq!(row_titles(&list(&mut view, &folder)).len(), 4);

    view.set_dropdown("images");
    assert_eq!(row_titles(&list(&mut view, "")), ["holiday.png"]);
    view.set_dropdown("folders");
    assert_eq!(row_titles(&list(&mut view, "")), ["Projects"]);
    view.set_dropdown("archives");
    let empty = list(&mut view, "");
    assert!(empty.sections.is_empty());
    assert_eq!(
        empty.empty.expect("an empty view").title,
        "No Matching Files"
    );
    view.set_dropdown("all");
    assert_eq!(row_titles(&list(&mut view, "")).len(), 4);
}

#[test]
fn copy_actions_put_the_path_or_the_file_on_the_clipboard() {
    let fixture = fixture();
    fixture.set_os_list(&[("notes.txt", NOW - MINUTE)]);
    let mut view = RecentFilesView::new(Arc::clone(&fixture.service));
    let row = list(&mut view, "").sections[0].items[0].clone();
    let actions: Vec<&str> = row.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        actions,
        [
            OPEN, REVEAL, PREVIEW, COPY_FILE, COPY_PATH, COPY_NAME, TRASH
        ]
    );

    let context = ActionContext::default();
    let path = fixture.path("notes.txt");
    assert!(matches!(
        view.perform(&row.id, COPY_PATH, &context),
        Ok(Outcome::Action(ActionOutcome::CopyText { text })) if Path::new(&text) == path
    ));
    assert!(matches!(
        view.perform(&row.id, COPY_FILE, &context),
        Ok(Outcome::Action(ActionOutcome::Hud { .. }))
    ));
    assert_eq!(
        *fixture.clipboard.copied.lock().expect("not poisoned"),
        [vec![path]]
    );
    assert!(matches!(
        view.perform(&row.id, COPY_NAME, &context),
        Ok(Outcome::Action(ActionOutcome::CopyText { text })) if text == "notes.txt"
    ));
    assert!(matches!(
        view.perform(&row.id, PREVIEW, &context),
        Ok(Outcome::Push(_))
    ));
    assert!(
        matches!(
            view.perform(&row.id, TRASH, &context),
            Ok(Outcome::Action(ActionOutcome::Confirm { .. }))
        ),
        "trashing asks first"
    );
    assert!(fixture.path("notes.txt").exists());
    assert!(matches!(
        view.perform("/not/listed", COPY_PATH, &context),
        Err(ActionError::ItemNotFound(_))
    ));
    assert!(matches!(
        view.perform(&row.id, "fly", &context),
        Err(ActionError::Unsupported { .. })
    ));
}

#[test]
fn root_search_shows_good_name_matches_only() {
    let fixture = fixture();
    fixture.set_os_list(&[
        ("Q4 report.pdf", NOW - MINUTE),
        ("notes.txt", NOW - 2 * MINUTE),
    ]);
    let store = Store::open_in_memory().expect("store");
    let engine = SearchEngine::new(store, RankingSettings::default());
    engine.register(fixture.service.clone());
    let files = |query: &str| -> Vec<String> {
        engine
            .search(query, 8)
            .sections
            .iter()
            .filter(|section| matches!(section.kind, SectionKind::Files | SectionKind::TopResult))
            .flat_map(|section| section.items.iter().map(|r| r.item.title.clone()))
            .collect()
    };
    assert_eq!(files("report"), ["Q4 report.pdf"]);
    assert_eq!(files("notes"), ["notes.txt"]);
    assert!(files("r").is_empty(), "too short");
    assert!(files("eprt").is_empty(), "scattered letters");

    let item = engine
        .search("report", 8)
        .items()
        .next()
        .expect("a result")
        .item
        .clone();
    assert_eq!(item.kind, ItemKind::File);
    assert_eq!(item.subtitle.as_deref(), Some("~"));
    let outcome = engine
        .perform(&item.id, COPY_PATH, &ActionContext::default())
        .expect("copies");
    assert!(matches!(outcome, ActionOutcome::CopyText { .. }));
}

#[test]
fn root_search_offers_the_newest_and_what_spellbar_opened() {
    let fixture = fixture();
    let names: Vec<String> = (0..ROOT_ENTRIES + 10)
        .map(|i| format!("file {i}.txt"))
        .collect();
    for name in &names {
        std::fs::write(fixture.path(name), "x").expect("written");
    }
    let list: Vec<(&str, i64)> = names
        .iter()
        .zip(0_i64..)
        .map(|(name, i)| (name.as_str(), NOW - i * MINUTE))
        .collect();
    fixture.set_os_list(&list);
    let oldest = fixture.path(names.last().expect("some"));
    let id = ItemId::new(PROVIDER, &oldest.to_string_lossy());
    // Opened in Spellbar a while ago: listed by its newest use, and offered in root search.
    fixture.clock.set(NOW - 1000 * MINUTE);
    fixture
        .store
        .record_selection("", id.as_str())
        .expect("recorded");
    fixture.service.rebuild();
    let items = fixture.service.items();
    assert_eq!(items.len(), ROOT_ENTRIES + 1);
    assert!(items.iter().any(|item| item.id == id));
    assert_eq!(fixture.service.state().entries().len(), ROOT_ENTRIES + 10);
}

#[test]
fn an_unavailable_os_list_still_shows_spellbars_history() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "x").expect("written");
    let store = Store::open_in_memory().expect("store");
    store
        .record_selection("", ItemId::new(PROVIDER, &file.to_string_lossy()).as_str())
        .expect("recorded");
    let service = RecentFiles::with_source(
        store,
        Arc::new(Clipboard::default()),
        FileServices::default(),
        Box::new(|| Err(spellbar_platform::Error::Unsupported("test".into()))),
        None,
    );
    service.refresh();
    assert!(!service.is_available());
    let mut view = RecentFilesView::new(Arc::clone(&service));
    assert_eq!(row_titles(&list(&mut view, "")), ["a.txt"]);
    let state = service.state();
    assert_eq!(
        state.entries()[0].folder,
        dir.path().to_string_lossy(),
        "without a home folder, folders are shown in full"
    );
}

#[test]
fn entries_offer_open_with_and_save_as_quicklink_when_the_app_has_them() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("notes.txt");
    std::fs::write(&file, "x").expect("written");
    let os = vec![RecentFile {
        path: file.clone(),
        used_at: NOW,
        mime_type: None,
        applications: Vec::new(),
    }];
    let apps = Arc::new(spellbar_core::providers::ApplicationsProvider::new());
    let service = RecentFiles::with_source(
        Store::open_in_memory().expect("store"),
        Arc::new(Clipboard::default()),
        FileServices::default().with_apps(Arc::clone(&apps)),
        Box::new(move || Ok(os.clone())),
        Some(dir.path().to_path_buf()),
    );
    service.refresh();
    let items = service.items();
    let ids: Vec<&str> = items[0].actions.iter().map(|a| a.id.as_str()).collect();
    assert!(ids.contains(&crate::files::OPEN_WITH), "{ids:?}");
    assert!(!ids.contains(&crate::files::SAVE_QUICKLINK), "{ids:?}");

    let mut view = RecentFilesView::new(Arc::clone(&service));
    let outcome = view
        .perform(
            &file.to_string_lossy(),
            crate::files::OPEN_WITH,
            &ActionContext::default(),
        )
        .expect("the applications");
    let Outcome::Push(open_with) = outcome else {
        panic!("expected a view");
    };
    assert_eq!(open_with.title(), "Open “notes.txt” With");
}
