//! Matching: provider snapshots prepared for the matcher, and the scoring of one item
//! against one query.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32String};

use spellbar_store::decay;

use crate::engine::UserState;
use crate::item::{Item, ItemId};
use crate::ranking::{MatchedField, ScoreBreakdown, Weights};
use crate::text::{PreparedQuery, PreparedTitle, PreparedWords, fold};

/// Shortest query, in graphemes, that is matched against keywords and subtitles. A single
/// letter starts a word in nearly every sentence, so it only matches titles and aliases.
const MIN_SECONDARY_QUERY: u32 = 2;

/// Memory reused between matches. One per thread avoids both reallocating it per search and
/// contention on a shared one.
pub(crate) struct Scratch {
    pub(crate) matcher: Matcher,
    /// Matched indices of one query word.
    indices: Vec<u32>,
}

thread_local! {
    pub(crate) static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch {
        matcher: Matcher::new(Config::DEFAULT),
        indices: Vec::new(),
    });
}

/// The score of the query matched against itself, which match scores are divided by.
pub(crate) fn self_score(pattern: &Pattern, query: &PreparedQuery, matcher: &mut Matcher) -> f64 {
    pattern
        .score(Utf32String::from(query.text.as_str()).slice(..), matcher)
        .map_or(1.0, f64::from)
        .max(1.0)
}

/// A provider snapshot prepared for matching.
pub(crate) struct Index {
    pub(crate) items: Arc<[Item]>,
    pub(crate) generation: u64,
    pub(crate) entries: Box<[Entry]>,
    pub(crate) by_id: HashMap<ItemId, u32>,
}

/// A title match: its points and what kind of match it was.
struct TitleMatch {
    points: f64,
    kind: TitleKind,
}

/// How a title matched, from strongest to weakest. Every kind but `Fuzzy` is coherent by
/// definition.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TitleKind {
    /// The title equals the query.
    Exact,
    /// The title starts with the query.
    Prefix,
    /// The query is the start of the title's word initials.
    Acronym,
    /// Every query word starts a later title word.
    WordPrefix,
    /// A [coherent](PreparedTitle::is_coherent) fuzzy match.
    Fuzzy,
}

pub(crate) struct Entry {
    pub(crate) title: PreparedTitle,
    pub(crate) keywords: Box<[PreparedWords]>,
    /// Union of the keywords' masks.
    pub(crate) keywords_mask: u64,
    pub(crate) subtitle: Option<PreparedWords>,
    /// Folded effective alias.
    pub(crate) alias_fold: Option<Box<str>>,
    /// The user's alias, when it replaces the item's own.
    pub(crate) alias_override: Option<String>,
    pub(crate) favorite: bool,
    /// The user's global hotkey, as text.
    pub(crate) hotkey: Option<String>,
    /// Left out of root search and the empty state.
    pub(crate) disabled: bool,
}

impl Index {
    pub(crate) fn build(items: Arc<[Item]>, user: &UserState) -> Self {
        let favorites: HashSet<&ItemId> = user.favorites.iter().collect();
        let mut by_id = HashMap::with_capacity(items.len());
        let entries = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                by_id.insert(item.id.clone(), u32::try_from(i).unwrap_or(u32::MAX));
                let alias_override = user.aliases.get(&item.id).cloned();
                let alias = alias_override.as_deref().or(item.alias.as_deref());
                let keywords: Box<[PreparedWords]> = item
                    .keywords
                    .iter()
                    .map(|k| PreparedWords::new(k))
                    .collect();
                Entry {
                    title: PreparedTitle::new(&item.title),
                    keywords_mask: keywords.iter().fold(0, |mask, k| mask | k.mask),
                    keywords,
                    subtitle: item.subtitle.as_deref().map(PreparedWords::new),
                    alias_fold: alias
                        .map(|a| fold(a.trim()))
                        .filter(|a| !a.is_empty())
                        .map(String::into_boxed_str),
                    alias_override,
                    favorite: favorites.contains(&item.id),
                    hotkey: user.hotkeys.get(&item.id).cloned(),
                    disabled: user.disabled.contains(&item.id),
                }
            })
            .collect();
        Self {
            items,
            generation: user.generation,
            entries,
            by_id,
        }
    }

    pub(crate) fn get(&self, id: &ItemId) -> Option<(&Item, &Entry)> {
        let i = *self.by_id.get(id)? as usize;
        Some((&self.items[i], &self.entries[i]))
    }
}

