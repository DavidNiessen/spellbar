//! Behaviour of root search: ranking, aliases, learning, sections, highlighting, Unicode.

#![allow(clippy::single_range_in_vec_init)] // Highlight ranges are ranges, not ranges to expand.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use spellbar_core::providers::{CalculatorProvider, Command, CommandsProvider, RUN_ACTION};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, ArgumentKind, ArgumentSpec, ContextApp,
    ContextRepository, DropdownOption, FallbackOrder, Item, ItemId, ItemKind, MatchedField,
    Provider, RankingSettings, SearchContext, SearchEngine, SearchResponse, SectionKind,
    StaticProvider,
};
use spellbar_store::{ManualClock, Store, StoreOptions};

fn app(key: &str, title: &str) -> Item {
    Item::new(ItemId::new("apps", key), title).with_kind(ItemKind::Application)
}

fn command(key: &str, title: &str) -> Item {
    Item::new(ItemId::new("cmd", key), title).with_kind(ItemKind::Command)
}

fn apps() -> Vec<Item> {
    vec![
        app("terminal", "Terminal").with_subtitle("Use the command line"),
        app("text-editor", "Text Editor").with_keywords(["notepad"]),
        app("telegram", "Telegram"),
        app("calendar", "Calendar"),
        app("calculator", "Calculator"),
        app("vscode", "Visual Studio Code"),
        app("settings", "System Settings").with_alias("ss"),
        app("photo", "Photo Editor").with_keywords(["image", "picture"]),
        app("cafe", "Cafe\u{301} Finder"),
        app("ime", "日本語入力"),
        app("notes", "Notes"),
        app("music", "Music Player"),
    ]
}

fn commands() -> Vec<Item> {
    vec![
        command("toggle-theme", "Toggle Theme"),
        command("search-files", "Search Files"),
        command("emoji", "Emoji Picker"),
    ]
}

struct Fixture {
    engine: SearchEngine,
    clock: Arc<ManualClock>,
}

fn fixture() -> Fixture {
    let clock = Arc::new(ManualClock::new(1_800_000_000_000));
    let store = Store::open_in_memory_with(StoreOptions::default(), clock.clone()).expect("store");
    let engine = SearchEngine::new(store, RankingSettings::default());
    engine.register(Arc::new(StaticProvider::new(
        "apps",
        SectionKind::Applications,
        apps(),
    )));
    engine.register(Arc::new(StaticProvider::new(
        "cmd",
        SectionKind::Commands,
        commands(),
    )));
    engine.register(Arc::new(CalculatorProvider::default()));
    Fixture { engine, clock }
}

fn titles(response: &SearchResponse) -> Vec<&str> {
    response.items().map(|r| r.item.title.as_str()).collect()
}

fn first(engine: &SearchEngine, query: &str) -> Option<String> {
    engine
        .search(query, 10)
        .items()
        .next()
        .map(|r| r.item.title.clone())
}

fn id(key: &str) -> ItemId {
    ItemId::from(key)
}

#[test]
fn best_result_per_query() {
    let f = fixture();
    let cases: &[(&str, Option<&str>)] = &[
        ("term", Some("Terminal")),
        ("terminal", Some("Terminal")),
        ("text", Some("Text Editor")),
        ("cal", Some("Calendar")),
        ("calc", Some("Calculator")),
        ("calcu", Some("Calculator")),
        ("vsc", Some("Visual Studio Code")),
        ("code", Some("Visual Studio Code")),
        ("visual code", Some("Visual Studio Code")),
        ("settings", Some("System Settings")),
        ("syset", Some("System Settings")),
        ("notes", Some("Notes")),
        ("notepad", Some("Text Editor")),
        ("image", Some("Photo Editor")),
        ("command line", Some("Terminal")),
        ("tt", Some("Toggle Theme")),
        ("emoji", Some("Emoji Picker")),
        ("cafe", Some("Café Finder")),
        ("café", Some("Café Finder")),
        ("日本", Some("日本語入力")),
        ("入力", Some("日本語入力")),
        ("xyzzy", None),
    ];
    for (query, expected) in cases {
        assert_eq!(
            first(&f.engine, query).as_deref(),
            *expected,
            "query {query:?}: {:?}",
            titles(&f.engine.search(query, 10))
        );
    }
}

#[test]
fn order_within_a_section() {
    let f = fixture();
    let cases: &[(&str, &[&str])] = &[
        // Same quality: shorter titles first, then alphabetical.
        ("te", &["Telegram", "Terminal", "Text Editor"]),
        ("calc", &["Calculator"]),
        ("ca", &["Calendar", "Calculator"]),
        ("editor", &["Text Editor", "Photo Editor"]),
    ];
    for (query, expected) in cases {
        let response = f.engine.search(query, 10);
        let apps = response
            .section(SectionKind::Applications)
            .expect("applications");
        let got: Vec<&str> = apps.items.iter().map(|r| r.item.title.as_str()).collect();
        assert!(
            got.starts_with(expected),
            "query {query:?}: got {got:?}, expected prefix {expected:?}"
        );
    }
}

#[test]
fn smart_case() {
    let f = fixture();
    // Lower case ignores case; any capital makes the query case-sensitive.
    assert_eq!(first(&f.engine, "TERM"), None);
    assert_eq!(first(&f.engine, "Term").as_deref(), Some("Terminal"));
    assert_eq!(first(&f.engine, "TE").as_deref(), Some("Text Editor"));
    // An accented query only matches accented text.
    let f2 = fixture();
    f2.engine.register(Arc::new(StaticProvider::new(
        "more",
        SectionKind::Plugins,
        vec![Item::new("more:plain", "Cafe Menu")],
    )));
    let response = f2.engine.search("café", 10);
    assert_eq!(titles(&response), ["Café Finder"]);
    let response = f2.engine.search("cafe", 10);
    assert_eq!(titles(&response), ["Café Finder", "Cafe Menu"]);
}

