use std::path::PathBuf;

use spellbar_core::ViewController;
use spellbar_core::protocol::View;

use super::*;
use crate::testing::known_glyphs;

#[derive(Default)]
struct FakeHost {
    opened: Mutex<Vec<(Option<String>, bool)>>,
    copied: Mutex<Vec<(String, String)>>,
    trashed: Mutex<Vec<PathBuf>>,
    changes: Mutex<Vec<Changes>>,
    pins: Mutex<Vec<(String, bool)>>,
}

impl NotesHost for FakeHost {
    fn open(&self, id: Option<&str>, new_window: bool) {
        lock(&self.opened).push((id.map(str::to_owned), new_window));
    }

    fn copy_html(&self, html: &str, plain: &str) -> Result<(), String> {
        lock(&self.copied).push((html.to_owned(), plain.to_owned()));
        Ok(())
    }

    fn trash(&self, path: &Path) -> Result<(), String> {
        lock(&self.trashed).push(path.to_owned());
        std::fs::remove_file(path).map_err(|error| error.to_string())
    }

    fn reveal(&self, _path: &Path) -> Result<(), String> {
        Ok(())
    }

    fn changed(&self, changes: &Changes) {
        lock(&self.changes).push(changes.clone());
    }

    fn pinned(&self, id: &str, pinned: bool) {
        lock(&self.pins).push((id.to_owned(), pinned));
    }
}

struct Setup {
    notes: Arc<Notes>,
    host: Arc<FakeHost>,
    dir: tempfile::TempDir,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().expect("temp dir");
    let folder = dir.path().join("notes");
    std::fs::create_dir_all(folder.join("Projects")).expect("folders");
    std::fs::write(
        folder.join("Groceries.md"),
        "# Groceries\n\n- [x] milk\n- [ ] eggs\n",
    )
    .expect("write");
    std::fs::write(
        folder.join("Projects/Launch plan.md"),
        "# Launch plan\n\nShip the **beta** on Friday.\n",
    )
    .expect("write");
    std::fs::write(folder.join(".hidden.md"), "secret").expect("write");
    std::fs::write(folder.join("picture.png"), "not a note").expect("write");
    let host = Arc::new(FakeHost::default());
    let library = Library::new(
        folder,
        Some(spellbar_config::UserFile::new(
            dir.path().join("notes.json"),
        )),
    );
    let notes = Notes::new(library, host.clone(), true);
    Setup { notes, host, dir }
}

fn ids(notes: &Notes) -> Vec<String> {
    notes
        .library()
        .list()
        .into_iter()
        .map(|note| note.id)
        .collect()
}

fn context() -> ActionContext {
    ActionContext::default()
}

#[test]
fn the_folder_is_read_with_titles_and_tasks() {
    let setup = setup();
    let mut found = ids(&setup.notes);
    found.sort();
    assert_eq!(found, ["Groceries.md", "Projects/Launch plan.md"]);
    let groceries = setup.notes.library().summary("Groceries.md").expect("note");
    assert_eq!(groceries.title, "Groceries");
    assert_eq!((groceries.tasks_done, groceries.tasks_total), (1, 2));
    assert_eq!(groceries.excerpt, "milk · eggs");
    assert!(!groceries.daily);
}

#[test]
fn ids_cannot_leave_the_folder() {
    let setup = setup();
    let library = setup.notes.library();
    for bad in [
        "../x.md",
        "/etc/passwd",
        "a/../../b.md",
        ".hidden.md",
        "x.txt",
        "",
    ] {
        assert!(library.path_of(bad).is_err(), "{bad} was accepted");
    }
    assert!(library.path_of("Projects/Launch plan.md").is_ok());
}

#[test]
fn new_notes_get_their_title_as_file_name() {
    let setup = setup();
    let file = setup
        .notes
        .create(Some("Trip: Rome/Paris"), "")
        .expect("create");
    assert_eq!(file.summary.id, "Trip- Rome-Paris.md");
    assert_eq!(file.text, "# Trip: Rome/Paris\n\n");
    let again = setup
        .notes
        .create(Some("Trip: Rome/Paris"), "")
        .expect("create");
    assert_eq!(again.summary.id, "Trip- Rome-Paris 2.md");
    assert!(
        lock(&setup.host.changes)
            .iter()
            .any(|changes| changes.changed == ["Trip- Rome-Paris.md"])
    );
}

