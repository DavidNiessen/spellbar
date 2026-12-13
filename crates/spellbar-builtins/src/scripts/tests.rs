use std::time::Duration;

use spellbar_config::UserFile;
use spellbar_core::ViewController;
use spellbar_core::protocol::{FormValues, View};

use super::*;

/// Records what scripts ask of the app.
#[derive(Default)]
struct TestHost {
    huds: Mutex<Vec<String>>,
    changes: AtomicU64,
    edited: Mutex<Vec<PathBuf>>,
}

impl ScriptHost for TestHost {
    fn show_hud(&self, message: &str) {
        lock(&self.huds).push(message.to_owned());
    }

    fn show_failure(&self, message: &str) {
        lock(&self.huds).push(format!("failed: {message}"));
    }

    fn results_changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }

    fn edit_file(&self, path: &Path) -> Result<(), String> {
        lock(&self.edited).push(path.to_path_buf());
        Ok(())
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    host: Arc<TestHost>,
    scripts: Arc<Scripts>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let library = ScriptLibrary::open(
            UserFile::new(dir.path().join("config/scripts.toml")),
            dir.path().join("config/scripts"),
        );
        let host = Arc::new(TestHost::default());
        let scripts = Scripts::new(library, Arc::clone(&host) as Arc<dyn ScriptHost>);
        Self { dir, host, scripts }
    }

    fn folder(&self) -> PathBuf {
        self.scripts.library().default_folder().to_path_buf()
    }

    /// Writes a script into the default folder and rescans.
    fn script(&self, name: &str, header: &str, body: &str) -> PathBuf {
        let path = self.folder().join(name);
        let text = format!("#!/bin/sh\n# @spellbar.schemaVersion 1\n{header}\n{body}\n");
        std::fs::write(&path, text).expect("written");
        set_executable(&path, true);
        self.scripts.library().rescan();
        path
    }

    fn item(&self, title: &str) -> Item {
        self.scripts
            .items()
            .iter()
            .find(|item| item.title == title)
            .cloned()
            .unwrap_or_else(|| panic!("no item {title}"))
    }

    fn perform(&self, title: &str, action: &str, arguments: &[&str], confirmed: bool) -> Outcome {
        let item = self.item(title);
        let context = ActionContext {
            arguments: arguments.iter().map(|&a| a.to_owned()).collect(),
            confirmed,
            ..ActionContext::default()
        };
        ScriptsProvider::new(&self.scripts)
            .perform(&item, action, &context)
            .expect("performed")
    }

    #[cfg(unix)]
    fn wait_for_hud(&self) -> String {
        wait_until(|| lock(&self.host.huds).first().cloned())
    }
}

fn wait_until<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn set_executable(path: &Path, executable: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if executable { 0o755 } else { 0o644 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
    }
    #[cfg(not(unix))]
    let _ = (path, executable);
}

#[test]
fn a_new_scripts_folder_gets_an_example_and_a_config_template() {
    let fixture = Fixture::new();
    let titles: Vec<String> = fixture
        .scripts
        .items()
        .iter()
        .map(|i| i.title.clone())
        .collect();
    assert_eq!(titles, ["Hello World"]);
    let config = std::fs::read_to_string(fixture.dir.path().join("config/scripts.toml"))
        .expect("config written");
    assert_eq!(config, library::CONFIG_TEMPLATE);
    let item = fixture.item("Hello World");
    assert_eq!(
        item.icon,
        Icon::Emoji {
            emoji: "👋".into()
        }
    );
    assert_eq!(item.subtitle.as_deref(), Some("Examples"));
    assert_eq!(item.arguments.len(), 1);
    assert!(!item.arguments[0].required);
    assert!(item.id.as_str().starts_with("scripts:"));
}