#[test]
fn highlight_ranges() {
    let f = fixture();
    let cases: &[(&str, &str, &[std::ops::Range<u32>])] = &[
        ("term", "Terminal", &[0..4]),
        ("vsc", "Visual Studio Code", &[0..1, 7..8, 14..15]),
        ("code", "Visual Studio Code", &[14..18]),
        ("cafe", "Café Finder", &[0..4]),
        ("finder", "Café Finder", &[5..11]),
        ("本語", "日本語入力", &[1..3]),
        ("settings", "System Settings", &[7..15]),
    ];
    for (query, title, expected) in cases {
        let response = f.engine.search(query, 10);
        let result = response
            .items()
            .find(|r| r.item.title == *title)
            .unwrap_or_else(|| panic!("{title} for {query:?}"));
        assert_eq!(result.match_ranges, *expected, "query {query:?}");
    }
    // Keyword and subtitle matches do not highlight the title.
    let response = f.engine.search("notepad", 10);
    let editor = response.items().next().expect("result");
    assert_eq!(editor.explanation.matched_field, MatchedField::Keyword);
    assert!(editor.match_ranges.is_empty());
}

#[test]
fn titles_come_back_normalized() {
    let f = fixture();
    let response = f.engine.search("finder", 10);
    let result = response.items().next().expect("result");
    // The provider's title was decomposed (e + combining acute); results use NFC.
    assert_eq!(result.item.title, "Café Finder");
    assert_eq!(result.item.title.chars().count(), 11);
}

#[test]
fn explanation_adds_up() {
    let f = fixture();
    f.engine
        .record_selection("term", &id("apps:terminal"))
        .expect("record");
    let response = f.engine.search("term", 10);
    for result in response.items() {
        let e = &result.explanation;
        let sum = e.alias
            + e.title
            + e.keywords
            + e.subtitle
            + e.frecency
            + e.usage
            + e.favorite
            + e.context;
        assert!((sum - result.score).abs() < 1e-9, "{}", result.item.title);
    }
    let terminal = response.items().next().expect("terminal");
    let e = &terminal.explanation;
    assert_eq!(e.matched_field, MatchedField::Title);
    assert!(e.title_prefix && !e.title_word_prefix && !e.title_exact && !e.acronym);
    assert!((e.learned_selections - 1.0).abs() < 1e-9);
    assert!(e.frecency > 0.0 && e.usage > 0.0);

    let exact = f.engine.search("terminal", 10);
    assert!(
        exact
            .items()
            .next()
            .expect("terminal")
            .explanation
            .title_exact
    );
    let acronym = f.engine.search("vsc", 10);
    assert!(acronym.items().next().expect("vsc").explanation.acronym);
}

/// Real application entries, whose long descriptions and keyword lists used to match
/// almost any query through letters scattered over a whole sentence.
fn desktop_apps() -> Vec<Item> {
    vec![
        app("impress", "LibreOffice Impress")
            .with_subtitle("Create and edit presentations for slideshows, meetings and Web pages.")
            .with_keywords([
                "Slideshow",
                "OpenDocument Presentation",
                "Microsoft PowerPoint",
                "odp",
                "ppt",
                "pptx",
            ]),
        app("writer", "LibreOffice Writer")
            .with_subtitle(
                "Create and edit text and graphics in letters, reports, documents and Web pages.",
            )
            .with_keywords([
                "Text",
                "Letter",
                "Document",
                "OpenDocument Text",
                "Microsoft Word",
                "odt",
                "docx",
            ]),
        app("vlc", "VLC media player")
            .with_subtitle("Read, capture, broadcast your multimedia streams")
            .with_keywords(["Player", "Capture", "DVD", "Audio", "Video", "Broadcast"]),
        app("terminal", "Terminal")
            .with_subtitle("Use the command line")
            .with_keywords(["shell", "prompt", "command", "cmd"]),
        app("files", "Files")
            .with_subtitle("Access and organize files")
            .with_keywords(["folder", "manager", "explore", "filesystem"]),
        app("monitor", "System Monitor")
            .with_subtitle("View current processes and monitor system state")
            .with_keywords(["Process", "CPU", "Memory", "Task", "Manager", "Activity"]),
        app("screenshot", "Screenshot")
            .with_subtitle("Save images of your screen or individual windows")
            .with_keywords(["snapshot", "capture", "print"]),
        app("chrome", "Google Chrome").with_subtitle("Access the Internet"),
        app("calculator", "Calculator"),
    ]
}

fn desktop() -> SearchEngine {
    let store = Store::open_in_memory().expect("store");
    let engine = SearchEngine::new(store, RankingSettings::default());
    engine.register(Arc::new(StaticProvider::new(
        "apps",
        SectionKind::Applications,
        desktop_apps(),
    )));
    engine
}

#[test]
fn scattered_letters_do_not_match() {
    let engine = desktop();
    let cases: &[(&str, &[&str])] = &[
        // Letters spread over a description.
        ("restart", &[]),
        ("reboot", &[]),
        // Letters spread over a keyword ("p-r-o-m-p-t").
        ("rpt", &[]),
        // Letters spread over titles, not starting words.
        ("lo", &["LibreOffice Impress", "LibreOffice Writer"]),
        ("res", &["LibreOffice Impress"]),
        ("tem", &["Terminal"]),
    ];
    for (query, expected) in cases {
        let response = engine.search(query, 10);
        let mut got = titles(&response);
        got.sort_unstable();
        assert_eq!(got, *expected, "query {query:?}");
    }
}

#[test]
fn coherent_fuzzy_titles_still_match() {
    let engine = desktop();
    for (query, title) in [
        ("chrm", "Google Chrome"),
        ("gc", "Google Chrome"),
        ("sysmon", "System Monitor"),
        ("lowr", "LibreOffice Writer"),
        ("scrn", "Screenshot"),
        ("calcu", "Calculator"),
    ] {
        assert_eq!(
            first(&engine, query).as_deref(),
            Some(title),
            "query {query:?}"
        );
    }
}

