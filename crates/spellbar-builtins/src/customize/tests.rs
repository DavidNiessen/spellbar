use std::sync::{Arc, Mutex};

use spellbar_config::{ConfigDocument, ConfigStore, UserFile};
use spellbar_core::protocol::{FormValues, Hotkey, View};
use spellbar_core::{
    ActionContext, ActionOutcome, Item, ItemId, ItemKind, RankingSettings, SearchEngine,
    SectionKind, StaticProvider, UserAction, ViewHandle,
};
use spellbar_store::Store;

use super::*;

fn id(text: &str) -> ItemId {
    ItemId::from(text)
}

fn hotkey(text: &str) -> Hotkey {
    text.parse().expect("a valid hotkey")
}

const HAND_WRITTEN: &str = r#"# My launcher settings
favorites = [
    "apps:terminal", # the shell first
    "apps:firefox",
]

# Browsers
[commands."apps:firefox"]
alias = "ff" # short
hotkey = "ctrl+alt+f"
hotkey-mode = "toggle"
"#;

#[test]
fn reads_a_hand_written_file() {
    let file = CommandsFile::parse(HAND_WRITTEN).expect("parses");
    assert_eq!(file.favorites(), [id("apps:terminal"), id("apps:firefox")]);
    let firefox = file.command(&id("apps:firefox")).expect("has settings");
    assert_eq!(firefox.alias.as_deref(), Some("ff"));
    assert_eq!(firefox.hotkey, Some(hotkey("Ctrl+Alt+F")));
    assert_eq!(firefox.hotkey_mode, HotkeyMode::Toggle);
    assert!(firefox.enabled);
    assert!(file.problems().is_empty(), "{:?}", file.problems());

    let customizations = file.customizations();
    assert_eq!(customizations.favorites.len(), 2);
    assert_eq!(
        customizations
            .hotkeys
            .get(&id("apps:firefox"))
            .map(String::as_str),
        Some("Ctrl+Alt+F")
    );
}

#[test]
fn edits_keep_comments_and_formatting() {
    let mut file = CommandsFile::parse(HAND_WRITTEN).expect("parses");
    file.set_alias(&id("apps:firefox"), Some("fx"))
        .expect("set");
    file.move_favorite(&id("apps:firefox"), -1).expect("moved");
    file.set_favorite(&id("cmd:emoji"), true).expect("added");
    file.set_enabled(&id("system:sleep"), false)
        .expect("hidden");
    let text = file.to_text();
    assert!(text.starts_with("# My launcher settings\n"), "{text}");
    assert!(text.contains("alias = \"fx\" # short"), "{text}");
    assert!(
        text.contains("\"apps:terminal\", # the shell first"),
        "{text}"
    );
    assert!(
        text.contains("# Browsers\n[commands.\"apps:firefox\"]"),
        "{text}"
    );
    assert!(
        text.contains("[commands.\"system:sleep\"]\nenabled = false"),
        "{text}"
    );

    // What was written reads back the same.
    let again = CommandsFile::parse(&text).expect("parses");
    assert_eq!(
        again.favorites(),
        [id("apps:firefox"), id("apps:terminal"), id("cmd:emoji")]
    );
    assert_eq!(again.commands(), file.commands());
    assert!(
        again
            .customizations()
            .disabled
            .contains(&id("system:sleep"))
    );

    // Removing the last setting of an item removes its table.
    let mut file = again;
    file.set_enabled(&id("system:sleep"), true).expect("shown");
    assert!(!file.to_text().contains("system:sleep"));
}

#[test]
fn a_new_file_keeps_its_header_above_a_first_command_table() {
    let mut file = CommandsFile::default();
    file.set_enabled(&id("system:sleep"), false)
        .expect("hidden");
    let text = file.to_text();
    assert!(text.starts_with("# Spellbar commands"), "{text}");
    assert!(
        text.ends_with("\n\n[commands.\"system:sleep\"]\nenabled = false\n"),
        "{text}"
    );
    let again = CommandsFile::parse(&text).expect("parses");
    assert!(again.problems().is_empty());
}