#[test]
fn files_without_headers_are_skipped_and_broken_headers_are_reported() {
    let fixture = Fixture::new();
    std::fs::write(fixture.folder().join("notes.txt"), "just text").expect("written");
    std::fs::write(
        fixture.folder().join(".hidden.sh"),
        "# @spellbar.title Hidden",
    )
    .expect("written");
    std::fs::write(
        fixture.folder().join("binary"),
        b"\0\x01# @spellbar.title X",
    )
    .expect("written");
    let broken = fixture.folder().join("broken.sh");
    std::fs::write(
        &broken,
        "#!/bin/sh\n# @spellbar.title Broken\n# @spellbar.mode loud\n",
    )
    .expect("written");
    fixture.scripts.library().rescan();

    let titles: Vec<String> = fixture
        .scripts
        .items()
        .iter()
        .map(|i| i.title.clone())
        .collect();
    assert_eq!(titles, ["broken.sh", "Hello World"]);
    let item = fixture.item("broken.sh");
    assert_eq!(
        item.accessories,
        [Accessory::Tag {
            text: "Error".into()
        }]
    );
    assert_eq!(
        item.subtitle.as_deref(),
        Some(
            "Line 3: Unknown mode “loud”; use full, compact, silent, inline, list, dmenu or jsonrpc"
        )
    );
    assert_eq!(item.actions[0].id, SHOW_PROBLEMS);
    assert!(matches!(
        fixture.perform("broken.sh", RUN, &[], false),
        Outcome::Push(_)
    ));
}

#[test]
fn arguments_and_keywords_come_from_the_header() {
    let fixture = Fixture::new();
    fixture.script(
        "search.sh",
        "# @spellbar.title Search Docs\n# @spellbar.mode silent\n# @spellbar.packageName Docs\n# @spellbar.keywords manual\n# @spellbar.icon terminal\n# @spellbar.argument1 {\"type\": \"text\", \"placeholder\": \"Query\", \"percentEncoded\": true}\n# @spellbar.argument2 {\"type\": \"dropdown\", \"placeholder\": \"Site\", \"data\": [{\"title\": \"API\", \"value\": \"api\"}]}\n# @spellbar.argument3 {\"type\": \"password\", \"placeholder\": \"Token\", \"optional\": true}",
        "true",
    );
    let item = fixture.item("Search Docs");
    assert_eq!(
        item.icon,
        Icon::Glyph {
            name: "terminal".into()
        }
    );
    assert!(item.keywords.iter().any(|k| k == "manual"));
    assert!(item.keywords.iter().any(|k| k == "Docs"));
    assert!(item.keywords.iter().any(|k| k == "search"));
    let kinds: Vec<_> = item.arguments.iter().map(|a| a.kind.clone()).collect();
    assert_eq!(
        kinds,
        [
            ArgumentKind::Text,
            ArgumentKind::Dropdown {
                options: vec![DropdownOption::new("api", "API")]
            },
            ArgumentKind::Password,
        ]
    );
    assert_eq!(item.arguments[0].placeholder, "Query");
    assert!(item.arguments[1].required && !item.arguments[2].required);
    let actions: Vec<_> = item.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(actions, [RUN, RUN_WITH_OUTPUT, EDIT, REVEAL]);
}

#[test]
fn values_are_passed_one_per_argument_and_encoded_on_request() {
    let header = match header::parse(
        "# @spellbar.schemaVersion 1\n# @spellbar.title X\n# @spellbar.argument1 {\"type\": \"text\", \"percentEncoded\": true}\n# @spellbar.argument2 {\"type\": \"text\", \"optional\": true}\n",
    ) {
        Some(header::Parsed {
            header: Some(header),
            ..
        }) => header,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        script_arguments(&header, &["a b/ä?".into()]),
        ["a%20b%2F%C3%A4%3F", ""]
    );
}

#[cfg(unix)]
#[test]
fn full_scripts_open_their_output_and_compact_ones_report_in_the_hud() {
    let fixture = Fixture::new();
    fixture.script("full.sh", "# @spellbar.title Full", "echo \"full $1\"");
    let Outcome::Push(mut view) = fixture.perform("Full", RUN, &[], false) else {
        panic!("full scripts open a view");
    };
    assert_eq!(view.title(), "Full");
    let markdown = wait_until(|| match view.render("") {
        View::Detail(detail) if !detail.loading => Some(detail.markdown),
        _ => None,
    });
    assert_eq!(markdown, "```text\nfull \n```");

    fixture.script(
        "compact.sh",
        "# @spellbar.title Compact\n# @spellbar.mode compact\n# @spellbar.argument1 {\"type\": \"text\"}",
        "echo working\necho \"done with $1\"",
    );
    let outcome = fixture.perform("Compact", RUN, &["files"], false);
    assert!(matches!(outcome, Outcome::Action(ActionOutcome::Close)));
    assert_eq!(fixture.wait_for_hud(), "done with files");
}

