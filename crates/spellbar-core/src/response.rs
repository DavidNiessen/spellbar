//! What a search returns to the UI.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::item::Item;
use crate::provider::SectionKind;
use crate::ranking::ScoreBreakdown;
use crate::scope::ScopeMatch;

/// The result of [`SearchEngine::search`](crate::SearchEngine::search) or
/// [`SearchEngine::empty_state`](crate::SearchEngine::empty_state).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SearchResponse {
    /// Non-empty sections in display order.
    pub sections: Vec<Section>,
    /// Set when the query started with a scope keyword (BAR-17): the scope the results come
    /// from and the query after the keyword. The bar shows the scope as a chip and searches
    /// the rest within it from then on.
    #[serde(default)]
    pub scope: Option<ScopeMatch>,
}

impl SearchResponse {
    /// All items in display order, across sections.
    pub fn items(&self) -> impl Iterator<Item = &ScoredItem> {
        self.sections.iter().flat_map(|s| s.items.iter())
    }

    /// The section of a kind, if present.
    pub fn section(&self, kind: SectionKind) -> Option<&Section> {
        self.sections.iter().find(|s| s.kind == kind)
    }

    /// True when there are no results.
    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }
}

/// A group of results under one heading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Section {
    /// Which section.
    pub kind: SectionKind,
    /// Heading.
    pub title: String,
    /// Results, best first.
    pub items: Vec<ScoredItem>,
}

/// One result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ScoredItem {
    /// The item. Its title is in Unicode normalisation form C and its alias is the effective
    /// one (the user's if set).
    pub item: Item,
    /// Combined score; higher is better. 0 for empty-state items.
    pub score: f64,
    /// How the score came about.
    pub explanation: ScoreBreakdown,
    /// Parts of the title to highlight, as half-open ranges of Unicode scalar values (chars),
    /// sorted and non-overlapping. In JavaScript, index `Array.from(title)`. Each range covers
    /// whole grapheme clusters.
    pub match_ranges: Vec<Range<u32>>,
}
