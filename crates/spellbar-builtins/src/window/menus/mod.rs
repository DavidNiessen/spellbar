//! Searching the menu items of the app in front (MENU-1).
//!
//! "Search Menu Items" lists every item of the menu bar of the window that was in front when
//! the bar opened, with its path (`File › Export › PDF`), its shortcut, and whether it is
//! disabled or checked. Choosing one hides the bar, gives the focus back to that window and
//! chooses the item there. How menus are read on each system, and what cannot be read, is in
//! [`spellbar_platform::menus`].
//!
//! Reading a menu bar can take a moment (on macOS every attribute is a message to the app),
//! so menus are kept per application ([`CACHE_TTL`]): the view shows the kept items at once
//! and reads them again in the background, and an application that restarted (another
//! process) is read anew. With [`MenuSearch::set_in_root`] the kept items of the app in front
//! also show in root search; they are read when the bar opens.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use spellbar_core::protocol::{
    Accessory, ActionSpec, EmptyView, Icon, ListItem, ListSection, ListView, SearchBar, View,
};
use spellbar_core::providers::Command;
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Item, ItemKind, Outcome, Provider, SectionKind,
    ViewController, ViewNotifier,
};
use spellbar_platform::menus::{self as platform, MenuItem};
use spellbar_platform::window::WindowId;
use spellbar_platform::{Error as PlatformError, Permission};

use super::{AppLook, FOCUS_RETURN_DELAY, WindowManager, spawn};

/// Provider ID of menu items in root search.
pub const PROVIDER: &str = "menu-items";
/// How long the menus of an application are kept.
pub const CACHE_TTL: Duration = Duration::from_mins(10);
/// How old kept menus may be before opening the bar reads them again for root search.
pub const PREFETCH_AFTER: Duration = Duration::from_secs(20);
/// The most menu items root search gets for one query.
const ROOT_CANDIDATES: usize = 24;
/// How long the app gets to take the focus back before an item is chosen.
const ACTIVATE_DELAY: Duration = Duration::from_millis(80);

const CHOOSE: &str = "choose";
const COPY_PATH: &str = "copy-path";
const RELOAD: &str = "reload";
const ALLOW: &str = "allow";

/// What menu search needs from the operating system. [`SystemMenus`] is the real one.
pub trait MenuSystem: Send + Sync {
    /// See [`platform::menu_items`].
    fn menu_items(&self, window: WindowId) -> spellbar_platform::Result<Vec<MenuItem>>;
    /// See [`platform::press`].
    fn press(&self, window: WindowId, id: &str) -> spellbar_platform::Result<()>;
    /// Asks for the Accessibility permission and opens the system settings where it is
    /// granted.
    fn ask_permission(&self) {}
}

/// The operating system's menus, through [`spellbar_platform::menus`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemMenus;

impl MenuSystem for SystemMenus {
    fn menu_items(&self, window: WindowId) -> spellbar_platform::Result<Vec<MenuItem>> {
        platform::menu_items(window)
    }

    fn press(&self, window: WindowId, id: &str) -> spellbar_platform::Result<()> {
        platform::press(window, id)
    }

    fn ask_permission(&self) {
        let permission = Permission::Accessibility;
        if !spellbar_platform::permissions::request(permission)
            && let Some(url) = spellbar_platform::permissions::settings_url(permission)
            && let Err(error) = spellbar_platform::shell::open_url(url)
        {
            log::warn!("could not open the Accessibility settings: {error}");
        }
    }
}

/// Why menus could not be read, kept with the menus.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ReadError {
    /// macOS: Spellbar lacks the Accessibility permission.
    Permission,
    /// The system cannot read menus; why.
    Unsupported(String),
    /// The window closed.
    WindowGone,
    /// Anything else, for the user.
    Other(String),
}

impl From<PlatformError> for ReadError {
    fn from(error: PlatformError) -> Self {
        match error {
            PlatformError::PermissionDenied(Permission::Accessibility) => Self::Permission,
            PlatformError::Unsupported(reason) => Self::Unsupported(reason),
            PlatformError::WindowNotFound => Self::WindowGone,
            other => {
                log::warn!("could not read the menus: {other}");
                Self::Other(other.to_string())
            }
        }
    }
}