#[cfg(unix)]
#[test]
fn silent_scripts_only_report_failures() {
    let fixture = Fixture::new();
    fixture.script(
        "ok.sh",
        "# @spellbar.title Quiet\n# @spellbar.mode silent",
        "echo fine",
    );
    fixture.script(
        "bad.sh",
        "# @spellbar.title Loud\n# @spellbar.mode silent",
        "echo output\necho 'disk is full' >&2\nexit 1",
    );
    assert!(matches!(
        fixture.perform("Quiet", RUN, &[], false),
        Outcome::Action(ActionOutcome::Close)
    ));
    assert!(matches!(
        fixture.perform("Loud", RUN, &[], false),
        Outcome::Action(ActionOutcome::Close)
    ));
    assert_eq!(fixture.wait_for_hud(), "failed: disk is full");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(lock(&fixture.host.huds).len(), 1);
}

#[cfg(unix)]
#[test]
fn scripts_can_ask_first() {
    let fixture = Fixture::new();
    fixture.script(
        "ask.sh",
        "# @spellbar.title Careful\n# @spellbar.mode compact\n# @spellbar.needsConfirmation true\n# @spellbar.description Deletes the cache",
        "echo deleted",
    );
    let Outcome::Action(ActionOutcome::Confirm { confirmation }) =
        fixture.perform("Careful", RUN, &[], false)
    else {
        panic!("asks first");
    };
    assert_eq!(confirmation.title, "Run “Careful”?");
    assert_eq!(confirmation.message.as_deref(), Some("Deletes the cache"));
    assert!(lock(&fixture.host.huds).is_empty());
    fixture.perform("Careful", RUN, &[], true);
    assert_eq!(fixture.wait_for_hud(), "deleted");
}

#[cfg(unix)]
#[test]
fn scripts_without_the_executable_bit_offer_to_fix_it() {
    let fixture = Fixture::new();
    let path = fixture.script(
        "plain.sh",
        "# @spellbar.title Plain\n# @spellbar.mode compact",
        "echo ran",
    );
    set_executable(&path, false);
    fixture.scripts.library().rescan();
    let item = fixture.item("Plain");
    assert!(item.accessories.contains(&Accessory::Tag {
        text: "Not Executable".into()
    }));
    assert!(item.actions.iter().any(|a| a.id == MAKE_EXECUTABLE));
    let Outcome::Action(ActionOutcome::Confirm { confirmation }) =
        fixture.perform("Plain", RUN, &[], false)
    else {
        panic!("offers to fix it");
    };
    assert_eq!(confirmation.confirm_title, "Make Executable");
    fixture.perform("Plain", RUN, &[], true);
    assert_eq!(fixture.wait_for_hud(), "ran");
    assert!(spellbar_platform::script::is_executable(&path));
    assert!(fixture.item("Plain").accessories.is_empty());
}

#[cfg(unix)]
#[test]
fn inline_scripts_show_their_output_in_the_subtitle() {
    let fixture = Fixture::new();
    let marker = fixture.dir.path().join("count");
    fixture.script(
        "inline.sh",
        "# @spellbar.title Weather\n# @spellbar.mode inline",
        &format!(
            "echo x >> '{}'\necho \"Sunny, 21°\"\necho second line",
            marker.display()
        ),
    );
    let subtitle = wait_until(|| {
        let item = fixture.item("Weather");
        (item.subtitle.as_deref() == Some("Sunny, 21°")).then_some(item.subtitle)
    });
    assert_eq!(subtitle.as_deref(), Some("Sunny, 21°"));
    assert!(fixture.host.changes.load(Ordering::SeqCst) > 0);
    // Without a refresh time it ran once; running it again is up to the user.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        std::fs::read_to_string(&marker)
            .expect("ran")
            .lines()
            .count(),
        1
    );
    assert!(matches!(
        fixture.perform("Weather", RUN, &[], false),
        Outcome::Action(ActionOutcome::KeepOpen)
    ));
    wait_until(|| {
        (std::fs::read_to_string(&marker).ok()?.lines().count() == 2
            && fixture.item("Weather").subtitle.as_deref() == Some("Sunny, 21°"))
        .then_some(())
    });
}

