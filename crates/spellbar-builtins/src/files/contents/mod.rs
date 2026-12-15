//! File contents (FILE-3, FILE-6): the words inside files, found through Spellbar's own
//! content index (`spellbar-content`) and the index the operating system keeps
//! ([`spellbar_platform::content_search`]).
//!
//! Both are [`ContentIndex`]es; the settings choose which are asked ([`ContentSearch::set_indexes`]).
//! Their matches are merged in order (Spellbar's index first, as it ranks by the text and
//! gives snippets), each file once.
//!
//! Three ways in:
//!
//! - **Search File Contents** opens a list of the files whose text holds every word typed,
//!   with the matched text where the index gives it (LocalSearch) or where Spellbar can read it
//!   (text files), and the file actions.
//! - **`content:`** in root search (`content:budget`, `invoice content:"annual report"`) is
//!   claimed for contents alone: the words of `content:` are looked up in the index, the other
//!   words must be in the file's name, and the other operators (`kind:`, `in:`, `modified:`…)
//!   filter the results. The **`fc`** scope opens Search File Contents with the rest.
//! - With `[files] contents-in-root` on, root queries of three or more characters also look in
//!   file contents; matches join the Files section below the files whose names match.
//!
//! The index answers in tens or hundreds of milliseconds, so every lookup runs on a thread
//! of its own after a short pause, and the next keystroke cancels it ([`Searcher`]). Root
//! search gets the results on the next search: the host is told that results changed, the
//! bar searches again, and the finished lookup answers at once.

mod snippet;
mod view;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use spellbar_core::protocol::Icon;
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, Item, ItemId, ItemKind, Outcome, Provider, ScopeSpec, ScopeTarget,
    SectionKind,
};
use spellbar_index::{Query, operators};
use spellbar_platform::content_search::{
    Availability, Cancel, ContentIndex, ContentMatch, ContentQuery, Snippet,
};

use super::actions::{FileHost as _, Place, Target, actions};
use super::{FileSearch, display_folder};

pub use view::SearchContentsView;

/// Provider ID; items are `contents:<path>`.
pub const PROVIDER: &str = "contents";
/// The commands' provider ID.
pub const COMMANDS: &str = "search-contents";

/// Shortest root query, in characters, that looks in contents.
const MIN_QUERY_CHARS: usize = 3;
/// Lowest score of a root search match; content matches score as a keyword (see
/// [`ContentSearch::item`]).
const MIN_SCORE: f64 = 60.0;
/// Content matches blended into root search.
const ROOT_LIMIT: usize = 6;
/// Matches a claimed (`content:`) root query lists.
const CLAIMED_LIMIT: usize = 24;
/// Rows of Search File Contents.
pub(crate) const VIEW_LIMIT: usize = 100;
/// The pause before a lookup starts, so that typing does not start one per keystroke.
const VIEW_DELAY: Duration = Duration::from_millis(120);
/// Root search waits a little longer: most keystrokes there are not meant for contents.
const ROOT_DELAY: Duration = Duration::from_millis(250);
/// How long the index's availability is trusted.
const AVAILABILITY_TTL: Duration = Duration::from_secs(30);

/// What content search tells the app.
pub trait ContentHost: Send + Sync {
    /// Root search results changed on their own (a lookup finished); the bar should search
    /// again if it shows them.
    fn results_changed(&self);
}

/// What one lookup is for: the words for the index and the filters for its results.
#[derive(Debug, Clone)]
pub(crate) struct Request {
    /// The query as typed, trimmed: the same text gets the same results.
    pub key: String,
    /// What the index is asked.
    pub query: ContentQuery,
    /// The name filters of the operators (`kind:`, `in:`, `-draft`…), and time and size.
    filter: Query,
    /// Folded words the file's name must contain (the words beside `content:`).
    names: Vec<String>,
    /// How many matches to keep.
    limit: usize,
}

