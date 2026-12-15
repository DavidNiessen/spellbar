//! Scoped search (BAR-17) and queries claimed by one provider (FILE-7).

use std::collections::HashMap;
use std::sync::Arc;

use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, Customizations, Item, ItemId, ItemKind, Outcome, Provider, RankingSettings,
    ScopeSpec, ScopeTarget, SearchEngine, SectionKind, StaticProvider,
};
use spellbar_store::Store;

fn app(key: &str, title: &str) -> Item {
    Item::new(ItemId::new("apps", key), title).with_kind(ItemKind::Application)
}

/// Apps with a scope of their own.
struct Apps(StaticProvider);

impl Provider for Apps {
    fn id(&self) -> &str {
        self.0.id()
    }
    fn section(&self) -> SectionKind {
        self.0.section()
    }
    fn items(&self) -> Arc<[Item]> {
        self.0.items()
    }
    fn scopes(&self) -> Vec<ScopeSpec> {
        vec![
            ScopeSpec::new(
                "apps",
                "Applications",
                &["a", "apps"],
                ScopeTarget::provider("apps"),
            )
            .with_placeholder("Search applications…"),
        ]
    }
}

/// Files found per query, with operators: `ext:x` claims the query.
struct Files;

impl Provider for Files {
    fn id(&self) -> &'static str {
        "files"
    }
    fn section(&self) -> SectionKind {
        SectionKind::Files
    }
    fn items(&self) -> Arc<[Item]> {
        Arc::new([])
    }
    fn min_score(&self) -> f64 {
        1_000.0
    }
    fn min_query_chars(&self) -> usize {
        3
    }
    fn query_items(&self, query: &str) -> Vec<Item> {
        let words: Vec<&str> = query.split(' ').filter(|w| !w.contains(':')).collect();
        let ext = query
            .split(' ')
            .find_map(|w| w.strip_prefix("ext:"))
            .unwrap_or("txt");
        vec![
            Item::new(
                ItemId::new("files", "b"),
                format!("b {}.{ext}", words.join(" ")),
            )
            .with_kind(ItemKind::File),
            Item::new(
                ItemId::new("files", "a"),
                format!("a {}.{ext}", words.join(" ")),
            )
            .with_kind(ItemKind::File),
        ]
    }
    fn claim_query(&self, query: &str) -> Option<String> {
        query.contains("ext:").then(|| {
            query
                .split(' ')
                .filter(|w| !w.starts_with("ext:"))
                .collect::<Vec<_>>()
                .join(" ")
        })
    }
    fn scopes(&self) -> Vec<ScopeSpec> {
        vec![ScopeSpec::new(
            "files",
            "Files",
            &["f", "files"],
            ScopeTarget::provider("files"),
        )]
    }
}

fn engine() -> SearchEngine {
    let engine = SearchEngine::new(
        Store::open_in_memory().expect("store"),
        RankingSettings::default(),
    );
    engine.register(Arc::new(Apps(StaticProvider::new(
        "apps",
        SectionKind::Applications,
        vec![
            app("term", "Terminal"),
            app("fox", "Firefox"),
            app("files", "Files"),
        ],
    ))));
    engine.register(Arc::new(Files));
    let history = Command::new(
        "history",
        "Clipboard History",
        |_: &str, _: &ActionContext| Ok(Outcome::Refresh),
    );
    engine.register(Arc::new(
        CommandsProvider::new("clipboard", SectionKind::Commands, vec![history]).with_scope(
            ScopeSpec::new(
                "clipboard",
                "Clipboard History",
                &["c"],
                ScopeTarget::Command(ItemId::new("clipboard", "history")),
            ),
        ),
    ));
    engine
}

fn titles(response: &spellbar_core::SearchResponse) -> Vec<&str> {
    response.items().map(|r| r.item.title.as_str()).collect()
}

#[test]
fn providers_and_the_engine_declare_scopes() {
    let engine = engine();
    let ids: Vec<String> = engine.scopes().into_iter().map(|s| s.id).collect();
    assert_eq!(ids, ["apps", "files", "clipboard", "commands"]);
}

#[test]
fn scopes_carry_their_placeholder() {
    let engine = engine();
    let scopes = engine.scopes();
    let placeholder = |id: &str| {
        scopes
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.placeholder.clone())
    };
    assert_eq!(placeholder("apps").as_deref(), Some("Search applications…"));
    // The engine's own scope is set in sentence case too.
    assert_eq!(placeholder("commands").as_deref(), Some("Search commands…"));
}

