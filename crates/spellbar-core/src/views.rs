//! Views pushed onto the bar by commands, and the host that keeps them.
//!
//! A [`ViewController`] owns a view's state and renders it as a [`View`] tree. The
//! [`ViewHost`] keeps the open controllers, filters their rows with the root search scorer
//! when they ask for it (the UI never filters), runs their actions and turns what those
//! actions lead to into [`ActionOutcome`]s for the app.
//!
//! # Forms
//!
//! A form's actions run like a detail view's, with an empty item ID, and carry the values
//! the user entered in [`ActionContext::form`]. The host checks them against the form's
//! latest rendering before the controller sees them (see that field for what is
//! guaranteed); a submission with empty required fields never reaches the controller. To
//! reject values, a controller answers [`ActionOutcome::Invalid`] with a message per field;
//! the bar shows them under the fields and the form stays open with the user's input.
//!
//! # Views that change on their own
//!
//! Most views change only when the user acts on them. Some follow something that goes on
//! without the user, such as the output of a running script. Their controller keeps the
//! [`ViewNotifier`] it gets in [`ViewController::attach`] and calls
//! [`notify`](ViewNotifier::notify) when its content changed; the host then renders it afresh
//! on the next request and tells the app's change listener
//! ([`ViewHost::set_change_listener`]), which asks the bar to fetch the view again. The same
//! notifier shows a toast with the view while it is open ([`ViewNotifier::toast`]), for work
//! that finishes after the action that started it returned.
//!
//! # Selection and pages
//!
//! The bar reports the selected row of a list or grid ([`ViewHost::select`], at most a few
//! times per second while the user moves) and asks for the next page of a view whose
//! [`Pagination`](spellbar_protocol::Pagination) says it has more when the user scrolls near
//! its end ([`ViewHost::load_more`]).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use serde::{Deserialize, Serialize};
use spellbar_protocol::{FormView, GridItem, ListItem, TextRange, View};

use crate::form;
use crate::item::Item;
use crate::matching::PreparedItems;
use crate::provider::{ActionContext, ActionError, ActionOutcome, Outcome, ToastStyle};
use crate::ranking::Weights;

/// Identifies an open view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "specta", specta(transparent))]
pub struct ViewId(pub u32);

impl fmt::Display for ViewId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A newly opened view, for the app to show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ViewHandle {
    /// Pass it back to search in, act on and close the view.
    pub id: ViewId,
    /// Navigation title, shown while the view is on top.
    pub title: String,
    /// The view, rendered for [`query`](Self::query).
    pub view: View,
    /// The search text the view opened with ([`ViewController::initial_query`]); usually
    /// empty. The bar puts it in the search field.
    pub query: String,
}

/// The state and behaviour of one view.
///
/// Calls for one view never overlap, but they may come from different threads and an action
/// may block (it runs off the UI thread).
pub trait ViewController: Send {
    /// Navigation title.
    fn title(&self) -> String;

    /// Renders the view. Views whose search bar filters ([`spellbar_protocol::SearchBar`]
    /// `filtering`) are rendered with an empty query and filtered by the host; the others are
    /// rendered again for every query.
    fn render(&mut self, query: &str) -> View;

    /// Runs an action of a row, or of the view itself for detail and form views, whose
    /// actions have no row: `item_id` is then empty. A form's values are in
    /// [`ActionContext::form`].
    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError>;

    /// The user picked another value in the search bar dropdown.
    fn set_dropdown(&mut self, _value: &str) {}

    /// The selected row of a list or grid changed, by ID; `None` when nothing is selected
    /// (no rows). Not called again for the same row.
    fn set_selection(&mut self, _item_id: Option<&str>) {}

    /// The user scrolled near the end of a list or grid whose pagination says it has more:
    /// load the next page. The view is rendered again afterwards.
    fn load_more(&mut self) {}

    /// Called once when the view opens, before its first rendering. Controllers whose content
    /// changes without the user acting keep `notifier` and call it after each change.
    fn attach(&mut self, _notifier: ViewNotifier) {}

    /// The search text the view opens with, such as the query a fallback command ran with.
    /// Asked once, after [`attach`](Self::attach).
    fn initial_query(&self) -> String {
        String::new()
    }
}

/// Called with the ID of a view whose content changed on its own.
type ChangeListener = Arc<dyn Fn(ViewId) + Send + Sync>;

/// Called with a toast an open view shows (`None` hides it); answers whether it was shown.
type ToastListener = Arc<dyn Fn(ViewId, Option<(ToastStyle, &str)>) -> bool + Send + Sync>;

/// Tells the host and the app that an open view changed on its own; see
/// [`ViewController::attach`]. Cheap to clone and to call from any thread; calls after the
/// view closed do nothing harmful (the app ignores unknown views).
#[derive(Clone)]
pub struct ViewNotifier {
    id: ViewId,
    stale: Arc<AtomicBool>,
    listener: Arc<RwLock<Option<ChangeListener>>>,
    toasts: Arc<RwLock<Option<ToastListener>>>,
}

