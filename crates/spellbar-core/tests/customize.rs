//! Favorites, aliases, hotkeys and hidden items as the engine applies them, and the actions
//! that change them (BAR-5, BAR-8).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, ArgumentSpec, Customizations, Customizer, Item,
    ItemId, ItemKind, Outcome, RankingSettings, SearchEngine, SectionKind, StaticProvider,
    UserAction,
};
use spellbar_store::Store;

fn id(text: &str) -> ItemId {
    ItemId::from(text)
}

/// Records what it was asked to do.
#[derive(Default)]
struct Recorder(Mutex<Vec<(ItemId, UserAction)>>);

impl Customizer for Recorder {
    fn perform(
        &self,
        item: &Item,
        action: UserAction,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        self.0
            .lock()
            .expect("not poisoned")
            .push((item.id.clone(), action));
        Ok(ActionOutcome::KeepOpen.into())
    }
}

fn engine() -> SearchEngine {
    let engine = SearchEngine::new(
        Store::open_in_memory().expect("store"),
        RankingSettings::default(),
    );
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
    engine.register(Arc::new(StaticProvider::new(
        "cmd",
        SectionKind::Commands,
        vec![
            Item::new("cmd:translate", "Translate")
                .with_kind(ItemKind::Command)
                .with_argument(ArgumentSpec::text("text", "Text")),
        ],
    )));
    engine
}

fn action_ids(item: &Item) -> Vec<&str> {
    item.actions.iter().map(|a| a.id.as_str()).collect()
}

#[test]
fn customizations_apply_to_search_and_the_empty_state() {
    let engine = engine();
    engine.set_customizations(Customizations {
        favorites: vec![id("apps:firefox"), id("apps:terminal")],
        aliases: HashMap::from([(id("apps:terminal"), " term ".to_owned())]),
        hotkeys: HashMap::from([(id("apps:terminal"), "Ctrl+Alt+T".to_owned())]),
        disabled: HashSet::from([id("apps:settings")]),
        scopes: HashMap::new(),
    });

    let found = engine.search("term", 8);
    let terminal = &found.items().next().expect("a result").item;
    assert_eq!(terminal.alias.as_deref(), Some("term"));
    assert_eq!(terminal.hotkey.as_deref(), Some("Ctrl+Alt+T"));

    // Hidden items are not found, not even by their alias, but stay reachable by ID.
    assert!(engine.search("settings", 8).items().next().is_none());
    assert!(engine.search("prefs", 8).items().next().is_none());
    assert!(engine.item(&id("apps:settings")).is_some());

    let empty = engine.empty_state();
    let favorites: Vec<&str> = empty
        .section(SectionKind::Favorites)
        .expect("favorites")
        .items
        .iter()
        .map(|r| r.item.title.as_str())
        .collect();
    assert_eq!(favorites, ["Firefox", "Terminal"]);
}

#[test]
fn user_actions_need_a_customizer() {
    let engine = engine();
    let terminal = engine.item(&id("apps:terminal")).expect("found");
    assert!(action_ids(&terminal).is_empty());
    assert!(matches!(
        engine.perform(
            &id("apps:terminal"),
            UserAction::AddFavorite.id(),
            &ActionContext::default()
        ),
        Err(ActionError::Unsupported { .. })
    ));
}

#[test]
fn user_actions_follow_the_items_state() {
    let engine = engine();
    engine.set_customizer(Arc::new(Recorder::default()));
    engine.set_customizations(Customizations {
        favorites: vec![id("apps:firefox"), id("apps:terminal")],
        aliases: HashMap::from([(id("apps:terminal"), "term".to_owned())]),
        ..Customizations::default()
    });
    let terminal = engine.item(&id("apps:terminal")).expect("found");
    assert_eq!(
        action_ids(&terminal),
        [
            UserAction::RemoveFavorite.id(),
            UserAction::MoveFavoriteUp.id(),
            UserAction::SetAlias.id(),
            UserAction::RemoveAlias.id(),
            UserAction::SetHotkey.id(),
        ]
    );
    let empty = engine.empty_state();
    let first = &empty.sections[0].items[0].item;
    assert!(action_ids(first).contains(&UserAction::MoveFavoriteDown.id()));

    // An item without settings offers to add them.
    let settings = engine.item(&id("apps:settings")).expect("found");
    assert_eq!(action_ids(&settings)[0], UserAction::AddFavorite.id());
}

#[test]
fn user_actions_run_without_the_items_arguments() {
    let engine = engine();
    let recorder = Arc::new(Recorder::default());
    engine.set_customizer(recorder.clone());
    // Translate needs text to run, but not to become a favorite.
    let outcome = engine
        .perform(
            &id("cmd:translate"),
            UserAction::AddFavorite.id(),
            &ActionContext::default(),
        )
        .expect("performed");
    assert_eq!(outcome, ActionOutcome::KeepOpen);
    assert_eq!(
        *recorder.0.lock().expect("not poisoned"),
        [(id("cmd:translate"), UserAction::AddFavorite)]
    );
    // An action the item does not offer in its state is refused.
    assert!(
        engine
            .perform(
                &id("cmd:translate"),
                UserAction::RemoveAlias.id(),
                &ActionContext::default()
            )
            .is_err()
    );
}

#[test]
fn alias_owners_are_found_by_folded_alias() {
    let engine = engine();
    engine.set_aliases(HashMap::from([(id("apps:firefox"), "FF".to_owned())]));
    let owner = engine
        .alias_owner("ff", &id("apps:terminal"))
        .expect("taken");
    assert_eq!(owner.title, "Firefox");
    // An item's own alias counts too, and an item does not conflict with itself.
    assert_eq!(
        engine
            .alias_owner("Prefs", &id("apps:terminal"))
            .map(|item| item.title),
        Some("Settings".to_owned())
    );
    assert!(engine.alias_owner("ff", &id("apps:firefox")).is_none());
    assert!(engine.alias_owner("  ", &id("apps:terminal")).is_none());
}

#[test]
fn one_item_can_be_shown_alone() {
    let engine = engine();
    let response = engine.single(&id("cmd:translate")).expect("known");
    assert_eq!(response.sections.len(), 1);
    assert_eq!(response.sections[0].kind, SectionKind::Commands);
    assert_eq!(response.sections[0].items[0].item.title, "Translate");
    assert!(engine.single(&id("cmd:gone")).is_none());
}