#[test]
fn keywords_and_subtitles_match_word_prefixes() {
    let engine = desktop();
    let explain = |query: &str| {
        let response = engine.search(query, 10);
        let top = response.items().next().expect("a result");
        (top.item.title.clone(), top.explanation.clone())
    };

    let (title, e) = explain("ppt");
    assert_eq!(title, "LibreOffice Impress");
    assert_eq!(e.matched_field, MatchedField::Keyword);
    assert!((e.keywords - 70.0).abs() < 1e-9, "exact keyword: {e:?}");

    // "doc" starts "docx" and the camel-case word in "OpenDocument": more of "docx" typed.
    let (title, e) = explain("doc");
    assert_eq!(title, "LibreOffice Writer");
    assert!(
        (e.keywords - 60.0 * (0.6 + 0.4 * 3.0 / 4.0)).abs() < 1e-9,
        "{e:?}"
    );

    let (title, e) = explain("command line");
    assert_eq!(title, "Terminal");
    assert_eq!(e.matched_field, MatchedField::Subtitle);
    assert!((e.subtitle - 35.0).abs() < 1e-9);

    let (title, e) = explain("individual win");
    assert_eq!(title, "Screenshot");
    assert_eq!(e.matched_field, MatchedField::Subtitle);
    assert!(e.subtitle < 35.0 && e.subtitle > 21.0, "{e:?}");

    assert!(
        engine.search("line command", 10).is_empty(),
        "words match in order"
    );
}

#[test]
fn single_letters_match_titles_only() {
    let engine = desktop();
    let response = engine.search("d", 10);
    // "DVD", "Document" and "documents" start with "d", but no title has a word that does.
    assert!(response.is_empty(), "{:?}", titles(&response));
    assert_eq!(first(&engine, "f").as_deref(), Some("Files"));
}

#[test]
fn aliases_rank_first() {
    let f = fixture();
    // The item's own alias.
    assert_eq!(first(&f.engine, "ss").as_deref(), Some("System Settings"));
    let ss = f.engine.search("ss", 10);
    assert!(ss.items().next().expect("result").explanation.alias_exact);

    // A user alias beats better text matches.
    f.engine.set_alias(id("apps:calendar"), Some("te".into()));
    let response = f.engine.search("te", 10);
    let top = response.items().next().expect("result");
    assert_eq!(top.item.title, "Calendar");
    assert_eq!(top.item.alias.as_deref(), Some("te"));
    assert_eq!(top.explanation.matched_field, MatchedField::Alias);

    // Alias prefix: typing part of an alias still ranks above text matches.
    f.engine.set_alias(id("apps:music"), Some("tunes".into()));
    let response = f.engine.search("tu", 10);
    assert_eq!(titles(&response)[0], "Music Player");

    // Exact alias beats alias prefix.
    f.engine.set_alias(id("apps:notes"), Some("tun".into()));
    assert_eq!(first(&f.engine, "tun").as_deref(), Some("Notes"));
    assert_eq!(first(&f.engine, "tune").as_deref(), Some("Music Player"));

    // Removing the alias restores text ranking.
    f.engine.set_alias(id("apps:calendar"), None);
    assert_eq!(first(&f.engine, "te").as_deref(), Some("Telegram"));
    // Aliases compare without case.
    assert_eq!(first(&f.engine, "TUN").as_deref(), Some("Notes"));
}

#[test]
fn user_aliases_load_in_bulk() {
    let f = fixture();
    f.engine
        .set_aliases(HashMap::from([(id("apps:photo"), "pe".to_owned())]));
    assert_eq!(first(&f.engine, "pe").as_deref(), Some("Photo Editor"));
}

#[test]
fn frecency_learns_per_prefix() {
    let f = fixture();
    let before = f.engine.search("te", 10);
    assert_eq!(
        titles(&before)[..3],
        ["Telegram", "Terminal", "Text Editor"]
    );

    f.engine
        .record_selection("te", &id("apps:text-editor"))
        .expect("record");
    let after = f.engine.search("te", 10);
    assert_eq!(titles(&after)[0], "Text Editor");

    // Learned for the prefixes of the query too ("t"), but not for other queries.
    let t = f.engine.search("t", 10);
    assert_eq!(
        t.section(SectionKind::Applications).expect("apps").items[0]
            .item
            .title,
        "Text Editor"
    );

    // Another item picked more often and more recently takes over.
    f.clock.advance(Duration::from_hours(1));
    for _ in 0..3 {
        f.engine
            .record_selection("te", &id("apps:terminal"))
            .expect("record");
    }
    assert_eq!(first(&f.engine, "te").as_deref(), Some("Terminal"));
}

#[test]
fn frecency_decays() {
    let f = fixture();
    f.engine
        .record_selection("te", &id("apps:text-editor"))
        .expect("record");
    let fresh = f.engine.search("te", 10);
    let fresh_points = fresh.items().next().expect("r").explanation.frecency;
    f.clock.advance(Duration::from_hours(7 * 24));
    let week = f.engine.search("te", 10);
    let editor = week
        .items()
        .find(|r| r.item.title == "Text Editor")
        .expect("editor");
    assert!((editor.explanation.learned_selections - 0.5).abs() < 1e-9);
    assert!(editor.explanation.frecency < fresh_points);
}

#[test]
fn reset_all_ranking_forgets_every_item() {
    let f = fixture();
    for item in ["apps:text-editor", "apps:calculator"] {
        f.engine.record_selection("", &id(item)).expect("record");
    }
    f.engine
        .record_selection("te", &id("apps:text-editor"))
        .expect("record");
    assert_eq!(first(&f.engine, "te").as_deref(), Some("Text Editor"));
    f.engine.reset_all_ranking().expect("reset");
    assert_eq!(first(&f.engine, "te").as_deref(), Some("Telegram"));
    assert!(
        f.engine
            .learned(&id("apps:calculator"))
            .expect("learned")
            .is_empty()
    );
}

#[test]
fn the_catalog_lists_every_snapshot_item_by_provider() {
    let f = fixture();
    let catalog = f.engine.catalog();
    let providers: Vec<&str> = catalog.iter().map(|(id, _, _)| id.as_str()).collect();
    // The calculator only answers queries; it has no items.
    assert_eq!(providers, ["apps", "cmd"]);
    assert_eq!(catalog[0].1, SectionKind::Applications);
    assert_eq!(catalog[0].2.len(), apps().len());
}

#[test]
fn reset_ranking() {
    let f = fixture();
    for _ in 0..2 {
        f.engine
            .record_selection("te", &id("apps:text-editor"))
            .expect("record");
    }
    assert_eq!(first(&f.engine, "te").as_deref(), Some("Text Editor"));
    assert!(
        !f.engine
            .learned(&id("apps:text-editor"))
            .expect("learned")
            .is_empty()
    );

    f.engine.reset_item(&id("apps:text-editor")).expect("reset");
    assert_eq!(first(&f.engine, "te").as_deref(), Some("Telegram"));
    assert!(
        f.engine
            .learned(&id("apps:text-editor"))
            .expect("learned")
            .is_empty()
    );
    let e = f.engine.search("te", 10);
    let editor = e
        .items()
        .find(|r| r.item.title == "Text Editor")
        .expect("editor");
    assert!(editor.explanation.usage.abs() < f64::EPSILON);
}