#[test]
fn a_new_file_keeps_its_header_on_top() {
    let mut file = CommandsFile::default();
    file.set_favorite(&id("apps:terminal"), true)
        .expect("added");
    file.set_hotkey(
        &id("apps:terminal"),
        Some((&hotkey("Ctrl+Alt+T"), HotkeyMode::Open)),
    )
    .expect("set");
    let text = file.to_text();
    assert!(text.starts_with("# Spellbar commands"), "{text}");
    assert!(
        text.contains("\nfavorites = [\"apps:terminal\"]\n\n[commands.\"apps:terminal\"]\nhotkey = \"Ctrl+Alt+T\"\n"),
        "{text}"
    );
    let again = CommandsFile::parse(&text).expect("parses");
    assert_eq!(again.favorites(), [id("apps:terminal")]);
    assert!(again.problems().is_empty());

    // Removing the hotkey leaves no empty table behind.
    let mut file = again;
    file.set_hotkey(&id("apps:terminal"), None)
        .expect("removed");
    assert!(
        !file.to_text().contains("[commands.\"apps:terminal\"]"),
        "{}",
        file.to_text()
    );
}

#[test]
fn problems_are_reported_and_the_rest_still_applies() {
    let text = r#"
favorites = ["apps:a", 3, "apps:a"]

[commands."apps:a"]
alias = "has space"
hotkey = "t"
hotkey-mode = "sometimes"
enabled = "no"
colour = "red"

[commands."apps:b"]
alias = "b"
hotkey = "Ctrl+B"

[commands."apps:c"]
alias = "B"
hotkey = "ctrl+b"
"#;
    let file = CommandsFile::parse(text).expect("parses");
    assert_eq!(file.favorites(), [id("apps:a")]);
    let problems = file.warnings();
    let expected = [
        "`favorites` holds 3, which is not an item ID",
        "“apps:a” is listed twice in `favorites`",
        "“apps:a”: An alias can't contain spaces",
        "“apps:a”: hotkey “t”: Add Ctrl, Alt or Super, or the hotkey would fire while typing",
        "“apps:a”: `hotkey-mode` must be \"open\" or \"toggle\", not \"sometimes\"",
        "“apps:a”: `enabled` must be true or false, not \"no\"",
        "“apps:a”: unknown setting `colour`, left as it is",
        "“apps:c”: the alias “B” is already used by “apps:b”",
        "“apps:c”: the hotkey Ctrl+B is already used by “apps:b”",
    ];
    assert_eq!(problems, expected);
    let a = file.command(&id("apps:a")).expect("listed");
    assert_eq!((a.alias.as_ref(), a.hotkey.as_ref()), (None, None));
    assert!(a.enabled);
    assert_eq!(
        file.command(&id("apps:b"))
            .and_then(|b| b.alias.clone())
            .as_deref(),
        Some("b")
    );
    assert_eq!(
        file.command(&id("apps:c")).and_then(|c| c.alias.clone()),
        None
    );

    // A file whose favorites are not a list is not overwritten by an edit.
    let mut broken = CommandsFile::parse("favorites = \"apps:a\"\n").expect("parses");
    assert_eq!(
        broken.warnings(),
        ["`favorites` must be a list of item IDs"]
    );
    assert!(matches!(
        broken.set_favorite(&id("apps:b"), true),
        Err(EditError::Malformed(_))
    ));
}

#[test]
fn edits_refuse_conflicts_within_the_file() {
    let mut file = CommandsFile::parse(HAND_WRITTEN).expect("parses");
    assert_eq!(
        file.set_alias(&id("apps:terminal"), Some("FF")),
        Err(EditError::AliasTaken(id("apps:firefox")))
    );
    assert!(matches!(
        file.set_alias(&id("apps:terminal"), Some("my term")),
        Err(EditError::InvalidAlias(_))
    ));
    assert_eq!(
        file.set_hotkey(
            &id("apps:terminal"),
            Some((&hotkey("Alt+Ctrl+F"), HotkeyMode::Open))
        ),
        Err(EditError::HotkeyTaken(id("apps:firefox")))
    );
    // An item may keep its own.
    file.set_hotkey(
        &id("apps:firefox"),
        Some((&hotkey("Ctrl+Alt+F"), HotkeyMode::Open)),
    )
    .expect("same item");
    assert!(!file.to_text().contains("hotkey-mode"));
    // Moving past either end does nothing.
    assert_eq!(file.move_favorite(&id("apps:terminal"), -1), Ok(false));
    assert_eq!(file.move_favorite(&id("apps:firefox"), 1), Ok(false));
    assert_eq!(file.move_favorite(&id("apps:nope"), 1), Ok(false));
}

