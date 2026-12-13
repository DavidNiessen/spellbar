//! The search core of Spellbar: providers, fuzzy matching, ranking and sections (BAR-2, BAR-3,
//! BAR-4, BAR-5, BAR-8).
//!
//! ```
//! use std::sync::Arc;
//! use spellbar_core::{Item, ItemKind, RankingSettings, SearchEngine, SectionKind, StaticProvider};
//! use spellbar_store::Store;
//!
//! let engine = SearchEngine::new(Store::open_in_memory().unwrap(), RankingSettings::default());
//! engine.register(Arc::new(StaticProvider::new(
//!     "apps",
//!     SectionKind::Applications,
//!     vec![
//!         Item::new("apps:term", "Terminal").with_kind(ItemKind::Application),
//!         Item::new("apps:edit", "Text Editor").with_kind(ItemKind::Application),
//!     ],
//! )));
//!
//! let response = engine.search("term", 8);
//! let first = response.items().next().unwrap();
//! assert_eq!(first.item.title, "Terminal");
//! assert_eq!(first.match_ranges, [0..4]);
//! ```
//!
//! # Pipeline
//!
//! 1. Providers ([`Provider`]) hand out in-memory snapshots (`Arc<[Item]>`). The engine
//!    indexes each snapshot once (Unicode NFC, folding, word initials, UTF-32 text for the
//!    matcher) and reuses the index until the provider returns a different `Arc` or
//!    favorites and aliases change.
//! 2. [`SearchEngine::search`] asks every provider for an inline answer, then matches every
//!    indexed item's title with [`nucleo_matcher`] using smart case (case-insensitive unless
//!    the query has capitals) and smart normalisation (`cafe` finds `Café`; `café` only
//!    accented text). Title matches must be coherent, and keywords and subtitles match by
//!    word prefixes; see [`ranking`] for the rules. The matcher and its scratch buffers are
//!    kept per thread and every per-item buffer is built at indexing time, so the loop over
//!    items does no allocation besides growing the match list. A 64-bit letter/digit mask
//!    skips texts that lack a query character before the matcher runs.
//! 3. Each match gets a combined score and a [`ScoreBreakdown`]; see [`ranking`] for the
//!    components and weights.
//! 4. Results are grouped into sections in [`SectionKind`] order, best first, with title
//!    highlight ranges computed only for the results returned.
//!
//! # Concurrency
//!
//! [`SearchEngine`] is `Send + Sync`; searches run on the caller's thread and may run in
//! parallel. Indexing happens lazily inside the first search after a snapshot changed, under
//! a per-provider lock. The answers of the latest search are remembered so that
//! [`SearchEngine::perform`] can run their actions; with concurrent searches, the latest one
//! wins.
//!
//! # Performance
//!
//! `cargo bench -p spellbar-core` searches 10,000 synthetic items in four providers with
//! queries of one to six characters. On a shared 4-core Linux container p95 latency is
//! 0.2–2.5 ms (worst for one- to three-letter queries, which match most items), and indexing
//! 10,000 items takes about 15 ms.
//!
//! Providers with too many items for a snapshot, such as the file index, answer each query
//! themselves ([`Provider::query_items`]) with a few candidates, which the engine then ranks
//! like every other item. Asynchronous providers (plugins) are not part of this crate yet.

pub mod brand;
mod context;
mod customize;
mod engine;
mod form;
mod item;
mod matching;
mod provider;
pub mod providers;
pub mod quick_keys;
pub mod ranking;
mod response;
mod scope;
mod text;
pub mod views;

/// The serialisable view and argument types shared with plugins.
pub use spellbar_protocol as protocol;

pub use context::{ContextApp, ContextKey, ContextRepository, SearchContext};
pub use customize::{Customizations, Customizer, UserAction};
pub use engine::{FallbackOrder, SearchEngine};
pub use item::{Accessory, ActionSpec, ActionStyle, Icon, Item, ItemId, ItemKind};
pub use provider::{
    ActionContext, ActionError, ActionOutcome, Confirmation, Outcome, Provider, SectionKind,
    StaticProvider, ToastStyle,
};
pub use quick_keys::QuickKeySuggestion;
pub use ranking::{MatchedField, RankingSettings, ScoreBreakdown, Weights};
pub use response::{ScoredItem, SearchResponse, Section};
pub use scope::{ScopeInfo, ScopeMatch, ScopeSpec, ScopeTarget, builtin_scopes};
pub use spellbar_protocol::{
    ArgumentKind, ArgumentSpec, DropdownOption, FormErrors, FormValue, FormValues, View,
};
pub use views::{ViewController, ViewHandle, ViewHost, ViewId, ViewNotifier};

/// Errors of the search engine.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Reading or writing learned data failed.
    #[error(transparent)]
    Store(#[from] spellbar_store::Error),
}

/// Result type of the search engine.
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(all(test, feature = "specta"))]
mod specta_tests {
    fn assert_type<T: specta::Type>() {}

    #[test]
    fn response_types_have_typescript_types() {
        assert_type::<super::SearchResponse>();
        assert_type::<super::ActionOutcome>();
        assert_type::<super::ItemId>();
        assert_type::<super::SectionKind>();
    }
}
