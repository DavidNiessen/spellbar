//! Browser bookmarks, history and tabs (BROWSE-1), read from the browsers' own files on this
//! computer.
//!
//! Bookmarks of Chromium-based browsers (Chrome, Edge, Brave, Vivaldi, Arc, Chromium),
//! Firefox and Safari show up in root search and in "Search Bookmarks"; each opens in the
//! browser it came from. "Search Browser History" searches the pages visited recently.
//! History stays out of root search unless the settings ask for it
//! (`[browsers] history-in-root`). Databases are read from copies, since browsers lock them
//! while they run (see [`sqlite`]). "Search Browser Tabs" lists the open tabs where the
//! browsers let other apps ask for them: through Apple Events on macOS, with the user's
//! permission. Other systems have no such way, and the command is not offered there.

pub mod chromium;
pub mod firefox;
mod front_page;
pub mod locations;
pub mod safari;
mod sqlite;
pub mod tabs;
#[cfg(test)]
mod tests;
mod view;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use spellbar_core::protocol::{ActionSpec as Action, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Item, ItemId, ItemKind, Outcome, Provider,
    SectionKind, ViewNotifier,
};

pub use front_page::is_browser;
pub use locations::{Browser, Engine, Folders, Os, Profile};
pub use tabs::Tab;
pub use view::{BookmarksView, HistoryView, TabsView};

/// Provider ID of bookmarks and history in root search.
pub const PROVIDER: &str = "browsers";
/// Provider ID of the browser commands.
pub const COMMANDS: &str = "browser-commands";
/// Pages read from each profile's history.
const HISTORY_PER_PROFILE: u32 = 5_000;
/// Bookmarks and, if wanted, history are read again this often.
const RELOAD_EVERY: Duration = Duration::from_mins(5);
/// History found in root search for one query, at most.
const ROOT_HISTORY: usize = 8;
/// Open lists refreshed when history arrives; older ones are forgotten.
const MAX_NOTIFIERS: usize = 8;

/// A bookmark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    /// Its title.
    pub title: String,
    /// Its URL.
    pub url: String,
    /// The folders it is in, outermost first, joined with " › ".
    pub folder: String,
    /// When it was added, in milliseconds since the Unix epoch; 0 when unknown.
    pub added_ms: i64,
}

/// A page in the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visit {
    /// Its URL.
    pub url: String,
    /// Its title when last visited.
    pub title: String,
    /// How often it was visited.
    pub visits: u32,
    /// When it was last visited, in milliseconds since the Unix epoch.
    pub last_visit_ms: i64,
}

/// Something read from a browser profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found<T> {
    /// The browser.
    pub browser: Browser,
    /// The profile's name, empty when the browser has only one.
    pub profile: String,
    /// What was read.
    pub entry: T,
}

/// How a browser looks in the lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserApp {
    /// The installed browser's name.
    pub name: String,
    /// Its icon.
    pub icon: Icon,
}

/// What browser commands need from the app.
pub trait BrowserHost: Send + Sync {
    /// The installed application of `browser`, if there is one.
    fn app(&self, browser: Browser) -> Option<BrowserApp>;
    /// Opens `url` in `browser`, else in the default browser.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn open(&self, browser: Option<Browser>, url: &str) -> Result<(), String>;
    /// Whether this system lets Spellbar ask browsers for their open tabs.
    fn can_list_tabs(&self) -> bool;
    /// The open tabs of the browsers that run.
    ///
    /// # Errors
    ///
    /// When the browsers cannot be asked, as a message for the user.
    fn tabs(&self) -> Result<Vec<Tab>, String>;
    /// Brings a tab to the front.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn focus_tab(&self, tab: &Tab) -> Result<(), String>;
}

/// What the settings say about browsers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrowserPreferences {
    /// Bookmarks show up in root search.
    pub bookmarks_in_root: bool,
    /// Visited pages show up in root search.
    pub history_in_root: bool,
}

impl Default for BrowserPreferences {
    fn default() -> Self {
        Self {
            bookmarks_in_root: true,
            history_in_root: false,
        }
    }
}

/// Where the browsers' data was found, for the settings window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The browser.
    pub browser: Browser,
    /// The profile, empty when the browser has only one.
    pub profile: String,
    /// Bookmarks read from it.
    pub bookmarks: usize,
    /// Why it could not be read, if it could not.
    pub problem: Option<String>,
}