/// Refuses one hotkey, like an operating system that has it taken.
struct Host {
    taken: Hotkey,
    asked: Mutex<Vec<Hotkey>>,
}

impl HotkeyHost for Host {
    fn check(&self, _item: &ItemId, hotkey: &Hotkey) -> Result<(), String> {
        self.asked
            .lock()
            .expect("not poisoned")
            .push(hotkey.clone());
        if *hotkey == self.taken {
            Err(format!("{hotkey} opens Spellbar"))
        } else {
            Ok(())
        }
    }
}

struct Setup {
    engine: Arc<SearchEngine>,
    settings: Arc<ItemSettings>,
    host: Arc<Host>,
    _dir: tempfile::TempDir,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = UserFile::new(dir.path().join("commands.toml"));
    file.write(HAND_WRITTEN).expect("written");
    let engine = Arc::new(SearchEngine::new(
        Store::open_in_memory().expect("store"),
        RankingSettings::default(),
    ));
    engine.register(Arc::new(StaticProvider::new(
        "apps",
        SectionKind::Applications,
        vec![
            Item::new("apps:terminal", "Terminal").with_kind(ItemKind::Application),
            Item::new("apps:firefox", "Firefox").with_kind(ItemKind::Application),
            Item::new("apps:settings", "Settings")
                .with_kind(ItemKind::Application)
                .with_alias("prefs"),
        ],
    )));
    let host = Arc::new(Host {
        taken: hotkey("Alt+Space"),
        asked: Mutex::new(Vec::new()),
    });
    let store = Arc::new(ConfigStore::open(file));
    let settings = ItemSettings::install(&store, &engine, host.clone());
    Setup {
        engine,
        settings,
        host,
        _dir: dir,
    }
}

impl Setup {
    fn run(&self, item: &str, action: UserAction) -> ActionOutcome {
        self.engine
            .perform(&id(item), action.id(), &ActionContext::default())
            .expect("performed")
    }

    fn open(&self, item: &str, action: UserAction) -> ViewHandle {
        match self.run(item, action) {
            ActionOutcome::Push { view } => view,
            other => panic!("expected a form, got {other:?}"),
        }
    }

    fn submit(&self, view: &ViewHandle, values: FormValues) -> ActionOutcome {
        let context = ActionContext {
            form: Some(values),
            ..ActionContext::default()
        };
        self.engine
            .views()
            .perform(view.id, "", "save", &context)
            .expect("submitted")
    }
}

fn field_error(outcome: &ActionOutcome, field: &str) -> String {
    match outcome {
        ActionOutcome::Invalid { errors } => errors.field(field).expect("an error").to_owned(),
        other => panic!("expected an error, got {other:?}"),
    }
}

#[test]
fn the_file_is_applied_to_the_engine_and_follows_edits() {
    let s = setup();
    let first = |query: &str| {
        s.engine
            .search(query, 8)
            .items()
            .next()
            .map(|r| r.item.title.clone())
    };
    assert_eq!(first("ff").as_deref(), Some("Firefox"));
    let empty = s.engine.empty_state();
    assert_eq!(empty.sections[0].items[0].item.title, "Terminal");

    // A hand edit applies once the store loads it.
    s.settings.store().load(Some(
        "favorites = [\"apps:firefox\"]\n[commands.\"apps:terminal\"]\nalias = \"ff\"\n".into(),
    ));
    assert_eq!(first("ff").as_deref(), Some("Terminal"));
    assert_eq!(
        s.engine.empty_state().sections[0].items[0].item.title,
        "Firefox"
    );
}

#[test]
fn favorites_are_added_moved_and_removed() {
    let s = setup();
    assert!(matches!(
        s.run("apps:settings", UserAction::AddFavorite),
        ActionOutcome::Toast { .. }
    ));
    s.run("apps:settings", UserAction::MoveFavoriteUp);
    let titles: Vec<String> = s.engine.empty_state().sections[0]
        .items
        .iter()
        .map(|r| r.item.title.clone())
        .collect();
    assert_eq!(titles, ["Terminal", "Settings", "Firefox"]);
    s.run("apps:terminal", UserAction::RemoveFavorite);
    assert_eq!(
        s.settings.store().read(|file| file.favorites().to_vec()),
        [id("apps:settings"), id("apps:firefox")]
    );
}

