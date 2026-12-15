//! The search engine: provider registry, indexing, matching, ranking and sections.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use spellbar_protocol::ArgumentKind;
use spellbar_store::{ContextEntry, FrecencyEntry, Store, decay, normalize_query};

use crate::Result;
use crate::context::{ContextKey, SearchContext};
use crate::customize::{self, Customizations, Customizer, ItemState, UserAction};
use crate::item::{Item, ItemId, ItemKind};
use crate::matching::{Candidate, Ctx, Entry, Index, SCRATCH, Scratch, self_score};
use crate::provider::{ActionContext, ActionError, ActionOutcome, Provider, SectionKind};
use crate::quick_keys::{self, QuickKeySuggestion};
use crate::ranking::{RankingSettings, ScoreBreakdown, Weights};
use crate::response::{ScoredItem, SearchResponse, Section};
use crate::scope::{self, ScopeInfo, ScopeMatch, ScopeSpec, ScopeTarget};
use crate::text::{PreparedQuery, fold};
use crate::views::ViewHost;

/// Score given to inline answers, which always come first.
const ANSWER_SCORE: f64 = 10_000.0;

/// Most items in the empty state's "Suggested" section (BAR-15).
const SUGGESTED_LIMIT: usize = 4;

/// Picks in a context (counted, not decayed) before an item is suggested in it: one pick
/// may be chance, two are a habit.
const SUGGESTED_MIN_PICKS: u32 = 2;

/// Decayed picks below which an item is no longer suggested: about two weeks without a
/// pick with the default half-life.
const SUGGESTED_MIN_SCORE: f64 = 0.5;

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
    /// Carries out the actions that change favorites, aliases and hotkeys.
    customizer: RwLock<Option<Arc<dyn Customizer>>>,
    /// Whether searches the user ran are remembered for ↑ (BAR-12).
    history: AtomicBool,
    /// Whether ranking learns and uses the context the bar opened in (BAR-15).
    context_aware: AtomicBool,
    /// The context the bar opened in last.
    context: RwLock<SearchContext>,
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

/// Favorites, aliases, hotkeys and hidden items: configuration owned by the app, applied to
/// every index.
#[derive(Debug, Default)]
pub(crate) struct UserState {
    pub(crate) favorites: Vec<ItemId>,
    pub(crate) aliases: HashMap<ItemId, String>,
    pub(crate) hotkeys: HashMap<ItemId, String>,
    pub(crate) disabled: HashSet<ItemId>,
    /// The user's choice and order of fallback commands.
    fallback_order: FallbackOrder,
    /// The user's keywords for scopes, by scope ID (BAR-17).
    scopes: HashMap<String, Vec<String>>,
    /// Bumped on every change, so indexes built for older settings are rebuilt.
    pub(crate) generation: u64,
}

/// What one search ranks: the providers searched (with the ones whose items were found for
/// the query appended), their indexes, and how many of them are snapshots.
struct Ranked<'a> {
    providers: &'a [Arc<Registered>],
    indexes: &'a [Arc<Index>],
    snapshots: usize,
    /// Scoped or claimed: thresholds for short and weak matches do not apply.
    lifted: bool,
}

impl Ranked<'_> {
    /// For each provider, whether its items were found for the query by a provider that
    /// ranked them itself, so equally good matches keep its order.
    fn ordered(&self) -> Vec<bool> {
        self.providers
            .iter()
            .enumerate()
            .map(|(p, registered)| p >= self.snapshots && registered.ranks_query_items)
            .collect()
    }
}

/// `weights` without a penalty for long titles.
fn without_length_penalty(weights: &Weights) -> Weights {
    Weights {
        length_penalty_per_char: 0.0,
        length_penalty_max: 0.0,
        ..weights.clone()
    }
}

struct Registered {
    id: String,
    section: SectionKind,
    min_score: f64,
    min_query_chars: usize,
    /// [`Provider::ranks_query_items`].
    ranks_query_items: bool,
    provider: Arc<dyn Provider>,
    index: Mutex<Option<Arc<Index>>>,
    /// The items [`Provider::query_items`] returned for the latest search.
    queried: Mutex<Option<Arc<Index>>>,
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
            customizer: RwLock::new(None),
            history: AtomicBool::new(true),
            context_aware: AtomicBool::new(true),
            context: RwLock::new(SearchContext::default()),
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
            min_score: provider.min_score(),
            min_query_chars: provider.min_query_chars(),
            ranks_query_items: provider.ranks_query_items(),
            provider,
            index: Mutex::new(None),
            queried: Mutex::new(None),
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

    /// Replaces the user's favorites, aliases, hotkeys and hidden items at once, for loading
    /// configuration (BAR-5, BAR-8).
    pub fn set_customizations(&self, customizations: Customizations) {
        let Customizations {
            favorites,
            aliases,
            hotkeys,
            disabled,
            scopes,
        } = customizations;
        let mut user = write(&self.user);
        user.favorites = favorites;
        user.aliases = aliases
            .into_iter()
            .filter_map(|(id, alias)| {
                let alias = alias.trim().to_owned();
                (!alias.is_empty()).then_some((id, alias))
            })
            .collect();
        user.hotkeys = hotkeys;
        user.disabled = disabled;
        user.scopes = scopes;
        user.generation += 1;
    }