/// The menus of one application, as read last.
#[derive(Debug, Clone)]
struct Menus {
    /// The window they were read from.
    window: WindowId,
    /// The application's name and icon.
    look: AppLook,
    /// When they were read.
    read: Instant,
    /// The items, or why they could not be read.
    items: Result<Arc<[MenuItem]>, ReadError>,
}

/// Menu search: the commands, the view and root search items share the kept menus.
pub struct MenuSearch {
    manager: Arc<WindowManager>,
    system: Arc<dyn MenuSystem>,
    /// Kept menus by application: its process ID, else its ID.
    cache: Mutex<HashMap<String, Menus>>,
    /// Reads under way, by application, so two never run for one app.
    reading: Mutex<HashMap<String, Instant>>,
    in_root: AtomicBool,
}

impl std::fmt::Debug for MenuSearch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MenuSearch")
            .field("in_root", &self.in_root.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

/// The window that was in front, its application's cache key and look.
struct Target {
    window: WindowId,
    key: String,
    look: AppLook,
}

impl MenuSearch {
    /// Menu search for the window `manager` notes in front, through `system`.
    pub fn new(manager: Arc<WindowManager>, system: Arc<dyn MenuSystem>) -> Arc<Self> {
        Arc::new(Self {
            manager,
            system,
            cache: Mutex::new(HashMap::new()),
            reading: Mutex::new(HashMap::new()),
            in_root: AtomicBool::new(false),
        })
    }

    /// Whether menu items show in root search.
    pub fn in_root(&self) -> bool {
        self.in_root.load(Ordering::Relaxed)
    }

    /// Shows menu items in root search, or stops.
    pub fn set_in_root(&self, on: bool) {
        self.in_root.store(on, Ordering::Relaxed);
        if !on {
            self.cache().clear();
        }
    }

    /// Reads the menus for root search each time [`WindowManager::note_front_window`]
    /// notes a window, while menu items are in root search.
    pub fn follow_front_window(self: &Arc<Self>) {
        let search = Arc::downgrade(self);
        self.manager.on_front_window(move || {
            if let Some(search) = search.upgrade() {
                search.prefetch();
            }
        });
    }

    /// Reads the menus of the window in front for root search, in the background, when they
    /// are not kept or older than [`PREFETCH_AFTER`]. Call it after
    /// [`WindowManager::note_front_window`].
    pub fn prefetch(self: &Arc<Self>) {
        if !self.in_root() || !platform::supported() {
            return;
        }
        let Some(window) = self.manager.target() else {
            return;
        };
        let search = Arc::clone(self);
        spawn("menu-prefetch", move || {
            let Some(target) = search.target(window) else {
                return;
            };
            let fresh = search.cache().get(&target.key).is_some_and(|menus| {
                menus.window == window && menus.read.elapsed() < PREFETCH_AFTER
            });
            if !fresh {
                search.read(&target);
            }
        });
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, HashMap<String, Menus>> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The application of `window`, from the window list. Blocks.
    fn target(&self, window: WindowId) -> Option<Target> {
        let windows = self.manager.system().windows().ok()?;
        let info = windows.into_iter().find(|info| info.id == window)?;
        let key = info
            .app
            .pid
            .map_or_else(|| info.app.id.clone(), |pid| pid.to_string());
        Some(Target {
            window,
            key,
            look: self.manager.host().present_app(&info.app),
        })
    }

    /// Reads the menus of `target` and keeps them. Blocks. A read already under way for the
    /// app is not repeated: its result is returned once it is done.
    fn read(&self, target: &Target) -> Menus {
        let started = {
            let mut reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
            let busy = reading
                .get(&target.key)
                .is_some_and(|started| started.elapsed() < Duration::from_secs(30));
            if !busy {
                reading.insert(target.key.clone(), Instant::now());
            }
            !busy
        };
        if !started {
            // Another thread reads them: wait for its result.
            let waited = Instant::now();
            while waited.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(50));
                let done = !self
                    .reading
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .contains_key(&target.key);
                if done && let Some(menus) = self.cache().get(&target.key) {
                    return menus.clone();
                }
            }
        }
        let read = Instant::now();
        let items = self
            .system
            .menu_items(target.window)
            .map(Arc::from)
            .map_err(ReadError::from);
        log::debug!(
            "read {} menu items of {} in {:?}",
            items
                .as_ref()
                .map_or(0, |items: &Arc<[MenuItem]>| items.len()),
            target.look.name,
            read.elapsed()
        );
        let menus = Menus {
            window: target.window,
            look: target.look.clone(),
            read,
            items,
        };
        let mut cache = self.cache();
        cache.retain(|_, menus| menus.read.elapsed() < CACHE_TTL);
        cache.insert(target.key.clone(), menus.clone());
        drop(cache);
        self.reading
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&target.key);
        menus
    }

    /// The kept menus of the window in front, if they are fresh enough.
    fn kept_for(&self, window: WindowId) -> Option<Menus> {
        self.cache()
            .values()
            .find(|menus| menus.window == window && menus.read.elapsed() < CACHE_TTL)
            .cloned()
    }

    /// Chooses `item` of `window`: hides the bar, gives the focus back to the window and
    /// presses the item. Failures show in the HUD.
    fn choose(self: &Arc<Self>, window: WindowId, item: &MenuItem) -> Result<Outcome, ActionError> {
        if !item.enabled {
            return Err(ActionError::Failed(format!(
                "“{}” is not available right now",
                item.title()
            )));
        }
        self.manager.host().hide_bar();
        let search = Arc::clone(self);
        let id = item.id.clone();
        spawn("menu-choose", move || {
            std::thread::sleep(FOCUS_RETURN_DELAY);
            if let Err(error) = search.manager.system().focus(window) {
                log::debug!("could not give the focus back to {window}: {error}");
            }
            std::thread::sleep(ACTIVATE_DELAY);
            if let Err(error) = search.system.press(window, &id) {
                log::warn!("could not choose menu item {id}: {error}");
                // The menus changed: read them anew next time.
                search.cache().retain(|_, menus| menus.window != window);
                search.manager.host().show_failure(&match error {
                    PlatformError::WindowNotFound => "The Menu Item Is Gone".to_owned(),
                    other => super::failure_message(&other),
                });
            }
        });
        Ok(ActionOutcome::Close.into())
    }
}