impl Request {
    /// The lookup for `text`, or `None` when it has nothing to look for. Without `content:`
    /// every word is looked for in the contents.
    pub(crate) fn new(text: &str, limit: usize) -> Option<Self> {
        let key = text.trim();
        let parsed = operators::parse(key);
        let (words, phrases, names) = if parsed.contents.is_empty() {
            (parsed.words.clone(), parsed.phrases.clone(), Vec::new())
        } else {
            let (phrases, words): (Vec<String>, Vec<String>) = parsed
                .contents
                .iter()
                .cloned()
                .partition(|value| value.contains(char::is_whitespace));
            let names = parsed
                .words
                .iter()
                .chain(&parsed.phrases)
                .map(|word| fold(word))
                .filter(|word| !word.is_empty())
                .collect();
            (words, phrases, names)
        };
        let filter = Query::with_operators(key);
        let narrowed = parsed.has_operators() || !names.is_empty();
        let query = ContentQuery {
            words,
            phrases,
            extensions: parsed.extensions.clone(),
            folders: filter.folder_paths(),
            // Filters drop some of what the index finds; ask for more.
            limit: if narrowed {
                limit * 3
            } else {
                limit + limit / 2
            },
        };
        (!query.is_empty()).then(|| Self {
            key: key.to_owned(),
            query,
            filter,
            names,
            limit,
        })
    }

    /// Whether a file the index found passes the filters and still exists.
    fn accepts(&self, found: &ContentMatch) -> bool {
        let path = &found.path;
        if !self.filter.accepts_path(path, false) {
            return false;
        }
        if !self.names.is_empty() {
            let name = path
                .file_name()
                .map(|name| fold(&name.to_string_lossy()))
                .unwrap_or_default();
            if !self.names.iter().all(|word| name.contains(word.as_str())) {
                return false;
            }
        }
        // The index may not have caught up with a deletion.
        let Ok(meta) = std::fs::metadata(path) else {
            return false;
        };
        meta.is_file()
            && (!self.filter.needs_metadata()
                || self
                    .filter
                    .accepts_metadata(meta.modified().ok(), meta.len()))
    }
}

/// Lower case without accents, as the file index folds names.
fn fold(text: &str) -> String {
    spellbar_index::fold(text).into_owned()
}

/// What a lookup found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Found {
    /// These files, best first.
    Matches(Vec<ContentMatch>),
    /// The index cannot answer; why, for the user.
    Unavailable(String),
    /// The lookup failed.
    Failed(String),
}

/// Whether the index can answer, asked at most every [`AVAILABILITY_TTL`].
#[derive(Debug, Default)]
struct AvailabilityCache {
    checked: Option<(Instant, Availability)>,
}

/// Runs one lookup at a time for one consumer (root search or a view): a new request cancels
/// the one running, and the last finished one is kept to answer the same request again.
pub(crate) struct Searcher {
    service: Arc<Shared>,
    delay: Duration,
    state: Mutex<SearchState>,
}

impl std::fmt::Debug for Searcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Searcher")
            .field("delay", &self.delay)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
struct SearchState {
    running: Option<(String, Cancel)>,
    done: Option<(String, Arc<Found>)>,
}

impl Searcher {
    fn new(service: Arc<Shared>, delay: Duration) -> Arc<Self> {
        Arc::new(Self {
            service,
            delay,
            state: Mutex::new(SearchState::default()),
        })
    }

    /// The result of `request` when a lookup for it finished; otherwise starts one (unless
    /// it is running) and returns `None`, which always means a lookup for `request` is
    /// running: callers show "loading" from this answer rather than asking again, because the
    /// lookup may finish in between. `done` is called when that lookup finishes.
    pub(crate) fn lookup(
        self: &Arc<Self>,
        request: &Request,
        done: impl FnOnce() + Send + 'static,
    ) -> Option<Arc<Found>> {
        let mut state = lock(&self.state);
        if let Some((key, found)) = &state.done
            && *key == request.key
        {
            return Some(Arc::clone(found));
        }
        if state
            .running
            .as_ref()
            .is_some_and(|(key, _)| *key == request.key)
        {
            return None;
        }
        if let Some((_, cancel)) = state.running.take() {
            cancel.cancel();
        }
        let cancel = Cancel::new();
        state.running = Some((request.key.clone(), cancel.clone()));
        drop(state);
        let this = Arc::clone(self);
        let request_key = request.key.clone();
        let request = request.clone();
        let spawned = std::thread::Builder::new()
            .name("content-search".into())
            .spawn(move || {
                if !wait(this.delay, &cancel) {
                    return;
                }
                let found = this.service.run(&request, &cancel);
                let mut state = lock(&this.state);
                if cancel.is_cancelled() {
                    return;
                }
                state.running = None;
                state.done = Some((request.key, Arc::new(found)));
                drop(state);
                done();
            });
        match spawned {
            Ok(_) => None,
            Err(error) => {
                log::warn!("cannot search file contents: {error}");
                let found = Arc::new(Found::Failed(error.to_string()));
                let mut state = lock(&self.state);
                state.running = None;
                state.done = Some((request_key, Arc::clone(&found)));
                Some(found)
            }
        }
    }

