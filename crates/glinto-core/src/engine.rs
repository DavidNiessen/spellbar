//! The search engine: provider registry, indexing, matching, ranking and sections.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use glinto_protocol::ArgumentKind;
use glinto_store::{FrecencyEntry, Store, decay, normalize_query};
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32String};

use crate::Result;
use crate::item::{Item, ItemId, ItemKind};
use crate::provider::{ActionContext, ActionError, ActionOutcome, Provider, SectionKind};
use crate::ranking::{MatchedField, RankingSettings, ScoreBreakdown, Weights};
use crate::response::{ScoredItem, SearchResponse, Section};
use crate::text::{PreparedQuery, PreparedTitle, char_mask, fold, nfc};
use crate::views::ViewHost;

thread_local! {
    /// The matcher keeps scratch memory between calls; one per thread avoids both
    /// reallocating it per search and contention on a shared one.
    static MATCHER: RefCell<Matcher> = RefCell::new(Matcher::new(Config::DEFAULT));
}

/// Score given to inline answers, which always come first.
const ANSWER_SCORE: f64 = 10_000.0;

/// Root search over registered [`Provider`]s.
///
/// All methods take `&self`; share the engine with an `Arc`. Searches run on the caller's
/// thread and may run concurrently.
pub struct SearchEngine {
    store: Store,
    settings: RwLock<RankingSettings>,
    providers: RwLock<Vec<Arc<Registered>>>,
    user: RwLock<UserState>,
    /// Global usage (the store's frecency for the empty prefix), kept in memory so ranking
    /// does not query the database per item: item ID → (score at `last_used`, `last_used`).
    usage: RwLock<HashMap<String, (f64, i64)>>,
    /// The answers of the latest search, so their actions can be performed.
    answers: Mutex<Vec<Item>>,
    /// The fallbacks of the latest search, for the same reason.
    fallbacks: Mutex<Vec<Item>>,
    /// Views opened by actions.
    views: ViewHost,
}

impl fmt::Debug for SearchEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let providers: Vec<String> = read(&self.providers).iter().map(|p| p.id.clone()).collect();
        f.debug_struct("SearchEngine")
            .field("store", &self.store)
            .field("providers", &providers)
            .finish_non_exhaustive()
    }
}

/// Favorites and aliases: configuration owned by the app, applied to every index.
#[derive(Debug, Default)]
struct UserState {
    favorites: Vec<ItemId>,
    aliases: HashMap<ItemId, String>,
    /// Which fallback commands to offer, in order; `None` offers every provider's.
    fallback_order: Option<Vec<ItemId>>,
    /// Bumped on every change, so indexes built for older settings are rebuilt.
    generation: u64,
}

struct Registered {
    id: String,
    section: SectionKind,
    provider: Arc<dyn Provider>,
    index: Mutex<Option<Arc<Index>>>,
}

/// A provider snapshot prepared for matching.
struct Index {
    items: Arc<[Item]>,
    generation: u64,
    entries: Box<[Entry]>,
    by_id: HashMap<ItemId, u32>,
}

struct Entry {
    title: PreparedTitle,
    keywords: Box<[Keyword]>,
    /// Union of the keywords' [`char_mask`]s.
    keywords_mask: u64,
    subtitle: Option<Utf32String>,
    subtitle_mask: u64,
    /// Folded effective alias.
    alias_fold: Option<Box<str>>,
    /// The user's alias, when it replaces the item's own.
    alias_override: Option<String>,
    favorite: bool,
}

struct Keyword {
    text: Utf32String,
    fold: Box<str>,
}

impl Index {
    fn build(items: Arc<[Item]>, user: &UserState) -> Self {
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

    fn get(&self, id: &ItemId) -> Option<(&Item, &Entry)> {
        let i = *self.by_id.get(id)? as usize;
        Some((&self.items[i], &self.entries[i]))
    }
}

/// Per-search state shared by every item evaluation.
struct Ctx<'a> {
    weights: &'a Weights,
    query: &'a PreparedQuery,
    pattern: &'a Pattern,
    self_score: f64,
    frecency: &'a HashMap<&'a str, f64>,
    usage: &'a HashMap<String, (f64, i64)>,
    now: i64,
    half_life_ms: f64,
}

/// A matched item during ranking.
#[derive(Clone, Copy)]
struct Candidate {
    score: f64,
    provider: u32,
    item: u32,
}