#[test]
fn untitled_notes_take_their_title_when_saved() {
    let setup = setup();
    let file = setup.notes.create(None, "").expect("create");
    assert_eq!(file.summary.id, "Untitled.md");
    let second = setup.notes.create(None, "").expect("create");
    assert_eq!(second.summary.id, "Untitled 2.md");

    // No title yet: the name stays.
    let saved = setup.notes.save("Untitled.md", "\n\n").expect("save");
    assert_eq!(saved.summary.id, "Untitled.md");

    setup.notes.set_pinned("Untitled.md", true);
    let saved = setup
        .notes
        .save("Untitled.md", "# Big idea\nmore")
        .expect("save");
    assert_eq!(saved.summary.id, "Big idea.md");
    assert!(saved.summary.pinned, "the pin moves with the note");
    let folder = setup.notes.library().folder();
    assert!(!folder.join("Untitled.md").exists());
    assert_eq!(
        std::fs::read_to_string(folder.join("Big idea.md")).expect("read"),
        "# Big idea\nmore"
    );
    let last = lock(&setup.host.changes).last().cloned().expect("changes");
    assert_eq!(last.changed, ["Big idea.md"]);
    assert_eq!(last.removed, ["Untitled.md"]);

    // Once named, a note keeps its file when its title changes.
    let saved = setup.notes.save("Big idea.md", "# Other\n").expect("save");
    assert_eq!(saved.summary.id, "Big idea.md");
    assert_eq!(saved.summary.title, "Other");
}

#[test]
fn empty_untitled_notes_are_discarded_when_left() {
    let setup = setup();
    let folder = setup.notes.library().folder();
    let empty = setup.notes.create(None, "").expect("create");
    setup.notes.save(&empty.summary.id, "\n  \n").expect("save");
    assert!(setup.notes.discard_if_empty("Untitled.md"));
    assert!(!folder.join("Untitled.md").exists());
    assert!(!ids(&setup.notes).contains(&"Untitled.md".to_owned()));
    let last = lock(&setup.host.changes).last().cloned().expect("changes");
    assert_eq!(last.removed, ["Untitled.md"]);
    assert!(
        lock(&setup.host.trashed).is_empty(),
        "an empty note is not trashed"
    );

    // Text, a title, a pin or a name of its own keep a note.
    let written = setup.notes.create(None, "a thought").expect("create");
    assert!(!setup.notes.discard_if_empty(&written.summary.id));
    let pinned = setup.notes.create(None, "").expect("create");
    setup.notes.set_pinned(&pinned.summary.id, true);
    assert!(!setup.notes.discard_if_empty(&pinned.summary.id));
    std::fs::write(folder.join("Empty on purpose.md"), "").expect("write");
    setup.notes.rescan();
    assert!(!setup.notes.discard_if_empty("Empty on purpose.md"));
    assert!(!setup.notes.discard_if_empty("Missing.md"));
    assert!(folder.join("Empty on purpose.md").exists());
}

#[test]
fn outside_edits_are_found_and_own_saves_are_not() {
    let setup = setup();
    setup
        .notes
        .save("Groceries.md", "# Groceries\n- bread\n")
        .expect("save");
    assert!(
        setup.notes.library().rescan().is_empty(),
        "own save reported"
    );

    let folder = setup.notes.library().folder();
    std::fs::write(
        folder.join("Groceries.md"),
        "# Groceries\n- butter and more\n",
    )
    .expect("write");
    std::fs::write(folder.join("New.md"), "# New one").expect("write");
    std::fs::remove_file(folder.join("Projects/Launch plan.md")).expect("remove");
    setup.notes.rescan();
    let last = lock(&setup.host.changes).last().cloned().expect("changes");
    let mut changed = last.changed.clone();
    changed.sort();
    assert_eq!(changed, ["Groceries.md", "New.md"]);
    assert_eq!(last.removed, ["Projects/Launch plan.md"]);
    assert_eq!(
        setup.notes.library().text("Groceries.md").as_deref(),
        Some("# Groceries\n- butter and more\n")
    );
}