impl fmt::Debug for ViewNotifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ViewNotifier")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl ViewNotifier {
    /// The view this notifier belongs to.
    pub fn id(&self) -> ViewId {
        self.id
    }

    /// Reports that the view's content changed: the host renders it again on the next
    /// request, and the app is told so the bar can ask for it. Callers that change often
    /// (streaming output) should call this at most a few times per second.
    pub fn notify(&self) {
        self.stale.store(true, Ordering::Release);
        let listener = self
            .listener
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(listener) = listener {
            listener(self.id);
        }
    }

    /// Shows a toast with the view (`None` hides the one shown), such as an update to a
    /// toast an action showed before it returned. Answers `false` when the app could not
    /// show it with the view (the bar is hidden or the view closed), so the caller can show
    /// it elsewhere.
    pub fn toast(&self, toast: Option<(ToastStyle, &str)>) -> bool {
        let listener = self
            .toasts
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        listener.is_some_and(|listener| listener(self.id, toast))
    }
}

/// Most views kept open at once. Opening one more closes the oldest, so a UI that forgets to
/// close views cannot make the host grow without bound.
pub const MAX_OPEN_VIEWS: usize = 32;

struct Slot {
    controller: Box<dyn ViewController>,
    query: String,
    /// The latest unfiltered rendering of a filtering view, with its rows prepared for
    /// ranking.
    filter: Option<Filter>,
    /// The latest rendering of a form view, to check submitted values against.
    form: Option<Box<FormView>>,
    /// The row the controller was last told is selected, once it was told.
    selected: Option<String>,
    /// Whether the controller was told about a selection yet.
    selection_reported: bool,
    /// Set by the view's [`ViewNotifier`]: the cached rendering is out of date.
    stale: Arc<AtomicBool>,
}

struct Filter {
    view: View,
    prepared: Option<PreparedRows>,
}

/// The rows of a view as items for the scorer, with their section and position.
struct PreparedRows {
    items: PreparedItems,
    positions: Vec<(usize, usize)>,
}

/// Keeps the open views.
pub struct ViewHost {
    next_id: AtomicU32,
    views: Mutex<BTreeMap<ViewId, Arc<Mutex<Slot>>>>,
    weights: Weights,
    listener: Arc<RwLock<Option<ChangeListener>>>,
    toasts: Arc<RwLock<Option<ToastListener>>>,
}

impl fmt::Debug for ViewHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ViewHost")
            .field("open", &lock(&self.views).len())
            .finish_non_exhaustive()
    }
}

impl Default for ViewHost {
    fn default() -> Self {
        Self::new(Weights::default())
    }
}

impl ViewHost {
    /// A host that filters rows with these ranking weights.
    pub fn new(weights: Weights) -> Self {
        Self {
            next_id: AtomicU32::new(1),
            views: Mutex::new(BTreeMap::new()),
            weights,
            listener: Arc::new(RwLock::new(None)),
            toasts: Arc::new(RwLock::new(None)),
        }
    }