/// How an item's path reads: `File › Export › PDF`.
pub fn path_text(item: &MenuItem) -> String {
    item.path.join(" › ")
}

fn accessories(item: &MenuItem) -> Vec<Accessory> {
    let mut accessories = Vec::new();
    if !item.enabled {
        accessories.push(Accessory::Tag {
            text: "Disabled".into(),
        });
    }
    if item.checked {
        accessories.push(Accessory::Tag { text: "✓".into() });
    }
    if let Some(shortcut) = &item.shortcut {
        accessories.push(Accessory::Text {
            text: shortcut.label(),
        });
    }
    accessories
}

fn actions(item: &MenuItem) -> Vec<ActionSpec> {
    let mut choose = ActionSpec::new(CHOOSE, "Choose Menu Item").with_shortcut("Enter");
    if !item.enabled {
        choose.title = "Choose Menu Item (Disabled)".into();
    }
    vec![
        choose,
        ActionSpec::new(COPY_PATH, "Copy Menu Path").with_shortcut("mod+shift+c"),
        ActionSpec::new(RELOAD, "Read Menus Again").with_shortcut("mod+r"),
    ]
}

/// What the view shows.
#[derive(Debug, Clone)]
enum State {
    /// Reading, with the kept menus if there are any.
    Loading(Option<Menus>),
    /// Read.
    Ready(Menus),
    /// No window was in front.
    NoWindow,
}

/// The "Search Menu Items" view.
pub struct MenuSearchView {
    search: Arc<MenuSearch>,
    window: Option<WindowId>,
    state: Arc<Mutex<State>>,
    notifier: Option<ViewNotifier>,
}

impl std::fmt::Debug for MenuSearchView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MenuSearchView")
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

impl MenuSearchView {
    /// The view for the window that was in front when the bar opened.
    pub fn new(search: Arc<MenuSearch>) -> Self {
        let window = search.manager.target();
        let state = match window {
            None => State::NoWindow,
            Some(window) => State::Loading(search.kept_for(window)),
        };
        Self {
            search,
            window,
            state: Arc::new(Mutex::new(state)),
            notifier: None,
        }
    }

