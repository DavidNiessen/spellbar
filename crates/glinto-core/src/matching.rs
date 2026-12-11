//! Matching: provider snapshots prepared for the matcher, and the scoring of one item
//! against one query.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32String};

use glinto_store::decay;

use crate::engine::UserState;
use crate::item::{Item, ItemId};
use crate::ranking::{MatchedField, ScoreBreakdown, Weights};
use crate::text::{PreparedQuery, PreparedTitle, char_mask, fold, nfc};

thread_local! {
    /// The matcher keeps scratch memory between calls; one per thread avoids both
    /// reallocating it per search and contention on a shared one.
    pub(crate) static MATCHER: RefCell<Matcher> = RefCell::new(Matcher::new(Config::DEFAULT));
}

/// A provider snapshot prepared for matching.
pub(crate) struct Index {
    pub(crate) items: Arc<[Item]>,
    pub(crate) generation: u64,
    pub(crate) entries: Box<[Entry]>,
    pub(crate) by_id: HashMap<ItemId, u32>,
}

pub(crate) struct Entry {
    pub(crate) title: PreparedTitle,
    pub(crate) keywords: Box<[Keyword]>,
    /// Union of the keywords' [`char_mask`]s.
    pub(crate) keywords_mask: u64,
    pub(crate) subtitle: Option<Utf32String>,
    pub(crate) subtitle_mask: u64,
    /// Folded effective alias.
    pub(crate) alias_fold: Option<Box<str>>,
    /// The user's alias, when it replaces the item's own.
    pub(crate) alias_override: Option<String>,
    pub(crate) favorite: bool,
}