#[cfg(unix)]
#[test]
fn failing_inline_scripts_say_so() {
    let fixture = Fixture::new();
    fixture.script(
        "inline.sh",
        "# @spellbar.title Status\n# @spellbar.mode inline\n# @spellbar.refreshTime 1h",
        "echo 'no network' >&2\nexit 2",
    );
    let item = wait_until(|| {
        let item = fixture.item("Status");
        (item.subtitle.as_deref() == Some("no network")).then_some(item)
    });
    assert_eq!(
        item.accessories,
        [Accessory::Tag {
            text: "Failed".into()
        }]
    );
    let state = lock(&fixture.scripts.inline)
        .get(&fixture.folder().join("inline.sh"))
        .map(|s| (s.failures, s.next.is_some()));
    assert_eq!(state, Some((1, true)));
}

#[test]
fn failures_back_off_exponentially_up_to_an_hour() {
    let minute = Duration::from_mins(1);
    assert_eq!(backoff(minute, 1), minute * 2);
    assert_eq!(backoff(minute, 3), minute * 8);
    assert_eq!(backoff(minute, 10), MAX_BACKOFF);
    let day = Duration::from_hours(24);
    assert_eq!(backoff(day, 2), day);
}

#[test]
fn folders_are_added_to_the_config_file_and_removed_again() {
    let fixture = Fixture::new();
    let library = fixture.scripts.library();
    let extra = fixture.dir.path().join("my scripts");
    std::fs::create_dir_all(&extra).expect("created");
    std::fs::write(
        extra.join("tool.sh"),
        "#!/bin/sh\n# @spellbar.schemaVersion 1\n# @spellbar.title Tool\n",
    )
    .expect("written");

    assert_eq!(library.add_folder(&extra), Ok(true));
    assert_eq!(library.add_folder(&extra), Ok(false));
    assert_eq!(library.add_folder(&fixture.folder()), Ok(false));
    let config = std::fs::read_to_string(library.config_path()).expect("read");
    assert!(
        config.starts_with("# Folders with script commands."),
        "{config}"
    );
    assert!(
        config.contains(&format!("\"{}\"", extra.display())),
        "{config}"
    );
    assert!(
        fixture
            .scripts
            .items()
            .iter()
            .any(|item| item.title == "Tool")
    );
    let folders = library.folders();
    assert_eq!(folders.len(), 2);
    assert!(folders[0].is_default && !folders[1].is_default);

    assert_eq!(library.remove_folder(&extra), Ok(true));
    assert_eq!(library.remove_folder(&extra), Ok(false));
    assert!(
        !fixture
            .scripts
            .items()
            .iter()
            .any(|item| item.title == "Tool")
    );
}

#[test]
fn a_broken_config_keeps_the_last_folders() {
    let fixture = Fixture::new();
    let library = fixture.scripts.library();
    let missing = fixture.dir.path().join("missing");
    assert_eq!(library.add_folder(&missing), Ok(true));
    assert_eq!(
        library.folders()[1].problem.as_deref(),
        Some("The folder does not exist")
    );
    std::fs::write(library.config_path(), "directories = [").expect("written");
    let error = library.add_folder(fixture.dir.path()).expect_err("refused");
    assert!(matches!(error, EditError::Invalid(_)), "{error:?}");
}

#[test]
fn paths_resolve_home_and_relative_folders() {
    let base = Path::new("/base");
    assert_eq!(library::resolve("/abs", base), PathBuf::from("/abs"));
    assert_eq!(
        library::resolve("rel/dir", base),
        PathBuf::from("/base/rel/dir")
    );
    if let Some(home) = std::env::home_dir() {
        assert_eq!(library::resolve("~/x", base), home.join("x"));
        assert_eq!(library::resolve("~", base), home);
    }
}