    fn state(&self) -> State {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Reads the menus in the background and renders again when they are read.
    fn load(&self) {
        let Some(window) = self.window else { return };
        let search = Arc::clone(&self.search);
        let state = Arc::clone(&self.state);
        let notifier = self.notifier.clone();
        spawn("menu-read", move || {
            let menus = match search.target(window) {
                Some(target) => search.read(&target),
                None => Menus {
                    window,
                    look: AppLook {
                        name: "The App".into(),
                        icon: Icon::Glyph { name: "app".into() },
                    },
                    read: Instant::now(),
                    items: Err(ReadError::WindowGone),
                },
            };
            *state.lock().unwrap_or_else(PoisonError::into_inner) = State::Ready(menus);
            if let Some(notifier) = notifier {
                notifier.notify();
            }
        });
    }

    fn item(&self, id: &str) -> Result<(WindowId, MenuItem), ActionError> {
        let menus = match self.state() {
            State::Ready(menus) | State::Loading(Some(menus)) => menus,
            State::Loading(None) | State::NoWindow => {
                return Err(ActionError::ItemNotFound(id.to_owned()));
            }
        };
        let items = menus
            .items
            .map_err(|_| ActionError::ItemNotFound(id.to_owned()))?;
        items
            .iter()
            .find(|item| item.id == id)
            .cloned()
            .map(|item| (menus.window, item))
            .ok_or_else(|| ActionError::ItemNotFound(id.to_owned()))
    }
}

fn list(items: Vec<ListItem>, empty: EmptyView, loading: bool, placeholder: String) -> View {
    ListView {
        search: SearchBar {
            placeholder: Some(placeholder),
            filtering: true,
            dropdown: None,
        },
        sections: vec![ListSection { title: None, items }],
        empty: Some(empty),
        show_detail: false,
        loading,
        selected: None,
        pagination: None,
    }
    .into()
}

fn empty(title: impl Into<String>, description: impl Into<String>, glyph: &str) -> EmptyView {
    EmptyView {
        title: title.into(),
        description: Some(description.into()),
        icon: Icon::Glyph { name: glyph.into() },
    }
}

/// Why an app's menus are not there, for the empty view.
fn no_menus(app: &str) -> EmptyView {
    let description = if cfg!(target_os = "linux") {
        format!(
            "{app} doesn't share its menu bar. On Linux only apps that export a global menu \
             can be searched: Qt and KDE apps with the global menu on, GTK apps with \
             appmenu-gtk-module, LibreOffice with its GTK or KDE look."
        )
    } else {
        format!("{app} has no menu bar, or doesn't show it to other apps.")
    };
    empty("No Menu Items", description, "menu")
}

impl ViewController for MenuSearchView {
    fn title(&self) -> String {
        "Search Menu Items".into()
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.notifier = Some(notifier);
        self.load();
    }

    fn render(&mut self, _query: &str) -> View {
        let (menus, loading) = match self.state() {
            State::NoWindow => {
                return list(
                    Vec::new(),
                    empty(
                        "No App Was in Front",
                        "Open Spellbar from the app whose menus you want to search.",
                        "menu",
                    ),
                    false,
                    "Search menu items…".into(),
                );
            }
            State::Loading(None) => {
                return list(
                    Vec::new(),
                    empty(
                        "Reading the Menus…",
                        "This takes a moment the first time.",
                        "menu",
                    ),
                    true,
                    "Search menu items…".into(),
                );
            }
            State::Loading(Some(menus)) => (menus, true),
            State::Ready(menus) => (menus, false),
        };
        let placeholder = format!("Search the menus of {}…", menus.look.name);
        match &menus.items {
            Ok(items) => {
                let rows = items
                    .iter()
                    .map(|item| {
                        let mut row = ListItem::new(item.id.clone(), path_text(item))
                            .with_icon(menus.look.icon.clone())
                            .with_keywords(item.path.clone());
                        row.accessories = accessories(item);
                        row.actions = actions(item);
                        row
                    })
                    .collect();
                list(rows, no_menus(&menus.look.name), loading, placeholder)
            }
            Err(ReadError::Permission) => {
                let mut row = ListItem::new(ALLOW, "Allow Accessibility Access")
                    .with_icon(Icon::Glyph {
                        name: "shield".into(),
                    })
                    .with_subtitle("Spellbar reads menus through the Accessibility API");
                row.actions = vec![
                    ActionSpec::new(ALLOW, "Open Accessibility Settings").with_shortcut("Enter"),
                ];
                list(
                    vec![row],
                    empty("Allow Accessibility Access", "", "shield"),
                    false,
                    placeholder,
                )
            }
            Err(ReadError::Unsupported(reason)) => list(
                Vec::new(),
                empty("Menus Can't Be Read Here", capitalize(reason), "menu"),
                false,
                placeholder,
            ),
            Err(ReadError::WindowGone) => list(
                Vec::new(),
                empty(
                    "The Window Has Closed",
                    "Open Spellbar from the app whose menus you want to search.",
                    "menu",
                ),
                false,
                placeholder,
            ),
            Err(ReadError::Other(other)) => list(
                Vec::new(),
                empty("Could Not Read the Menus", other.clone(), "warning"),
                false,
                placeholder,
            ),
        }
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id == ALLOW {
            self.search.system.ask_permission();
            return Ok(ActionOutcome::Close.into());
        }
        if action_id == RELOAD {
            *self.state.lock().unwrap_or_else(PoisonError::into_inner) = State::Loading(None);
            self.load();
            return Ok(Outcome::Refresh);
        }
        let (window, item) = self.item(item_id)?;
        match action_id {
            CHOOSE => self.search.choose(window, &item),
            COPY_PATH => Ok(ActionOutcome::CopyText {
                text: path_text(&item),
            }
            .into()),
            other => Err(ActionError::Unsupported {
                item: item_id.to_owned(),
                action: other.to_owned(),
            }),
        }
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect::<String>() + "."
    })
}

