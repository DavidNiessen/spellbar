//! Widgets (EXT-5): the bar's widget row, desktop widgets and the dock.
//!
//! [`Widgets`] keeps which widgets are placed where (`widgets.toml`, [`layout`]), renders them
//! through their [`WidgetSource`] — Spellbar's own ([`builtin`]) or the plugins'
//! ([`PluginWidgets`]) — and keeps the latest content of each placement for the surfaces to
//! draw. Rendering happens on a thread of its own, one widget at a time, so a slow plugin
//! never holds up the bar: a surface asks for contents, gets what is ready, and hears about
//! the rest when it is.
//!
//! **When widgets render.** A placement renders when it is placed, resized or changed, and
//! when its widget asks to (a plugin rendered it again on its own). A widget with an interval
//! also renders on it — at least a minute apart, 10 seconds while it is visible — but only
//! while a surface shows it: the bar's row counts as visible while the bar is, desktop
//! widgets and the dock always. When the bar appears, row widgets older than 10 seconds
//! render at once.

pub mod builtin;
pub mod layout;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock, Weak};
use std::time::{Duration, Instant};

use spellbar_config::{ConfigStore, FileWatch, SaveError};
use spellbar_core::protocol::widget::{WidgetContent, WidgetInfo, WidgetPlacement, WidgetSize};
use spellbar_core::{Icon, ItemId, Outcome};

pub use self::builtin::{BuiltinSources, BuiltinWidgets};
pub use self::layout::{
    DesktopLevel, DesktopPosition, DesktopWidget, DisplayFrame, Dock, DockEdge, Placed, Surface,
    WIDGETS_FILE, WidgetsFile,
};
use crate::plugins::Plugins;
use crate::plugins::widgets::{WIDGET_PREFIX, parse_widget_id};

/// The widgets file, kept in step with the disk.
pub type WidgetsStore = ConfigStore<WidgetsFile>;

/// The shortest interval of a widget while a surface shows it.
pub const VISIBLE_INTERVAL: Duration = Duration::from_secs(10);
/// The shortest interval of plugin widgets.
pub const MIN_INTERVAL: Duration = Duration::from_mins(1);
/// The longest the render thread sleeps, so it notices when the widgets are gone.
const MAX_SLEEP: Duration = Duration::from_secs(30);

/// What an action of a widget asks the app to do.
#[derive(Debug)]
pub enum WidgetOutcome {
    /// What a command's action would: open a view, copy, show a HUD…
    Outcome(Outcome),
    /// Run the primary action of a root search item, such as opening the Timers command.
    RunItem(ItemId),
    /// Open a page of the settings window.
    OpenSettings(String),
    /// The widget changed; it renders again on its own.
    Changed,
}

/// Where widgets come from.
pub trait WidgetSource: Send + Sync {
    /// The start of the IDs of its widgets, such as `builtin:`.
    fn prefix(&self) -> &'static str;
    /// The widgets it offers.
    fn catalog(&self) -> Vec<WidgetInfo>;
    /// How often `widget` renders afresh, if it asks to.
    fn interval(&self, widget: &str) -> Option<Duration>;
    /// Renders `widget` (its ID without the prefix) for the placement `instance`. `fresh`
    /// asks for new data; otherwise a source may answer with what it has. Never fails: a
    /// widget that cannot render says why.
    fn render(
        &self,
        instance: &str,
        widget: &str,
        size: WidgetSize,
        options: &BTreeMap<String, String>,
        fresh: bool,
    ) -> WidgetContent;
    /// Runs action `action` of row `row` (`""` for the card). `None` when there is no such
    /// action or it asked for nothing.
    fn action(
        &self,
        instance: &str,
        widget: &str,
        row: &str,
        action: &str,
    ) -> Option<WidgetOutcome>;
    /// The placement `instance` is gone.
    fn release(&self, _instance: &str) {}
}

/// The widgets of plugins, through [`Plugins`].
#[derive(Debug, Clone)]
pub struct PluginWidgets(pub Plugins);

