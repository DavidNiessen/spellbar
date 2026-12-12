//! The bookmark, history and tab lists.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, DropdownOption, EmptyView, Icon, ListItem, ListSection,
    ListView, SearchBar, SearchDropdown, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, ViewController, ViewNotifier,
};

use super::{
    Bookmark, Browser, BrowserApp, Browsers, Found, Tab, Visit, host_of, link_actions, lock,
    perform_link, source_label,
};
use crate::format::{now_ms, relative_time};

/// Most history rows shown at once; searching finds the others.
const MAX_HISTORY_ROWS: usize = 200;
/// The dropdown value for every browser.
const ALL: &str = "all";

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

/// The installed apps of the browsers, looked up once per rendering.
fn apps(browsers: &Browsers) -> Vec<(Browser, Option<BrowserApp>)> {
    Browser::ALL
        .iter()
        .map(|browser| (*browser, browsers.host().app(*browser)))
        .collect()
}

fn app_of(apps: &[(Browser, Option<BrowserApp>)], browser: Browser) -> Option<&BrowserApp> {
    apps.iter()
        .find(|(each, _)| *each == browser)
        .and_then(|(_, app)| app.as_ref())
}

fn icon_of(apps: &[(Browser, Option<BrowserApp>)], browser: Browser, fallback: &str) -> Icon {
    app_of(apps, browser).map_or_else(|| glyph(fallback), |app| app.icon.clone())
}

fn browser_dropdown(present: &[Browser], value: Option<Browser>) -> SearchDropdown {
    SearchDropdown {
        tooltip: "Browser".into(),
        options: std::iter::once(DropdownOption::new(ALL, "All Browsers"))
            .chain(
                present
                    .iter()
                    .map(|browser| DropdownOption::new(browser.key(), browser.name())),
            )
            .collect(),
        value: value.map_or(ALL, Browser::key).into(),
    }
}

/// "Search Bookmarks": every bookmark, by browser and profile.
#[derive(Debug)]
pub struct BookmarksView {
    browsers: Arc<Browsers>,
    only: Option<Browser>,
    /// The bookmarks as rendered last, by row ID.
    shown: Arc<Vec<Found<Bookmark>>>,
}

impl BookmarksView {
    /// The bookmarks `browsers` read last; they are read again in the background.
    pub fn new(browsers: Arc<Browsers>) -> Self {
        let shown = browsers.bookmarks();
        Self {
            browsers,
            only: None,
            shown,
        }
    }
}

impl ViewController for BookmarksView {
    fn title(&self) -> String {
        "Bookmarks".into()
    }