#[test]
fn changes_in_the_folders_are_picked_up() {
    let fixture = Fixture::new();
    let _watch = fixture.scripts.library().watch().expect("watching");
    std::fs::write(
        fixture.folder().join("new.sh"),
        "#!/bin/sh\n# @spellbar.schemaVersion 1\n# @spellbar.title Fresh\n",
    )
    .expect("written");
    wait_until(|| {
        fixture
            .scripts
            .items()
            .iter()
            .any(|item| item.title == "Fresh")
            .then_some(())
    });
    std::fs::remove_file(fixture.folder().join("new.sh")).expect("removed");
    wait_until(|| {
        (!fixture
            .scripts
            .items()
            .iter()
            .any(|item| item.title == "Fresh"))
        .then_some(())
    });
}

#[test]
fn the_create_form_writes_a_script_and_opens_it() {
    let fixture = Fixture::new();
    let mut form = CreateScriptForm::new(Arc::clone(&fixture.scripts));
    let View::Form(rendered) = form.render("") else {
        panic!("a form");
    };
    assert_eq!(
        rendered.submit_action().map(|a| a.id.as_str()),
        Some("create")
    );
    let language = Language::available()[0];
    let values = FormValues::new()
        .with("title", "Open Pull Requests")
        .with("mode", "compact")
        .with("language", language.id())
        .with("package", "Dev")
        .with("description", "");
    let context = ActionContext {
        form: Some(values),
        ..ActionContext::default()
    };
    let outcome = form.perform("", "create", &context).expect("created");
    let name = format!("open-pull-requests.{}", language.extension());
    assert!(matches!(
        outcome,
        Outcome::Action(ActionOutcome::Hud { ref message }) if *message == format!("Created {name}")
    ));
    let path = fixture.folder().join(&name);
    assert_eq!(*lock(&fixture.host.edited), std::slice::from_ref(&path));
    let item = fixture.item("Open Pull Requests");
    assert_eq!(item.subtitle.as_deref(), Some("Dev"));

    let empty = ActionContext {
        form: Some(
            FormValues::new()
                .with("title", " ")
                .with("language", language.id()),
        ),
        ..ActionContext::default()
    };
    assert!(matches!(
        form.perform("", "create", &empty).expect("answered"),
        Outcome::Action(ActionOutcome::Invalid { .. })
    ));
}

#[test]
fn the_overview_lists_scripts_folders_and_problems() {
    let fixture = Fixture::new();
    std::fs::write(
        fixture.folder().join("broken.sh"),
        "# @spellbar.title Broken\n",
    )
    .expect("written");
    fixture.scripts.library().rescan();
    let mut view = ScriptsView::new(Arc::clone(&fixture.scripts));
    let View::List(list) = view.render("") else {
        panic!("a list");
    };
    let sections: Vec<_> = list
        .sections
        .iter()
        .map(|s| (s.title.clone().unwrap_or_default(), s.items.len()))
        .collect();
    assert_eq!(
        sections,
        [
            ("Need Attention".to_owned(), 1),
            ("Script Commands".to_owned(), 1),
            ("Script Directories".to_owned(), 1),
        ]
    );
    let broken = &list.sections[0].items[0];
    let detail = broken
        .detail
        .as_ref()
        .and_then(|d| d.markdown.clone())
        .unwrap_or_default();
    assert!(
        detail.contains("Add “@spellbar.schemaVersion 1” to the header"),
        "{detail}"
    );
}

#[test]
fn icons_are_known_glyphs() {
    struct NoDialogs;
    impl FileDialogs for NoDialogs {
        fn pick_file(&self, _: &str, _: &[&str]) -> Option<PathBuf> {
            None
        }
        fn save_file(&self, _: &str, _: &str) -> Option<PathBuf> {
            None
        }
        fn pick_folder(&self, _: &str) -> Option<PathBuf> {
            None
        }
    }
    let known = crate::testing::known_glyphs();
    let fixture = Fixture::new();
    let provider = commands(&fixture.scripts, Arc::new(NoDialogs));
    let mut glyphs: Vec<String> = provider
        .items()
        .iter()
        .filter_map(|item| match &item.icon {
            Icon::Glyph { name } => Some(name.clone()),
            _ => None,
        })
        .collect();
    glyphs.extend([
        "script".to_owned(),
        "warning".to_owned(),
        "folder".to_owned(),
    ]);
    for glyph in glyphs {
        assert!(known.contains(&glyph), "unknown glyph {glyph}");
    }
}