#[test]
fn forget_one_learned_prefix() {
    let f = fixture();
    f.engine
        .record_selection("tex", &id("apps:text-editor"))
        .expect("record");
    f.engine
        .forget_learned("te", &id("apps:text-editor"))
        .expect("forget");
    let prefixes: Vec<String> = f
        .engine
        .learned(&id("apps:text-editor"))
        .expect("learned")
        .into_iter()
        .map(|e| e.query_prefix)
        .collect();
    assert_eq!(prefixes.len(), 2);
    // Nothing learned for "te" any more; global usage still counts.
    let response = f.engine.search("te", 10);
    let editor = response
        .items()
        .find(|r| r.item.title == "Text Editor")
        .expect("editor");
    assert!(editor.explanation.frecency.abs() < f64::EPSILON);
    assert!(editor.explanation.usage > 0.0);
}

#[test]
fn empty_state_shows_favorites_then_recents() {
    let f = fixture();
    assert!(f.engine.empty_state().is_empty());

    for key in [
        "apps:notes",
        "apps:calendar",
        "cmd:toggle-theme",
        "apps:terminal",
    ] {
        f.clock.advance(Duration::from_mins(1));
        f.engine.record_selection("x", &id(key)).expect("record");
    }
    f.engine.set_favorites(vec![
        id("apps:terminal"),
        id("apps:gone"), // not provided by anyone: skipped
        id("cmd:search-files"),
    ]);

    let response = f.engine.empty_state();
    let kinds: Vec<SectionKind> = response.sections.iter().map(|s| s.kind).collect();
    assert_eq!(kinds, [SectionKind::Favorites, SectionKind::Recent]);
    let favorites: Vec<&str> = response.sections[0]
        .items
        .iter()
        .map(|r| r.item.title.as_str())
        .collect();
    assert_eq!(favorites, ["Terminal", "Search Files"]);
    let recent: Vec<&str> = response.sections[1]
        .items
        .iter()
        .map(|r| r.item.title.as_str())
        .collect();
    // Newest first, favorites left out.
    assert_eq!(recent, ["Toggle Theme", "Calendar", "Notes"]);

    // Blank queries are the empty state too.
    assert_eq!(f.engine.search("   ", 10), response);

    // The recent list is capped.
    let mut settings = f.engine.settings();
    settings.recent_limit = 1;
    f.engine.set_settings(settings);
    assert_eq!(f.engine.empty_state().sections[1].items.len(), 1);
}

#[test]
fn favorites_get_a_small_boost() {
    let f = fixture();
    f.engine.set_favorites(vec![id("apps:text-editor")]);
    assert_eq!(first(&f.engine, "te").as_deref(), Some("Text Editor"));
    let response = f.engine.search("te", 10);
    assert!(response.items().next().expect("r").explanation.favorite > 0.0);
}

#[test]
fn sections_have_a_fixed_order_and_limit() {
    let f = fixture();
    let response = f.engine.search("e", 2);
    let kinds: Vec<SectionKind> = response.sections.iter().map(|s| s.kind).collect();
    let mut sorted = kinds.clone();
    sorted.sort();
    assert_eq!(kinds, sorted);
    assert!(response.sections.iter().all(|s| s.items.len() <= 2));
    assert!(response.sections.iter().all(|s| s.title == s.kind.title()));
    assert!(f.engine.search("e", 0).is_empty());
}

#[test]
fn top_result_lifts_a_dominant_match() {
    let f = fixture();
    // "tt" is the acronym of a command; apps match it only weakly.
    let response = f.engine.search("tt", 10);
    let top = response
        .section(SectionKind::TopResult)
        .expect("top result");
    assert_eq!(top.items[0].item.title, "Toggle Theme");
    assert_eq!(response.sections[0].kind, SectionKind::TopResult);
    // Not repeated in its own section.
    assert!(
        response
            .section(SectionKind::Commands)
            .is_none_or(|s| s.items.iter().all(|r| r.item.title != "Toggle Theme"))
    );

    // Not when the best result is first anyway.
    let response = f.engine.search("term", 10);
    assert!(response.section(SectionKind::TopResult).is_none());

    // Not when switched off.
    let mut settings = f.engine.settings();
    settings.top_result = false;
    f.engine.set_settings(settings);
    let response = f.engine.search("tt", 10);
    assert!(response.section(SectionKind::TopResult).is_none());
}

#[test]
fn top_result_beats_a_weak_first_section_even_with_a_close_runner_up() {
    let f = fixture();
    // An app that only matches by its subtitle, and two strong title matches in later
    // sections that are close to each other.
    f.engine.register(Arc::new(StaticProvider::new(
        "office",
        SectionKind::Applications,
        vec![app("office", "Office Suite").with_subtitle("Write documents and spreadsheets")],
    )));
    f.engine.register(Arc::new(StaticProvider::new(
        "links",
        SectionKind::Quicklinks,
        vec![
            Item::new(ItemId::new("links", "docs"), "Documents Folder")
                .with_kind(ItemKind::Quicklink),
            Item::new(ItemId::new("links", "crates"), "Search Crates")
                .with_kind(ItemKind::Quicklink),
        ],
    )));
    f.engine.register(Arc::new(StaticProvider::new(
        "files",
        SectionKind::Files,
        vec![Item::new(ItemId::new("files", "docs"), "Documents").with_kind(ItemKind::File)],
    )));
    let response = f.engine.search("documents", 10);
    assert_eq!(response.sections[0].kind, SectionKind::TopResult);
    assert_eq!(first(&f.engine, "documents").as_deref(), Some("Documents"));

    // A whole word of a later title beats letters picked across an earlier one.
    f.engine.register(Arc::new(StaticProvider::new(
        "more",
        SectionKind::Commands,
        vec![command("create-snippet", "Create Snippet")],
    )));
    let crates = f.engine.search("crates", 10);
    let top = crates.items().next().expect("a result");
    assert_eq!(top.item.title, "Search Crates");
    assert!(top.explanation.title_word_prefix && !top.explanation.title_prefix);
}