/// Per-search state shared by every item evaluation.
pub(crate) struct Ctx<'a> {
    pub(crate) weights: &'a Weights,
    pub(crate) query: &'a PreparedQuery,
    pub(crate) pattern: &'a Pattern,
    pub(crate) self_score: f64,
    pub(crate) frecency: &'a HashMap<&'a str, f64>,
    pub(crate) usage: &'a HashMap<String, (f64, i64)>,
    /// Picks in the current context (BAR-15): item ID → (decayed picks, index of the
    /// context's label in `context_labels`).
    pub(crate) context: &'a HashMap<&'a str, (f64, usize)>,
    pub(crate) context_labels: &'a [String],
    pub(crate) now: i64,
    pub(crate) half_life_ms: f64,
}

/// A matched item during ranking.
#[derive(Clone, Copy)]
pub(crate) struct Candidate {
    pub(crate) score: f64,
    pub(crate) provider: u32,
    pub(crate) item: u32,
}

impl Ctx<'_> {
    /// Scores one item, or `None` if it does not match. Allocation-free once the scratch
    /// buffers have grown.
    pub(crate) fn evaluate(
        &self,
        item: &Item,
        entry: &Entry,
        scratch: &mut Scratch,
    ) -> Option<ScoreBreakdown> {
        let w = self.weights;
        let q = self.query;
        let mut b = ScoreBreakdown::default();

        if let Some(alias) = entry.alias_fold.as_deref() {
            if alias == q.fold {
                b.alias = w.alias_exact;
                b.alias_exact = true;
            } else if alias.starts_with(q.fold.as_str()) {
                #[allow(clippy::cast_precision_loss)]
                let coverage = f64::from(q.len) / alias.chars().count().max(1) as f64;
                b.alias = w.alias_prefix + w.alias_prefix_coverage * coverage;
            }
        }

        // Text: the best of title, keywords and subtitle counts. Secondary text is only
        // matched when it could beat what matched so far.
        let title = self.title_points(entry, scratch);
        let title_points = title.as_ref().map(|t| t.points);
        let secondary = q.len >= MIN_SECONDARY_QUERY;
        let keywords = if secondary
            && self.may_match(entry.keywords_mask)
            && title_points.is_none_or(|t| t < w.keyword + w.keyword_exact)
        {
            self.keyword_points(entry)
        } else {
            None
        };
        let so_far = title_points.into_iter().chain(keywords).reduce(f64::max);
        let subtitle = match (&entry.subtitle, so_far) {
            (Some(subtitle), best)
                if secondary
                    && self.may_match(subtitle.mask)
                    && best.is_none_or(|b| b < w.subtitle) =>
            {
                subtitle
                    .match_words(q)
                    .map(|coverage| w.subtitle * w.word_prefix_share(coverage))
            }
            _ => None,
        };
        let beats = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => a >= b,
            (a, None) => a.is_some(),
            (None, Some(_)) => false,
        };
        if let Some(title) =
            title.filter(|_| beats(title_points, keywords) && beats(title_points, subtitle))
        {
            b.title = title.points;
            b.title_exact = title.kind == TitleKind::Exact;
            b.title_prefix = title.kind == TitleKind::Prefix;
            b.title_word_prefix = title.kind == TitleKind::WordPrefix;
            b.acronym = title.kind == TitleKind::Acronym;
            b.matched_field = MatchedField::Title;
        } else if let Some(points) = keywords.filter(|_| beats(keywords, subtitle)) {
            b.keywords = points;
            b.matched_field = MatchedField::Keyword;
        } else if let Some(points) = subtitle {
            b.subtitle = points;
            b.matched_field = MatchedField::Subtitle;
        } else if b.alias > 0.0 {
            b.matched_field = MatchedField::Alias;
        } else {
            return None;
        }

        if !self.frecency.is_empty()
            && let Some(&selections) = self.frecency.get(item.id.as_str())
        {
            b.learned_selections = selections;
            b.frecency = w.frecency_points(selections);
        }
        if !self.usage.is_empty()
            && let Some(&(score, last_used)) = self.usage.get(item.id.as_str())
        {
            let selections = decay(score, last_used, self.now, self.half_life_ms);
            b.total_selections = selections;
            b.usage = w.usage_points(selections);
        }
        if entry.favorite {
            b.favorite = w.favorite;
        }
        if !self.context.is_empty()
            && let Some(&(selections, label)) = self.context.get(item.id.as_str())
        {
            b.context = w.context_points(selections);
            b.context_reason = self.context_labels.get(label).cloned();
        }
        Some(b)
    }

    /// False when text with this [`char_mask`](crate::text::char_mask) cannot contain every
    /// query character.
    fn may_match(&self, mask: u64) -> bool {
        self.query.mask & !mask == 0
    }

    /// Matcher score relative to the query matched against itself, at most 1.
    fn quality(&self, raw: u32) -> f64 {
        (f64::from(raw) / self.self_score).min(1.0)
    }

    /// Title points and what kind of match it was. Fuzzy matches that are not
    /// [coherent](PreparedTitle::is_coherent) do not count.
    fn title_points(&self, entry: &Entry, scratch: &mut Scratch) -> Option<TitleMatch> {
        let w = self.weights;
        let q = self.query;
        if !self.may_match(entry.title.mask) {
            return None;
        }
        let raw = self
            .pattern
            .score(entry.title.text.slice(..), &mut scratch.matcher)?;
        let mut quality = self.quality(raw);
        let title = &entry.title;
        let kind = if *title.fold == *q.fold {
            TitleKind::Exact
        } else if title.fold.starts_with(q.fold.as_str()) {
            TitleKind::Prefix
        } else if q.compact.chars().nth(1).is_some()
            && title.initials.starts_with(q.compact.as_str())
        {
            TitleKind::Acronym
        } else if title.words_start_with(q) {
            TitleKind::WordPrefix
        } else if self.is_coherent(title, scratch) {
            TitleKind::Fuzzy
        } else {
            return None;
        };
        if kind == TitleKind::Acronym {
            quality = quality.max(w.acronym_floor);
        }
        let extra = f64::from(title.len.saturating_sub(q.len));
        let points = w.title * quality
            - (extra * w.length_penalty_per_char).min(w.length_penalty_max)
            + match kind {
                TitleKind::Exact => w.title_exact,
                TitleKind::Prefix => w.title_prefix,
                TitleKind::Acronym => w.acronym,
                TitleKind::WordPrefix => w.title_word_prefix,
                TitleKind::Fuzzy => 0.0,
            };
        Some(TitleMatch {
            points: points.max(0.0),
            kind,
        })
    }

    /// Whether every query word matches the title coherently. Each word is checked on its
    /// own, since the words of a query may match in any order.
    ///
    /// Most titles are decided without match positions: see
    /// [`PreparedTitle::quick_coherence`]. That needs a query the matcher compares like
    /// folded text.
    fn is_coherent(&self, title: &PreparedTitle, scratch: &mut Scratch) -> bool {
        if self.query.plain {
            let mut decided = true;
            for word in self.query.fold.split(' ') {
                match title.quick_coherence(word) {
                    Some(true) => {}
                    Some(false) => return false,
                    None => decided = false,
                }
            }
            if decided {
                return true;
            }
        }
        self.pattern.atoms.iter().all(|atom| {
            scratch.indices.clear();
            atom.indices(
                title.text.slice(..),
                &mut scratch.matcher,
                &mut scratch.indices,
            )
            .is_some()
                && {
                    scratch.indices.sort_unstable();
                    scratch.indices.dedup();
                    title.is_coherent(&scratch.indices)
                }
        })
    }

    /// Points of the best keyword match: a keyword equal to the query, or one whose words
    /// start with the query's words.
    fn keyword_points(&self, entry: &Entry) -> Option<f64> {
        let w = self.weights;
        entry
            .keywords
            .iter()
            .filter(|keyword| self.may_match(keyword.mask))
            .filter_map(|keyword| {
                if *keyword.fold == *self.query.fold {
                    return Some(w.keyword + w.keyword_exact);
                }
                let coverage = keyword.match_words(self.query)?;
                Some(w.keyword * w.word_prefix_share(coverage))
            })
            .reduce(f64::max)
    }

    /// Highlight indices (grapheme indices) for a title match.
    pub(crate) fn title_indices(
        &self,
        entry: &Entry,
        b: &ScoreBreakdown,
        scratch: &mut Scratch,
    ) -> Vec<u32> {
        if b.matched_field != MatchedField::Title {
            return Vec::new();
        }
        if b.acronym {
            let n = self.query.compact.chars().count();
            return entry.title.initial_positions[..n.min(entry.title.initial_positions.len())]
                .to_vec();
        }
        let mut indices = Vec::new();
        self.pattern.indices(
            entry.title.text.slice(..),
            &mut scratch.matcher,
            &mut indices,
        );
        indices.sort_unstable();
        indices.dedup();
        indices
    }
}