#[test]
fn search_finds_titles_first_then_text() {
    let setup = setup();
    setup
        .notes
        .create(Some("Friday"), "nothing here")
        .expect("create");
    let found = setup.notes.library().search("friday", 10);
    let titles: Vec<&str> = found.iter().map(|(note, _)| note.title.as_str()).collect();
    assert_eq!(titles, ["Friday", "Launch plan"]);
    assert_eq!(found[0].1, None);
    // The line comes without its Markdown marks, as the excerpts do.
    assert_eq!(found[1].1.as_deref(), Some("Ship the beta on Friday."));
    setup
        .notes
        .create(Some("Chores"), "- [ ] call the plumber")
        .expect("create");
    let found = setup.notes.library().search("plumb", 10);
    assert_eq!(found[0].1.as_deref(), Some("call the plumber"));
    // Every word must match.
    assert_eq!(setup.notes.library().search("beta eggs", 10).len(), 0);
    assert_eq!(setup.notes.library().search("", 10).len(), 4);
}

#[test]
fn root_search_lists_notes_and_finds_text_inside() {
    let setup = setup();
    let provider = NotesProvider::new(&setup.notes);
    assert_eq!(provider.items().len(), 2);
    let item = provider
        .items()
        .iter()
        .find(|item| item.title == "Groceries")
        .cloned()
        .expect("item");
    assert_eq!(item.kind, ItemKind::Note);
    assert_eq!(item.id.as_str(), "notes:Groceries.md");
    assert!(
        item.accessories
            .contains(&Accessory::Text { text: "1/2".into() })
    );

    let inside = provider.query_items("beta");
    assert_eq!(inside.len(), 1);
    assert_eq!(inside[0].title, "Launch plan");
    assert!(provider.query_items("be").is_empty(), "too short");

    setup.notes.set_in_root(false);
    assert!(provider.items().is_empty());
    assert!(provider.query_items("beta").is_empty());
}

#[test]
fn note_actions_open_copy_pin_and_trash() {
    let setup = setup();
    let notes = &setup.notes;
    notes
        .perform("Groceries.md", actions::OPEN_NEW_WINDOW, &context())
        .expect("open");
    assert_eq!(
        lock(&setup.host.opened).last().cloned(),
        Some((Some("Groceries.md".into()), true))
    );

    let copied = notes
        .perform("Groceries.md", actions::COPY_PLAIN, &context())
        .expect("copy");
    assert_eq!(
        copied.into_action(),
        Some(ActionOutcome::CopyText {
            text: "Groceries\n\n☑ milk\n☐ eggs\n".into()
        })
    );
    notes
        .perform("Groceries.md", actions::COPY_HTML, &context())
        .expect("copy html");
    let (html, plain) = lock(&setup.host.copied).last().cloned().expect("copied");
    assert!(html.starts_with("<h1>Groceries</h1>"));
    assert!(plain.starts_with("Groceries"));

    notes
        .perform("Groceries.md", actions::PIN, &context())
        .expect("pin");
    assert!(notes.library().is_pinned("Groceries.md"));
    assert_eq!(ids(notes)[0], "Groceries.md", "pinned notes come first");
    assert_eq!(
        lock(&setup.host.pins).last().cloned(),
        Some(("Groceries.md".into(), true))
    );
    // Pins survive a restart.
    let again = Library::new(
        notes.library().folder(),
        Some(spellbar_config::UserFile::new(
            setup.dir.path().join("notes.json"),
        )),
    );
    assert!(again.is_pinned("Groceries.md"));

    let asked = notes
        .perform("Groceries.md", actions::TRASH, &context())
        .expect("ask");
    assert!(matches!(
        asked.into_action(),
        Some(ActionOutcome::Confirm { .. })
    ));
    let confirmed = ActionContext {
        confirmed: true,
        ..context()
    };
    notes
        .perform("Groceries.md", actions::TRASH, &confirmed)
        .expect("trash");
    assert_eq!(lock(&setup.host.trashed).len(), 1);
    assert!(!ids(notes).contains(&"Groceries.md".to_owned()));
    assert!(!notes.library().is_pinned("Groceries.md"));
}