#[test]
fn calculator_answers_come_first_and_are_not_learned() {
    let f = fixture();
    let response = f.engine.search("12 * 12", 10);
    assert_eq!(response.sections[0].kind, SectionKind::Answer);
    let answer = &response.sections[0].items[0];
    assert_eq!(answer.item.title, "144");
    assert_eq!(answer.item.kind, ItemKind::Answer);

    assert_eq!(
        f.engine
            .perform(&answer.item.id, "copy", &ActionContext::default())
            .expect("copy"),
        ActionOutcome::CopyText { text: "144".into() }
    );
    assert_eq!(
        f.engine
            .perform(&answer.item.id, "paste", &ActionContext::default())
            .expect("paste"),
        ActionOutcome::PasteText { text: "144".into() }
    );
    f.engine
        .record_selection("12 * 12", &answer.item.id)
        .expect("record");
    assert!(f.engine.empty_state().is_empty());
    assert!(
        f.engine
            .search("terminal", 10)
            .section(SectionKind::Answer)
            .is_none()
    );
}

#[test]
fn perform_checks_items_and_actions() {
    let f = fixture();
    assert!(matches!(
        f.engine
            .perform(&id("apps:nope"), "open", &ActionContext::default()),
        Err(ActionError::ItemNotFound(_))
    ));
    // The item exists but offers no such action.
    assert!(matches!(
        f.engine
            .perform(&id("apps:terminal"), "open", &ActionContext::default()),
        Err(ActionError::Unsupported { .. })
    ));
}

/// Web search and a translate command with a dropdown, both offered as fallbacks.
fn web_commands() -> CommandsProvider {
    let echo = |_: &str, context: &ActionContext| {
        Ok(ActionOutcome::CopyText {
            text: context.arguments.join("|"),
        }
        .into())
    };
    let language = ArgumentSpec::text("to", "Language").with_kind(ArgumentKind::Dropdown {
        options: vec![
            DropdownOption {
                value: "de".into(),
                title: "German".into(),
            },
            DropdownOption {
                value: "fr".into(),
                title: "French".into(),
            },
        ],
    });
    CommandsProvider::new(
        "web",
        SectionKind::Commands,
        vec![
            Command::new("search", "Search the Web", echo)
                .with_argument(ArgumentSpec::text("query", "Query"))
                .as_fallback(),
            Command::new("translate", "Translate", echo)
                .with_argument(ArgumentSpec::text("text", "Text"))
                .with_argument(language.optional())
                .as_fallback(),
            Command::new("open", "Open Website", echo)
                .with_argument(ArgumentSpec::text("url", "URL")),
        ],
    )
}

fn run(
    engine: &SearchEngine,
    item: &str,
    arguments: &[&str],
) -> Result<ActionOutcome, ActionError> {
    let context = ActionContext {
        arguments: arguments.iter().map(|a| (*a).to_owned()).collect(),
        ..ActionContext::default()
    };
    engine.perform(&id(item), RUN_ACTION, &context)
}

#[test]
fn fallbacks_follow_the_results_and_the_users_order() {
    let f = fixture();
    f.engine.register(Arc::new(web_commands()));

    // Listed after everything else, with the query in the heading.
    let response = f.engine.search("term", 8);
    let last = response.sections.last().expect("sections");
    assert_eq!(last.kind, SectionKind::Fallback);
    assert_eq!(last.title, "Use “term” with…");
    let fallbacks: Vec<&str> = last.items.iter().map(|r| r.item.title.as_str()).collect();
    assert_eq!(fallbacks, ["Search the Web", "Translate"]);
    assert_eq!(first(&f.engine, "term").as_deref(), Some("Terminal"));

    // A query that matches nothing still offers them.
    let response = f.engine.search("qqqqzz", 8);
    assert_eq!(response.sections.len(), 1);
    assert_eq!(response.sections[0].kind, SectionKind::Fallback);

    // The user's order wins; fallbacks left unlisted follow, disabled ones and IDs that
    // name nothing are skipped.
    let ids = |engine: &SearchEngine| -> Vec<String> {
        engine
            .fallbacks()
            .iter()
            .map(|item| item.id.to_string())
            .collect()
    };
    f.engine.set_fallback_order(FallbackOrder {
        order: vec![id("web:translate"), id("web:gone")],
        disabled: HashSet::new(),
    });
    assert_eq!(ids(&f.engine), ["web:translate", "web:search"]);
    f.engine.set_fallback_order(FallbackOrder {
        order: vec![id("web:translate")],
        disabled: HashSet::from([id("web:search")]),
    });
    assert_eq!(ids(&f.engine), ["web:translate"]);

    // Any command whose first argument takes text becomes a fallback by being listed;
    // one without arguments does not.
    f.engine.set_fallback_order(FallbackOrder {
        order: vec![id("web:open"), id("apps:terminal"), id("web:search")],
        disabled: HashSet::from([id("web:translate")]),
    });
    assert_eq!(ids(&f.engine), ["web:open", "web:search"]);
    let response = f.engine.search("qqqqzz", 8);
    let shown: Vec<&str> = response.sections[0]
        .items
        .iter()
        .map(|r| r.item.title.as_str())
        .collect();
    assert_eq!(shown, ["Open Website", "Search the Web"]);
    assert_eq!(
        run(&f.engine, "web:open", &["qqqqzz"]).expect("runs"),
        ActionOutcome::CopyText {
            text: "qqqqzz".into()
        }
    );
    // The providers' own list stays the same.
    let defaults: Vec<String> = f
        .engine
        .default_fallbacks()
        .iter()
        .map(|item| item.id.to_string())
        .collect();
    assert_eq!(defaults, ["web:search", "web:translate"]);

    // The empty state has no fallbacks.
    assert!(
        f.engine
            .search("", 8)
            .section(SectionKind::Fallback)
            .is_none()
    );
}

#[test]
fn fallbacks_run_with_the_query_as_their_first_argument() {
    let f = fixture();
    f.engine.register(Arc::new(web_commands()));
    f.engine.search("rust traits", 8);
    assert_eq!(
        run(&f.engine, "web:search", &["rust traits"]).expect("run"),
        ActionOutcome::CopyText {
            text: "rust traits".into()
        }
    );
}