    fn render(&mut self, _query: &str) -> View {
        self.shown = self.browsers.bookmarks();
        let apps = apps(&self.browsers);
        let mut present: Vec<Browser> = self.shown.iter().map(|found| found.browser).collect();
        present.sort();
        present.dedup();
        let mut sections: BTreeMap<(usize, String), Vec<ListItem>> = BTreeMap::new();
        for (at, found) in self.shown.iter().enumerate() {
            if self.only.is_some_and(|only| only != found.browser) {
                continue;
            }
            let bookmark = &found.entry;
            let title = if bookmark.title.is_empty() {
                bookmark.url.clone()
            } else {
                bookmark.title.clone()
            };
            let mut item = ListItem::new(at.to_string(), title)
                .with_subtitle(host_of(&bookmark.url))
                .with_icon(icon_of(&apps, found.browser, "bookmark"))
                .with_keywords([bookmark.url.clone(), bookmark.folder.clone()]);
            if !bookmark.folder.is_empty() {
                item = item.with_accessory(Accessory::Text {
                    text: bookmark.folder.clone(),
                });
            }
            for action in link_actions(found.browser, app_of(&apps, found.browser)) {
                item = item.with_action(action);
            }
            let order = Browser::ALL
                .iter()
                .position(|browser| *browser == found.browser)
                .unwrap_or(usize::MAX);
            sections
                .entry((order, source_label(found.browser, &found.profile)))
                .or_default()
                .push(item);
        }
        let empty = if self.shown.is_empty() {
            EmptyView {
                title: "No Bookmarks".into(),
                description: Some(
                    "Spellbar reads the bookmarks of Chrome, Edge, Brave, Vivaldi, Arc, Chromium, Firefox and Safari on this computer."
                        .into(),
                ),
                icon: glyph("bookmark"),
            }
        } else {
            EmptyView {
                title: "No Matching Bookmarks".into(),
                description: Some("Try other words, or every browser.".into()),
                icon: glyph("bookmark"),
            }
        };
        ListView {
            search: SearchBar {
                placeholder: Some("Search bookmarks…".into()),
                filtering: true,
                dropdown: (present.len() > 1).then(|| browser_dropdown(&present, self.only)),
            },
            sections: sections
                .into_iter()
                .map(|((_, title), items)| ListSection {
                    title: Some(title),
                    items,
                })
                .collect(),
            empty: Some(empty),
            show_detail: false,
            loading: false,
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let found = item_id
            .parse::<usize>()
            .ok()
            .and_then(|at| self.shown.get(at))
            .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
        perform_link(
            self.browsers.host(),
            found.browser,
            &found.entry.url,
            &found.entry.title,
            action_id,
        )
    }

    fn set_dropdown(&mut self, value: &str) {
        self.only = Browser::from_key(value);
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        // Bookmarks change while Spellbar runs; read them again, then show the new ones.
        let browsers = Arc::clone(&self.browsers);
        let spawned = std::thread::Builder::new()
            .name("bookmarks".into())
            .spawn(move || {
                browsers.reload();
                notifier.notify();
            });
        if let Err(error) = spawned {
            log::warn!("could not read the bookmarks again: {error}");
        }
    }
}

/// "Search Browser History": the pages visited recently, newest first.
#[derive(Debug)]
pub struct HistoryView {
    browsers: Arc<Browsers>,
    history: Option<Arc<Vec<Found<Visit>>>>,
    only: Option<Browser>,
    /// The rows rendered last, by row ID.
    shown: Vec<usize>,
}

impl HistoryView {
    /// The history of `browsers`, read when the list opens unless it was just read.
    pub fn new(browsers: Arc<Browsers>) -> Self {
        let history = browsers.recent_history();
        Self {
            browsers,
            history,
            only: None,
            shown: Vec::new(),
        }
    }
}

impl ViewController for HistoryView {
    fn title(&self) -> String {
        "Browser History".into()
    }

    fn render(&mut self, query: &str) -> View {
        if self.history.is_none() {
            self.history = self.browsers.recent_history();
        }
        let Some(history) = self.history.clone() else {
            return ListView {
                search: SearchBar {
                    placeholder: Some("Search history…".into()),
                    filtering: false,
                    dropdown: None,
                },
                sections: Vec::new(),
                empty: None,
                show_detail: false,
                loading: true,
                selected: None,
                pagination: None,
            }
            .into();
        };
        let apps = apps(&self.browsers);
        let needle = query.trim().to_lowercase();
        let now = now_ms();
        self.shown = history
            .iter()
            .enumerate()
            .filter(|(_, found)| self.only.is_none_or(|only| only == found.browser))
            .filter(|(_, found)| {
                needle.is_empty()
                    || found.entry.title.to_lowercase().contains(&needle)
                    || found.entry.url.to_lowercase().contains(&needle)
            })
            .map(|(at, _)| at)
            .take(MAX_HISTORY_ROWS)
            .collect();
        let items = self
            .shown
            .iter()
            .map(|&at| {
                let found = &history[at];
                let visit = &found.entry;
                let title = if visit.title.is_empty() {
                    visit.url.clone()
                } else {
                    visit.title.clone()
                };
                let mut item = ListItem::new(at.to_string(), title)
                    .with_subtitle(host_of(&visit.url))
                    .with_icon(icon_of(&apps, found.browser, "history"))
                    .with_accessory(Accessory::Text {
                        text: relative_time(visit.last_visit_ms, now),
                    });
                for action in link_actions(found.browser, app_of(&apps, found.browser)) {
                    item = item.with_action(action);
                }
                item
            })
            .collect::<Vec<_>>();
        let mut present: Vec<Browser> = history.iter().map(|found| found.browser).collect();
        present.sort();
        present.dedup();
        ListView {
            search: SearchBar {
                placeholder: Some("Search history…".into()),
                filtering: false,
                dropdown: (present.len() > 1).then(|| browser_dropdown(&present, self.only)),
            },
            sections: if items.is_empty() {
                Vec::new()
            } else {
                vec![ListSection { title: None, items }]
            },
            empty: Some(EmptyView {
                title: if history.is_empty() {
                    "No History".into()
                } else {
                    "No Matching Pages".into()
                },
                description: Some(
                    "History is read from the browsers on this computer and stays on it.".into(),
                ),
                icon: glyph("history"),
            }),
            show_detail: false,
            loading: false,
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let found = item_id
            .parse::<usize>()
            .ok()
            .and_then(|at| self.history.as_ref()?.get(at))
            .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
        perform_link(
            self.browsers.host(),
            found.browser,
            &found.entry.url,
            &found.entry.title,
            action_id,
        )
    }

    fn set_dropdown(&mut self, value: &str) {
        self.only = Browser::from_key(value);
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.browsers.attach(notifier);
        if self.history.is_some() {
            return;
        }
        let browsers = Arc::clone(&self.browsers);
        let spawned = std::thread::Builder::new()
            .name("browser-history".into())
            .spawn(move || {
                browsers.read_history();
            });
        if let Err(error) = spawned {
            log::warn!("could not read browser history: {error}");
        }
    }
}

const SWITCH: &str = "switch";
const COPY_URL: &str = "copy-url";

/// What asking the browsers for tabs gave.
type TabsAnswer = Option<Result<Vec<Tab>, String>>;

/// "Search Browser Tabs": the open tabs of the browsers that run.
#[derive(Debug)]
pub struct TabsView {
    browsers: Arc<Browsers>,
    tabs: Arc<Mutex<TabsAnswer>>,
}

impl TabsView {
    /// The tabs of `browsers`, asked for when the list opens.
    pub fn new(browsers: Arc<Browsers>) -> Self {
        Self {
            browsers,
            tabs: Arc::new(Mutex::new(None)),
        }
    }
}

impl ViewController for TabsView {
    fn title(&self) -> String {
        "Browser Tabs".into()
    }