/// The "Search Menu Items" command.
pub fn commands(search: &Arc<MenuSearch>) -> Vec<Command> {
    let search = Arc::clone(search);
    vec![
        Command::new(
            "search-menu-items",
            "Search Menu Items",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(MenuSearchView::new(Arc::clone(
                    &search,
                )))))
            },
        )
        .with_subtitle("Window Management")
        .with_icon(Icon::Glyph {
            name: "menu".into(),
        })
        .with_keywords(&["menu", "menus", "menu bar", "commands", "actions", "app"]),
    ]
}

/// The kept menu items of the app in front in root search, when [`MenuSearch::in_root`].
#[derive(Debug)]
pub struct MenuItemsProvider(Arc<MenuSearch>);

impl MenuItemsProvider {
    /// Items from `search`.
    pub fn new(search: &Arc<MenuSearch>) -> Self {
        Self(Arc::clone(search))
    }
}

impl Provider for MenuItemsProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::from([])
    }

    fn min_query_chars(&self) -> usize {
        2
    }

    fn query_items(&self, query: &str) -> Vec<Item> {
        if !self.0.in_root() {
            return Vec::new();
        }
        let Some(window) = self.0.manager.target() else {
            return Vec::new();
        };
        let Some(menus) = self.0.kept_for(window) else {
            return Vec::new();
        };
        let Ok(items) = &menus.items else {
            return Vec::new();
        };
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        items
            .iter()
            .filter(|item| item.enabled)
            .filter(|item| {
                let path = path_text(item).to_lowercase();
                words.iter().all(|word| path.contains(word.as_str()))
            })
            .take(ROOT_CANDIDATES)
            .map(|item| {
                let mut entry =
                    Item::new(format!("{PROVIDER}:{}", item.id), item.title().to_owned())
                        .with_kind(ItemKind::Command)
                        .with_icon(menus.look.icon.clone())
                        .with_keywords(item.path.clone());
                entry.subtitle = Some(format!("{} · {}", menus.look.name, path_text(item)));
                entry.actions =
                    vec![ActionSpec::new(CHOOSE, "Choose Menu Item").with_shortcut("Enter")];
                entry.payload = Some(Arc::from(item.id.as_str()));
                entry
            })
            .collect()
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let id = item.payload.as_deref().unwrap_or_else(|| item.id.key());
        let not_found = || ActionError::ItemNotFound(item.id.to_string());
        let window = self.0.manager.target().ok_or_else(not_found)?;
        let menus = self.0.kept_for(window).ok_or_else(not_found)?;
        let entry = menus
            .items
            .as_ref()
            .ok()
            .and_then(|items| items.iter().find(|entry| entry.id == id))
            .cloned()
            .ok_or_else(not_found)?;
        match action_id {
            CHOOSE => self.0.choose(window, &entry),
            other => Err(ActionError::Unsupported {
                item: item.id.to_string(),
                action: other.to_owned(),
            }),
        }
    }
}