#[test]
fn the_alias_form_names_the_item_that_has_the_alias() {
    let s = setup();
    let view = s.open("apps:terminal", UserAction::SetAlias);
    assert_eq!(view.title, "Set Alias");
    let outcome = s.submit(&view, FormValues::new().with("alias", "FF"));
    assert_eq!(
        field_error(&outcome, "alias"),
        "“FF” is already the alias of Firefox"
    );
    // An item's own alias counts too.
    let outcome = s.submit(&view, FormValues::new().with("alias", "prefs"));
    assert_eq!(
        field_error(&outcome, "alias"),
        "“prefs” is already the alias of Settings"
    );
    let outcome = s.submit(&view, FormValues::new().with("alias", "t t"));
    assert_eq!(
        field_error(&outcome, "alias"),
        "An alias can't contain spaces"
    );

    let outcome = s.submit(&view, FormValues::new().with("alias", " tt "));
    assert_eq!(outcome, ActionOutcome::Pop);
    let terminal = s.engine.item(&id("apps:terminal")).expect("found");
    assert_eq!(terminal.alias.as_deref(), Some("tt"));

    // Editing starts with the alias; removing takes it away.
    let view = s.open("apps:terminal", UserAction::SetAlias);
    assert_eq!(view.title, "Edit Alias");
    match &view.view {
        View::Form(form) => assert_eq!(
            form.fields[0].default_value(),
            Some(spellbar_core::FormValue::Text("tt".into()))
        ),
        other => panic!("expected a form, got {other:?}"),
    }
    s.run("apps:terminal", UserAction::RemoveAlias);
    assert_eq!(
        s.engine.item(&id("apps:terminal")).and_then(|i| i.alias),
        None
    );
}

#[test]
fn the_hotkey_form_detects_conflicts() {
    let s = setup();
    let view = s.open("apps:terminal", UserAction::SetHotkey);
    // Applications choose what the hotkey does when they are in front.
    match &view.view {
        View::Form(form) => assert_eq!(form.fields.len(), 2),
        other => panic!("expected a form, got {other:?}"),
    }
    let submit = |text: &str| {
        s.submit(
            &view,
            FormValues::new()
                .with("hotkey", text)
                .with("mode", "toggle"),
        )
    };
    assert_eq!(
        field_error(&submit("Ctrl+Alt+F"), "hotkey"),
        "Ctrl+Alt+F already runs Firefox"
    );
    assert_eq!(
        field_error(&submit("Alt+Space"), "hotkey"),
        "Alt+Space opens Spellbar"
    );
    assert_eq!(
        field_error(&submit("Shift+T"), "hotkey"),
        "Add Ctrl, Alt or Super, or the hotkey would fire while typing"
    );

    assert_eq!(submit("ctrl+alt+t"), ActionOutcome::Pop);
    assert_eq!(
        s.settings.hotkeys(),
        [
            (id("apps:firefox"), hotkey("Ctrl+Alt+F"), HotkeyMode::Toggle),
            (
                id("apps:terminal"),
                hotkey("Ctrl+Alt+T"),
                HotkeyMode::Toggle
            ),
        ]
    );
    let terminal = s.engine.item(&id("apps:terminal")).expect("found");
    assert_eq!(terminal.hotkey.as_deref(), Some("Ctrl+Alt+T"));
    assert!(
        s.host
            .asked
            .lock()
            .expect("not poisoned")
            .contains(&hotkey("Ctrl+Alt+T"))
    );

    s.run("apps:terminal", UserAction::RemoveHotkey);
    assert_eq!(s.settings.hotkeys().len(), 1);
}

#[test]
fn reads_scope_keywords() {
    let file = CommandsFile::parse(
        r#"
[scopes]
files = ["ff", " fi "]
apps = "x"
clipboard = false
emoji = []
bad = 3
spaced = "a b"
"#,
    )
    .expect("parses");
    let scopes = file.scopes();
    assert_eq!(scopes["files"], ["ff", "fi"]);
    assert_eq!(scopes["apps"], ["x"]);
    assert!(scopes["clipboard"].is_empty());
    assert!(scopes["emoji"].is_empty());
    assert!(!scopes.contains_key("bad") && !scopes.contains_key("spaced"));
    assert_eq!(file.problems().len(), 2, "{:?}", file.problems());
    assert_eq!(file.customizations().scopes, *scopes);
}