impl WidgetSource for PluginWidgets {
    fn prefix(&self) -> &'static str {
        WIDGET_PREFIX
    }

    fn catalog(&self) -> Vec<WidgetInfo> {
        self.0.widget_catalog()
    }

    fn interval(&self, widget: &str) -> Option<Duration> {
        let (plugin, name) = parse_widget_id(&format!("{WIDGET_PREFIX}{widget}"))
            .map(|(plugin, name)| (plugin, name.to_owned()))?;
        self.0
            .widget_interval(&plugin, &name)
            .map(|interval| interval.max(MIN_INTERVAL))
    }

    fn render(
        &self,
        instance: &str,
        widget: &str,
        size: WidgetSize,
        _options: &BTreeMap<String, String>,
        fresh: bool,
    ) -> WidgetContent {
        let id = format!("{WIDGET_PREFIX}{widget}");
        match parse_widget_id(&id) {
            Some((plugin, name)) => self.0.render_widget(instance, &plugin, name, size, fresh),
            None => WidgetContent::message(
                format!("{id} is not a widget ID"),
                Icon::Glyph {
                    name: "alert".into(),
                },
            ),
        }
    }

    fn action(
        &self,
        instance: &str,
        _widget: &str,
        row: &str,
        action: &str,
    ) -> Option<WidgetOutcome> {
        self.0
            .widget_action(instance, row, action)
            .map(WidgetOutcome::Outcome)
    }

    fn release(&self, instance: &str) {
        self.0.release_widget(instance);
    }
}

/// What changed, for the surfaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WidgetsEvent {
    /// The placements changed: which widgets, where, at which size.
    Layout,
    /// These placements have new content.
    Contents(Vec<String>),
}

/// The latest content of a placement.
#[derive(Debug, Clone)]
struct Rendered {
    widget: String,
    size: WidgetSize,
    options: BTreeMap<String, String>,
    content: WidgetContent,
    at: Instant,
}

#[derive(Default)]
struct State {
    cache: HashMap<String, Rendered>,
    /// Placements to render, and whether with fresh data.
    queue: BTreeMap<String, bool>,
    row_visible: bool,
}

type Listener = Box<dyn Fn(&WidgetsEvent) + Send + Sync>;

struct Inner {
    store: Arc<WidgetsStore>,
    sources: Vec<Arc<dyn WidgetSource>>,
    state: Mutex<State>,
    wake: Condvar,
    listeners: RwLock<Vec<Listener>>,
    /// Follows hand edits of `widgets.toml` while the widgets live.
    file_watch: Mutex<Option<FileWatch>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The placed widgets and their content. Cheap to clone.
#[derive(Clone)]
pub struct Widgets {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Widgets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Widgets")
            .field("store", &self.inner.store)
            .finish_non_exhaustive()
    }
}

/// One placement's content, for a surface.
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceContent {
    /// The placement.
    pub instance: String,
    /// What it shows; `None` while it renders for the first time.
    pub content: Option<WidgetContent>,
}

impl Widgets {
    /// Widgets placed in `store`, rendered by `sources`. Starts the render thread, which
    /// ends when the last clone is dropped.
    pub fn new(store: Arc<WidgetsStore>, sources: Vec<Arc<dyn WidgetSource>>) -> Self {
        let widgets = Self {
            inner: Arc::new(Inner {
                store,
                sources,
                state: Mutex::new(State::default()),
                wake: Condvar::new(),
                listeners: RwLock::default(),
                file_watch: Mutex::new(None),
            }),
        };
        let weak = Arc::downgrade(&widgets.inner);
        widgets.inner.store.on_change(move || {
            if let Some(inner) = weak.upgrade() {
                Self { inner }.layout_changed();
            }
        });
        widgets.layout_changed();
        let weak = Arc::downgrade(&widgets.inner);
        if let Err(error) = std::thread::Builder::new()
            .name("widgets".into())
            .spawn(move || render_loop(&weak))
        {
            log::warn!("widgets will not render: {error}");
        }
        widgets
    }

    /// Applies hand edits of `widgets.toml` from now on, as they are saved.
    ///
    /// # Errors
    ///
    /// When the file's folder cannot be watched.
    pub fn watch_file(&self) -> std::io::Result<()> {
        let watch = self.inner.store.watch()?;
        *lock(&self.inner.file_watch) = Some(watch);
        Ok(())
    }

    /// Has the plugins' widgets drawn again when a plugin renders one on its own.
    pub fn follow_plugins(&self, plugins: &Plugins) {
        let weak = Arc::downgrade(&self.inner);
        plugins.on_widget_changed(move |instance| {
            if let Some(inner) = weak.upgrade() {
                Self { inner }.enqueue(instance, false);
            }
        });
    }