// Protocol adapters (EXT-9).

#[test]
fn adapter_modes_and_the_filter_key_are_read() {
    let parse = |text: &str| header::parse(text).expect("a header");
    let list = parse(
        "# @spellbar.schemaVersion 1\n# @spellbar.title Issues\n# @spellbar.mode list\n# @spellbar.filter script\n",
    );
    let header = list.header.expect("valid");
    assert_eq!(header.mode, Mode::List);
    assert_eq!(header.filter, Filter::Script);
    assert!(list.problems.is_empty());

    let rpc =
        parse("# @spellbar.schemaVersion 1\n# @spellbar.title Rpc\n# @spellbar.mode json-rpc\n");
    assert_eq!(rpc.header.expect("valid").mode, Mode::JsonRpc);

    let misplaced = parse(
        "# @spellbar.schemaVersion 1\n# @spellbar.title X\n# @spellbar.mode dmenu\n# @spellbar.filter script\n",
    );
    assert_eq!(misplaced.header.expect("valid").filter, Filter::Spellbar);
    assert_eq!(misplaced.problems.len(), 1);
    assert_eq!(misplaced.problems[0].severity, Severity::Warning);
}

#[test]
fn json_item_lists_are_read_in_every_shape() {
    use adapters::{ActionKind, ScriptList};

    let list = ScriptList::parse(
        r#"{"placeholder": "Find", "items": [
            {"title": "One", "arg": "1", "url": "https://example.com"},
            {"uid": "two", "title": "Two", "actions": [{"title": "Do", "type": "run", "value": "x"}]},
            {"subtitle": "no title"},
            "Three"
        ]}"#,
    )
    .expect("parsed");
    assert_eq!(list.placeholder.as_deref(), Some("Find"));
    let titles: Vec<&str> = list.items.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["One", "Two", "Three"]);
    // Rows without actions open their link first and can be copied and pasted.
    let kinds: Vec<ActionKind> = list.items[0]
        .actions(false)
        .iter()
        .map(|a| a.kind)
        .collect();
    assert_eq!(
        kinds,
        [ActionKind::Open, ActionKind::Copy, ActionKind::Paste]
    );
    assert_eq!(list.get("two").map(|item| item.title.as_str()), Some("Two"));
    assert_eq!(
        list.get("#2").map(|item| item.title.as_str()),
        Some("Three")
    );
    // JSON-RPC rows hand themselves back first.
    assert_eq!(list.items[2].actions(true)[0].kind, ActionKind::Run);

    let bare = ScriptList::parse(r#"[{"title": "A"}]"#).expect("an array works");
    assert_eq!(bare.items.len(), 1);
    assert!(ScriptList::parse("not json").is_err());
    assert!(ScriptList::parse("  ").is_err());
}

#[cfg(unix)]
fn list_rows(view: &mut dyn ViewController, query: &str) -> Vec<(String, String)> {
    wait_until(|| match view.render(query) {
        View::List(list) if !list.loading => Some(
            list.sections
                .into_iter()
                .flat_map(|section| section.items)
                .map(|item| (item.id, item.title))
                .collect(),
        ),
        _ => None,
    })
}

