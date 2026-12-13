//! Ranking: weights, the combined score and its breakdown.
//!
//! Every result gets one score, the sum of these components (BAR-3):
//!
//! | Component | Range (defaults) | When |
//! | --- | --- | --- |
//! | `alias` | 1000 exact, 300–350 prefix | The query equals, or starts, the item's alias |
//! | `title` | about 0–145 | Fuzzy match on the title (see below) |
//! | `keywords` | 36–70 | A keyword's words start with the query's words; 70 if it equals the query |
//! | `subtitle` | 21–35 | The subtitle's words start with the query's words |
//! | `frecency` | 0–60 | Learned for this query prefix: `60 · s / (s + 1)`, `s` = decayed selections |
//! | `usage` | 0–12 | Global usage: `12 · s / (s + 2)`, `s` = decayed selections with any query |
//! | `favorite` | 5 | The item is a favorite |
//! | `context` | 0–24 | Picked before in this context (BAR-15): `24 · s / (s + 2)`, `s` = decayed picks under the context key where the item was picked most |
//!
//! Only the best of `title`, `keywords` and `subtitle` counts (the others are reported as 0),
//! so an item does not win by matching the same text twice.
//!
//! **What matches.** Titles match fuzzily, but only coherently: the matched letters must
//! start words or stay in the word they started ("chrm" finds "Chrome", "fox" finds
//! "Firefox"), or form one run of at least three letters inside a word ("set" finds
//! "Reset"). Letters picked from all over a title do not match. Keywords and subtitles match
//! more strictly, by word prefixes in order ("command line" finds "Use the command line"),
//! and only for queries of two or more characters, because a fuzzy match over a whole
//! sentence finds almost anything.
//!
//! **Keyword and subtitle score.** `keyword · share` or `subtitle · share`, where
//! `share = word_prefix_share + (1 − word_prefix_share) · coverage` and coverage is the share
//! of the matched words' letters that the query typed: "comm" covers 4 of the 7 letters of
//! "command".
//!
//! **Title score.** The matcher's score is divided by the score the query gets against itself,
//! which makes it about 1.0 for a match at the start of a word and lower for scattered
//! letters. Then `100 · that`, plus 30 when the title equals the query, 15 when it starts with
//! it, 10 when each query word starts one of its words ("crates" in "Search Crates"), 12 for
//! an acronym ("vsc" for "Visual Studio Code", which also lifts the ratio to at
//! least 0.85), minus 0.25 per extra character up to 6 so that shorter titles win ties.
//!
//! **Why these numbers.** Exact alias beats everything, alias prefix beats any text match, and a
//! title match beats a keyword match of the same quality, as the spec orders them. Frecency is
//! deliberately strong enough (up to 60) to reorder good matches after a few selections, and
//! even to lift a decent fuzzy match above a better one the user never picks: that is what
//! "learned per query" means. Global usage only breaks near-ties. Context (the application,
//! web site or repository in front, or a selection) is worth less than frecency but more
//! than usage: it reorders close matches toward what the user picks in that situation,
//! without hiding what they typed for.

use serde::{Deserialize, Serialize};

/// Weights of the score components. See the [module docs](self).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Weights {
    /// The query equals the alias.
    pub alias_exact: f64,
    /// The query is a prefix of the alias; scaled from this to `+ alias_prefix_coverage` by
    /// how much of the alias was typed.
    pub alias_prefix: f64,
    /// Extra for typing more of the alias.
    pub alias_prefix_coverage: f64,
    /// A perfect fuzzy title match.
    pub title: f64,
    /// The title equals the query.
    pub title_exact: f64,
    /// The title starts with the query.
    pub title_prefix: f64,
    /// Every query word starts a later title word, in order, when the title does not start
    /// with the query.
    pub title_word_prefix: f64,
    /// The query is the start of the title's word initials.
    pub acronym: f64,
    /// Lowest match quality of an acronym match, from 0 to 1.
    pub acronym_floor: f64,
    /// Penalty per title character beyond the query's length.
    pub length_penalty_per_char: f64,
    /// Largest length penalty.
    pub length_penalty_max: f64,
    /// A perfect keyword match.
    pub keyword: f64,
    /// A keyword equals the query.
    pub keyword_exact: f64,
    /// A perfect subtitle match.
    pub subtitle: f64,
    /// Share of the keyword or subtitle points that a word-prefix match gets however little
    /// of the word was typed; the rest grows with the share typed.
    pub word_prefix_share: f64,
    /// Most points from frecency for the query prefix.
    pub frecency: f64,
    /// Decayed selections at which frecency gives half its points.
    pub frecency_half: f64,
    /// Most points from global usage.
    pub usage: f64,
    /// Decayed selections at which usage gives half its points.
    pub usage_half: f64,
    /// Boost for favorites.
    pub favorite: f64,
    /// Most points from picks in the current context (BAR-15).
    pub context: f64,
    /// Decayed picks in the context at which it gives half its points.
    pub context_half: f64,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            alias_exact: 1000.0,
            alias_prefix: 300.0,
            alias_prefix_coverage: 50.0,
            title: 100.0,
            title_exact: 30.0,
            title_prefix: 15.0,
            title_word_prefix: 10.0,
            acronym: 12.0,
            acronym_floor: 0.85,
            length_penalty_per_char: 0.25,
            length_penalty_max: 6.0,
            keyword: 60.0,
            keyword_exact: 10.0,
            subtitle: 35.0,
            word_prefix_share: 0.6,
            frecency: 60.0,
            frecency_half: 1.0,
            usage: 12.0,
            usage_half: 2.0,
            favorite: 5.0,
            context: 24.0,
            context_half: 2.0,
        }
    }
}