/// Items prepared once for repeated ranking with the root search scorer, without learned
/// data: views use it to filter their rows as the user types.
pub(crate) struct PreparedItems {
    index: Index,
}

impl PreparedItems {
    pub(crate) fn new(items: Vec<Item>) -> Self {
        Self {
            index: Index::build(items.into(), &UserState::default()),
        }
    }

    /// The items matching `query`, best first, as (position in the input, title match
    /// ranges). An empty query keeps every item in its original order.
    ///
    /// A view's rows come in an order of their own (most recent first, numeric, by
    /// importance), so matches that are equally good keep it: title length is not counted
    /// here, unlike in root search, where a shorter title is the likelier pick. `400 Bad
    /// Request` stays above `409 Conflict` for `40`.
    pub(crate) fn rank(
        &self,
        query: &str,
        weights: &Weights,
    ) -> Vec<(usize, Vec<std::ops::Range<u32>>)> {
        let weights = &Weights {
            length_penalty_per_char: 0.0,
            length_penalty_max: 0.0,
            ..weights.clone()
        };
        let query = PreparedQuery::new(query);
        if query.text.is_empty() {
            return (0..self.index.items.len())
                .map(|i| (i, Vec::new()))
                .collect();
        }
        let pattern = Pattern::new(
            &query.text,
            CaseMatching::Smart,
            Normalization::Smart,
            AtomKind::Fuzzy,
        );
        let frecency = HashMap::new();
        let usage = HashMap::new();
        SCRATCH.with_borrow_mut(|scratch| {
            let self_score = self_score(&pattern, &query, &mut scratch.matcher);
            let ctx = Ctx {
                weights,
                query: &query,
                pattern: &pattern,
                self_score,
                frecency: &frecency,
                usage: &usage,
                context: &HashMap::new(),
                context_labels: &[],
                now: 0,
                half_life_ms: 1.0,
            };
            let mut matches: Vec<(usize, ScoreBreakdown)> = self
                .index
                .items
                .iter()
                .zip(&*self.index.entries)
                .enumerate()
                .filter_map(|(i, (item, entry))| Some((i, ctx.evaluate(item, entry, scratch)?)))
                .collect();
            matches.sort_by(|(ia, a), (ib, b)| b.total().total_cmp(&a.total()).then(ia.cmp(ib)));
            matches
                .into_iter()
                .map(|(i, b)| {
                    let entry = &self.index.entries[i];
                    let indices = ctx.title_indices(entry, &b, scratch);
                    (i, entry.title.ranges(&indices))
                })
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked(titles: &[&str], query: &str) -> Vec<String> {
        let items = titles
            .iter()
            .enumerate()
            .map(|(i, title)| Item::new(format!("item-{i}"), *title))
            .collect();
        PreparedItems::new(items)
            .rank(query, &Weights::default())
            .into_iter()
            .map(|(i, _)| titles[i].to_owned())
            .collect()
    }

    #[test]
    fn views_keep_their_order_for_equally_good_matches() {
        let codes = [
            "400 Bad Request",
            "401 Unauthorized",
            "409 Conflict",
            "500 Error",
        ];
        assert_eq!(
            ranked(&codes, "40"),
            ["400 Bad Request", "401 Unauthorized", "409 Conflict"]
        );
        // Better matches still come first: exact over prefix over word prefix over fuzzy.
        assert_eq!(
            ranked(&["Pineapple", "Apple pie", "Apple"], "apple"),
            ["Apple", "Apple pie", "Pineapple"]
        );
    }
}