#[derive(Default)]
struct State {
    preferences: BrowserPreferences,
    bookmarks: Arc<Vec<Found<Bookmark>>>,
    /// Root search's items for `bookmarks`, or none when they are not wanted there.
    items: Arc<[Item]>,
    history: Option<Arc<Vec<Found<Visit>>>>,
    history_read_at: Option<Instant>,
    sources: Vec<Source>,
}

/// Bookmarks, history and tabs of the browsers on this computer.
pub struct Browsers {
    host: Arc<dyn BrowserHost>,
    os: Os,
    folders: Folders,
    state: Mutex<State>,
    notifiers: Mutex<Vec<ViewNotifier>>,
}

impl std::fmt::Debug for Browsers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browsers").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Browsers {
    /// The browsers whose profiles are in `folders` on `os`. Nothing is read until
    /// [`reload`](Self::reload) or [`start`](Self::start).
    pub fn new(host: Arc<dyn BrowserHost>, os: Os, folders: Folders) -> Arc<Self> {
        Arc::new(Self {
            host,
            os,
            folders,
            state: Mutex::new(State::default()),
            notifiers: Mutex::new(Vec::new()),
        })
    }

    /// Reads the bookmarks now and every few minutes on a thread of its own, which ends when
    /// the browsers are dropped; history too while root search wants it.
    pub fn start(self: &Arc<Self>) {
        let weak: Weak<Self> = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("browsers".into())
            .spawn(move || {
                loop {
                    let Some(browsers) = weak.upgrade() else {
                        return;
                    };
                    browsers.reload();
                    if browsers.preferences().history_in_root {
                        browsers.read_history();
                    }
                    drop(browsers);
                    std::thread::sleep(RELOAD_EVERY);
                }
            });
        if let Err(error) = spawned {
            log::warn!("browser bookmarks are unavailable: {error}");
        }
    }

    /// Applies the settings.
    pub fn set_preferences(self: &Arc<Self>, preferences: BrowserPreferences) {
        let read_history = {
            let mut state = lock(&self.state);
            if state.preferences == preferences {
                return;
            }
            state.preferences = preferences;
            state.items = if preferences.bookmarks_in_root {
                self.items(&state.bookmarks)
            } else {
                Arc::from(Vec::new())
            };
            if !preferences.history_in_root {
                state.history = None;
            }
            preferences.history_in_root && state.history.is_none()
        };
        if read_history {
            let browsers = Arc::clone(self);
            let spawned = std::thread::Builder::new()
                .name("browser-history".into())
                .spawn(move || browsers.read_history());
            if let Err(error) = spawned {
                log::warn!("could not read browser history: {error}");
            }
        }
    }

    /// The settings in force.
    pub fn preferences(&self) -> BrowserPreferences {
        lock(&self.state).preferences
    }

    /// The profiles with data on this computer.
    pub fn profiles(&self) -> Vec<Profile> {
        locations::profiles(self.os, &self.folders)
    }

    /// Reads every profile's bookmarks. Blocking: call it off the UI thread.
    pub fn reload(&self) {
        let profiles = self.profiles();
        let several = several_profiles(&profiles);
        let mut found = Vec::new();
        let mut sources = Vec::new();
        for profile in &profiles {
            let read = match profile.browser.engine() {
                Engine::Chromium => std::fs::read_to_string(profile.dir.join("Bookmarks"))
                    .map(|text| chromium::bookmarks(&text))
                    // A profile without bookmarks has no file.
                    .or_else(|error| match error.kind() {
                        std::io::ErrorKind::NotFound => Ok(Vec::new()),
                        _ => Err(error.to_string()),
                    }),
                Engine::Firefox => firefox::bookmarks(&profile.dir),
                Engine::Safari => safari::bookmarks(&profile.dir.join("Bookmarks.plist")),
            };
            let label = profile_label(profile, &several);
            match read {
                Ok(bookmarks) => {
                    sources.push(Source {
                        browser: profile.browser,
                        profile: label.clone(),
                        bookmarks: bookmarks.len(),
                        problem: None,
                    });
                    found.extend(bookmarks.into_iter().map(|entry| Found {
                        browser: profile.browser,
                        profile: label.clone(),
                        entry,
                    }));
                }
                Err(error) => {
                    log::debug!(
                        "could not read the bookmarks of {} {}: {error}",
                        profile.browser.name(),
                        profile.name
                    );
                    sources.push(Source {
                        browser: profile.browser,
                        profile: label,
                        bookmarks: 0,
                        problem: Some(problem_text(profile.browser, &error)),
                    });
                }
            }
        }
        let bookmarks = Arc::new(found);
        let mut state = lock(&self.state);
        if state.preferences.bookmarks_in_root {
            state.items = self.items(&bookmarks);
        }
        state.bookmarks = bookmarks;
        state.sources = sources;
    }

    /// Reads every profile's recent history. Blocking: call it off the UI thread.
    pub fn read_history(&self) -> Arc<Vec<Found<Visit>>> {
        let profiles = self.profiles();
        let several = several_profiles(&profiles);
        let mut visits = Vec::new();
        for profile in &profiles {
            let read = match profile.browser.engine() {
                Engine::Chromium => chromium::history(&profile.dir, HISTORY_PER_PROFILE),
                Engine::Firefox => firefox::history(&profile.dir, HISTORY_PER_PROFILE),
                Engine::Safari => safari::history(&profile.dir, HISTORY_PER_PROFILE),
            };
            match read {
                Ok(read) => {
                    let label = profile_label(profile, &several);
                    visits.extend(read.into_iter().map(|entry| Found {
                        browser: profile.browser,
                        profile: label.clone(),
                        entry,
                    }));
                }
                Err(error) => log::debug!(
                    "could not read the history of {} {}: {error}",
                    profile.browser.name(),
                    profile.name
                ),
            }
        }
        visits.sort_by_key(|found| std::cmp::Reverse(found.entry.last_visit_ms));
        let history = Arc::new(visits);
        {
            let mut state = lock(&self.state);
            state.history = Some(Arc::clone(&history));
            state.history_read_at = Some(Instant::now());
        }
        for notifier in lock(&self.notifiers).iter() {
            notifier.notify();
        }
        history
    }

    /// The history read last, if it is recent enough.
    pub(crate) fn recent_history(&self) -> Option<Arc<Vec<Found<Visit>>>> {
        let state = lock(&self.state);
        let fresh = state
            .history_read_at
            .is_some_and(|at| at.elapsed() < RELOAD_EVERY);
        fresh.then(|| state.history.clone()).flatten()
    }

    /// The bookmarks read last.
    pub fn bookmarks(&self) -> Arc<Vec<Found<Bookmark>>> {
        Arc::clone(&lock(&self.state).bookmarks)
    }

    /// Where bookmarks were found, and where they could not be read.
    pub fn sources(&self) -> Vec<Source> {
        lock(&self.state).sources.clone()
    }

    pub(crate) fn host(&self) -> &dyn BrowserHost {
        self.host.as_ref()
    }

    pub(crate) fn attach(&self, notifier: ViewNotifier) {
        let mut notifiers = lock(&self.notifiers);
        notifiers.push(notifier);
        let excess = notifiers.len().saturating_sub(MAX_NOTIFIERS);
        notifiers.drain(..excess);
    }

    /// Root search items for `bookmarks`, each URL once: from the first browser in
    /// [`Browser::ALL`] that has it.
    fn items(&self, bookmarks: &[Found<Bookmark>]) -> Arc<[Item]> {
        let mut ordered: Vec<&Found<Bookmark>> = bookmarks.iter().collect();
        ordered.sort_by_key(|found| {
            Browser::ALL
                .iter()
                .position(|browser| *browser == found.browser)
        });
        let mut seen = HashSet::new();
        let apps: Vec<(Browser, Option<BrowserApp>)> = Browser::ALL
            .iter()
            .map(|browser| (*browser, self.host.app(*browser)))
            .collect();
        ordered
            .into_iter()
            .filter(|found| seen.insert(found.entry.url.as_str()))
            .map(|found| {
                let app = apps
                    .iter()
                    .find(|(browser, _)| *browser == found.browser)
                    .and_then(|(_, app)| app.as_ref());
                bookmark_item(found, app)
            })
            .collect()
    }
}