#[cfg(unix)]
fn pushed(outcome: Outcome) -> Box<dyn ViewController> {
    match outcome {
        Outcome::Push(view) => view,
        other => panic!("expected a view, got {other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn a_list_script_shows_its_items_and_runs_again_for_a_chosen_row() {
    let fixture = Fixture::new();
    fixture.script(
        "issues.sh",
        "# @spellbar.title Issues\n# @spellbar.mode list\n# @spellbar.argument1 {\"type\": \"text\", \"placeholder\": \"Repo\"}",
        r#"if [ "$SPELLBAR_ACTION" = run ]; then
  echo "[{\"title\": \"Closed $SPELLBAR_ARG in $1\"}]"
  exit 0
fi
echo "{\"items\": [{\"title\": \"Fix $1\", \"arg\": \"42\", \"actions\": [{\"title\": \"Close\", \"type\": \"run\"}, {\"title\": \"Copy\", \"type\": \"copy\"}]}]}""#,
    );
    let mut view = pushed(fixture.perform("Issues", RUN, &["spellbar"], false));
    let rows = list_rows(view.as_mut(), "");
    assert_eq!(rows, [("#0".to_owned(), "Fix spellbar".to_owned())]);

    let copied = view
        .perform("#0", "1:copy", &ActionContext::default())
        .expect("copied");
    assert!(matches!(copied, Outcome::Action(ActionOutcome::CopyText { text }) if text == "42"));

    let mut next = pushed(
        view.perform("#0", "0:run", &ActionContext::default())
            .expect("ran"),
    );
    assert_eq!(next.title(), "Fix spellbar");
    assert_eq!(list_rows(next.as_mut(), "")[0].1, "Closed 42 in spellbar");
}

#[cfg(unix)]
#[test]
fn a_list_script_that_filters_runs_for_each_query() {
    let fixture = Fixture::new();
    fixture.script(
        "search.sh",
        "# @spellbar.title Search\n# @spellbar.mode list\n# @spellbar.filter script",
        r#"echo "[\"q=$SPELLBAR_QUERY\", \"arg=$1\"]""#,
    );
    let mut view = pushed(fixture.perform("Search", RUN, &[], false));
    let rows = list_rows(view.as_mut(), "");
    assert_eq!(rows[0].1, "q=");
    let rows = wait_until(|| {
        let rows = list_rows(view.as_mut(), "abc");
        (rows[0].1 == "q=abc").then_some(rows)
    });
    assert_eq!(rows[1].1, "arg=abc");
    match view.render("abc") {
        View::List(list) => assert!(!list.search.filtering),
        other => panic!("{other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn a_broken_list_script_says_why() {
    let fixture = Fixture::new();
    fixture.script(
        "broken.sh",
        "# @spellbar.title Broken\n# @spellbar.mode list",
        "echo not json",
    );
    let mut view = pushed(fixture.perform("Broken", RUN, &[], false));
    let list = wait_until(|| match view.render("") {
        View::List(list) if !list.loading => Some(list),
        _ => None,
    });
    let empty = list.empty.expect("an empty view");
    assert_eq!(empty.title, "The Script Failed");
    assert!(
        empty
            .description
            .unwrap_or_default()
            .contains("not a JSON item list")
    );
}

#[cfg(unix)]
#[test]
fn a_dmenu_script_gets_the_chosen_line_back() {
    let fixture = Fixture::new();
    let log = fixture.dir.path().join("chosen.txt");
    fixture.script(
        "fruit.sh",
        "# @spellbar.title Fruit\n# @spellbar.mode dmenu",
        &format!(
            r#"if [ -z "$SPELLBAR_CHOICE" ]; then printf 'Apple\nBanana\n'; exit 0; fi
read -r piped
echo "$1|$SPELLBAR_CHOICE|$piped" > {}
if [ "$1" = Apple ]; then printf 'Green\nRed\n'; fi"#,
            log.display()
        ),
    );
    let mut view = pushed(fixture.perform("Fruit", RUN, &[], false));
    let rows = list_rows(view.as_mut(), "");
    let titles: Vec<&str> = rows.iter().map(|(_, title)| title.as_str()).collect();
    assert_eq!(titles, ["Apple", "Banana"]);

    // A choice that prints lines opens them as the next list.
    let mut next = pushed(
        view.perform("#0", "0:run", &ActionContext::default())
            .expect("chosen"),
    );
    assert_eq!(
        std::fs::read_to_string(&log).expect("logged"),
        "Apple|Apple|Apple\n"
    );
    assert_eq!(list_rows(next.as_mut(), "").len(), 2);

    // One that prints nothing closes the bar.
    let done = view
        .perform("#1", "0:run", &ActionContext::default())
        .expect("chosen");
    assert!(matches!(done, Outcome::Action(ActionOutcome::Close)));
}

#[cfg(unix)]
#[test]
fn a_json_rpc_script_answers_queries_and_actions() {
    let fixture = Fixture::new();
    // A tiny server in plain sh: answers by method, echoing the request's ID.
    fixture.script(
        "rpc.sh",
        "# @spellbar.title Rpc\n# @spellbar.mode jsonrpc",
        r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"placeholder\":\"Ask\"}}" ;;
    *'"method":"query"'*)
      q=$(printf '%s' "$line" | sed -n 's/.*"query":"\([^"]*\)".*/\1/p')
      echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"items\":[{\"id\":\"a\",\"title\":\"echo $q\"},{\"id\":\"b\",\"title\":\"Clear\"}]}}" ;;
    *'"method":"action"'*'"id":"b"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"type\":\"query\",\"query\":\"\"}}" ;;
    *'"method":"action"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"type\":\"copy\",\"text\":\"chosen\"}}" ;;
    *'"method":"shutdown"'*) exit 0 ;;
  esac
done"#,
    );
    let mut view = pushed(fixture.perform("Rpc", RUN, &[], false));
    assert_eq!(list_rows(view.as_mut(), "")[0].1, "echo ");
    let rows = wait_until(|| {
        let rows = list_rows(view.as_mut(), "hi");
        (rows[0].1 == "echo hi").then_some(rows)
    });
    assert_eq!(rows[0].0, "a");
    let answer = view
        .perform("a", "0:run", &ActionContext::default())
        .expect("acted");
    assert!(
        matches!(answer, Outcome::Action(ActionOutcome::CopyText { text }) if text == "chosen")
    );
    // A `query` answer replaces the search text, as after adding what was typed.
    let cleared = view
        .perform("b", "0:run", &ActionContext::default())
        .expect("acted");
    assert!(
        matches!(&cleared, Outcome::Action(ActionOutcome::SetQuery { query }) if query.is_empty()),
        "{cleared:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_json_rpc_script_that_cannot_start_says_so() {
    let fixture = Fixture::new();
    let path = fixture.script(
        "dead.sh",
        "# @spellbar.title Dead\n# @spellbar.mode jsonrpc",
        "exit 3",
    );
    let mut view = pushed(fixture.perform("Dead", RUN, &[], false));
    let list = wait_until(|| match view.render("") {
        View::List(list) if !list.loading => Some(list),
        _ => None,
    });
    let description = list
        .empty
        .and_then(|empty| empty.description)
        .unwrap_or_default();
    assert!(
        description.contains("exit code 3") || description.contains("not running"),
        "{description}"
    );
    let _ = path;
}

/// The example scripts in `examples/scripts` read as adapter commands without problems,
/// and the ones that need only a shell work.
#[cfg(unix)]
#[test]
fn the_example_adapter_scripts_work() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/scripts");
    let fixture = Fixture::new();
    let mut modes = Vec::new();
    for entry in std::fs::read_dir(&examples).expect("examples/scripts") {
        let path = entry.expect("entry").path();
        let text = std::fs::read_to_string(&path).expect("read");
        let parsed = header::parse(&text).expect("a script command");
        assert_eq!(parsed.problems, [], "{}", path.display());
        modes.push(parsed.header.expect("runs").mode);
        let copy = fixture.folder().join(path.file_name().expect("a name"));
        std::fs::copy(&path, &copy).expect("copied");
        set_executable(&copy, true);
    }
    for mode in [Mode::List, Mode::Dmenu, Mode::JsonRpc] {
        assert!(modes.contains(&mode), "no example of {}", mode.name());
    }
    fixture.scripts.library().rescan();

    let mut codes = pushed(fixture.perform("HTTP Status Codes", RUN, &[], false));
    let rows = list_rows(codes.as_mut(), "");
    assert_eq!(rows.len(), 18);
    assert_eq!(rows[9].1, "404 Not Found");

    let mut cities = pushed(fixture.perform("Time In…", RUN, &[], false));
    let rows = list_rows(cities.as_mut(), "");
    assert!(rows.iter().any(|(_, title)| title == "Tokyo"), "{rows:?}");
    let tokyo = rows
        .iter()
        .find(|(_, title)| title == "Tokyo")
        .expect("Tokyo");
    let chosen = cities
        .perform(&tokyo.0, "0:run", &ActionContext::default())
        .expect("chosen");
    assert!(
        matches!(&chosen, Outcome::Action(ActionOutcome::Hud { message }) if message.starts_with("Tokyo: ")),
        "{chosen:?}"
    );
}