#[test]
fn the_daily_note_is_made_once() {
    let setup = setup();
    let first = setup.notes.today().expect("today");
    assert!(first.summary.id.starts_with("Daily/"));
    assert!(first.summary.daily);
    assert!(first.text.starts_with("# "));
    assert!(first.text.ends_with("- [ ] "));
    setup
        .notes
        .save(&first.summary.id, "# Today\n- [x] done\n")
        .expect("save");
    let again = setup.notes.today().expect("today");
    assert_eq!(again.summary.id, first.summary.id);
    assert_eq!(again.text, "# Today\n- [x] done\n");
}

#[test]
fn moving_to_another_folder_reads_it() {
    let setup = setup();
    let other = setup.dir.path().join("other");
    std::fs::create_dir_all(&other).expect("folder");
    std::fs::write(other.join("Only.md"), "# Only").expect("write");
    setup.notes.set_folder(other);
    assert_eq!(ids(&setup.notes), ["Only.md"]);
    let last = lock(&setup.host.changes).last().cloned().expect("changes");
    assert_eq!(last.changed, ["Only.md"]);
    assert_eq!(last.removed.len(), 2);
}

#[test]
fn commands_create_and_open_notes() {
    let setup = setup();
    let commands = commands(&setup.notes);
    let items = commands.items();
    let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(
        titles,
        ["New Note", "Open Daily Note", "Search Notes", "Open Notes"]
    );
    let new = items
        .iter()
        .find(|item| item.title == "New Note")
        .expect("new");
    let outcome = commands
        .perform(
            new,
            "open",
            &ActionContext {
                arguments: vec!["Reading list".into()],
                ..context()
            },
        )
        .expect("new");
    assert_eq!(outcome.into_action(), Some(ActionOutcome::Close));
    assert_eq!(
        lock(&setup.host.opened).last().cloned(),
        Some((Some("Reading list.md".into()), false))
    );
    let open = items
        .iter()
        .find(|item| item.title == "Open Notes")
        .expect("open");
    commands.perform(open, "open", &context()).expect("open");
    assert_eq!(
        lock(&setup.host.opened).last().cloned(),
        Some((None, false))
    );
}

#[test]
fn search_notes_lists_searches_and_creates() {
    let setup = setup();
    setup.notes.set_pinned("Groceries.md", true);
    let mut view = SearchNotesView::new(Arc::clone(&setup.notes));
    let View::List(list) = view.render("") else {
        panic!("not a list");
    };
    let titles: Vec<Option<&str>> = list
        .sections
        .iter()
        .map(|section| section.title.as_deref())
        .collect();
    assert_eq!(titles, [Some("Pinned"), Some("Notes")]);
    assert!(list.show_detail);
    let detail = list.sections[0].items[0].detail.clone().expect("detail");
    assert!(detail.markdown.expect("markdown").contains("- [ ] eggs"));

    let View::List(list) = view.render("rome") else {
        panic!("not a list");
    };
    let rows = &list.sections[0].items;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Create Note “rome”");
    assert!(
        !list.show_detail,
        "a lone Create row has nothing to preview"
    );
    let outcome = view
        .perform(
            &rows[0].id,
            "create",
            &ActionContext {
                query: "rome".into(),
                ..context()
            },
        )
        .expect("create");
    assert_eq!(outcome.into_action(), Some(ActionOutcome::Close));
    assert!(ids(&setup.notes).contains(&"rome.md".to_owned()));
}

#[test]
fn glyphs_exist() {
    let known = known_glyphs();
    let setup = setup();
    let provider = NotesProvider::new(&setup.notes);
    for item in provider
        .items()
        .iter()
        .chain(commands(&setup.notes).items().iter())
    {
        if let Icon::Glyph { name } = &item.icon {
            assert!(known.contains(name), "unknown glyph {name}");
        }
    }
    for name in ["calendar-days", "sticky-note", "square-pen", "notebook-pen"] {
        assert!(known.contains(name), "unknown glyph {name}");
    }
}