    /// Calls `listener` with every toast an open view shows on its own
    /// ([`ViewNotifier::toast`]); it answers whether the toast was shown. Replaces the
    /// previous listener.
    pub fn set_toast_listener(
        &self,
        listener: impl Fn(ViewId, Option<(ToastStyle, &str)>) -> bool + Send + Sync + 'static,
    ) {
        *self.toasts.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(listener));
    }

    /// Whether view `id` is open.
    pub fn is_open(&self, id: ViewId) -> bool {
        lock(&self.views).contains_key(&id)
    }

    /// Calls `listener` with the ID of every open view that reports a change of its own
    /// ([`ViewNotifier::notify`]), on the thread that reported it. Replaces the previous
    /// listener.
    pub fn set_change_listener(&self, listener: impl Fn(ViewId) + Send + Sync + 'static) {
        *self
            .listener
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(listener));
    }

    /// Number of open views.
    pub fn len(&self) -> usize {
        lock(&self.views).len()
    }

    /// Whether no view is open.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Opens a view and renders it for its initial query
    /// ([`ViewController::initial_query`]), usually empty.
    pub fn open(&self, mut controller: Box<dyn ViewController>) -> ViewHandle {
        let id = ViewId(self.next_id.fetch_add(1, Ordering::Relaxed));
        let stale = Arc::new(AtomicBool::new(false));
        controller.attach(ViewNotifier {
            id,
            stale: Arc::clone(&stale),
            listener: Arc::clone(&self.listener),
            toasts: Arc::clone(&self.toasts),
        });
        let title = controller.title();
        let view = controller.render("");
        let mut slot = Slot {
            controller,
            query: String::new(),
            filter: None,
            form: None,
            selected: None,
            selection_reported: false,
            stale,
        };
        let mut view = Self::present(&mut slot, view);
        let query = slot.controller.initial_query();
        if !query.is_empty() {
            query.clone_into(&mut slot.query);
            view = self.current(&mut slot);
        }
        let mut views = lock(&self.views);
        while views.len() >= MAX_OPEN_VIEWS {
            let Some((&oldest, _)) = views.first_key_value() else {
                break;
            };
            log::warn!("closing view {oldest}: too many open views");
            views.remove(&oldest);
        }
        views.insert(id, Arc::new(Mutex::new(slot)));
        ViewHandle {
            id,
            title,
            view,
            query,
        }
    }

    /// The view for a new search text.
    pub fn search(&self, id: ViewId, query: &str) -> Result<View, ActionError> {
        let slot = self.slot(id)?;
        let mut slot = lock(&slot);
        query.clone_into(&mut slot.query);
        Ok(self.current(&mut slot))
    }

    /// The view after the user picked a dropdown value.
    pub fn set_dropdown(&self, id: ViewId, value: &str) -> Result<View, ActionError> {
        let slot = self.slot(id)?;
        let mut slot = lock(&slot);
        slot.controller.set_dropdown(value);
        slot.filter = None;
        Ok(self.current(&mut slot))
    }

    /// Tells the view which row is selected, by ID (`None`: none). Repeats of the same row
    /// are dropped, so the bar may report every move.
    pub fn select(&self, id: ViewId, item_id: Option<&str>) -> Result<(), ActionError> {
        let slot = self.slot(id)?;
        let mut slot = lock(&slot);
        if slot.selection_reported && slot.selected.as_deref() == item_id {
            return Ok(());
        }
        slot.controller.set_selection(item_id);
        slot.selected = item_id.map(str::to_owned);
        slot.selection_reported = true;
        Ok(())
    }

    /// Loads the next page of a paginated view and renders it again for its query.
    pub fn load_more(&self, id: ViewId) -> Result<View, ActionError> {
        let slot = self.slot(id)?;
        let mut slot = lock(&slot);
        slot.controller.load_more();
        slot.filter = None;
        Ok(self.current(&mut slot))
    }

    /// Runs an action of a row of a view, or of a form. A form's values are checked first
    /// (see [`ActionContext::form`]); values that do not pass come back as
    /// [`ActionOutcome::Invalid`] without running the action. Values sent to other views
    /// are dropped.
    pub fn perform(
        &self,
        id: ViewId,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<ActionOutcome, ActionError> {
        let slot = self.slot(id)?;
        let outcome = {
            let mut slot = lock(&slot);
            let checked = match &slot.form {
                Some(form) => match form::check(form, context.form.as_ref(), action_id) {
                    Ok(values) => Some(ActionContext {
                        form: Some(values),
                        ..context.clone()
                    }),
                    Err(errors) => return Ok(ActionOutcome::Invalid { errors }),
                },
                None if context.form.is_some() => Some(ActionContext {
                    form: None,
                    ..context.clone()
                }),
                None => None,
            };
            let context = checked.as_ref().unwrap_or(context);
            let outcome = slot.controller.perform(item_id, action_id, context)?;
            if matches!(outcome, Outcome::Refresh) {
                slot.filter = None;
                return Ok(ActionOutcome::Update {
                    view: self.current(&mut slot),
                });
            }
            outcome
        };
        Ok(self.resolve(outcome))
    }

    /// Turns an [`Outcome`] into what the app needs, opening pushed views.
    pub fn resolve(&self, outcome: Outcome) -> ActionOutcome {
        match outcome {
            Outcome::Action(outcome) => outcome,
            Outcome::Push(controller) => ActionOutcome::Push {
                view: self.open(controller),
            },
            // Only views can be refreshed; at the root there is nothing to redraw.
            Outcome::Refresh => ActionOutcome::KeepOpen,
        }
    }

    /// Closes a view. Unknown IDs are ignored, so closing twice is harmless.
    pub fn close(&self, id: ViewId) {
        lock(&self.views).remove(&id);
    }

    /// Closes every view, for example when the bar returns to root search.
    pub fn close_all(&self) {
        lock(&self.views).clear();
    }

    fn slot(&self, id: ViewId) -> Result<Arc<Mutex<Slot>>, ActionError> {
        lock(&self.views)
            .get(&id)
            .cloned()
            .ok_or(ActionError::ViewNotFound(id.0))
    }

    /// Renders the slot for its query, filtering when the view asks for it.
    fn current(&self, slot: &mut Slot) -> View {
        let Slot {
            controller,
            query,
            filter,
            form,
            stale,
            ..
        } = slot;
        if stale.swap(false, Ordering::AcqRel) {
            *filter = None;
        }
        if filter.is_none() {
            let view = controller.render(query);
            if !filters(&view) {
                *form = form_of(&view);
                return view;
            }
            // Filtering views are rendered for an empty query and filtered here.
            let view = if query.is_empty() {
                view
            } else {
                controller.render("")
            };
            *filter = Some(Filter {
                view,
                prepared: None,
            });
        }
        match filter {
            Some(filter) => filter_view(filter, query, &self.weights),
            None => controller.render(query),
        }
    }

    /// Keeps the first rendering of a newly opened view (its query is empty).
    fn present(slot: &mut Slot, view: View) -> View {
        slot.form = form_of(&view);
        if filters(&view) {
            slot.filter = Some(Filter {
                view: view.clone(),
                prepared: None,
            });
        }
        view
    }
}

/// The form of a form view, kept to check submissions against.
fn form_of(view: &View) -> Option<Box<FormView>> {
    match view {
        View::Form(form) => Some(form.clone()),
        _ => None,
    }
}

fn filters(view: &View) -> bool {
    view.search().is_some_and(|search| search.filtering)
}