    /// Calls `listener` whenever placements or contents change.
    pub fn on_change(&self, listener: impl Fn(&WidgetsEvent) + Send + Sync + 'static) {
        self.inner
            .listeners
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Box::new(listener));
    }

    fn emit(&self, event: &WidgetsEvent) {
        for listener in self
            .inner
            .listeners
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            listener(event);
        }
    }

    /// Every widget that can be placed, Spellbar's first.
    pub fn catalog(&self) -> Vec<WidgetInfo> {
        self.inner
            .sources
            .iter()
            .flat_map(|source| source.catalog())
            .collect()
    }

    /// The placements as the file has them.
    pub fn file(&self) -> WidgetsFile {
        self.inner.store.read(Clone::clone)
    }

    /// Why the file cannot be read, if it cannot.
    pub fn error(&self) -> Option<String> {
        self.inner.store.error()
    }

    /// The bar's widget row.
    pub fn row(&self) -> Vec<WidgetPlacement> {
        self.inner
            .store
            .read(|file| file.row.iter().map(Placed::placement).collect())
    }

    /// The latest content of each placement; those that have none yet render, and their
    /// content comes with a [`WidgetsEvent::Contents`].
    pub fn contents(&self, instances: &[String]) -> Vec<InstanceContent> {
        let state = lock(&self.inner.state);
        let mut missing = Vec::new();
        let contents = instances
            .iter()
            .map(|instance| {
                let content = state
                    .cache
                    .get(instance)
                    .map(|rendered| rendered.content.clone());
                if content.is_none() {
                    missing.push(instance.clone());
                }
                InstanceContent {
                    instance: instance.clone(),
                    content,
                }
            })
            .collect();
        drop(state);
        for instance in missing {
            self.enqueue(&instance, false);
        }
        contents
    }

    /// The bar was shown or hidden. Shown, row widgets older than [`VISIBLE_INTERVAL`]
    /// render at once.
    pub fn set_row_visible(&self, visible: bool) {
        let row: Vec<String> = self
            .inner
            .store
            .read(|file| file.row.iter().map(|placed| placed.id.clone()).collect());
        let mut state = lock(&self.inner.state);
        state.row_visible = visible;
        if visible {
            let now = Instant::now();
            for instance in row {
                let outdated = state
                    .cache
                    .get(&instance)
                    .is_none_or(|rendered| now - rendered.at >= VISIBLE_INTERVAL);
                if outdated {
                    state.queue.insert(instance, true);
                }
            }
        }
        drop(state);
        self.inner.wake.notify_all();
    }

    /// Renders `instance` again with fresh data, as the user asked.
    pub fn refresh(&self, instance: &str) {
        self.enqueue(instance, true);
    }

    fn enqueue(&self, instance: &str, fresh: bool) {
        let mut state = lock(&self.inner.state);
        let entry = state.queue.entry(instance.to_owned()).or_default();
        *entry |= fresh;
        drop(state);
        self.inner.wake.notify_all();
    }

    fn source(&self, widget: &str) -> Option<(&Arc<dyn WidgetSource>, String)> {
        self.inner.sources.iter().find_map(|source| {
            widget
                .strip_prefix(source.prefix())
                .map(|name| (source, name.to_owned()))
        })
    }

    /// Runs action `action` of row `row` (`""` for the card) of placement `instance`, as the
    /// user.
    ///
    /// # Errors
    ///
    /// When the placement or action is gone.
    pub fn action(&self, instance: &str, row: &str, action: &str) -> Result<WidgetOutcome, String> {
        let placed = self
            .inner
            .store
            .read(|file| file.find(instance).map(|(_, placed)| placed.clone()))
            .ok_or_else(|| format!("no widget {instance:?} is placed"))?;
        let (source, name) = self
            .source(&placed.widget)
            .ok_or_else(|| format!("{} is not a widget of this version", placed.widget))?;
        let outcome = source
            .action(instance, &name, row, action)
            .unwrap_or(WidgetOutcome::Changed);
        // What the action changed shows: plugins render on their own, built-ins afresh.
        let fresh = !placed.widget.starts_with(WIDGET_PREFIX);
        self.enqueue(instance, fresh);
        Ok(outcome)
    }

    /// Changes the file: the placements, the dock or a desktop widget's place.
    ///
    /// # Errors
    ///
    /// When the change is not allowed or the file cannot be written.
    pub fn edit(
        &self,
        change: impl FnOnce(&mut WidgetsFile) -> Result<(), String>,
    ) -> Result<(), String> {
        self.inner.store.edit(change).map_err(|error| match error {
            SaveError::Edit(message) => message,
            other => other.to_string(),
        })
    }

    /// Places `widget` at `size` on `surface`, last; returns the new placement.
    ///
    /// # Errors
    ///
    /// When there is no such widget or size, or the surface is full.
    pub fn add(&self, surface: Surface, widget: &str, size: WidgetSize) -> Result<String, String> {
        self.check(widget, size)?;
        let mut added = String::new();
        self.edit(|file| {
            let placed = Placed {
                id: file.new_id(),
                widget: widget.to_owned(),
                size,
                options: BTreeMap::new(),
            };
            added.clone_from(&placed.id);
            match surface {
                Surface::Row if file.row.len() >= layout::MAX_ROW => {
                    return Err(format!(
                        "The widget row holds at most {} widgets",
                        layout::MAX_ROW
                    ));
                }
                Surface::Row => file.row.push(placed),
                Surface::Desktop if file.desktop.len() >= layout::MAX_DESKTOP => {
                    return Err(format!(
                        "The desktop holds at most {} widgets",
                        layout::MAX_DESKTOP
                    ));
                }
                Surface::Desktop => file.desktop.push(DesktopWidget {
                    placed,
                    level: DesktopLevel::default(),
                    locked: false,
                    positions: BTreeMap::new(),
                }),
                Surface::Dock if file.dock.items.len() >= layout::MAX_DOCK => {
                    return Err(format!(
                        "The dock holds at most {} widgets",
                        layout::MAX_DOCK
                    ));
                }
                Surface::Dock => {
                    file.dock.enabled = true;
                    file.dock.items.push(placed);
                }
            }
            Ok(())
        })?;
        Ok(added)
    }

    /// Places a copy of placement `instance` (with its options) on `surface`.
    ///
    /// # Errors
    ///
    /// When the placement is gone or the surface is full.
    pub fn copy_to(&self, instance: &str, surface: Surface) -> Result<String, String> {
        let placed = self
            .inner
            .store
            .read(|file| file.find(instance).map(|(_, placed)| placed.clone()))
            .ok_or_else(|| format!("no widget {instance:?} is placed"))?;
        let id = self.add(surface, &placed.widget, placed.size)?;
        if !placed.options.is_empty() {
            self.edit(|file| {
                let copy = file
                    .row
                    .iter_mut()
                    .chain(file.desktop.iter_mut().map(|widget| &mut widget.placed))
                    .chain(file.dock.items.iter_mut())
                    .find(|other| other.id == id);
                if let Some(copy) = copy {
                    copy.options.clone_from(&placed.options);
                }
                Ok(())
            })?;
        }
        Ok(id)
    }

    /// Removes placement `instance` from wherever it is.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn remove(&self, instance: &str) -> Result<(), String> {
        self.edit(|file| {
            file.row.retain(|placed| placed.id != instance);
            file.desktop.retain(|widget| widget.placed.id != instance);
            file.dock.items.retain(|placed| placed.id != instance);
            Ok(())
        })
    }

    /// Replaces the widget row with `row`, as customize mode leaves it: placements in their
    /// new order and sizes, new ones and without the removed ones. Options of placements
    /// that stay are kept.
    ///
    /// # Errors
    ///
    /// When a widget or size does not exist, IDs repeat, or the row holds too many.
    pub fn set_row(&self, row: &[WidgetPlacement]) -> Result<(), String> {
        if row.len() > layout::MAX_ROW {
            return Err(format!(
                "The widget row holds at most {} widgets",
                layout::MAX_ROW
            ));
        }
        for placement in row {
            self.check(&placement.widget, placement.size)?;
        }
        // New placements come without an ID and get one below.
        let mut ids = BTreeSet::new();
        if !row
            .iter()
            .filter(|placement| !placement.instance.is_empty())
            .all(|placement| ids.insert(placement.instance.as_str()))
        {
            return Err("A widget is placed twice".into());
        }
        let kept: HashSet<&str> = ids.into_iter().collect();
        self.edit(|file| {
            let mut options: HashMap<String, BTreeMap<String, String>> = file
                .row
                .drain(..)
                .map(|placed| (placed.id, placed.options))
                .collect();
            for placement in row {
                let id = if placement.instance.is_empty() {
                    file.new_id_except(&kept)
                } else {
                    placement.instance.clone()
                };
                if file
                    .desktop
                    .iter()
                    .map(|widget| &widget.placed)
                    .chain(&file.dock.items)
                    .any(|other| other.id == id)
                {
                    return Err(format!("{id:?} is placed elsewhere already"));
                }
                file.row.push(Placed {
                    options: options.remove(&id).unwrap_or_default(),
                    id,
                    widget: placement.widget.clone(),
                    size: placement.size,
                });
            }
            Ok(())
        })
    }

    /// Checks that `widget` exists in `size`.
    ///
    /// # Errors
    ///
    /// When there is no such widget, or not in that size.
    pub fn check(&self, widget: &str, size: WidgetSize) -> Result<(), String> {
        let info = self
            .catalog()
            .into_iter()
            .find(|info| info.id == widget)
            .ok_or_else(|| format!("There is no widget {widget:?}"))?;
        if info.sizes.contains(&size) {
            Ok(())
        } else {
            Err(format!("{} has no {} size", info.title, size.as_str()))
        }
    }

    /// The file changed: placements that are gone are released, new and changed ones
    /// render, and the surfaces hear about it.
    fn layout_changed(&self) {
        let placed: HashMap<String, Placed> = self.inner.store.read(|file| {
            file.placed()
                .map(|(_, placed)| (placed.id.clone(), placed.clone()))
                .collect()
        });
        let gone: Vec<(String, String)> = {
            let mut state = lock(&self.inner.state);
            let gone: Vec<(String, String)> = state
                .cache
                .iter()
                .filter(|(instance, rendered)| {
                    placed
                        .get(*instance)
                        .is_none_or(|now| now.widget != rendered.widget)
                })
                .map(|(instance, rendered)| (instance.clone(), rendered.widget.clone()))
                .collect();
            for (instance, _) in &gone {
                state.cache.remove(instance);
            }
            for (instance, now) in &placed {
                let changed = state.cache.get(instance).is_none_or(|rendered| {
                    rendered.size != now.size || rendered.options != now.options
                });
                if changed {
                    state.queue.insert(instance.clone(), false);
                }
            }
            gone
        };
        for (instance, widget) in gone {
            if let Some((source, _)) = self.source(&widget) {
                source.release(&instance);
            }
        }
        self.inner.wake.notify_all();
        self.emit(&WidgetsEvent::Layout);
    }

    /// Renders the queued and due placements; returns how long to wait for the next.
    fn work(&self) -> Duration {
        let now = Instant::now();
        let placed: Vec<(Surface, Placed)> = self.inner.store.read(|file| {
            file.placed()
                .map(|(surface, placed)| (surface, placed.clone()))
                .collect()
        });
        let mut jobs: Vec<(Placed, bool)> = Vec::new();
        let mut next = MAX_SLEEP;
        {
            let mut state = lock(&self.inner.state);
            let queue = std::mem::take(&mut state.queue);
            for (surface, placed) in &placed {
                if let Some(fresh) = queue.get(&placed.id) {
                    jobs.push((placed.clone(), *fresh));
                    continue;
                }
                let visible = *surface != Surface::Row || state.row_visible;
                let Some(interval) = visible.then(|| self.interval(&placed.widget)).flatten()
                else {
                    continue;
                };
                let due = state
                    .cache
                    .get(&placed.id)
                    .map_or(now, |rendered| rendered.at + interval);
                if due <= now {
                    jobs.push((placed.clone(), true));
                } else {
                    next = next.min(due - now);
                }
            }
        }
        let mut changed = Vec::new();
        for (placed, fresh) in jobs {
            let content = match self.source(&placed.widget) {
                Some((source, name)) => {
                    source.render(&placed.id, &name, placed.size, &placed.options, fresh)
                }
                None => WidgetContent::message(
                    format!("{} is not available", placed.widget),
                    Icon::Glyph {
                        name: "alert".into(),
                    },
                ),
            };
            let mut state = lock(&self.inner.state);
            let same = state.cache.get(&placed.id).is_some_and(|rendered| {
                rendered.content == content && rendered.size == placed.size
            });
            state.cache.insert(
                placed.id.clone(),
                Rendered {
                    widget: placed.widget.clone(),
                    size: placed.size,
                    options: placed.options.clone(),
                    content,
                    at: Instant::now(),
                },
            );
            drop(state);
            if !same {
                changed.push(placed.id.clone());
            }
        }
        if !changed.is_empty() {
            self.emit(&WidgetsEvent::Contents(changed));
        }
        next
    }

    /// How often a widget renders while visible: at least [`VISIBLE_INTERVAL`].
    fn interval(&self, widget: &str) -> Option<Duration> {
        let (source, name) = self.source(widget)?;
        source
            .interval(&name)
            .map(|interval| interval.max(VISIBLE_INTERVAL))
    }
}

fn render_loop(weak: &Weak<Inner>) {
    loop {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        let widgets = Widgets { inner };
        let wait = widgets.work();
        let state = lock(&widgets.inner.state);
        if state.queue.is_empty() {
            let _ = widgets
                .inner
                .wake
                .wait_timeout(state, wait.min(MAX_SLEEP))
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}