impl Ctx<'_> {
    /// Scores one item, or `None` if it does not match. Allocation-free.
    fn evaluate(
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
    fn title_indices(&self, entry: &Entry, b: &ScoreBreakdown, matcher: &mut Matcher) -> Vec<u32> {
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

impl SearchEngine {
    /// An engine with no providers.
    pub fn new(store: Store, settings: RankingSettings) -> Self {
        let usage = match store.frecency_for_query("") {
            Ok(entries) => entries
                .into_iter()
                .map(|e| (e.item_id, (e.score, store.now())))
                .collect(),
            Err(err) => {
                log::warn!("cannot load usage data: {err}");
                HashMap::new()
            }
        };
        let views = ViewHost::new(settings.weights.clone());
        Self {
            store,
            settings: RwLock::new(settings),
            providers: RwLock::new(Vec::new()),
            user: RwLock::new(UserState::default()),
            usage: RwLock::new(usage),
            answers: Mutex::new(Vec::new()),
            fallbacks: Mutex::new(Vec::new()),
            views,
        }
    }

    /// The store the engine learns into.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The current ranking settings.
    pub fn settings(&self) -> RankingSettings {
        read(&self.settings).clone()
    }

    /// Replaces the ranking settings.
    pub fn set_settings(&self, settings: RankingSettings) {
        *write(&self.settings) = settings;
    }

    /// Adds a provider, replacing one with the same ID.
    pub fn register(&self, provider: Arc<dyn Provider>) {
        let registered = Arc::new(Registered {
            id: provider.id().to_owned(),
            section: provider.section(),
            provider,
            index: Mutex::new(None),
        });
        let mut providers = write(&self.providers);
        providers.retain(|p| p.id != registered.id);
        providers.push(registered);
    }

    /// Removes the provider with this ID. Returns whether there was one.
    pub fn unregister(&self, provider_id: &str) -> bool {
        let mut providers = write(&self.providers);
        let before = providers.len();
        providers.retain(|p| p.id != provider_id);
        providers.len() != before
    }

    /// Sets the favorites, in display order (BAR-5).
    pub fn set_favorites(&self, ids: Vec<ItemId>) {
        let mut user = write(&self.user);
        user.favorites = ids;
        user.generation += 1;
    }

    /// The favorites, in display order.
    pub fn favorites(&self) -> Vec<ItemId> {
        read(&self.user).favorites.clone()
    }

    /// Sets the user's alias for an item, replacing the item's own; `None` or a blank alias
    /// removes it (BAR-8).
    pub fn set_alias(&self, id: ItemId, alias: Option<String>) {
        let mut user = write(&self.user);
        match alias.map(|a| a.trim().to_owned()).filter(|a| !a.is_empty()) {
            Some(alias) => user.aliases.insert(id, alias),
            None => user.aliases.remove(&id),
        };
        user.generation += 1;
    }

    /// Chooses the fallback commands and their order (BAR-7). `None` offers every
    /// provider's fallbacks in registration order; IDs that no provider offers as a fallback
    /// are ignored, so a list saved before a plugin was removed stays valid.
    pub fn set_fallback_order(&self, ids: Option<Vec<ItemId>>) {
        write(&self.user).fallback_order = ids;
    }

    /// The fallback commands offered for every query, in order (BAR-7).
    pub fn fallbacks(&self) -> Vec<Item> {
        let providers = read(&self.providers).clone();
        let all = all_fallbacks(&providers);
        match &read(&self.user).fallback_order {
            None => all,
            Some(order) => order
                .iter()
                .filter_map(|id| all.iter().find(|item| item.id == *id).cloned())
                .collect(),
        }
    }

    /// Replaces all user aliases at once, for loading configuration.
    pub fn set_aliases(&self, aliases: HashMap<ItemId, String>) {
        let mut user = write(&self.user);
        user.aliases = aliases;
        user.generation += 1;
    }

    /// Searches every provider. An empty or blank query returns [`Self::empty_state`].
    ///
    /// Sections come in [`SectionKind`] order with at most `limit_per_section` items each.
    /// The best result is lifted into a [`SectionKind::TopResult`] section when it leads the
    /// runner-up by [`RankingSettings::top_result_margin`] and would otherwise not be the first
    /// result after the answers.
    pub fn search(&self, query: &str, limit_per_section: usize) -> SearchResponse {
        let query = PreparedQuery::new(query);
        if query.text.is_empty() {
            return self.empty_state();
        }
        let settings = self.settings();
        let providers = read(&self.providers).clone();

        let mut sections = Vec::new();
        let answers = answers(&providers, &query.text);
        if !answers.is_empty() {
            sections.push(answer_section(&answers));
        }
        *lock(&self.answers) = answers;
        if limit_per_section == 0 {
            lock(&self.fallbacks).clear();
            return SearchResponse { sections };
        }

        let learned = self
            .store
            .frecency_for_query(&query.text)
            .unwrap_or_else(|err| {
                log::warn!("cannot read frecency: {err}");
                Vec::new()
            });
        let frecency: HashMap<&str, f64> = learned
            .iter()
            .map(|e: &FrecencyEntry| (e.item_id.as_str(), e.score))
            .collect();
        let usage = read(&self.usage);
        let pattern = Pattern::new(
            &query.text,
            CaseMatching::Smart,
            Normalization::Smart,
            AtomKind::Fuzzy,
        );
        let indexes: Vec<Arc<Index>> = providers.iter().map(|p| self.index(p)).collect();

        MATCHER.with_borrow_mut(|matcher| {
            let self_score = pattern
                .score(Utf32String::from(query.text.as_str()).slice(..), matcher)
                .map_or(1.0, f64::from)
                .max(1.0);
            let ctx = Ctx {
                weights: &settings.weights,
                query: &query,
                pattern: &pattern,
                self_score,
                frecency: &frecency,
                usage: &usage,
                now: self.store.now(),
                half_life_ms: half_life_ms(&self.store),
            };

            let cmp = |a: &Candidate, b: &Candidate| compare(&indexes, a, b);
            let mut by_section = match_all(&ctx, &providers, &indexes, matcher);
            // Keep one spare per section in case the top result is taken out.
            keep_best(&mut by_section, limit_per_section + 1, &cmp);

            let top = if settings.top_result {
                top_result(&by_section, settings.top_result_margin, &cmp)
            } else {
                None
            };
            let mut emit = |c: &Candidate| {
                let index = &indexes[c.provider as usize];
                let (item, entry) = (
                    &index.items[c.item as usize],
                    &index.entries[c.item as usize],
                );
                let explanation = ctx.evaluate(item, entry, matcher).unwrap_or_default();
                let indices = ctx.title_indices(entry, &explanation, matcher);
                result(item, entry, explanation, entry.title.ranges(&indices))
            };
            if let Some((slot, _)) = top {
                let best = by_section[slot].1.remove(0);
                sections.push(Section {
                    kind: SectionKind::TopResult,
                    title: SectionKind::TopResult.title().to_owned(),
                    items: vec![emit(&best)],
                });
            }
            for (kind, candidates) in &by_section {
                let items: Vec<ScoredItem> = candidates
                    .iter()
                    .take(limit_per_section)
                    .map(&mut emit)
                    .collect();
                if !items.is_empty() {
                    sections.push(Section {
                        kind: *kind,
                        title: kind.title().to_owned(),
                        items,
                    });
                }
            }
        });

        let fallbacks = self.fallbacks();
        if !fallbacks.is_empty() {
            sections.push(fallback_section(&query.text, &fallbacks, limit_per_section));
        }
        *lock(&self.fallbacks) = fallbacks;
        SearchResponse { sections }
    }

    /// What the bar shows before anything is typed: favorites in their order, then recently
    /// used items, newest first, without the favorites. Items that no provider knows (an
    /// uninstalled app) are skipped.
    pub fn empty_state(&self) -> SearchResponse {
        let settings = self.settings();
        let providers = read(&self.providers).clone();
        let indexes: Vec<Arc<Index>> = providers.iter().map(|p| self.index(p)).collect();
        let lookup = |id: &ItemId| {
            providers
                .iter()
                .zip(&indexes)
                .filter(|(p, _)| p.id == id.provider())
                .find_map(|(_, index)| index.get(id))
        };
        let favorites = self.favorites();
        let mut sections = Vec::new();

        let favorite_items: Vec<ScoredItem> = favorites
            .iter()
            .filter_map(&lookup)
            .map(|(item, entry)| result(item, entry, ScoreBreakdown::default(), Vec::new()))
            .collect();
        if !favorite_items.is_empty() {
            sections.push(Section {
                kind: SectionKind::Favorites,
                title: SectionKind::Favorites.title().to_owned(),
                items: favorite_items,
            });
        }

        let limit = settings.recent_limit;
        if limit > 0 {
            let recent = self
                .store
                .recent_items(limit.saturating_mul(2).saturating_add(favorites.len()))
                .unwrap_or_else(|err| {
                    log::warn!("cannot read recent items: {err}");
                    Vec::new()
                });
            let recent_items: Vec<ScoredItem> = recent
                .into_iter()
                .map(|usage| ItemId::from(usage.item_id))
                .filter(|id| !favorites.contains(id))
                .filter_map(|id| lookup(&id))
                .take(limit)
                .map(|(item, entry)| result(item, entry, ScoreBreakdown::default(), Vec::new()))
                .collect();
            if !recent_items.is_empty() {
                sections.push(Section {
                    kind: SectionKind::Recent,
                    title: SectionKind::Recent.title().to_owned(),
                    items: recent_items,
                });
            }
        }
        SearchResponse { sections }
    }

    /// Learns that the user picked `item_id` for `query`: frecency for the query's prefixes,
    /// global usage, and search history. Answers (calculations) are not learned.
    pub fn record_selection(&self, query: &str, item_id: &ItemId) -> Result<()> {
        if lock(&self.answers).iter().any(|a| a.id == *item_id) {
            return Ok(());
        }
        // Normalise like `search` does, so NFD input learns the same prefixes.
        let query = PreparedQuery::new(query).text;
        self.store.record_selection(&query, item_id.as_str())?;
        self.store.push_history(&query)?;
        let now = self.store.now();
        let half_life = half_life_ms(&self.store);
        let mut usage = write(&self.usage);
        let entry = usage
            .entry(item_id.as_str().to_owned())
            .or_insert((0.0, now));
        *entry = (
            decay(entry.0, entry.1, now, half_life) + 1.0,
            now.max(entry.1),
        );
        Ok(())
    }

    /// Forgets everything learned about an item (BAR-3 "reset ranking").
    pub fn reset_item(&self, item_id: &ItemId) -> Result<()> {
        self.store.reset_item(item_id.as_str())?;
        write(&self.usage).remove(item_id.as_str());
        Ok(())
    }

    /// The learned shortcuts of an item: each query prefix it was picked for, strongest first.
    pub fn learned(&self, item_id: &ItemId) -> Result<Vec<FrecencyEntry>> {
        Ok(self.store.frecency_for_item(item_id.as_str())?)
    }

    /// Forgets one learned prefix of an item and all longer ones. Forgetting the empty
    /// prefix forgets everything, like [`Self::reset_item`] but keeping the recent list.
    pub fn forget_learned(&self, query_prefix: &str, item_id: &ItemId) -> Result<()> {
        self.store.forget_prefix(query_prefix, item_id.as_str())?;
        if normalize_query(query_prefix).is_empty() {
            write(&self.usage).remove(item_id.as_str());
        }
        Ok(())
    }

    /// Looks up an item by ID in its provider's current snapshot or the latest answers.
    pub fn item(&self, item_id: &ItemId) -> Option<Item> {
        if let Some(answer) = lock(&self.answers).iter().find(|a| a.id == *item_id) {
            return Some(answer.clone());
        }
        if let Some(fallback) = lock(&self.fallbacks).iter().find(|f| f.id == *item_id) {
            return Some(fallback.clone());
        }
        let provider = self.provider_for(item_id)?;
        let index = self.index(&provider);
        index
            .get(item_id)
            .map(|(item, entry)| result(item, entry, ScoreBreakdown::default(), Vec::new()).item)
    }

    /// Runs an action of an item through its provider, opening the view it pushes, if any.
    /// Does not record the selection; call [`Self::record_selection`] for the primary action.
    ///
    /// The context's arguments are checked against the item's: required ones must be filled
    /// and dropdown values must be among the choices. A fallback runs with the query as its
    /// first argument, which the caller passes like any other value.
    pub fn perform(
        &self,
        item_id: &ItemId,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<ActionOutcome, ActionError> {
        let item = self
            .item(item_id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_string()))?;
        if !item.actions.iter().any(|a| a.id == action_id) {
            return Err(ActionError::Unsupported {
                item: item_id.to_string(),
                action: action_id.to_owned(),
            });
        }
        check_arguments(&item, context)?;
        let provider = self
            .provider_for(item_id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_string()))?;
        let outcome = self
            .views
            .resolve(provider.provider.perform(&item, action_id, context)?);
        if !item.arguments.is_empty() && !matches!(outcome, ActionOutcome::Confirm { .. }) {
            self.remember_arguments(&item, &context.arguments);
        }
        Ok(outcome)
    }

    /// The values an item's arguments last ran with, by position (`""` where there is none),
    /// to prefill its fields (BAR-6). Password arguments are never remembered.
    pub fn remembered_arguments(&self, item_id: &ItemId) -> Vec<String> {
        self.store
            .remembered_arguments(item_id.as_str())
            .unwrap_or_else(|err| {
                log::warn!("cannot read the arguments of {item_id}: {err}");
                Vec::new()
            })
    }

    fn remember_arguments(&self, item: &Item, values: &[String]) {
        let values: Vec<Option<&str>> = item
            .arguments
            .iter()
            .zip(values)
            .map(|(spec, value)| (spec.kind != ArgumentKind::Password).then_some(value.as_str()))
            .collect();
        if let Err(err) = self.store.remember_arguments(item.id.as_str(), &values) {
            // Remembering is a convenience; the action itself ran.
            log::warn!("cannot remember the arguments of {}: {err}", item.id);
        }
    }

    /// The views opened by actions.
    pub fn views(&self) -> &ViewHost {
        &self.views
    }

    fn provider_for(&self, item_id: &ItemId) -> Option<Arc<Registered>> {
        read(&self.providers)
            .iter()
            .find(|p| p.id == item_id.provider())
            .cloned()
    }

    /// The provider's index, rebuilt when its snapshot or the user state changed.
    fn index(&self, registered: &Registered) -> Arc<Index> {
        let items = registered.provider.items();
        let mut slot = lock(&registered.index);
        let generation = read(&self.user).generation;
        if let Some(index) = slot.as_ref()
            && Arc::ptr_eq(&index.items, &items)
            && index.generation == generation
        {
            return Arc::clone(index);
        }
        let index = Arc::new(Index::build(items, &read(&self.user)));
        *slot = Some(Arc::clone(&index));
        index
    }
}

fn answers(providers: &[Arc<Registered>], query: &str) -> Vec<Item> {
    providers
        .iter()
        .filter_map(|p| p.provider.answer(query))
        .map(|mut item| {
            if item.kind == ItemKind::Other {
                item.kind = ItemKind::Answer;
            }
            item
        })
        .collect()
}

/// Every provider's fallbacks in registration order. A provider can only offer its own items,
/// since actions are routed by the item ID's provider prefix.
fn all_fallbacks(providers: &[Arc<Registered>]) -> Vec<Item> {
    let mut seen = HashSet::new();
    providers
        .iter()
        .flat_map(|p| {
            p.provider
                .fallbacks()
                .into_iter()
                .filter(move |item| item.id.provider() == p.id)
        })
        .filter(|item| seen.insert(item.id.clone()))
        .collect()
}

fn fallback_section(query: &str, fallbacks: &[Item], limit: usize) -> Section {
    Section {
        kind: SectionKind::Fallback,
        title: format!("Use “{query}” with…"),
        items: fallbacks
            .iter()
            .take(limit)
            .map(|item| ScoredItem {
                item: item.clone(),
                score: 0.0,
                explanation: ScoreBreakdown::default(),
                match_ranges: Vec::new(),
            })
            .collect(),
    }
}

/// Checks the argument values an action runs with against the item's declared arguments.
fn check_arguments(item: &Item, context: &ActionContext) -> Result<(), ActionError> {
    if context.arguments.len() > item.arguments.len() {
        return Err(ActionError::InvalidArgument {
            argument: format!("#{}", item.arguments.len() + 1),
            reason: format!("{} takes {} arguments", item.title, item.arguments.len()),
        });
    }
    for (index, spec) in item.arguments.iter().enumerate() {
        let value = context.arguments.get(index).map_or("", String::as_str);
        if value.trim().is_empty() {
            if spec.required {
                return Err(ActionError::InvalidArgument {
                    argument: spec.name.clone(),
                    reason: format!("{} is required", spec.placeholder),
                });
            }
            continue;
        }
        if let ArgumentKind::Dropdown { options } = &spec.kind
            && !options.iter().any(|o| o.value == value)
        {
            return Err(ActionError::InvalidArgument {
                argument: spec.name.clone(),
                reason: format!("{value:?} is not one of the choices"),
            });
        }
    }
    Ok(())
}

fn answer_section(answers: &[Item]) -> Section {
    Section {
        kind: SectionKind::Answer,
        title: SectionKind::Answer.title().to_owned(),
        items: answers
            .iter()
            .map(|item| ScoredItem {
                item: item.clone(),
                score: ANSWER_SCORE,
                explanation: ScoreBreakdown::default(),
                match_ranges: Vec::new(),
            })
            .collect(),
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

/// Matches every indexed item; returns the matches grouped by section, in section order.
fn match_all(
    ctx: &Ctx<'_>,
    providers: &[Arc<Registered>],
    indexes: &[Arc<Index>],
    matcher: &mut Matcher,
) -> Vec<(SectionKind, Vec<Candidate>)> {
    let mut by_section: Vec<(SectionKind, Vec<Candidate>)> = Vec::new();
    for (p, (registered, index)) in providers.iter().zip(indexes).enumerate() {
        let slot = if let Some(slot) = by_section
            .iter()
            .position(|(k, _)| *k == registered.section)
        {
            slot
        } else {
            by_section.push((registered.section, Vec::new()));
            by_section.len() - 1
        };
        let candidates = &mut by_section[slot].1;
        let provider = u32::try_from(p).unwrap_or(u32::MAX);
        for (i, (item, entry)) in index.items.iter().zip(&*index.entries).enumerate() {
            if let Some(b) = ctx.evaluate(item, entry, matcher) {
                candidates.push(Candidate {
                    score: b.total(),
                    provider,
                    item: u32::try_from(i).unwrap_or(u32::MAX),
                });
            }
        }
    }
    by_section.retain(|(_, c)| !c.is_empty());
    by_section.sort_by_key(|(kind, _)| *kind);
    by_section
}

/// Keeps the best `keep` candidates of each section, sorted best first, in O(n).
fn keep_best(
    by_section: &mut [(SectionKind, Vec<Candidate>)],
    keep: usize,
    cmp: &impl Fn(&Candidate, &Candidate) -> Ordering,
) {
    for (_, candidates) in by_section {
        if candidates.len() > keep && keep > 0 {
            candidates.select_nth_unstable_by(keep - 1, cmp);
            candidates.truncate(keep);
        }
        candidates.sort_unstable_by(cmp);
    }
}

/// Better first: higher score, then shorter title, then title, then ID.
fn compare(indexes: &[Arc<Index>], a: &Candidate, b: &Candidate) -> Ordering {
    b.score.total_cmp(&a.score).then_with(|| {
        let ia = &indexes[a.provider as usize];
        let ib = &indexes[b.provider as usize];
        let (ea, eb) = (&ia.entries[a.item as usize], &ib.entries[b.item as usize]);
        let (xa, xb) = (&ia.items[a.item as usize], &ib.items[b.item as usize]);
        ea.title
            .len
            .cmp(&eb.title.len)
            .then_with(|| ea.title.fold.cmp(&eb.title.fold))
            .then_with(|| xa.id.cmp(&xb.id))
    })
}

/// Picks the section slot whose head should become the top result, if any.
fn top_result(
    sections: &[(SectionKind, Vec<Candidate>)],
    margin: f64,
    cmp: &impl Fn(&Candidate, &Candidate) -> Ordering,
) -> Option<(usize, Candidate)> {
    let (slot, best) = sections
        .iter()
        .enumerate()
        .filter_map(|(slot, (_, c))| c.first().map(|c| (slot, *c)))
        .min_by(|a, b| cmp(&a.1, &b.1))?;
    // Already the first result: a separate section would only repeat it.
    if slot == 0 {
        return None;
    }
    let runner_up = sections
        .iter()
        .enumerate()
        .flat_map(|(s, (_, c))| {
            c.iter()
                .take(if s == slot { 2 } else { 1 })
                .map(move |c| (s, c))
        })
        .filter(|(s, c)| !(*s == slot && c.item == best.item && c.provider == best.provider))
        .map(|(_, c)| c.score)
        .fold(f64::NEG_INFINITY, f64::max);
    (best.score - runner_up >= margin).then_some((slot, best))
}

fn result(
    item: &Item,
    entry: &Entry,
    explanation: ScoreBreakdown,
    ranges: Vec<std::ops::Range<u32>>,
) -> ScoredItem {
    let mut item = item.clone();
    if let Some(title) = &entry.title.nfc {
        item.title = title.to_string();
    }
    if let Some(alias) = &entry.alias_override {
        item.alias = Some(alias.clone());
    }
    ScoredItem {
        score: explanation.total(),
        item,
        explanation,
        match_ranges: ranges,
    }
}

fn half_life_ms(store: &Store) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let ms = store.options().half_life.as_millis() as f64;
    ms.max(1.0)
}

fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

fn lock<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}