    /// Stops the running lookup and forgets the last result.
    pub(crate) fn clear(&self) {
        let mut state = lock(&self.state);
        if let Some((_, cancel)) = state.running.take() {
            cancel.cancel();
        }
        state.done = None;
    }
}

/// Waits `delay` unless cancelled first; returns whether to go on.
fn wait(delay: Duration, cancel: &Cancel) -> bool {
    const STEP: Duration = Duration::from_millis(20);
    let end = Instant::now() + delay;
    while Instant::now() < end {
        if cancel.is_cancelled() {
            return false;
        }
        std::thread::sleep(STEP.min(end.saturating_duration_since(Instant::now())));
    }
    !cancel.is_cancelled()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One index and whether it can answer.
struct Engine {
    index: Arc<dyn ContentIndex>,
    availability: Mutex<AvailabilityCache>,
}

impl Engine {
    fn availability(&self) -> Availability {
        let mut cache = lock(&self.availability);
        if let Some((checked, availability)) = &cache.checked
            && checked.elapsed() < AVAILABILITY_TTL
        {
            return availability.clone();
        }
        let availability = self.index.availability();
        cache.checked = Some((Instant::now(), availability.clone()));
        availability
    }
}

/// The indexes and their availability, shared by every searcher.
struct Shared {
    engines: std::sync::RwLock<Vec<Arc<Engine>>>,
}

/// Why content search cannot answer when no index is asked.
const NO_INDEX: &str = "Content search is off. Turn on Spellbar's content index or the \
                        system's index in Settings › Files.";

impl Shared {
    fn engines(&self) -> Vec<Arc<Engine>> {
        self.engines
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Available when one of the indexes is.
    fn availability(&self) -> Availability {
        let mut reasons = Vec::new();
        for engine in self.engines() {
            match engine.availability() {
                Availability::Available => return Availability::Available,
                Availability::Unavailable(reason) => reasons.push(reason),
            }
        }
        if reasons.is_empty() {
            Availability::Unavailable(NO_INDEX.to_owned())
        } else {
            Availability::Unavailable(reasons.join(" "))
        }
    }

    /// Runs a lookup: asks every index that can answer, merges, filters, adds snippets.
    fn run(&self, request: &Request, cancel: &Cancel) -> Found {
        let engines = self.engines();
        let mut found = Vec::new();
        let mut answered = false;
        let mut reasons = Vec::new();
        let mut failure = None;
        for engine in &engines {
            if cancel.is_cancelled() {
                break;
            }
            if let Availability::Unavailable(reason) = engine.availability() {
                reasons.push(reason);
                continue;
            }
            match engine.index.search(&request.query, cancel) {
                Ok(matches) => {
                    answered = true;
                    found.extend(matches);
                }
                Err(error) => {
                    // Asked again next time: the index may have stopped.
                    lock(&engine.availability).checked = None;
                    log::warn!(
                        "content search with {} failed: {error}",
                        engine.index.name()
                    );
                    failure = Some(error.to_string());
                }
            }
        }
        if !answered {
            return match failure {
                Some(message) => Found::Failed(message),
                None if reasons.is_empty() => Found::Unavailable(NO_INDEX.to_owned()),
                None => Found::Unavailable(reasons.join(" ")),
            };
        }
        let mut seen = std::collections::HashSet::new();
        let mut matches: Vec<ContentMatch> = found
            .into_iter()
            .filter(|found| seen.insert(found.path.clone()) && request.accepts(found))
            .take(request.limit)
            .collect();
        for found in &mut matches {
            if cancel.is_cancelled() {
                break;
            }
            if found.snippet.is_none() {
                found.snippet = snippet::read(&found.path, &request.query);
            }
        }
        Found::Matches(matches)
    }
}

/// Content search: the index, root search's lookups and the file actions. Share it with an
/// `Arc`.
pub struct ContentSearch {
    shared: Arc<Shared>,
    files: Arc<FileSearch>,
    host: Arc<dyn ContentHost>,
    /// Look in contents for every root query, not only `content:` ones.
    in_root: AtomicBool,
    root: Arc<Searcher>,
}

impl std::fmt::Debug for ContentSearch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContentSearch")
            .field("indexes", &self.index_name())
            .field("in_root", &self.in_root)
            .finish_non_exhaustive()
    }
}