/// Browsers that have more than one profile, whose entries name the profile.
fn several_profiles(profiles: &[Profile]) -> HashSet<Browser> {
    let mut seen = HashSet::new();
    profiles
        .iter()
        .filter(|profile| !seen.insert(profile.browser))
        .map(|profile| profile.browser)
        .collect()
}

fn profile_label(profile: &Profile, several: &HashSet<Browser>) -> String {
    if several.contains(&profile.browser) {
        profile.name.clone()
    } else {
        String::new()
    }
}

/// What the user can do about a profile that could not be read.
fn problem_text(browser: Browser, error: &str) -> String {
    if browser == Browser::Safari && (error.contains("permitted") || error.contains("denied")) {
        "Spellbar needs Full Disk Access to read Safari's bookmarks and history.".into()
    } else {
        error.to_owned()
    }
}

/// `example.com`, the part of a URL people recognise.
pub(crate) fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    host.strip_prefix("www.").unwrap_or(host)
}

/// "Firefox" or "Firefox · Work".
pub(crate) fn source_label(browser: Browser, profile: &str) -> String {
    if profile.is_empty() {
        browser.name().to_owned()
    } else {
        format!("{} · {profile}", browser.name())
    }
}

const OPEN: &str = "open";
const OPEN_DEFAULT: &str = "open-default";
const COPY_URL: &str = "copy-url";
const COPY_MARKDOWN: &str = "copy-markdown";