#[test]
fn a_keyword_narrows_root_search() {
    let engine = engine();
    let unscoped = engine.search("fi", 8);
    assert!(unscoped.scope.is_none());
    assert_eq!(titles(&unscoped), ["Files", "Firefox"]);

    let scoped = engine.search("f fi", 8);
    let scope = scoped.scope.as_ref().expect("a scope");
    assert_eq!(
        (scope.scope.id.as_str(), scope.rest.as_str()),
        ("files", "fi")
    );
    // Only files, even for a two-letter query and below the provider's root threshold.
    assert_eq!(titles(&scoped), ["a fi.txt", "b fi.txt"]);
    assert_eq!(
        titles(&engine.search_in("files", "fi", 8)),
        ["a fi.txt", "b fi.txt"]
    );
    assert_eq!(
        titles(&engine.search_in("apps", "fi", 8)),
        ["Files", "Firefox"]
    );
    assert!(engine.search_in("nope", "fi", 8).is_empty());
}

#[test]
fn an_empty_scope_lists_recent_then_first_items() {
    let engine = engine();
    engine
        .record_selection("fire", &ItemId::new("apps", "fox"))
        .expect("record");
    let response = engine.search("a ", 8);
    assert_eq!(response.scope.as_ref().map(|s| s.rest.as_str()), Some(""));
    assert_eq!(titles(&response), ["Firefox", "Terminal", "Files"]);
    assert_eq!(
        titles(&engine.search_in("apps", "", 2)),
        ["Firefox", "Terminal"]
    );
}

#[test]
fn command_scopes_hand_over_to_the_view() {
    let engine = engine();
    let response = engine.search("c hello world", 8);
    assert!(response.sections.is_empty());
    let found = response.scope.expect("scope");
    assert_eq!(
        found.scope.command,
        Some(ItemId::new("clipboard", "history"))
    );
    assert_eq!(found.rest, "hello world");
    assert!(engine.search_in("clipboard", "x", 8).is_empty());
    assert!(engine.open_scope("clipboard").is_ok());
    assert!(engine.open_scope("files").is_err());
}

#[test]
fn engine_scope_spans_sections() {
    let engine = engine();
    assert_eq!(titles(&engine.search("cmd clip", 8)), ["Clipboard History"]);
}

#[test]
fn user_keywords_apply() {
    let engine = engine();
    engine.set_customizations(Customizations {
        scopes: HashMap::from([
            ("files".to_owned(), vec!["ff".to_owned()]),
            ("apps".to_owned(), Vec::new()),
        ]),
        ..Customizations::default()
    });
    assert!(engine.search("f x", 8).scope.is_none());
    assert_eq!(
        engine.search("ff x", 8).scope.map(|s| s.scope.id),
        Some("files".to_owned())
    );
    assert!(engine.search("a x", 8).scope.is_none());
    assert_eq!(
        engine.complete_scope("fil").map(|s| s.id),
        Some("files".to_owned())
    );
    assert_eq!(engine.complete_scope("app"), None);
}

#[test]
fn claimed_queries_search_one_provider_with_the_rest() {
    let engine = engine();
    // "term" would find Terminal, but `ext:` claims the query for files.
    let response = engine.search("term ext:md", 8);
    assert_eq!(titles(&response), ["a term.md", "b term.md"]);
    // Operators alone keep the provider's order.
    let response = engine.search("ext:md", 8);
    assert_eq!(titles(&response), ["b .md", "a .md"]);
    // Items found that way can run their actions.
    assert!(engine.item(&ItemId::new("files", "a")).is_some());
}

/// Files the provider ranks itself, as the file index does: newest first among equals.
struct RankedFiles;

impl Provider for RankedFiles {
    fn id(&self) -> &'static str {
        "ranked"
    }
    fn section(&self) -> SectionKind {
        SectionKind::Files
    }
    fn items(&self) -> Arc<[Item]> {
        Arc::new([])
    }
    fn query_items(&self, _query: &str) -> Vec<Item> {
        ["file-38", "file-3", "file-100", "file-4"]
            .into_iter()
            .map(|name| Item::new(ItemId::new("ranked", name), name).with_kind(ItemKind::File))
            .collect()
    }
    fn ranks_query_items(&self) -> bool {
        true
    }
    fn scopes(&self) -> Vec<ScopeSpec> {
        vec![ScopeSpec::new(
            "ranked",
            "Ranked Files",
            &["r"],
            ScopeTarget::provider("ranked"),
        )]
    }
}

#[test]
fn providers_that_rank_their_items_keep_their_order_for_equal_matches() {
    let engine = SearchEngine::new(
        Store::open_in_memory().expect("store"),
        RankingSettings::default(),
    );
    engine.register(Arc::new(RankedFiles));
    // Equally good matches, whatever their length: the provider's order, in root search and
    // in the provider's scope.
    let order = ["file-38", "file-3", "file-100", "file-4"];
    assert_eq!(titles(&engine.search("file", 8)), order);
    assert_eq!(titles(&engine.search_in("ranked", "file", 8)), order);
    // A better match still comes first.
    assert_eq!(titles(&engine.search("file-4", 8))[0], "file-4");
}