impl ContentSearch {
    /// Content search over `indexes`, asked in this order, with the file actions of `files`.
    pub fn new(
        indexes: Vec<Arc<dyn ContentIndex>>,
        files: Arc<FileSearch>,
        host: Arc<dyn ContentHost>,
    ) -> Arc<Self> {
        let shared = Arc::new(Shared {
            engines: std::sync::RwLock::new(Vec::new()),
        });
        let search = Arc::new(Self {
            root: Searcher::new(Arc::clone(&shared), ROOT_DELAY),
            shared,
            files,
            host,
            in_root: AtomicBool::new(false),
        });
        search.set_indexes(indexes);
        search
    }

    /// Asks `indexes` from now on, in this order.
    pub fn set_indexes(&self, indexes: Vec<Arc<dyn ContentIndex>>) {
        let engines = indexes
            .into_iter()
            .map(|index| {
                Arc::new(Engine {
                    index,
                    availability: Mutex::new(AvailabilityCache::default()),
                })
            })
            .collect();
        *self
            .shared
            .engines
            .write()
            .unwrap_or_else(PoisonError::into_inner) = engines;
        self.root.clear();
    }

    /// Looks in contents for every root query of three or more characters, or only for
    /// `content:` ones.
    pub fn set_in_root(&self, on: bool) {
        if self.in_root.swap(on, Ordering::Relaxed) != on {
            self.root.clear();
        }
    }

    /// Whether every root query looks in contents.
    pub fn in_root(&self) -> bool {
        self.in_root.load(Ordering::Relaxed)
    }