/// The rows of `filter.view` that match `query`, best first within each section; sections
/// without matches are left out.
fn filter_view(filter: &mut Filter, query: &str, weights: &Weights) -> View {
    if query.trim().is_empty() {
        return filter.view.clone();
    }
    let prepared = filter
        .prepared
        .get_or_insert_with(|| prepare_rows(&filter.view));
    let ranked = prepared.items.rank(query, weights);
    let mut view = filter.view.clone();
    match &mut view {
        View::List(list) => {
            let mut picked: Vec<Vec<ListItem>> = vec![Vec::new(); list.sections.len()];
            for (index, ranges) in ranked {
                let (section, row) = prepared.positions[index];
                let mut item = list.sections[section].items[row].clone();
                item.match_ranges = ranges
                    .into_iter()
                    .map(|r| TextRange {
                        start: r.start,
                        end: r.end,
                    })
                    .collect();
                picked[section].push(item);
            }
            for (section, items) in list.sections.iter_mut().zip(picked) {
                section.items = items;
            }
            list.sections.retain(|section| !section.items.is_empty());
            list.selected = None;
            if list.sections.is_empty() {
                // The view's empty state speaks of having nothing at all; the bar says
                // that nothing matches instead.
                list.empty = None;
            }
        }
        View::Grid(grid) => {
            let mut picked: Vec<Vec<GridItem>> = vec![Vec::new(); grid.sections.len()];
            for (index, _) in ranked {
                let (section, row) = prepared.positions[index];
                picked[section].push(grid.sections[section].items[row].clone());
            }
            for (section, items) in grid.sections.iter_mut().zip(picked) {
                section.items = items;
            }
            grid.sections.retain(|section| !section.items.is_empty());
            grid.selected = None;
            if grid.sections.is_empty() {
                grid.empty = None;
            }
        }
        // Detail and form views have no search bar, so they never filter.
        _ => {}
    }
    view
}