/// The actions of a bookmark or page from `browser`.
pub(crate) fn link_actions(browser: Browser, app: Option<&BrowserApp>) -> Vec<Action> {
    let name = app.map_or(browser.name(), |app| app.name.as_str());
    vec![
        Action::new(OPEN, format!("Open in {name}")).with_shortcut("Enter"),
        Action::new(OPEN_DEFAULT, "Open in Default Browser").with_shortcut("mod+Enter"),
        Action::new(COPY_URL, "Copy URL").with_shortcut("mod+shift+c"),
        Action::new(COPY_MARKDOWN, "Copy as Markdown Link").with_shortcut("mod+shift+m"),
    ]
}

/// Runs a link action on `url` from `browser`.
pub(crate) fn perform_link(
    host: &dyn BrowserHost,
    browser: Browser,
    url: &str,
    title: &str,
    action_id: &str,
) -> Result<Outcome, ActionError> {
    match action_id {
        OPEN | OPEN_DEFAULT => {
            let target = (action_id == OPEN).then_some(browser);
            host.open(target, url).map_err(ActionError::Failed)?;
            Ok(ActionOutcome::Close.into())
        }
        COPY_URL => Ok(ActionOutcome::CopyText { text: url.into() }.into()),
        COPY_MARKDOWN => Ok(ActionOutcome::CopyText {
            text: format!(
                "[{}]({url})",
                if title.is_empty() { url } else { title }.replace(['[', ']'], "")
            ),
        }
        .into()),
        other => Err(ActionError::Unsupported {
            item: url.into(),
            action: other.into(),
        }),
    }
}

fn icon(app: Option<&BrowserApp>) -> Icon {
    app.map_or_else(
        || Icon::Glyph {
            name: "bookmark".into(),
        },
        |app| app.icon.clone(),
    )
}

fn bookmark_item(found: &Found<Bookmark>, app: Option<&BrowserApp>) -> Item {
    let bookmark = &found.entry;
    let title = if bookmark.title.is_empty() {
        bookmark.url.clone()
    } else {
        bookmark.title.clone()
    };
    let mut subtitle = host_of(&bookmark.url).to_owned();
    if !bookmark.folder.is_empty() {
        subtitle = format!("{subtitle} · {}", bookmark.folder);
    }
    let mut item = Item::new(
        ItemId::from(format!(
            "{PROVIDER}:b:{}:{}",
            found.browser.key(),
            bookmark.url
        )),
        title.clone(),
    )
    .with_subtitle(subtitle)
    .with_kind(ItemKind::Bookmark)
    .with_icon(icon(app))
    .with_keywords(vec![bookmark.url.clone(), bookmark.folder.clone()]);
    for action in link_actions(found.browser, app) {
        item = item.with_action(action);
    }
    item.payload = Some(payload(found.browser, &bookmark.url, &title).into());
    item
}

fn visit_item(found: &Found<Visit>, app: Option<&BrowserApp>) -> Item {
    let visit = &found.entry;
    let title = if visit.title.is_empty() {
        visit.url.clone()
    } else {
        visit.title.clone()
    };
    let mut item = Item::new(
        ItemId::from(format!(
            "{PROVIDER}:h:{}:{}",
            found.browser.key(),
            visit.url
        )),
        title.clone(),
    )
    .with_subtitle(format!(
        "{} · History in {}",
        host_of(&visit.url),
        found.browser.name()
    ))
    // The subtitle says it is history; the row's kind label would call it a bookmark.
    .with_kind(ItemKind::Other)
    .with_icon(icon(app))
    .with_keywords(vec![visit.url.clone()]);
    for action in link_actions(found.browser, app) {
        item = item.with_action(action);
    }
    item.payload = Some(payload(found.browser, &visit.url, &title).into());
    item
}