    /// Installs what carries out the actions that change favorites, aliases and hotkeys.
    /// From then on every item in root search and the empty state offers them (see
    /// [`UserAction`]), except answers, fallbacks and items found per query.
    pub fn set_customizer(&self, customizer: Arc<dyn Customizer>) {
        *write(&self.customizer) = Some(customizer);
    }

    /// The item, other than `except`, whose alias (the user's, or its own) is `alias`,
    /// compared like search compares them (case and accents folded).
    pub fn alias_owner(&self, alias: &str, except: &ItemId) -> Option<Item> {
        let wanted = fold(alias.trim());
        if wanted.is_empty() {
            return None;
        }
        let providers = read(&self.providers).clone();
        providers.iter().find_map(|registered| {
            let index = self.index(registered);
            index
                .items
                .iter()
                .zip(&*index.entries)
                .find(|(item, entry)| {
                    item.id != *except && entry.alias_fold.as_deref() == Some(wanted.as_str())
                })
                .map(|(item, entry)| {
                    result(item, entry, ScoreBreakdown::default(), Vec::new(), None).item
                })
        })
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

    /// Chooses the fallback commands and their order (BAR-7). IDs that name nothing are
    /// ignored, so a list saved before a plugin was removed stays valid.
    pub fn set_fallback_order(&self, order: FallbackOrder) {
        write(&self.user).fallback_order = order;
    }

    /// The fallback commands offered for every query, in order (BAR-7): the listed ones in
    /// the user's order (a listed command that is no fallback of its own counts when its
    /// first argument takes text), then the providers' own fallbacks the user did not list,
    /// in registration order. Disabled ones are left out.
    pub fn fallbacks(&self) -> Vec<Item> {
        let providers = read(&self.providers).clone();
        let own = all_fallbacks(&providers);
        // Copied, so looking items up below never holds the lock.
        let FallbackOrder { order, disabled } = read(&self.user).fallback_order.clone();
        let mut chosen: Vec<Item> = Vec::new();
        for id in order.iter().filter(|id| !disabled.contains(*id)) {
            if chosen.iter().any(|item| item.id == *id) {
                continue;
            }
            if let Some(item) = own.iter().find(|item| item.id == *id) {
                chosen.push(item.clone());
            } else if let Some(item) = self.snapshot_item(&providers, id).filter(takes_text_first) {
                chosen.push(item);
            }
        }
        chosen.extend(
            own.into_iter()
                .filter(|item| !order.contains(&item.id) && !disabled.contains(&item.id)),
        );
        chosen
    }

    /// The providers' own fallback commands, in registration order, whatever the user chose.
    pub fn default_fallbacks(&self) -> Vec<Item> {
        all_fallbacks(&read(&self.providers).clone())
    }

    /// Every item in the providers' snapshots, by provider in registration order: what the
    /// user can give an alias, a hotkey or a place among the fallbacks. Items found per
    /// query (files), answers and fallbacks are not in it.
    pub fn catalog(&self) -> Vec<(String, SectionKind, Arc<[Item]>)> {
        read(&self.providers)
            .iter()
            .map(|registered| {
                (
                    registered.id.clone(),
                    registered.section,
                    registered.provider.items(),
                )
            })
            .filter(|(_, _, items)| !items.is_empty())
            .collect()
    }

    /// A snapshot item, undecorated.
    fn snapshot_item(&self, providers: &[Arc<Registered>], id: &ItemId) -> Option<Item> {
        let registered = providers.iter().find(|p| p.id == id.provider())?;
        let index = self.index(registered);
        index.get(id).map(|(item, _)| item.clone())
    }

    /// Replaces all user aliases at once, for loading configuration.
    pub fn set_aliases(&self, aliases: HashMap<ItemId, String>) {
        let mut user = write(&self.user);
        user.aliases = aliases;
        user.generation += 1;
    }

    /// The scopes the user can search in (BAR-17), in order: those the providers declare, in
    /// registration order, then the engine's own; with the user's keywords, and without the
    /// ones the user turned off.
    pub fn scopes(&self) -> Vec<ScopeInfo> {
        self.scope_table()
            .into_iter()
            .map(|(_, info)| info)
            .collect()
    }

    fn scope_table(&self) -> Vec<(ScopeSpec, ScopeInfo)> {
        let mut specs: Vec<ScopeSpec> = read(&self.providers)
            .iter()
            .flat_map(|p| p.provider.scopes())
            .collect();
        specs.extend(scope::builtin_scopes());
        scope::effective(specs, &read(&self.user).scopes)
    }

    /// The scope a query starts with (`f invoice` → Files and `invoice`), if any.
    pub fn parse_scope(&self, query: &str) -> Option<ScopeMatch> {
        scope::parse(query, &self.scope_table())
    }

    /// The scope Tab enters after `text`: the one with this keyword, else the first whose
    /// title or keyword starts with it.
    pub fn complete_scope(&self, text: &str) -> Option<ScopeInfo> {
        scope::complete(text, &self.scope_table())
    }

    /// Opens a scope that searches a command's view (BAR-17): runs the command's primary
    /// action, which opens the view.
    ///
    /// # Errors
    ///
    /// When there is no such scope, it searches root search, or its command failed.
    pub fn open_scope(&self, scope_id: &str) -> Result<ActionOutcome, ActionError> {
        let command = self
            .scope_table()
            .into_iter()
            .find_map(|(spec, info)| match spec.target {
                ScopeTarget::Command(command) if info.id == scope_id => Some(command),
                _ => None,
            })
            .ok_or_else(|| ActionError::Failed(format!("no scope {scope_id} opens a view")))?;
        let item = self
            .item(&command)
            .ok_or_else(|| ActionError::ItemNotFound(command.to_string()))?;
        let action = item
            .primary_action()
            .ok_or_else(|| ActionError::Unsupported {
                item: command.to_string(),
                action: String::new(),
            })?;
        self.perform(&command, &action.id, &ActionContext::default())
    }

    /// Searches every provider. An empty or blank query returns [`Self::empty_state`].
    ///
    /// A query that starts with a scope keyword (BAR-17) searches that scope with the rest of
    /// the query, and says so in [`SearchResponse::scope`]; for a scope that searches a
    /// command's view, the response has no sections and the bar opens the view.
    ///
    /// Sections come in [`SectionKind`] order with at most `limit_per_section` items each.
    /// The best result is lifted into a [`SectionKind::TopResult`] section when it would
    /// otherwise not be the first result and leads the first result by
    /// [`RankingSettings::top_result_margin`].
    pub fn search(&self, query: &str, limit_per_section: usize) -> SearchResponse {
        let scopes = self.scope_table();
        if let Some(found) = scope::parse(query, &scopes) {
            let target = scopes
                .iter()
                .find(|(_, info)| info.id == found.scope.id)
                .map(|(spec, _)| spec.target.clone());
            let mut response = match target {
                Some(target @ ScopeTarget::Search { .. }) => {
                    self.search_scoped(&target, &found.rest, limit_per_section)
                }
                _ => SearchResponse::default(),
            };
            response.scope = Some(found);
            return response;
        }
        self.search_with(None, query, limit_per_section)
    }

    /// Searches within one scope (BAR-17): only the providers the scope names, without
    /// answers and fallbacks, and without the thresholds that keep weak or short matches of
    /// some providers (files) out of root search. An empty query lists the scope's recently
    /// used items, then its first items. An unknown scope, or one that searches a command's
    /// view, finds nothing.
    pub fn search_in(
        &self,
        scope_id: &str,
        query: &str,
        limit_per_section: usize,
    ) -> SearchResponse {
        let target = self
            .scope_table()
            .into_iter()
            .find(|(_, info)| info.id == scope_id)
            .map(|(spec, _)| spec.target);
        match target {
            Some(target @ ScopeTarget::Search { .. }) => {
                self.search_scoped(&target, query, limit_per_section)
            }
            _ => SearchResponse::default(),
        }
    }

    fn search_scoped(
        &self,
        target: &ScopeTarget,
        query: &str,
        limit_per_section: usize,
    ) -> SearchResponse {
        if query.trim().is_empty() {
            return self.scope_empty_state(target, limit_per_section);
        }
        self.search_with(Some(target), query, limit_per_section)
    }

    fn search_with(
        &self,
        scope: Option<&ScopeTarget>,
        query: &str,
        limit_per_section: usize,
    ) -> SearchResponse {
        let raw = PreparedQuery::new(query);
        if raw.text.is_empty() {
            return self.empty_state();
        }
        let settings = self.settings();
        let mut providers: Vec<Arc<Registered>> = read(&self.providers)
            .iter()
            .filter(|p| scope.is_none_or(|target| target.includes(&p.id, p.section)))
            .cloned()
            .collect();
        // A query meant for one provider alone (search operators) is matched against the
        // text that provider gives back.
        let claim = providers.iter().find_map(|p| {
            p.provider
                .claim_query(&raw.text)
                .map(|text| (Arc::clone(p), text))
        });
        let (query, claimed) = match claim {
            Some((registered, text)) => {
                providers = vec![registered];
                (PreparedQuery::new(&text), true)
            }
            None => (PreparedQuery::new(&raw.text), false),
        };
        let lifted = scope.is_some() || claimed;

        let mut sections = Vec::new();
        let answers = if lifted {
            Vec::new()
        } else {
            answers(&providers, &query.text)
        };
        if !answers.is_empty() {
            sections.push(answer_section(&answers));
        }
        *lock(&self.answers) = answers;
        if limit_per_section == 0 {
            lock(&self.fallbacks).clear();
            return SearchResponse {
                sections,
                scope: None,
            };
        }

        // Items found for this query are matched as if a provider of their own had them.
        let found = self.query_items(&providers, &raw.text, lifted);
        if claimed && query.text.is_empty() {
            // Only operators: the provider's own order is the ranking.
            lock(&self.fallbacks).clear();
            let items: Vec<ScoredItem> = found
                .iter()
                .flat_map(|(_, index)| index.items.iter().zip(&*index.entries))
                .take(limit_per_section)
                .map(|(item, entry)| {
                    result(item, entry, ScoreBreakdown::default(), Vec::new(), None)
                })
                .collect();
            if let (Some((registered, _)), false) = (found.first(), items.is_empty()) {
                sections.push(Section {
                    kind: registered.section,
                    title: registered.section.title().to_owned(),
                    items,
                });
            }
            return SearchResponse {
                sections,
                scope: None,
            };
        }

        let mut indexes: Vec<Arc<Index>> = providers.iter().map(|p| self.index(p)).collect();
        // Only snapshot items get user actions: items found per query can't be favorites.
        let snapshots = providers.len();
        for (registered, index) in found {
            providers.push(registered);
            indexes.push(index);
        }
        let ranked = Ranked {
            providers: &providers,
            indexes: &indexes,
            snapshots,
            lifted,
        };
        sections.extend(self.rank(&ranked, &query, &settings, limit_per_section));

        let fallbacks = if lifted { Vec::new() } else { self.fallbacks() };
        if !fallbacks.is_empty() {
            sections.push(fallback_section(&query.text, &fallbacks, limit_per_section));
        }
        *lock(&self.fallbacks) = fallbacks;
        SearchResponse {
            sections,
            scope: None,
        }
    }

    /// Matches and ranks the items of `ranked` against the query, into sections (the top
    /// result first).
    fn rank(
        &self,
        ranked: &Ranked<'_>,
        query: &PreparedQuery,
        settings: &RankingSettings,
        limit_per_section: usize,
    ) -> Vec<Section> {
        let (providers, indexes) = (ranked.providers, ranked.indexes);
        let mut sections = Vec::new();
        let learned = self.learned_for_query(&query.text);
        let frecency: HashMap<&str, f64> = learned
            .iter()
            .map(|e: &FrecencyEntry| (e.item_id.as_str(), e.score))
            .collect();
        let usage = read(&self.usage);
        let (context_labels, context) = self.context_picks();
        let context: HashMap<&str, (f64, usize)> = context
            .iter()
            .map(|(id, picks)| (id.as_str(), *picks))
            .collect();
        let pattern = Pattern::new(
            &query.text,
            CaseMatching::Smart,
            Normalization::Smart,
            AtomKind::Fuzzy,
        );

        let user = read(&self.user);
        let customize = read(&self.customizer).is_some().then_some(&*user);
        SCRATCH.with_borrow_mut(|scratch| {
            let self_score = self_score(&pattern, query, &mut scratch.matcher);
            let ctx = Ctx {
                weights: &settings.weights,
                query,
                pattern: &pattern,
                self_score,
                frecency: &frecency,
                usage: &usage,
                context: &context,
                context_labels: &context_labels,
                now: self.store.now(),
                half_life_ms: half_life_ms(&self.store),
            };

            // Items whose provider ranked them: equally good matches keep its order, so their
            // title length does not count.
            let ordered = ranked.ordered();
            let no_length = without_length_penalty(&settings.weights);
            let ordered_ctx = Ctx {
                weights: &no_length,
                ..ctx
            };
            let ctx_for = |provider: u32| {
                if ordered[provider as usize] {
                    &ordered_ctx
                } else {
                    &ctx
                }
            };
            let cmp = |a: &Candidate, b: &Candidate| compare(indexes, &ordered, a, b);
            let mut by_section = match_all(&ctx_for, providers, indexes, scratch, ranked.lifted);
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
                let ctx = ctx_for(c.provider);
                let explanation = ctx.evaluate(item, entry, scratch).unwrap_or_default();
                let indices = ctx.title_indices(entry, &explanation, scratch);
                let ranges = entry.title.ranges(&indices);
                let decor = customize.filter(|_| (c.provider as usize) < ranked.snapshots);
                result(item, entry, explanation, ranges, decor)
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
        drop(user);
        sections
    }

    /// What a scope shows before anything is typed after its keyword: the scope's recently
    /// used items, newest first, then its providers' first items, in one section per
    /// section kind.
    fn scope_empty_state(&self, target: &ScopeTarget, limit: usize) -> SearchResponse {
        lock(&self.answers).clear();
        lock(&self.fallbacks).clear();
        let providers: Vec<Arc<Registered>> = read(&self.providers)
            .iter()
            .filter(|p| target.includes(&p.id, p.section))
            .cloned()
            .collect();
        let indexes: Vec<Arc<Index>> = providers.iter().map(|p| self.index(p)).collect();
        let customizable = read(&self.customizer).is_some();
        let user = read(&self.user);
        let decor = customizable.then_some(&*user);
        let mut seen: HashSet<ItemId> = HashSet::new();
        let mut by_section: Vec<(SectionKind, Vec<ScoredItem>)> = Vec::new();
        let mut add =
            |kind: SectionKind, item: &Item, entry: &Entry, seen: &mut HashSet<ItemId>| {
                if entry.disabled || !seen.insert(item.id.clone()) {
                    return;
                }
                let slot = if let Some(slot) = by_section.iter().position(|(k, _)| *k == kind) {
                    slot
                } else {
                    by_section.push((kind, Vec::new()));
                    by_section.len() - 1
                };
                if by_section[slot].1.len() < limit {
                    by_section[slot].1.push(result(
                        item,
                        entry,
                        ScoreBreakdown::default(),
                        Vec::new(),
                        decor,
                    ));
                }
            };
        let recent = self
            .store
            .recent_items(limit.saturating_mul(4).max(32))
            .unwrap_or_else(|err| {
                log::warn!("cannot read recent items: {err}");
                Vec::new()
            });
        for usage in recent {
            let id = ItemId::from(usage.item_id);
            if let Some((registered, (item, entry))) = providers
                .iter()
                .zip(&indexes)
                .filter(|(p, _)| p.id == id.provider())
                .find_map(|(p, index)| index.get(&id).map(|found| (p, found)))
            {
                add(registered.section, item, entry, &mut seen);
            }
        }
        for (registered, index) in providers.iter().zip(&indexes) {
            for (item, entry) in index.items.iter().zip(&*index.entries).take(limit * 2) {
                add(registered.section, item, entry, &mut seen);
            }
        }
        by_section.retain(|(_, items)| !items.is_empty());
        by_section.sort_by_key(|(kind, _)| *kind);
        SearchResponse {
            sections: by_section
                .into_iter()
                .map(|(kind, items)| Section {
                    kind,
                    title: kind.title().to_owned(),
                    items,
                })
                .collect(),
            scope: None,
        }
    }

    /// What was learned for this query: frecency by item ID.
    fn learned_for_query(&self, query: &str) -> Vec<FrecencyEntry> {
        self.store.frecency_for_query(query).unwrap_or_else(|err| {
            log::warn!("cannot read frecency: {err}");
            Vec::new()
        })
    }

    /// Asks the providers for items of this query, and keeps them for [`Self::item`].
    fn query_items(
        &self,
        providers: &[Arc<Registered>],
        query: &str,
        scoped: bool,
    ) -> Vec<(Arc<Registered>, Arc<Index>)> {
        let query_chars = query.chars().count();
        let mut found = Vec::new();
        for registered in providers {
            let items = if scoped {
                registered.provider.scoped_query_items(query)
            } else if query_chars >= registered.min_query_chars {
                registered.provider.query_items(query)
            } else {
                Vec::new()
            };
            let mut slot = lock(&registered.queried);
            if items.is_empty() {
                *slot = None;
                continue;
            }
            let items: Vec<Item> = items
                .into_iter()
                .filter(|item| item.id.provider() == registered.id)
                .collect();
            let index = Arc::new(Index::build(items.into(), &read(&self.user)));
            *slot = Some(Arc::clone(&index));
            found.push((Arc::clone(registered), index));
        }
        found
    }

    /// What the bar shows before anything is typed: favorites in their order, then what the
    /// user picks in the current context (BAR-15), then recently used items, newest first,
    /// without the ones above. Items that no provider knows (an uninstalled app) are
    /// skipped.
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
        let customizable = read(&self.customizer).is_some();
        let user = read(&self.user);
        let decor = customizable.then_some(&*user);
        let present = |(item, entry): (&Item, &Entry)| {
            result(item, entry, ScoreBreakdown::default(), Vec::new(), decor)
        };
        let favorites = &user.favorites;
        let mut sections = Vec::new();

        let favorite_items: Vec<ScoredItem> = favorites
            .iter()
            .filter_map(&lookup)
            .filter(|(_, entry)| !entry.disabled)
            .map(present)
            .collect();
        if !favorite_items.is_empty() {
            sections.push(Section {
                kind: SectionKind::Favorites,
                title: SectionKind::Favorites.title().to_owned(),
                items: favorite_items,
            });
        }

        // What the user picks in this context, explained like a search result's context
        // points, under a heading that names the strongest context.
        let mut suggested_ids: Vec<ItemId> = Vec::new();
        let mut suggested_title = None;
        let suggested: Vec<ScoredItem> = self
            .suggestions()
            .into_iter()
            .filter(|(id, _, _)| !favorites.contains(id))
            .filter_map(|(id, picks, label)| {
                let (item, entry) = lookup(&id).filter(|(_, entry)| !entry.disabled)?;
                suggested_title.get_or_insert_with(|| format!("Suggested {label}"));
                suggested_ids.push(id);
                let explanation = ScoreBreakdown {
                    context: settings.weights.context_points(picks),
                    context_reason: Some(label),
                    ..ScoreBreakdown::default()
                };
                Some(result(item, entry, explanation, Vec::new(), decor))
            })
            .take(SUGGESTED_LIMIT)
            .collect();
        suggested_ids.truncate(suggested.len());
        if let Some(title) = suggested_title.filter(|_| !suggested.is_empty()) {
            sections.push(Section {
                kind: SectionKind::Suggested,
                title,
                items: suggested,
            });
        }

        let limit = settings.recent_limit;
        if limit > 0 {
            let recent = self
                .store
                .recent_items(
                    limit
                        .saturating_mul(2)
                        .saturating_add(favorites.len() + suggested_ids.len()),
                )
                .unwrap_or_else(|err| {
                    log::warn!("cannot read recent items: {err}");
                    Vec::new()
                });
            let recent_items: Vec<ScoredItem> = recent
                .into_iter()
                .map(|usage| ItemId::from(usage.item_id))
                .filter(|id| !favorites.contains(id) && !suggested_ids.contains(id))
                .filter_map(|id| lookup(&id))
                .filter(|(_, entry)| !entry.disabled)
                .take(limit)
                .map(present)
                .collect();
            if !recent_items.is_empty() {
                sections.push(Section {
                    kind: SectionKind::Recent,
                    title: SectionKind::Recent.title().to_owned(),
                    items: recent_items,
                });
            }
        }
        SearchResponse {
            sections,
            scope: None,
        }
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
        if self.history.load(AtomicOrdering::Relaxed) {
            self.store.push_history(&query)?;
        }
        if self.context_aware.load(AtomicOrdering::Relaxed) {
            let keys: Vec<String> = read(&self.context)
                .keys()
                .into_iter()
                .map(|key| key.key)
                .collect();
            self.store.record_context(&keys, item_id.as_str())?;
        }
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

    /// Remembers searches for ↑ on an empty search from now on, or stops (BAR-12). Turning it
    /// off also forgets the searches remembered so far.
    pub fn set_search_history(&self, on: bool) -> Result<()> {
        let was = self.history.swap(on, AtomicOrdering::Relaxed);
        if was && !on {
            self.store.clear_history()?;
        }
        Ok(())
    }

    /// The searches the user ran, newest first, at most `limit`; none while search history
    /// is off (BAR-12).
    pub fn search_history(&self, limit: usize) -> Vec<String> {
        if !self.history.load(AtomicOrdering::Relaxed) {
            return Vec::new();
        }
        self.store.history(limit).map_or_else(
            |err| {
                log::warn!("cannot read the search history: {err}");
                Vec::new()
            },
            |entries| entries.into_iter().map(|entry| entry.query).collect(),
        )
    }

    /// Tells the engine what the user was doing when the bar opened (BAR-15): picks from now
    /// on are learned in this context, and items picked in it before rank higher and are
    /// suggested in the empty state. Ignored while context awareness is off.
    pub fn set_context(&self, context: SearchContext) {
        if self.context_aware.load(AtomicOrdering::Relaxed) {
            *write(&self.context) = context;
        }
    }

    /// Whether context awareness is on (BAR-15): only then is the context worth reading.
    pub fn context_awareness(&self) -> bool {
        self.context_aware.load(AtomicOrdering::Relaxed)
    }

    /// The context the bar opened in last; empty while context awareness is off.
    pub fn context(&self) -> SearchContext {
        read(&self.context).clone()
    }

    /// Turns context awareness on or off (BAR-15). Turning it off also forgets the current
    /// context and everything learned in contexts.
    pub fn set_context_awareness(&self, on: bool) -> Result<()> {
        let was = self.context_aware.swap(on, AtomicOrdering::Relaxed);
        if was && !on {
            *write(&self.context) = SearchContext::default();
            self.store.clear_contexts()?;
        }
        Ok(())
    }

    /// The labels of the current context's keys, and per item the picks under the key it was
    /// picked most under with the index of that key's label. Empty while context awareness
    /// is off or nothing is known about the context.
    fn context_picks(&self) -> (Vec<String>, HashMap<String, (f64, usize)>) {
        let keys = read(&self.context).keys();
        if keys.is_empty() || !self.context_aware.load(AtomicOrdering::Relaxed) {
            return (Vec::new(), HashMap::new());
        }
        let mut picks: HashMap<String, (f64, usize)> = HashMap::new();
        // Strongest first, so the first entry of an item is its strongest context.
        for (entry, label) in self.context_entries(&keys) {
            picks.entry(entry.item_id).or_insert((entry.score, label));
        }
        let labels = keys.into_iter().map(|key| key.label).collect();
        (labels, picks)
    }

    /// What was learned under `keys`, each entry with the index of its key: highest score
    /// first, and on equal scores the more specific key first.
    fn context_entries(&self, keys: &[ContextKey]) -> Vec<(ContextEntry, usize)> {
        let names: Vec<String> = keys.iter().map(|key| key.key.clone()).collect();
        let entries = self.store.context_entries(&names).unwrap_or_else(|err| {
            log::warn!("cannot read what was learned in this context: {err}");
            Vec::new()
        });
        let mut ranked: Vec<(ContextEntry, usize)> = entries
            .into_iter()
            .filter_map(|entry| {
                let key = names.iter().position(|name| *name == entry.context)?;
                Some((entry, key))
            })
            .collect();
        ranked.sort_by(|(a, a_key), (b, b_key)| {
            b.score
                .total_cmp(&a.score)
                .then(a_key.cmp(b_key))
                .then_with(|| a.item_id.cmp(&b.item_id))
        });
        ranked
    }

    /// The empty state's suggestions (BAR-15): the items picked most in the current context,
    /// with the label of the context they were picked most in.
    fn suggestions(&self) -> Vec<(ItemId, f64, String)> {
        let keys = read(&self.context).keys();
        if keys.is_empty() || !self.context_aware.load(AtomicOrdering::Relaxed) {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        self.context_entries(&keys)
            .into_iter()
            .filter(|(entry, _)| {
                entry.count >= SUGGESTED_MIN_PICKS && entry.score >= SUGGESTED_MIN_SCORE
            })
            .filter(|(entry, _)| seen.insert(entry.item_id.clone()))
            .map(|(entry, key)| {
                (
                    ItemId::from(entry.item_id),
                    entry.score,
                    keys[key].label.clone(),
                )
            })
            .collect()
    }

    /// Short aliases worth giving the items the user picks most (BAR-16), most picked first,
    /// at most `limit`. See [`quick_keys`](crate::quick_keys) for when an item gets one and
    /// which key. Only items of the providers' snapshots get suggestions.
    pub fn quick_key_suggestions(&self, limit: usize) -> Vec<QuickKeySuggestion> {
        if limit == 0 {
            return Vec::new();
        }
        let frequent = self
            .store
            .frequent_items(quick_keys::MIN_PICKS, limit.saturating_mul(8).max(32))
            .unwrap_or_else(|err| {
                log::warn!("cannot read item usage: {err}");
                Vec::new()
            });
        if frequent.is_empty() {
            return Vec::new();
        }
        let dismissed = self.store.dismissed_quick_keys().unwrap_or_else(|err| {
            log::warn!("cannot read dismissed quick keys: {err}");
            HashSet::new()
        });
        let providers = read(&self.providers).clone();
        let indexes: Vec<Arc<Index>> = providers.iter().map(|p| self.index(p)).collect();
        // Every alias in effect and every scope keyword: a key must not collide with any.
        let mut taken: Vec<String> = indexes
            .iter()
            .flat_map(|index| index.entries.iter())
            .filter_map(|entry| entry.alias_fold.as_deref().map(str::to_owned))
            .collect();
        let keywords: Vec<String> = self
            .scopes()
            .into_iter()
            .flat_map(|scope| scope.keywords)
            .map(|keyword| fold(&keyword))
            .collect();
        let customizable = read(&self.customizer).is_some();
        let user = read(&self.user);
        let decor = customizable.then_some(&*user);

        let mut suggestions = Vec::new();
        for usage in frequent {
            if suggestions.len() == limit {
                break;
            }
            if dismissed.contains(&usage.item_id) {
                continue;
            }
            let id = ItemId::from(usage.item_id);
            let Some((item, entry)) = providers
                .iter()
                .zip(&indexes)
                .filter(|(p, _)| p.id == id.provider())
                .find_map(|(_, index)| index.get(&id))
            else {
                continue;
            };
            if entry.disabled || entry.alias_fold.is_some() {
                continue;
            }
            let learned: Vec<(String, u32)> = self
                .store
                .frecency_for_item(id.as_str())
                .unwrap_or_default()
                .into_iter()
                .map(|e| (e.query_prefix, e.count))
                .collect();
            let Some(typed) = quick_keys::typical_query(&learned, usage.count) else {
                continue;
            };
            let typed_chars = typed.chars().count();
            if typed_chars < quick_keys::MIN_TYPED_CHARS {
                continue;
            }
            let Some(alias) = quick_keys::candidates(&item.title).into_iter().find(|key| {
                key.chars().count() < typed_chars
                    && !keywords.contains(key)
                    && !taken.iter().any(|other| quick_keys::conflicts(key, other))
            }) else {
                continue;
            };
            taken.push(alias.clone());
            let shown = result(item, entry, ScoreBreakdown::default(), Vec::new(), decor).item;
            suggestions.push(QuickKeySuggestion {
                item: shown,
                alias,
                typed,
                picks: usage.count,
            });
        }
        suggestions
    }

    /// Stops suggesting a quick key for an item (BAR-16), until ranking is reset.
    pub fn dismiss_quick_key(&self, item_id: &ItemId) -> Result<()> {
        Ok(self.store.dismiss_quick_key(item_id.as_str())?)
    }

    /// Forgets everything learned about every item: ranking starts over as on a new install.
    pub fn reset_all_ranking(&self) -> Result<()> {
        self.store.reset_all()?;
        write(&self.usage).clear();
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
        if let Some((item, entry)) = index.get(item_id) {
            let customizable = read(&self.customizer).is_some();
            let user = read(&self.user);
            let decor = customizable.then_some(&*user);
            return Some(result(item, entry, ScoreBreakdown::default(), Vec::new(), decor).item);
        }
        let queried = lock(&provider.queried).clone();
        queried
            .as_deref()
            .and_then(|index| index.get(item_id))
            .map(|(item, entry)| {
                result(item, entry, ScoreBreakdown::default(), Vec::new(), None).item
            })
    }

    /// A response with one item alone, in its provider's section, as root search shows it:
    /// for showing an item that was not searched for, such as one a link opened or a command
    /// whose hotkey was pressed but that needs its arguments first. `None` when no provider
    /// has the item in its current snapshot.
    pub fn single(&self, item_id: &ItemId) -> Option<SearchResponse> {
        let provider = self.provider_for(item_id)?;
        let index = self.index(&provider);
        let (item, entry) = index.get(item_id)?;
        let customizable = read(&self.customizer).is_some();
        let user = read(&self.user);
        let decor = customizable.then_some(&*user);
        Some(SearchResponse {
            sections: vec![Section {
                kind: provider.section,
                title: provider.section.title().to_owned(),
                items: vec![result(
                    item,
                    entry,
                    ScoreBreakdown::default(),
                    Vec::new(),
                    decor,
                )],
            }],
            scope: None,
        })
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
        // Changing favorites, aliases or hotkeys does not run the item: no arguments needed.
        if let Some(action) = UserAction::from_id(action_id) {
            let customizer =
                read(&self.customizer)
                    .clone()
                    .ok_or_else(|| ActionError::Unsupported {
                        item: item_id.to_string(),
                        action: action_id.to_owned(),
                    })?;
            return Ok(self
                .views
                .resolve(customizer.perform(&item, action, context)?));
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

/// Whether a command's first argument takes text, so it can run with the query.
fn takes_text_first(item: &Item) -> bool {
    item.arguments
        .first()
        .is_some_and(|argument| argument.kind == ArgumentKind::Text)
}

/// The user's choice of fallback commands (BAR-7).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FallbackOrder {
    /// Listed first, in this order.
    pub order: Vec<ItemId>,
    /// Never offered.
    pub disabled: HashSet<ItemId>,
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

/// Matches every indexed item; returns the matches grouped by section, in section order.
fn match_all<'c>(
    ctx_for: &impl Fn(u32) -> &'c Ctx<'c>,
    providers: &[Arc<Registered>],
    indexes: &[Arc<Index>],
    scratch: &mut Scratch,
    scoped: bool,
) -> Vec<(SectionKind, Vec<Candidate>)> {
    let mut by_section: Vec<(SectionKind, Vec<Candidate>)> = Vec::new();
    let query_chars = ctx_for(0).query.text.chars().count();
    for (p, (registered, index)) in providers.iter().zip(indexes).enumerate() {
        if !scoped && query_chars < registered.min_query_chars {
            continue;
        }
        let min_score = if scoped { 0.0 } else { registered.min_score };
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
        let ctx = ctx_for(provider);
        for (i, (item, entry)) in index.items.iter().zip(&*index.entries).enumerate() {
            if entry.disabled {
                continue;
            }
            if let Some(b) = ctx.evaluate(item, entry, scratch)
                && b.total() >= min_score
            {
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

/// Better first: higher score, then shorter title, then title, then ID. Items whose provider
/// ranked them ([`Provider::ranks_query_items`], `ordered` by provider slot) come after the
/// others of the same score and keep their provider's order among themselves, which keeps
/// the order total.
fn compare(indexes: &[Arc<Index>], ordered: &[bool], a: &Candidate, b: &Candidate) -> Ordering {
    b.score.total_cmp(&a.score).then_with(|| {
        let (oa, ob) = (ordered[a.provider as usize], ordered[b.provider as usize]);
        if oa || ob {
            return oa
                .cmp(&ob)
                .then(a.provider.cmp(&b.provider))
                .then(a.item.cmp(&b.item));
        }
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

/// Picks the section slot whose head should become the top result, if any: the best result,
/// when it is not the first result already and leads the result that would otherwise be first
/// by `margin`. Comparing with the first result rather than the runner-up means two strong
/// matches in later sections do not leave a weak match in an earlier section to be picked
/// with Enter.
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
    let (first_slot, first) = sections
        .iter()
        .enumerate()
        .find_map(|(slot, (_, c))| c.first().map(|c| (slot, *c)))?;
    // Already the first result: a separate section would only repeat it.
    if slot == first_slot {
        return None;
    }
    (best.score - first.score >= margin).then_some((slot, best))
}

/// An item as search shows it: with the user's alias and hotkey, and with `user` (when the
/// item may be customized) the actions that change them.
fn result(
    item: &Item,
    entry: &Entry,
    explanation: ScoreBreakdown,
    ranges: Vec<std::ops::Range<u32>>,
    user: Option<&UserState>,
) -> ScoredItem {
    let mut item = item.clone();
    if let Some(title) = &entry.title.nfc {
        item.title = title.to_string();
    }
    if let Some(alias) = &entry.alias_override {
        item.alias = Some(alias.clone());
    }
    item.hotkey.clone_from(&entry.hotkey);
    if let Some(user) = user
        && item.kind != ItemKind::Answer
    {
        let state = ItemState {
            favorite: user
                .favorites
                .iter()
                .position(|id| *id == item.id)
                .map(|position| (position, user.favorites.len())),
            alias: entry.alias_override.is_some(),
            hotkey: entry.hotkey.is_some(),
        };
        item.actions.extend(customize::actions(&state));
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