fn prepare_rows(view: &View) -> PreparedRows {
    let mut items = Vec::new();
    let mut positions = Vec::new();
    let mut add = |section: usize, row: usize, item: Item| {
        items.push(item);
        positions.push((section, row));
    };
    match view {
        View::List(list) => {
            for (s, section) in list.sections.iter().enumerate() {
                for (r, row) in section.items.iter().enumerate() {
                    let mut item =
                        Item::new(row.id.as_str(), &*row.title).with_keywords(&row.keywords);
                    item.subtitle.clone_from(&row.subtitle);
                    add(s, r, item);
                }
            }
        }
        View::Grid(grid) => {
            for (s, section) in grid.sections.iter().enumerate() {
                for (r, tile) in section.items.iter().enumerate() {
                    let mut item =
                        Item::new(tile.id.as_str(), &*tile.title).with_keywords(&tile.keywords);
                    item.subtitle.clone_from(&tile.subtitle);
                    add(s, r, item);
                }
            }
        }
        _ => {}
    }
    PreparedRows {
        items: PreparedItems::new(items),
        positions,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use spellbar_protocol::{
        ActionSpec, Dropdown, DropdownOption, EmptyView, FormErrors, FormValues, GridContent,
        GridSection, GridView, Icon, ListSection, ListView, SearchBar, TextArea, TextField,
    };

    use super::*;

    /// A list of fruit that counts renders and can push, pop and refresh.
    struct Fruit {
        renders: Arc<AtomicU32>,
        filtering: bool,
        extra: Vec<&'static str>,
        initial: &'static str,
    }

    impl Fruit {
        fn boxed(filtering: bool) -> (Box<Self>, Arc<AtomicU32>) {
            let renders = Arc::new(AtomicU32::new(0));
            let fruit = Box::new(Self {
                renders: Arc::clone(&renders),
                filtering,
                extra: Vec::new(),
                initial: "",
            });
            (fruit, renders)
        }
    }

    impl ViewController for Fruit {
        fn title(&self) -> String {
            "Fruit".into()
        }

        fn initial_query(&self) -> String {
            self.initial.into()
        }

        fn render(&mut self, query: &str) -> View {
            self.renders.fetch_add(1, Ordering::Relaxed);
            let names = ["Apple", "Banana", "Cherry", "Pineapple"]
                .into_iter()
                .chain(self.extra.iter().copied())
                .filter(|name| self.filtering || name.to_lowercase().contains(query));
            let (red, other): (Vec<_>, Vec<_>) =
                names.partition(|name| matches!(*name, "Apple" | "Cherry"));
            let section = |title: &str, names: Vec<&str>| ListSection {
                title: Some(title.into()),
                items: names
                    .into_iter()
                    .map(|name| {
                        ListItem::new(name.to_lowercase(), name)
                            .with_action(ActionSpec::new("eat", "Eat"))
                    })
                    .collect(),
            };
            View::from(ListView {
                search: SearchBar {
                    filtering: self.filtering,
                    ..SearchBar::default()
                },
                sections: vec![section("Red", red), section("Other", other)],
                empty: Some(EmptyView {
                    title: "No Fruit".into(),
                    description: None,
                    icon: Icon::Emoji {
                        emoji: "🍎".into()
                    },
                }),
                ..ListView::default()
            })
        }

        fn perform(
            &mut self,
            item_id: &str,
            action_id: &str,
            context: &ActionContext,
        ) -> Result<Outcome, ActionError> {
            match (item_id, action_id) {
                ("apple", "eat") => Ok(Outcome::Push(Fruit::boxed(true).0)),
                ("banana", "eat") => Ok(ActionOutcome::Pop.into()),
                ("cherry", "eat") => {
                    self.extra.push("Date");
                    Ok(Outcome::Refresh)
                }
                ("pineapple", "eat") if !context.confirmed => Ok(ActionOutcome::Confirm {
                    confirmation: crate::provider::Confirmation {
                        title: "Eat a whole pineapple?".into(),
                        message: None,
                        confirm_title: "Eat".into(),
                        destructive: false,
                    },
                }
                .into()),
                ("pineapple", "eat") => Ok(ActionOutcome::Close.into()),
                _ => Err(ActionError::Unsupported {
                    item: item_id.into(),
                    action: action_id.into(),
                }),
            }
        }
    }

    fn titles(view: &View) -> Vec<Vec<String>> {
        match view {
            View::List(list) => list
                .sections
                .iter()
                .map(|s| s.items.iter().map(|i| i.title.clone()).collect())
                .collect(),
            View::Grid(grid) => grid
                .sections
                .iter()
                .map(|s| s.items.iter().map(|i| i.title.clone()).collect())
                .collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn filtering_views_are_rendered_once_and_filtered_by_the_host() {
        let host = ViewHost::default();
        let (fruit, renders) = Fruit::boxed(true);
        let handle = host.open(fruit);
        assert_eq!(handle.title, "Fruit");
        assert_eq!(
            titles(&handle.view),
            [vec!["Apple", "Cherry"], vec!["Banana", "Pineapple"]]
        );

        let view = host.search(handle.id, "apple").expect("search");
        // Sections are kept, empty ones dropped; the better match comes first.
        assert_eq!(titles(&view), [vec!["Apple"], vec!["Pineapple"]]);
        let View::List(list) = &view else {
            panic!("list")
        };
        assert_eq!(
            list.sections[0].items[0].match_ranges,
            [TextRange { start: 0, end: 5 }]
        );
        host.search(handle.id, "ban").expect("search");
        host.search(handle.id, "").expect("search");
        assert_eq!(
            renders.load(Ordering::Relaxed),
            1,
            "no render per keystroke"
        );
    }

    #[test]
    fn filtering_that_matches_nothing_drops_the_views_empty_state() {
        let host = ViewHost::default();
        let (fruit, _) = Fruit::boxed(true);
        let handle = host.open(fruit);
        let View::List(none) = host.search(handle.id, "zzz").expect("search") else {
            panic!("list")
        };
        assert!(none.sections.is_empty());
        assert_eq!(none.empty, None, "the bar says that nothing matches");
        let View::List(all) = host.search(handle.id, "").expect("search") else {
            panic!("list")
        };
        assert!(all.empty.is_some());
    }

    #[test]
    fn views_open_with_their_initial_query() {
        let host = ViewHost::default();
        for filtering in [false, true] {
            let (mut fruit, _) = Fruit::boxed(filtering);
            fruit.initial = "ban";
            let handle = host.open(fruit);
            assert_eq!(handle.query, "ban");
            assert_eq!(
                titles(&handle.view).concat(),
                ["Banana"],
                "filtering: {filtering}"
            );
            // Later searches start from there.
            let view = host.search(handle.id, "").expect("search");
            assert_eq!(titles(&view).concat().len(), 4);
        }
        assert_eq!(host.open(Fruit::boxed(false).0).query, "");
    }

    #[test]
    fn other_views_render_for_every_query() {
        let host = ViewHost::default();
        let (fruit, renders) = Fruit::boxed(false);
        let handle = host.open(fruit);
        let view = host.search(handle.id, "an").expect("search");
        assert_eq!(titles(&view), [vec![], vec!["Banana"]]);
        assert_eq!(renders.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn actions_push_pop_refresh_and_confirm() {
        let host = ViewHost::default();
        let handle = host.open(Fruit::boxed(true).0);
        let context = ActionContext::default();

        let pushed = host
            .perform(handle.id, "apple", "eat", &context)
            .expect("push");
        let ActionOutcome::Push { view } = pushed else {
            panic!("expected a push, got {pushed:?}")
        };
        assert_ne!(view.id, handle.id);
        assert_eq!(host.len(), 2);

        assert_eq!(
            host.perform(handle.id, "banana", "eat", &context)
                .expect("pop"),
            ActionOutcome::Pop
        );

        // Refreshing re-renders the view for its current query.
        host.search(handle.id, "da").expect("search");
        let ActionOutcome::Update { view: updated } = host
            .perform(handle.id, "cherry", "eat", &context)
            .expect("refresh")
        else {
            panic!("expected an update")
        };
        assert_eq!(titles(&updated), [vec!["Date"]]);

        let ActionOutcome::Confirm { confirmation } = host
            .perform(handle.id, "pineapple", "eat", &context)
            .expect("confirm")
        else {
            panic!("expected a question")
        };
        assert_eq!(confirmation.confirm_title, "Eat");
        let confirmed = ActionContext {
            confirmed: true,
            ..ActionContext::default()
        };
        assert_eq!(
            host.perform(handle.id, "pineapple", "eat", &confirmed)
                .expect("eat"),
            ActionOutcome::Close
        );
        assert!(host.perform(handle.id, "kiwi", "eat", &context).is_err());
    }

    #[test]
    fn closed_and_unknown_views_are_errors() {
        let host = ViewHost::default();
        let handle = host.open(Fruit::boxed(true).0);
        host.close(handle.id);
        host.close(handle.id);
        assert!(matches!(
            host.search(handle.id, "a"),
            Err(ActionError::ViewNotFound(_))
        ));
        assert!(host.is_empty());
    }

    #[test]
    fn the_oldest_views_close_beyond_the_limit() {
        let host = ViewHost::default();
        let first = host.open(Fruit::boxed(true).0);
        for _ in 0..MAX_OPEN_VIEWS {
            host.open(Fruit::boxed(true).0);
        }
        assert_eq!(host.len(), MAX_OPEN_VIEWS);
        assert!(host.search(first.id, "").is_err());
    }

    struct Colors;

    impl ViewController for Colors {
        fn title(&self) -> String {
            "Colors".into()
        }

        fn render(&mut self, _query: &str) -> View {
            let tile = |name: &str, color: &str, keyword: &str| GridItem {
                id: name.to_lowercase(),
                content: GridContent::Color {
                    color: color.into(),
                },
                title: name.into(),
                subtitle: None,
                keywords: vec![keyword.into()],
                actions: vec![],
            };
            View::from(GridView {
                search: SearchBar {
                    filtering: true,
                    ..SearchBar::default()
                },
                columns: 4,
                sections: vec![GridSection {
                    title: None,
                    items: vec![
                        tile("Crimson", "#dc143c", "red"),
                        tile("Navy", "#000080", "blue"),
                    ],
                }],
                ..GridView::default()
            })
        }

        fn perform(
            &mut self,
            _: &str,
            _: &str,
            context: &ActionContext,
        ) -> Result<Outcome, ActionError> {
            assert!(context.form.is_none(), "grids take no form values");
            Ok(Outcome::Refresh)
        }
    }

    #[test]
    fn grids_filter_by_keywords_too() {
        let host = ViewHost::default();
        let handle = host.open(Box::new(Colors));
        let view = host.search(handle.id, "blue").expect("search");
        assert_eq!(titles(&view), [vec!["Navy"]]);
        let view = host.search(handle.id, "zzz").expect("search");
        assert!(titles(&view).is_empty());
    }

    /// A "Create Snippet" form that remembers what it was asked to do.
    #[derive(Default)]
    struct SnippetForm {
        /// The contexts the controller saw, by action.
        seen: Arc<Mutex<Vec<(String, ActionContext)>>>,
        /// Show a "folder" dropdown after the first refresh.
        with_folder: bool,
    }

    impl ViewController for SnippetForm {
        fn title(&self) -> String {
            "Create Snippet".into()
        }

        fn render(&mut self, _query: &str) -> View {
            let mut fields = vec![
                TextField::new("name", "Name").required().text(),
                TextField::new("keyword", "Keyword").text(),
                TextArea::new("text", "Snippet")
                    .monospace()
                    .required()
                    .into(),
            ];
            if self.with_folder {
                fields.push(
                    Dropdown::new(
                        "folder",
                        "Folder",
                        vec![DropdownOption::new("mail", "Mail")],
                    )
                    .into(),
                );
            }
            View::from(FormView::new(
                fields,
                vec![
                    ActionSpec::new("save", "Create Snippet"),
                    ActionSpec::new("more", "Add Folder"),
                    ActionSpec::new("delete", "Delete Draft").destructive(),
                ],
            ))
        }

        fn perform(
            &mut self,
            item_id: &str,
            action_id: &str,
            context: &ActionContext,
        ) -> Result<Outcome, ActionError> {
            assert_eq!(item_id, "");
            lock(&self.seen).push((action_id.to_owned(), context.clone()));
            let values = context.form.as_ref().expect("forms always get values");
            match action_id {
                "save" => {
                    let keyword = values.text("keyword").expect("checked");
                    if keyword.contains(' ') {
                        return Ok(ActionOutcome::Invalid {
                            errors: FormErrors::new()
                                .with_message("Could not create the snippet")
                                .with_field("keyword", "Keywords can't contain spaces"),
                        }
                        .into());
                    }
                    Ok(ActionOutcome::Pop.into())
                }
                "more" => {
                    self.with_folder = true;
                    Ok(Outcome::Refresh)
                }
                "delete" if !context.confirmed => Ok(ActionOutcome::Confirm {
                    confirmation: crate::provider::Confirmation {
                        title: "Delete the draft?".into(),
                        message: None,
                        confirm_title: "Delete".into(),
                        destructive: true,
                    },
                }
                .into()),
                _ => Ok(ActionOutcome::Close.into()),
            }
        }
    }

    fn submit(values: FormValues) -> ActionContext {
        ActionContext {
            form: Some(values),
            ..ActionContext::default()
        }
    }

    #[test]
    fn forms_reject_missing_required_values_before_the_controller_runs() {
        let host = ViewHost::default();
        let form = SnippetForm::default();
        let seen = Arc::clone(&form.seen);
        let handle = host.open(Box::new(form));
        assert!(matches!(handle.view, View::Form(_)));

        let outcome = host
            .perform(
                handle.id,
                "",
                "save",
                &submit(FormValues::new().with("name", "Sig")),
            )
            .expect("checked");
        let ActionOutcome::Invalid { errors } = outcome else {
            panic!("expected errors, got {outcome:?}")
        };
        assert_eq!(errors.field("text"), Some("Snippet is required"));
        assert_eq!(errors.field("name"), None);
        assert!(lock(&seen).is_empty(), "the controller never saw it");
        assert_eq!(host.len(), 1, "the form stays open");
    }

    #[test]
    fn controllers_reject_values_with_field_errors() {
        let host = ViewHost::default();
        let form = SnippetForm::default();
        let seen = Arc::clone(&form.seen);
        let handle = host.open(Box::new(form));
        let values = FormValues::new()
            .with("name", "Signature")
            .with("keyword", "my sig")
            .with("text", "Best regards");

        let ActionOutcome::Invalid { errors } = host
            .perform(handle.id, "", "save", &submit(values.clone()))
            .expect("performed")
        else {
            panic!("expected errors")
        };
        assert_eq!(
            errors.message.as_deref(),
            Some("Could not create the snippet")
        );
        assert_eq!(
            errors.field("keyword"),
            Some("Keywords can't contain spaces")
        );
        assert_eq!(lock(&seen).len(), 1);

        let fixed = values.with("keyword", "sig");
        assert_eq!(
            host.perform(handle.id, "", "save", &submit(fixed.clone()))
                .expect("saved"),
            ActionOutcome::Pop
        );
        let (_, context) = lock(&seen).pop().expect("seen");
        assert_eq!(context.form, Some(fixed));
    }

    #[test]
    fn other_form_actions_get_unchecked_values_and_keep_them_through_confirmation() {
        let host = ViewHost::default();
        let form = SnippetForm::default();
        let seen = Arc::clone(&form.seen);
        let handle = host.open(Box::new(form));

        // Nothing is filled in, but deleting a draft needs no name.
        let ActionOutcome::Confirm { .. } = host
            .perform(handle.id, "", "delete", &submit(FormValues::new()))
            .expect("asks")
        else {
            panic!("expected a question")
        };
        let confirmed = ActionContext {
            confirmed: true,
            ..submit(FormValues::new().with("keyword", "x"))
        };
        assert_eq!(
            host.perform(handle.id, "", "delete", &confirmed)
                .expect("deleted"),
            ActionOutcome::Close
        );
        let seen = lock(&seen);
        let (_, context) = seen.last().expect("seen");
        let values = context.form.as_ref().expect("values");
        assert!(context.confirmed);
        // Every field has a value, defaults where the bar sent none.
        assert_eq!(values.text("keyword"), Some("x"));
        assert_eq!(values.text("name"), Some(""));
        assert_eq!(values.len(), 3);
    }

    #[test]
    fn submissions_are_checked_against_the_latest_rendering() {
        let host = ViewHost::default();
        let handle = host.open(Box::<SnippetForm>::default());
        let ActionOutcome::Update { view } = host
            .perform(handle.id, "", "more", &submit(FormValues::new()))
            .expect("refreshed")
        else {
            panic!("expected an update")
        };
        let View::Form(form) = &view else {
            panic!("expected a form")
        };
        assert_eq!(form.fields.len(), 4);

        let values = FormValues::new()
            .with("name", "Sig")
            .with("text", "Hi")
            .with("folder", "music");
        let ActionOutcome::Invalid { errors } = host
            .perform(handle.id, "", "save", &submit(values))
            .expect("checked")
        else {
            panic!("expected errors")
        };
        assert_eq!(errors.field("folder"), Some("Choose one of the options"));
    }

    #[test]
    fn values_sent_to_other_views_are_dropped() {
        let host = ViewHost::default();
        let handle = host.open(Box::new(Colors));
        // Colors refreshes on any action; it must not see form values.
        let outcome = host
            .perform(
                handle.id,
                "navy",
                "pick",
                &submit(FormValues::new().with("a", "b")),
            )
            .expect("performed");
        assert!(matches!(outcome, ActionOutcome::Update { .. }));
    }

    #[test]
    fn refresh_at_the_root_keeps_the_bar_open() {
        assert_eq!(
            ViewHost::default().resolve(Outcome::Refresh),
            ActionOutcome::KeepOpen
        );
    }

    /// A filtering list whose rows change on their own, like a running script's output.
    struct Ticker {
        rows: Arc<Mutex<Vec<&'static str>>>,
        notifier: Arc<Mutex<Option<ViewNotifier>>>,
    }

    impl ViewController for Ticker {
        fn title(&self) -> String {
            "Ticker".into()
        }

        fn render(&mut self, _query: &str) -> View {
            let rows = lock(&self.rows).clone();
            View::from(ListView {
                search: SearchBar {
                    filtering: true,
                    ..SearchBar::default()
                },
                sections: vec![ListSection {
                    title: None,
                    items: rows
                        .into_iter()
                        .map(|row| ListItem::new(row.to_lowercase(), row))
                        .collect(),
                }],
                ..ListView::default()
            })
        }

        fn perform(&mut self, _: &str, _: &str, _: &ActionContext) -> Result<Outcome, ActionError> {
            Ok(Outcome::Refresh)
        }

        fn attach(&mut self, notifier: ViewNotifier) {
            *lock(&self.notifier) = Some(notifier);
        }
    }

    #[test]
    fn views_that_change_on_their_own_are_rendered_again_and_reported() {
        let host = ViewHost::default();
        let changed = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&changed);
        host.set_change_listener(move |id| lock(&seen).push(id));
        let rows = Arc::new(Mutex::new(vec!["Apple"]));
        let notifier = Arc::new(Mutex::new(None));
        let handle = host.open(Box::new(Ticker {
            rows: Arc::clone(&rows),
            notifier: Arc::clone(&notifier),
        }));
        let notifier = lock(&notifier).clone().expect("attached before rendering");
        assert_eq!(notifier.id(), handle.id);
        assert_eq!(titles(&handle.view), [["Apple"]]);

        // Without a notification the filtered rendering is reused.
        lock(&rows).push("Apricot");
        let view = host.search(handle.id, "ap").expect("open");
        assert_eq!(titles(&view), [["Apple"]]);

        notifier.notify();
        assert_eq!(*lock(&changed), [handle.id]);
        let view = host.search(handle.id, "ap").expect("open");
        assert_eq!(titles(&view), [["Apple", "Apricot"]]);

        // Notifying after the view closed is harmless.
        host.close(handle.id);
        notifier.notify();
        assert_eq!(lock(&changed).len(), 2);
    }
    /// A paginated list of numbers that records the selections it was told about.
    struct Numbers {
        pages: usize,
        selections: Arc<Mutex<Vec<Option<String>>>>,
        notifier: Arc<Mutex<Option<ViewNotifier>>>,
    }

    impl ViewController for Numbers {
        fn title(&self) -> String {
            "Numbers".into()
        }

        fn render(&mut self, _query: &str) -> View {
            let items = (0..self.pages * 3)
                .map(|n| ListItem::new(n.to_string(), format!("Number {n}")))
                .collect();
            View::from(ListView {
                search: SearchBar {
                    filtering: true,
                    ..SearchBar::default()
                },
                sections: vec![ListSection { title: None, items }],
                pagination: Some(spellbar_protocol::Pagination {
                    has_more: self.pages < 3,
                }),
                ..ListView::default()
            })
        }

        fn perform(&mut self, _: &str, _: &str, _: &ActionContext) -> Result<Outcome, ActionError> {
            Ok(ActionOutcome::KeepOpen.into())
        }

        fn set_selection(&mut self, item_id: Option<&str>) {
            lock(&self.selections).push(item_id.map(str::to_owned));
        }

        fn load_more(&mut self) {
            self.pages += 1;
        }

        fn attach(&mut self, notifier: ViewNotifier) {
            *lock(&self.notifier) = Some(notifier);
        }
    }

    #[test]
    fn pages_load_and_selections_reach_the_controller_once() {
        let host = ViewHost::default();
        let selections = Arc::new(Mutex::new(Vec::new()));
        let notifier = Arc::new(Mutex::new(None));
        let handle = host.open(Box::new(Numbers {
            pages: 1,
            selections: Arc::clone(&selections),
            notifier: Arc::clone(&notifier),
        }));
        assert_eq!(titles(&handle.view)[0].len(), 3);
        let View::List(more) = host.load_more(handle.id).expect("more") else {
            panic!("list")
        };
        assert_eq!(more.sections[0].items.len(), 6);
        assert_eq!(
            more.pagination,
            Some(spellbar_protocol::Pagination { has_more: true })
        );
        // Filtering covers the rows loaded so far.
        assert_eq!(
            titles(&host.search(handle.id, "number 5").expect("search"))[0][0],
            "Number 5"
        );
        let View::List(last) = host.load_more(handle.id).expect("more") else {
            panic!("list")
        };
        assert_eq!(
            last.pagination,
            Some(spellbar_protocol::Pagination { has_more: false })
        );

        host.select(handle.id, Some("1")).expect("select");
        host.select(handle.id, Some("1")).expect("select");
        host.select(handle.id, Some("2")).expect("select");
        host.select(handle.id, None).expect("select");
        assert_eq!(
            *lock(&selections),
            [Some("1".to_owned()), Some("2".to_owned()), None]
        );
        assert!(host.select(ViewId(999), None).is_err());

        // Toasts reach the listener while it shows them.
        let shown = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&shown);
        host.set_toast_listener(move |id, toast| {
            lock(&seen).push((id, toast.map(|(style, text)| (style, text.to_owned()))));
            true
        });
        let notifier = lock(&notifier).clone().expect("attached");
        assert!(notifier.toast(Some((ToastStyle::Success, "Saved"))));
        assert!(notifier.toast(None));
        assert_eq!(
            *lock(&shown),
            [
                (handle.id, Some((ToastStyle::Success, "Saved".to_owned()))),
                (handle.id, None)
            ]
        );
        assert!(host.is_open(handle.id));
        host.close(handle.id);
        assert!(!host.is_open(handle.id));
    }
}