#[test]
fn arguments_are_checked_before_an_action_runs() {
    let f = fixture();
    f.engine.register(Arc::new(web_commands()));
    let invalid = |result: Result<ActionOutcome, ActionError>| match result {
        Err(ActionError::InvalidArgument { argument, .. }) => argument,
        other => panic!("expected an invalid argument, got {other:?}"),
    };

    // Required values must be present and not blank.
    assert_eq!(invalid(run(&f.engine, "web:open", &[])), "url");
    assert_eq!(invalid(run(&f.engine, "web:open", &["  "])), "url");
    // No more values than declared arguments.
    assert_eq!(invalid(run(&f.engine, "web:open", &["a", "b"])), "#2");
    // Dropdown values must be among the choices; optional ones may be left out.
    assert_eq!(
        invalid(run(&f.engine, "web:translate", &["hello", "xx"])),
        "to"
    );
    assert_eq!(
        run(&f.engine, "web:translate", &["hello", "fr"]).expect("run"),
        ActionOutcome::CopyText {
            text: "hello|fr".into()
        }
    );
    assert_eq!(
        run(&f.engine, "web:translate", &["hello"]).expect("run"),
        ActionOutcome::CopyText {
            text: "hello".into()
        }
    );

    // Values that ran are remembered to prefill the fields next time; failed runs are not.
    assert_eq!(
        f.engine.remembered_arguments(&id("web:translate")),
        ["hello"]
    );
    assert!(f.engine.remembered_arguments(&id("web:open")).is_empty());
}

#[test]
fn password_arguments_are_never_remembered() {
    let f = fixture();
    let echo = |_: &str, _: &ActionContext| Ok(ActionOutcome::Close.into());
    f.engine.register(Arc::new(CommandsProvider::new(
        "vault",
        SectionKind::Commands,
        vec![
            Command::new("unlock", "Unlock Vault", echo)
                .with_argument(ArgumentSpec::text("name", "Vault"))
                .with_argument(
                    ArgumentSpec::text("password", "Password").with_kind(ArgumentKind::Password),
                ),
        ],
    )));
    run(&f.engine, "vault:unlock", &["work", "hunter2"]).expect("run");
    assert_eq!(f.engine.remembered_arguments(&id("vault:unlock")), ["work"]);
}

/// A provider whose snapshot can be swapped, like the applications provider after a rescan.
struct Swappable(RwLock<Arc<[Item]>>);

impl Provider for Swappable {
    fn id(&self) -> &'static str {
        "swap"
    }
    fn section(&self) -> SectionKind {
        SectionKind::Plugins
    }
    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&self.0.read().expect("lock"))
    }
}

#[test]
fn snapshots_are_reindexed_when_replaced() {
    let f = fixture();
    let provider = Arc::new(Swappable(RwLock::new(Arc::from(vec![Item::new(
        "swap:a",
        "Alpha Widget",
    )]))));
    f.engine.register(provider.clone());
    assert_eq!(first(&f.engine, "widget").as_deref(), Some("Alpha Widget"));
    *provider.0.write().expect("lock") = Arc::from(vec![Item::new("swap:b", "Beta Widget")]);
    assert_eq!(first(&f.engine, "widget").as_deref(), Some("Beta Widget"));
    assert!(f.engine.unregister("swap"));
    assert_eq!(first(&f.engine, "widget"), None);
}

#[test]
fn registering_twice_replaces() {
    let f = fixture();
    f.engine.register(Arc::new(StaticProvider::new(
        "cmd",
        SectionKind::Commands,
        vec![command("only", "Only Command")],
    )));
    assert_eq!(first(&f.engine, "toggle theme"), None);
    assert_eq!(first(&f.engine, "only").as_deref(), Some("Only Command"));
}