    fn render(&mut self, _query: &str) -> View {
        let answer = lock(&self.tabs).clone();
        let apps = apps(&self.browsers);
        let (items, empty) = match &answer {
            None => (Vec::new(), None),
            Some(Err(message)) => (
                Vec::new(),
                Some(EmptyView {
                    title: "Could Not List Tabs".into(),
                    description: Some(message.clone()),
                    icon: glyph("warning"),
                }),
            ),
            Some(Ok(tabs)) => (
                tabs.iter()
                    .enumerate()
                    .map(|(at, tab)| {
                        ListItem::new(
                            at.to_string(),
                            if tab.title.is_empty() {
                                tab.url.clone()
                            } else {
                                tab.title.clone()
                            },
                        )
                        .with_subtitle(host_of(&tab.url))
                        .with_icon(icon_of(&apps, tab.browser, "panels"))
                        .with_keywords([tab.url.clone()])
                        .with_accessory(Accessory::Tag {
                            text: tab.browser.name().into(),
                        })
                        .with_action(Action::new(SWITCH, "Switch to Tab").with_shortcut("Enter"))
                        .with_action(
                            Action::new(COPY_URL, "Copy URL").with_shortcut("mod+shift+c"),
                        )
                    })
                    .collect(),
                Some(EmptyView {
                    title: "No Open Tabs".into(),
                    description: Some(
                        "Tabs of Safari, Chrome, Edge, Brave, Arc and Vivaldi show up while they run."
                            .into(),
                    ),
                    icon: glyph("panels"),
                }),
            ),
        };
        ListView {
            search: SearchBar {
                placeholder: Some("Search tabs…".into()),
                filtering: true,
                dropdown: None,
            },
            sections: if items.is_empty() {
                Vec::new()
            } else {
                vec![ListSection { title: None, items }]
            },
            empty,
            show_detail: false,
            loading: answer.is_none(),
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let tab = {
            let answer = lock(&self.tabs);
            item_id
                .parse::<usize>()
                .ok()
                .and_then(|at| answer.as_ref()?.as_ref().ok()?.get(at).cloned())
                .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?
        };
        match action_id {
            SWITCH => {
                self.browsers
                    .host()
                    .focus_tab(&tab)
                    .map_err(ActionError::Failed)?;
                Ok(ActionOutcome::Close.into())
            }
            COPY_URL => Ok(ActionOutcome::CopyText { text: tab.url }.into()),
            other => Err(ActionError::Unsupported {
                item: item_id.into(),
                action: other.into(),
            }),
        }
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        let browsers = Arc::clone(&self.browsers);
        let tabs = Arc::clone(&self.tabs);
        let spawned = std::thread::Builder::new()
            .name("browser-tabs".into())
            .spawn(move || {
                let answer = browsers.host().tabs();
                *lock(&tabs) = Some(answer);
                notifier.notify();
            });
        if let Err(error) = spawned {
            *lock(&self.tabs) = Some(Err(error.to_string()));
        }
    }
}