    /// The names of the indexes asked, for the user: "Spellbar's content index and
    /// LocalSearch".
    pub fn index_name(&self) -> String {
        let names: Vec<&str> = self
            .shared
            .engines()
            .iter()
            .map(|engine| engine.index.name())
            .collect();
        match names.as_slice() {
            [] => "no index".to_owned(),
            [one] => (*one).to_owned(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        }
    }

    /// Whether the index can answer. May block briefly the first time; call it off the UI
    /// thread.
    pub fn availability(&self) -> Availability {
        self.shared.availability()
    }

    /// A searcher of its own, for a view.
    pub(crate) fn searcher(&self) -> Arc<Searcher> {
        Searcher::new(Arc::clone(&self.shared), VIEW_DELAY)
    }

    pub(crate) fn files(&self) -> &Arc<FileSearch> {
        &self.files
    }

    /// Root search's item for a match. Its keyword is the query: the index matched it, so it
    /// is found like an item whose keyword the user typed, below files whose names match.
    fn item(&self, found: &ContentMatch, query: &str) -> Item {
        let key = found.path.to_string_lossy();
        let name = found.path.file_name().map_or_else(
            || key.clone().into_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let folder = found
            .path
            .parent()
            .map(|parent| display_folder(parent, self.files.home()))
            .unwrap_or_default();
        let subtitle = found
            .snippet
            .as_ref()
            .map_or(folder, |snippet| snippet.text.clone());
        let subtitle_ranges = found
            .snippet
            .as_ref()
            .map(|snippet| char_ranges(snippet).collect())
            .unwrap_or_default();
        let mut item = Item::new(ItemId::new(PROVIDER, &key), name)
            .with_kind(ItemKind::File)
            .with_icon(Icon::File {
                path: key.into_owned(),
            })
            .with_subtitle(subtitle)
            .with_keywords([query]);
        item.actions = actions(false, true, self.files.services());
        item.subtitle_ranges = subtitle_ranges;
        item
    }

    /// The root items for `query`, when its lookup finished; starts it otherwise.
    fn root_items(&self, query: &str, limit: usize, blended: bool) -> Vec<Item> {
        let Some(request) = Request::new(query, limit) else {
            return Vec::new();
        };
        let host = Arc::clone(&self.host);
        let Some(found) = self.root.lookup(&request, move || host.results_changed()) else {
            return Vec::new();
        };
        let Found::Matches(matches) = &*found else {
            return Vec::new();
        };
        // Files whose names match are already in the Files section.
        let by_name: Vec<PathBuf> = if blended {
            self.files
                .index()
                .search(&Query::with_operators(query), 24)
                .matches
                .into_iter()
                .map(|found| found.path)
                .collect()
        } else {
            Vec::new()
        };
        matches
            .iter()
            .filter(|found| !by_name.contains(&found.path))
            .map(|found| self.item(found, query))
            .collect()
    }
}

/// Whether `query` names contents with `content:`.
fn names_contents(query: &str) -> bool {
    let lower = query.to_ascii_lowercase();
    (lower.contains("content:") || lower.contains("contents:"))
        && !operators::parse(query).contents.is_empty()
}

impl Provider for ContentSearch {
    fn id(&self) -> &'static str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Files
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::new([])
    }

    fn min_score(&self) -> f64 {
        MIN_SCORE
    }

    fn min_query_chars(&self) -> usize {
        MIN_QUERY_CHARS
    }

    fn claim_query(&self, query: &str) -> Option<String> {
        names_contents(query).then(|| operators::parse(query).text())
    }

    fn query_items(&self, query: &str) -> Vec<Item> {
        if names_contents(query) {
            self.root_items(query, CLAIMED_LIMIT, false)
        } else if self.in_root() && !operators::parse(query).has_operators() {
            self.root_items(query, ROOT_LIMIT, true)
        } else {
            Vec::new()
        }
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let target = Target {
            path: PathBuf::from(item.id.key()),
            is_dir: false,
        };
        self.files.act(&target, action_id, context, Place::Root)
    }
}

/// The "Search File Contents" command, with the `fc` scope that opens it.
pub fn commands(service: &Arc<ContentSearch>) -> CommandsProvider {
    let open = Arc::clone(service);
    let command = Command::new(
        "search",
        "Search File Contents",
        move |_: &str, _: &ActionContext| {
            Ok(Outcome::Push(Box::new(SearchContentsView::new(
                Arc::clone(&open),
            ))))
        },
    )
    .with_subtitle("Find files by the words inside them")
    .with_icon(Icon::Glyph {
        name: "file-text".into(),
    })
    .with_keywords(&[
        "contents",
        "content",
        "text",
        "inside",
        "full text",
        "documents",
        "grep",
        "find",
    ])
    .with_action(spellbar_core::ActionSpec::new("open", "Open Command").with_shortcut("Enter"));
    CommandsProvider::new(COMMANDS, SectionKind::Commands, vec![command]).with_scope(
        ScopeSpec::new(
            "contents",
            "File Contents",
            &["fc"],
            ScopeTarget::Command(ItemId::new(COMMANDS, "search")),
        )
        .with_icon(Icon::Glyph {
            name: "file-text".into(),
        })
        .with_placeholder("Search file contents…"),
    )
}

/// A snippet's highlights as ranges of characters, as the bar marks them.
pub(crate) fn char_ranges(snippet: &Snippet) -> impl Iterator<Item = std::ops::Range<u32>> + '_ {
    let at = |byte: usize| {
        u32::try_from(
            snippet
                .text
                .get(..byte)
                .map_or(0, |text| text.chars().count()),
        )
        .unwrap_or(u32::MAX)
    };
    snippet
        .highlights
        .iter()
        .filter(|range| snippet.text.get((*range).clone()).is_some())
        .map(move |range| at(range.start)..at(range.end))
}

/// The folder of `path` for a subtitle.
pub(crate) fn folder_of(path: &Path, home: Option<&Path>) -> String {
    path.parent()
        .map(|parent| display_folder(parent, home))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