/// What a root search item carries: browser key, URL and title, one per line.
fn payload(browser: Browser, url: &str, title: &str) -> String {
    format!("{}\n{url}\n{title}", browser.key())
}

fn read_payload(payload: &str) -> Option<(Browser, &str, &str)> {
    let mut lines = payload.splitn(3, '\n');
    let browser = Browser::from_key(lines.next()?)?;
    Some((browser, lines.next()?, lines.next().unwrap_or("")))
}

/// Bookmarks, and history if the settings want it, in root search.
#[derive(Debug)]
pub struct BrowsersProvider {
    browsers: Arc<Browsers>,
}

impl BrowsersProvider {
    /// Root search over `browsers`.
    pub fn new(browsers: &Arc<Browsers>) -> Self {
        Self {
            browsers: Arc::clone(browsers),
        }
    }
}

impl Provider for BrowsersProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Bookmarks
    }

    fn scopes(&self) -> Vec<spellbar_core::ScopeSpec> {
        vec![
            spellbar_core::ScopeSpec::new(
                "bookmarks",
                "Bookmarks",
                &["b"],
                spellbar_core::ScopeTarget::provider(PROVIDER),
            )
            .with_icon(Icon::Glyph {
                name: "bookmark".into(),
            })
            .with_placeholder("Search bookmarks…"),
        ]
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&lock(&self.browsers.state).items)
    }

    // Bookmarks are many and their titles long: one good match, not a letter.
    fn min_score(&self) -> f64 {
        0.3
    }

    fn min_query_chars(&self) -> usize {
        2
    }

    fn query_items(&self, query: &str) -> Vec<Item> {
        let history = {
            let state = lock(&self.browsers.state);
            if !state.preferences.history_in_root {
                return Vec::new();
            }
            let Some(history) = state.history.clone() else {
                return Vec::new();
            };
            history
        };
        let needle = query.to_lowercase();
        let mut seen = HashSet::new();
        history
            .iter()
            .filter(|found| {
                found.entry.title.to_lowercase().contains(&needle)
                    || found.entry.url.to_lowercase().contains(&needle)
            })
            .filter(|found| seen.insert(found.entry.url.as_str()))
            .take(ROOT_HISTORY)
            .map(|found| visit_item(found, self.browsers.host.app(found.browser).as_ref()))
            .collect()
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let (browser, url, title) = item
            .payload
            .as_deref()
            .and_then(read_payload)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        perform_link(self.browsers.host(), browser, url, title, action_id)
    }
}

/// "Search Bookmarks", "Search Browser History" and, where tabs can be listed, "Search
/// Browser Tabs".
pub fn commands(browsers: &Arc<Browsers>) -> CommandsProvider {
    let glyph = |name: &str| Icon::Glyph { name: name.into() };
    let bookmarks = {
        let browsers = Arc::clone(browsers);
        Command::new(
            "bookmarks",
            "Search Bookmarks",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(BookmarksView::new(Arc::clone(
                    &browsers,
                )))))
            },
        )
        .with_subtitle("Bookmarks of your browsers")
        .with_icon(glyph("bookmark"))
        .with_keywords(&[
            "browser",
            "favorites",
            "links",
            "chrome",
            "firefox",
            "safari",
        ])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
    };
    let history = {
        let browsers = Arc::clone(browsers);
        Command::new(
            "history",
            "Search Browser History",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(HistoryView::new(Arc::clone(
                    &browsers,
                )))))
            },
        )
        .with_subtitle("Pages you visited recently")
        .with_icon(glyph("history"))
        .with_keywords(&["browser", "visited", "web", "pages", "chrome", "firefox"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
    };
    let mut commands = vec![bookmarks, history];
    if browsers.host.can_list_tabs() {
        let browsers = Arc::clone(browsers);
        commands.push(
            Command::new(
                "tabs",
                "Search Browser Tabs",
                move |_: &str, _: &ActionContext| {
                    Ok(Outcome::Push(Box::new(TabsView::new(Arc::clone(
                        &browsers,
                    )))))
                },
            )
            .with_subtitle("Switch to an open tab")
            .with_icon(glyph("panels"))
            .with_keywords(&["browser", "tab", "switch", "open tabs", "safari", "chrome"])
            .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
        );
    }
    CommandsProvider::new(COMMANDS, SectionKind::Commands, commands)
}