#[test]
fn learning_survives_a_restart() {
    let dir = std::env::temp_dir().join(format!("spellbar-core-test-{}", std::process::id()));
    let path = dir.join("state.db");
    {
        let engine = SearchEngine::new(
            Store::open(&path).expect("open"),
            RankingSettings::default(),
        );
        engine.register(Arc::new(StaticProvider::new(
            "apps",
            SectionKind::Applications,
            apps(),
        )));
        engine
            .record_selection("te", &id("apps:text-editor"))
            .expect("record");
    }
    let engine = SearchEngine::new(
        Store::open(&path).expect("open"),
        RankingSettings::default(),
    );
    engine.register(Arc::new(StaticProvider::new(
        "apps",
        SectionKind::Applications,
        apps(),
    )));
    assert_eq!(first(&engine, "te").as_deref(), Some("Text Editor"));
    let recent = engine.empty_state();
    assert_eq!(recent.sections[0].items[0].item.title, "Text Editor");
    drop(engine);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn search_history_is_recorded() {
    let f = fixture();
    f.engine
        .record_selection("  term ", &id("apps:terminal"))
        .expect("record");
    let history = f.engine.store().history(10).expect("history");
    assert_eq!(history[0].query, "term");
}

#[test]
fn search_history_can_be_turned_off_and_forgets_when_it_is() {
    let f = fixture();
    for query in ["term", "text", "term"] {
        f.engine
            .record_selection(query, &id("apps:terminal"))
            .expect("record");
    }
    assert_eq!(f.engine.search_history(10), ["term", "text"]);
    assert_eq!(f.engine.search_history(1), ["term"]);

    f.engine.set_search_history(false).expect("off");
    assert!(f.engine.search_history(10).is_empty());
    f.engine
        .record_selection("calc", &id("apps:terminal"))
        .expect("record");
    f.engine.set_search_history(true).expect("on");
    // Turning it off forgot what was there, and nothing was recorded meanwhile.
    assert!(f.engine.search_history(10).is_empty());
}

#[test]
fn serializes_for_the_ui() {
    let f = fixture();
    let response = f.engine.search("term", 10);
    let json = serde_json::to_value(&response).expect("serialize");
    let result = &json["sections"][0]["items"][0];
    assert_eq!(json["sections"][0]["kind"], "applications");
    assert_eq!(result["item"]["title"], "Terminal");
    assert_eq!(result["matchRanges"][0]["start"], 0);
    assert_eq!(result["matchRanges"][0]["end"], 4);
    assert_eq!(result["explanation"]["matchedField"], "title");
    assert_eq!(result["explanation"]["titlePrefix"], true);
    assert!(result["score"].is_f64());
}

#[test]
fn results_are_deterministic() {
    let f = fixture();
    for query in ["e", "te", "a", "cal", "o"] {
        assert_eq!(
            f.engine.search(query, 5),
            f.engine.search(query, 5),
            "{query}"
        );
    }
}

#[test]
fn concurrent_searches() {
    let f = Arc::new(fixture());
    let handles: Vec<_> = (0..4)
        .map(|i| {
            let f = Arc::clone(&f);
            std::thread::spawn(move || {
                for _ in 0..50 {
                    let response = f.engine.search(["te", "cal", "vsc", "note"][i], 10);
                    assert!(!response.is_empty());
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("thread");
    }
}

/// A provider that only shows good matches for queries of two or more characters.
struct Picky(StaticProvider);

impl Provider for Picky {
    fn id(&self) -> &str {
        self.0.id()
    }

    fn section(&self) -> SectionKind {
        SectionKind::Files
    }

    fn items(&self) -> Arc<[Item]> {
        self.0.items()
    }

    fn min_score(&self) -> f64 {
        60.0
    }

    fn min_query_chars(&self) -> usize {
        2
    }
}

#[test]
fn providers_can_ask_for_good_matches_only() {
    let fixture = fixture();
    let file = |key: &str, title: &str| {
        Item::new(ItemId::new("files", key), title)
            .with_kind(ItemKind::File)
            .with_subtitle("~/Documents/Taxes")
    };
    fixture.engine.register(Arc::new(Picky(StaticProvider::new(
        "files",
        SectionKind::Files,
        vec![
            file("report", "report.pdf"),
            file("notes", "meeting notes.txt"),
        ],
    ))));
    let files = |query: &str| -> Vec<String> {
        fixture
            .engine
            .search(query, 10)
            .sections
            .iter()
            .filter(|section| section.kind == SectionKind::Files)
            .flat_map(|section| section.items.iter().map(|r| r.item.title.clone()))
            .collect()
    };
    assert!(files("r").is_empty(), "one letter is too short");
    assert_eq!(files("rep"), ["report.pdf"]);
    assert_eq!(files("notes"), ["meeting notes.txt"]);
    assert!(
        files("taxes").is_empty(),
        "a subtitle match alone is not good enough"
    );
}

/// A provider that finds its items per query, like the file index.
struct Queried;

impl Provider for Queried {
    fn id(&self) -> &'static str {
        "found"
    }

    fn section(&self) -> SectionKind {
        SectionKind::Files
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::new([])
    }

    fn min_score(&self) -> f64 {
        60.0
    }

    fn min_query_chars(&self) -> usize {
        3
    }

    fn query_items(&self, query: &str) -> Vec<Item> {
        let file = |key: &str, title: &str| {
            Item::new(ItemId::new("found", key), title)
                .with_kind(ItemKind::File)
                .with_subtitle("~/Documents")
                .with_action(spellbar_core::ActionSpec::new("open", "Open"))
        };
        let mut items = vec![
            file(&format!("{query}-match"), &format!("{query} plan.md")),
            file("unrelated", "zzz.txt"),
        ];
        // Items of other providers are dropped.
        items.push(Item::new(ItemId::new("apps", "spoof"), query));
        items
    }

    fn perform(
        &self,
        item: &Item,
        _action_id: &str,
        _context: &ActionContext,
    ) -> Result<spellbar_core::Outcome, ActionError> {
        Ok(ActionOutcome::CopyText {
            text: item.title.clone(),
        }
        .into())
    }
}

#[test]
fn query_providers_are_ranked_like_snapshots() {
    let fixture = fixture();
    fixture.engine.register(Arc::new(Queried));
    let response = fixture.engine.search("budget", 10);
    let files: Vec<&str> = response
        .sections
        .iter()
        .filter(|section| section.kind == SectionKind::Files)
        .flat_map(|section| section.items.iter().map(|r| r.item.title.as_str()))
        .collect();
    assert_eq!(
        files,
        ["budget plan.md"],
        "non-matching candidates are dropped"
    );
    assert!(
        response.items().all(|r| r.item.id.as_str() != "apps:spoof"),
        "providers only answer for their own IDs"
    );
    let outcome = fixture
        .engine
        .perform(
            &ItemId::new("found", "budget-match"),
            "open",
            &ActionContext::with_query("budget"),
        )
        .expect("the latest candidates can run");
    assert_eq!(
        outcome,
        ActionOutcome::CopyText {
            text: "budget plan.md".into()
        }
    );
    assert!(
        fixture
            .engine
            .search("bu", 10)
            .sections
            .iter()
            .all(|section| section.kind != SectionKind::Files),
        "too short for this provider"
    );
    assert!(
        fixture
            .engine
            .item(&ItemId::new("found", "budget-match"))
            .is_none(),
        "candidates are forgotten once a search no longer finds them"
    );
}

#[test]
fn single_item_in_its_section() {
    let Fixture { engine, .. } = fixture();
    let response = engine.single(&id("cmd:emoji")).expect("known item");
    assert_eq!(titles(&response), ["Emoji Picker"]);
    assert_eq!(response.sections[0].kind, SectionKind::Commands);
    assert_eq!(response.sections[0].title, "Commands");
    let settings = engine.single(&id("apps:settings")).expect("known item");
    assert_eq!(
        settings.sections[0].items[0].item.alias.as_deref(),
        Some("ss")
    );
    assert!(engine.single(&id("cmd:missing")).is_none());
    assert!(engine.single(&id("nobody:emoji")).is_none());
}

fn titles_of(section: &spellbar_core::Section) -> Vec<&str> {
    section
        .items
        .iter()
        .map(|r| r.item.title.as_str())
        .collect()
}

fn in_app(id: &str, name: &str) -> SearchContext {
    SearchContext {
        app: Some(ContextApp {
            id: id.into(),
            name: name.into(),
        }),
        ..SearchContext::default()
    }
}

#[test]
fn picks_in_a_context_rank_higher_in_it_and_say_why() {
    let f = fixture();
    // "te" finds another app first by itself; in the editor the user keeps picking Text
    // Editor.
    assert_ne!(first(&f.engine, "te").as_deref(), Some("Text Editor"));
    f.engine.set_context(in_app("code", "Visual Studio Code"));
    for _ in 0..3 {
        f.engine
            .record_selection("", &id("apps:text-editor"))
            .expect("record");
    }
    let response = f.engine.search("te", 10);
    let top = response.items().next().expect("a result");
    assert_eq!(top.item.title, "Text Editor");
    assert!(top.explanation.context > 0.0);
    assert_eq!(
        top.explanation.context_reason.as_deref(),
        Some("in Visual Studio Code")
    );
    assert!((top.explanation.total() - top.score).abs() < 1e-9);

    // In another application the habit does not apply, only global usage does.
    f.engine.set_context(in_app("firefox", "Firefox"));
    let elsewhere = f.engine.search("te", 10);
    let editor = elsewhere
        .items()
        .find(|r| r.item.title == "Text Editor")
        .expect("editor");
    assert!(editor.explanation.context.abs() < f64::EPSILON);
    assert_eq!(editor.explanation.context_reason, None);
}

#[test]
fn the_empty_state_suggests_what_is_picked_in_the_context() {
    let f = fixture();
    let repo = SearchContext {
        repository: Some(ContextRepository {
            path: "/src/spellbar".into(),
            name: "spellbar".into(),
        }),
        ..in_app("code", "Visual Studio Code")
    };
    f.engine.set_context(repo.clone());
    f.engine
        .record_selection("term", &id("apps:terminal"))
        .expect("record");
    // One pick is no habit yet.
    let once = f.engine.empty_state();
    assert!(
        once.sections
            .iter()
            .all(|s| s.kind != SectionKind::Suggested)
    );
    f.engine
        .record_selection("term", &id("apps:terminal"))
        .expect("record");
    f.engine
        .record_selection("cal", &id("apps:calendar"))
        .expect("record");
    f.engine.set_favorites(vec![id("apps:notes")]);

    let empty = f.engine.empty_state();
    let kinds: Vec<SectionKind> = empty.sections.iter().map(|s| s.kind).collect();
    assert_eq!(
        kinds,
        [
            SectionKind::Favorites,
            SectionKind::Suggested,
            SectionKind::Recent
        ]
    );
    let suggested = &empty.sections[1];
    assert_eq!(suggested.title, "Suggested in the spellbar repository");
    assert_eq!(suggested.items[0].item.title, "Terminal");
    assert_eq!(
        suggested.items[0].explanation.context_reason.as_deref(),
        Some("in the spellbar repository")
    );
    // Recent leaves out what is suggested.
    assert_eq!(titles_of(&empty.sections[2]), ["Calendar"]);

    // Elsewhere nothing is suggested; suggestions fade with time.
    f.engine.set_context(in_app("firefox", "Firefox"));
    assert!(
        f.engine
            .empty_state()
            .sections
            .iter()
            .all(|s| s.kind != SectionKind::Suggested)
    );
    f.engine.set_context(repo);
    f.clock.advance(Duration::from_hours(24 * 7 * 3));
    assert!(
        f.engine
            .empty_state()
            .sections
            .iter()
            .all(|s| s.kind != SectionKind::Suggested)
    );
}

#[test]
fn context_awareness_can_be_turned_off_and_forgets_when_it_is() {
    let f = fixture();
    f.engine.set_context(in_app("code", "Code"));
    for _ in 0..3 {
        f.engine
            .record_selection("", &id("apps:text-editor"))
            .expect("record");
    }
    f.engine.set_context_awareness(false).expect("off");
    assert_eq!(f.engine.context(), SearchContext::default());
    f.engine.set_context(in_app("code", "Code"));
    assert_eq!(
        f.engine.context(),
        SearchContext::default(),
        "the context is not even kept while off"
    );
    let off = f.engine.search("te", 10);
    assert!(
        off.items()
            .all(|r| r.explanation.context.abs() < f64::EPSILON)
    );

    f.engine.set_context_awareness(true).expect("on");
    f.engine.set_context(in_app("code", "Code"));
    let on = f.engine.search("te", 10);
    assert!(
        on.items()
            .all(|r| r.explanation.context.abs() < f64::EPSILON),
        "what was learned before was forgotten"
    );
    assert!(
        f.engine
            .store()
            .context_entries(&["app:code".to_owned()])
            .expect("read")
            .is_empty()
    );
}

#[test]
fn quick_keys_are_suggested_for_items_found_by_typing() {
    let f = fixture();
    for _ in 0..6 {
        f.engine
            .record_selection("visual", &id("apps:vscode"))
            .expect("record");
        f.engine
            .record_selection("", &id("apps:calendar"))
            .expect("record");
        f.engine
            .record_selection("termi", &id("apps:terminal"))
            .expect("record");
    }
    // Picked from the empty state: nothing to shorten. Settings has an alias already.
    for _ in 0..6 {
        f.engine
            .record_selection("system", &id("apps:settings"))
            .expect("record");
    }
    let suggestions = f.engine.quick_key_suggestions(10);
    let keys: Vec<(&str, &str, &str)> = suggestions
        .iter()
        .map(|s| (s.item.id.as_str(), s.alias.as_str(), s.typed.as_str()))
        .collect();
    assert_eq!(
        keys,
        [
            ("apps:terminal", "te", "termi"),
            ("apps:vscode", "vsc", "visual")
        ]
    );
    assert_eq!(suggestions[0].picks, 6);

    // A key another alias starts, or that starts another alias, is skipped.
    f.engine.set_alias(id("apps:notes"), Some("vsc".into()));
    f.engine.set_alias(id("apps:music"), Some("vi".into()));
    let keys: Vec<String> = f
        .engine
        .quick_key_suggestions(10)
        .into_iter()
        .map(|s| s.alias)
        .collect();
    assert_eq!(keys, ["te"], "vsc is taken, vi and vis start with vi");

    // Accepted (an alias now) or dismissed: no longer suggested.
    f.engine.set_alias(id("apps:notes"), None);
    f.engine.set_alias(id("apps:music"), None);
    f.engine.set_alias(id("apps:vscode"), Some("code".into()));
    f.engine
        .dismiss_quick_key(&id("apps:terminal"))
        .expect("dismiss");
    assert!(f.engine.quick_key_suggestions(10).is_empty());
    assert!(f.engine.quick_key_suggestions(0).is_empty());
}