pub(crate) struct Keyword {
    pub(crate) text: Utf32String,
    pub(crate) fold: Box<str>,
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
                let keywords: Box<[Keyword]> = item
                    .keywords
                    .iter()
                    .map(|k| Keyword {
                        text: Utf32String::from(&*nfc(k)),
                        fold: fold(k).into_boxed_str(),
                    })
                    .collect();
                Entry {
                    title: PreparedTitle::new(&item.title),
                    keywords_mask: keywords.iter().fold(0, |mask, k| mask | char_mask(&k.fold)),
                    keywords,
                    subtitle: item
                        .subtitle
                        .as_deref()
                        .map(|s| Utf32String::from(&*nfc(s))),
                    subtitle_mask: item.subtitle.as_deref().map_or(0, |s| char_mask(&fold(s))),
                    alias_fold: alias
                        .map(|a| fold(a.trim()))
                        .filter(|a| !a.is_empty())
                        .map(String::into_boxed_str),
                    alias_override,
                    favorite: favorites.contains(&item.id),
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
    /// Scores one item, or `None` if it does not match. Allocation-free.
    pub(crate) fn evaluate(
        &self,
        item: &Item,
        entry: &Entry,
        matcher: &mut Matcher,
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
        let title = self.title_points(entry, matcher);
        let title_points = title.map(|t| t.0);
        let keywords = if self.may_match(entry.keywords_mask)
            && title_points.is_none_or(|t| t < w.keyword + w.keyword_exact)
        {
            self.keyword_points(entry, matcher)
        } else {
            None
        };
        let so_far = title_points.into_iter().chain(keywords).reduce(f64::max);
        let subtitle = match (&entry.subtitle, so_far) {
            (Some(subtitle), best)
                if self.may_match(entry.subtitle_mask) && best.is_none_or(|b| b < w.subtitle) =>
            {
                self.pattern
                    .score(subtitle.slice(..), matcher)
                    .map(|raw| w.subtitle * self.quality(raw))
            }
            _ => None,
        };
        let beats = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => a >= b,
            (a, None) => a.is_some(),
            (None, Some(_)) => false,
        };
        if let Some((points, exact, prefix, acronym)) =
            title.filter(|_| beats(title_points, keywords) && beats(title_points, subtitle))
        {
            b.title = points;
            b.title_exact = exact;
            b.title_prefix = prefix;
            b.acronym = acronym;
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
        Some(b)
    }

    /// False when text with this [`char_mask`] cannot contain every query character.
    fn may_match(&self, mask: u64) -> bool {
        self.query.mask & !mask == 0
    }

    /// Matcher score relative to the query matched against itself, at most 1.
    fn quality(&self, raw: u32) -> f64 {
        (f64::from(raw) / self.self_score).min(1.0)
    }

    /// Title points and whether the match was exact, a prefix, or an acronym.
    fn title_points(
        &self,
        entry: &Entry,
        matcher: &mut Matcher,
    ) -> Option<(f64, bool, bool, bool)> {
        let w = self.weights;
        let q = self.query;
        if !self.may_match(entry.title.mask) {
            return None;
        }
        let raw = self.pattern.score(entry.title.text.slice(..), matcher)?;
        let mut quality = self.quality(raw);
        let exact = *entry.title.fold == *q.fold;
        let prefix = !exact && entry.title.fold.starts_with(q.fold.as_str());
        let acronym = !exact
            && !prefix
            && q.compact.chars().nth(1).is_some()
            && entry.title.initials.starts_with(q.compact.as_str());
        if acronym {
            quality = quality.max(w.acronym_floor);
        }
        let extra = f64::from(entry.title.len.saturating_sub(q.len));
        let mut points =
            w.title * quality - (extra * w.length_penalty_per_char).min(w.length_penalty_max);
        if exact {
            points += w.title_exact;
        }
        if prefix {
            points += w.title_prefix;
        }
        if acronym {
            points += w.acronym;
        }
        Some((points.max(0.0), exact, prefix, acronym))
    }

    /// Points of the best keyword match.
    fn keyword_points(&self, entry: &Entry, matcher: &mut Matcher) -> Option<f64> {
        let w = self.weights;
        entry
            .keywords
            .iter()
            .filter_map(|keyword| {
                let raw = self.pattern.score(keyword.text.slice(..), matcher)?;
                let exact = *keyword.fold == *self.query.fold;
                Some(w.keyword * self.quality(raw) + if exact { w.keyword_exact } else { 0.0 })
            })
            .reduce(f64::max)
    }

    /// Highlight indices (grapheme indices) for a title match.
    pub(crate) fn title_indices(
        &self,
        entry: &Entry,
        b: &ScoreBreakdown,
        matcher: &mut Matcher,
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
        self.pattern
            .indices(entry.title.text.slice(..), matcher, &mut indices);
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
    pub(crate) fn rank(
        &self,
        query: &str,
        weights: &Weights,
    ) -> Vec<(usize, Vec<std::ops::Range<u32>>)> {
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
        MATCHER.with_borrow_mut(|matcher| {
            let self_score = pattern
                .score(Utf32String::from(query.text.as_str()).slice(..), matcher)
                .map_or(1.0, f64::from)
                .max(1.0);
            let ctx = Ctx {
                weights,
                query: &query,
                pattern: &pattern,
                self_score,
                frecency: &frecency,
                usage: &usage,
                now: 0,
                half_life_ms: 1.0,
            };
            let mut matches: Vec<(usize, ScoreBreakdown)> = self
                .index
                .items
                .iter()
                .zip(&*self.index.entries)
                .enumerate()
                .filter_map(|(i, (item, entry))| Some((i, ctx.evaluate(item, entry, matcher)?)))
                .collect();
            matches.sort_by(|(ia, a), (ib, b)| {
                let (ea, eb) = (&self.index.entries[*ia], &self.index.entries[*ib]);
                b.total()
                    .total_cmp(&a.total())
                    .then_with(|| ea.title.len.cmp(&eb.title.len))
                    .then_with(|| ia.cmp(ib))
            });
            matches
                .into_iter()
                .map(|(i, b)| {
                    let entry = &self.index.entries[i];
                    let indices = ctx.title_indices(entry, &b, matcher);
                    (i, entry.title.ranges(&indices))
                })
                .collect()
        })
    }
}