impl Weights {
    pub(crate) fn frecency_points(&self, selections: f64) -> f64 {
        saturate(self.frecency, selections, self.frecency_half)
    }

    pub(crate) fn usage_points(&self, selections: f64) -> f64 {
        saturate(self.usage, selections, self.usage_half)
    }

    pub(crate) fn context_points(&self, selections: f64) -> f64 {
        saturate(self.context, selections, self.context_half)
    }

    /// The share of the keyword or subtitle points for a word-prefix match with this
    /// coverage (0 to 1).
    pub(crate) fn word_prefix_share(&self, coverage: f64) -> f64 {
        let base = self.word_prefix_share.clamp(0.0, 1.0);
        base + (1.0 - base) * coverage.clamp(0.0, 1.0)
    }
}

fn saturate(max: f64, value: f64, half: f64) -> f64 {
    if value <= 0.0 {
        0.0
    } else {
        max * value / (value + half.max(f64::EPSILON))
    }
}

/// Settings of the search engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RankingSettings {
    /// Component weights.
    pub weights: Weights,
    /// Lift a clearly dominant result into a "Top Result" section above the others.
    pub top_result: bool,
    /// How many points the best result must lead the first result by to become the top
    /// result.
    pub top_result_margin: f64,
    /// Items in the "Recent" section of the empty state.
    pub recent_limit: usize,
}

impl Default for RankingSettings {
    fn default() -> Self {
        Self {
            weights: Weights::default(),
            top_result: true,
            top_result_margin: 20.0,
            recent_limit: 8,
        }
    }
}

/// Which text of the item matched the query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum MatchedField {
    /// Nothing (empty-state items, answers).
    #[default]
    None,
    /// Only the alias.
    Alias,
    /// The title.
    Title,
    /// A keyword.
    Keyword,
    /// The subtitle.
    Subtitle,
}

/// How a result's score came about, for the "why is this first?" view. The numeric
/// components add up to the score.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[allow(clippy::struct_excessive_bools)] // A flat record for the UI, not a state machine.
pub struct ScoreBreakdown {
    /// Points for an exact or prefix alias match.
    pub alias: f64,
    /// Points for the title match, including exact, prefix, acronym and length adjustments.
    pub title: f64,
    /// Points for a keyword match.
    pub keywords: f64,
    /// Points for a subtitle match.
    pub subtitle: f64,
    /// Points learned for this query prefix.
    pub frecency: f64,
    /// Points from global usage.
    pub usage: f64,
    /// Points for being a favorite.
    pub favorite: f64,
    /// Points for being picked before in the current context (BAR-15).
    pub context: f64,
    /// The context those points come from, such as "in Firefox".
    pub context_reason: Option<String>,
    /// Which text matched.
    pub matched_field: MatchedField,
    /// The query equals the alias.
    pub alias_exact: bool,
    /// The title equals the query.
    pub title_exact: bool,
    /// The title starts with the query.
    pub title_prefix: bool,
    /// Every query word starts a later word of the title.
    pub title_word_prefix: bool,
    /// The query matched the title's word initials.
    pub acronym: bool,
    /// Decayed number of times the item was picked for this query prefix.
    pub learned_selections: f64,
    /// Decayed number of times the item was picked with any query.
    pub total_selections: f64,
}

impl ScoreBreakdown {
    /// The sum of the components.
    pub fn total(&self) -> f64 {
        self.alias
            + self.title
            + self.keywords
            + self.subtitle
            + self.frecency
            + self.usage
            + self.favorite
            + self.context
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturation_curves() {
        let w = Weights::default();
        assert!((w.frecency_points(0.0)).abs() < f64::EPSILON);
        assert!((w.frecency_points(1.0) - 30.0).abs() < 1e-9);
        assert!(w.frecency_points(100.0) < w.frecency);
        assert!((w.usage_points(2.0) - 6.0).abs() < 1e-9);
        assert!((w.context_points(2.0) - 12.0).abs() < 1e-9);
    }

    #[test]
    fn word_prefix_share_grows_with_coverage() {
        let w = Weights::default();
        assert!((w.word_prefix_share(0.0) - 0.6).abs() < 1e-9);
        assert!((w.word_prefix_share(0.5) - 0.8).abs() < 1e-9);
        assert!((w.word_prefix_share(1.0) - 1.0).abs() < 1e-9);
        assert!(
            (w.word_prefix_share(2.0) - 1.0).abs() < 1e-9,
            "coverage is clamped"
        );
        let odd = Weights {
            word_prefix_share: 1.5,
            ..Weights::default()
        };
        assert!(
            (odd.word_prefix_share(0.0) - 1.0).abs() < 1e-9,
            "share is clamped"
        );
    }

    #[test]
    fn spec_order_holds_for_default_weights() {
        let w = Weights::default();
        let best_text = w.title + w.title_exact + w.title_prefix + w.acronym;
        assert!(w.alias_exact > w.alias_prefix + w.alias_prefix_coverage + best_text);
        assert!(w.alias_prefix > best_text + w.frecency + w.usage + w.favorite + w.context);
        assert!(w.frecency > w.context && w.context > w.usage);
        assert!(w.title > w.keyword + w.keyword_exact);
        assert!(w.keyword > w.subtitle);
    }

    #[test]
    fn settings_deserialize_with_defaults() {
        let s: RankingSettings =
            serde_json::from_str(r#"{"topResult": false, "weights": {"favorite": 9}}"#)
                .expect("parse");
        assert!(!s.top_result);
        assert!((s.weights.favorite - 9.0).abs() < f64::EPSILON);
        assert!((s.weights.title - 100.0).abs() < f64::EPSILON);
    }
}
