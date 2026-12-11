//! Views pushed onto the bar by commands, and the host that keeps them.
//!
//! A [`ViewController`] owns a view's state and renders it as a [`View`] tree. The
//! [`ViewHost`] keeps the open controllers, filters their rows with the root search scorer
//! when they ask for it (the UI never filters), runs their actions and turns what those
//! actions lead to into [`ActionOutcome`]s for the app.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glinto_protocol::{GridItem, ListItem, TextRange, View};
use serde::{Deserialize, Serialize};

use crate::item::Item;
use crate::matching::PreparedItems;
use crate::provider::{ActionContext, ActionError, ActionOutcome, Outcome};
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
    /// The view, rendered for an empty query.
    pub view: View,
}

/// The state and behaviour of one view.
///
/// Calls for one view never overlap, but they may come from different threads and an action
/// may block (it runs off the UI thread).
pub trait ViewController: Send {
    /// Navigation title.
    fn title(&self) -> String;

    /// Renders the view. Views whose search bar filters ([`glinto_protocol::SearchBar`]
    /// `filtering`) are rendered with an empty query and filtered by the host; the others are
    /// rendered again for every query.
    fn render(&mut self, query: &str) -> View;

    /// Runs an action of a row (or of the view itself for detail views, whose actions have
    /// no row: `item_id` is then empty).
    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError>;

    /// The user picked another value in the search bar dropdown.
    fn set_dropdown(&mut self, _value: &str) {}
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
        }
    }

    /// Number of open views.
    pub fn len(&self) -> usize {
        lock(&self.views).len()
    }

    /// Whether no view is open.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Opens a view and renders it for an empty query.
    pub fn open(&self, mut controller: Box<dyn ViewController>) -> ViewHandle {
        let id = ViewId(self.next_id.fetch_add(1, Ordering::Relaxed));
        let title = controller.title();
        let view = controller.render("");
        let mut slot = Slot {
            controller,
            query: String::new(),
            filter: None,
        };
        let view = Self::present(&mut slot, view);
        let mut views = lock(&self.views);
        while views.len() >= MAX_OPEN_VIEWS {
            let Some((&oldest, _)) = views.first_key_value() else {
                break;
            };
            log::warn!("closing view {oldest}: too many open views");
            views.remove(&oldest);
        }
        views.insert(id, Arc::new(Mutex::new(slot)));
        ViewHandle { id, title, view }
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

    /// Runs an action of a row of a view.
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
        } = slot;
        if filter.is_none() {
            let view = controller.render(query);
            if !filters(&view) {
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
        if filters(&view) {
            slot.filter = Some(Filter {
                view: view.clone(),
                prepared: None,
            });
        }
        view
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
        }
        // Detail views have no search bar, so they never filter.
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
    use glinto_protocol::{
        ActionSpec, GridContent, GridSection, GridView, ListSection, ListView, SearchBar,
    };

    use super::*;

    /// A list of fruit that counts renders and can push, pop and refresh.
    struct Fruit {
        renders: Arc<AtomicU32>,
        filtering: bool,
        extra: Vec<&'static str>,
    }

    impl Fruit {
        fn boxed(filtering: bool) -> (Box<Self>, Arc<AtomicU32>) {
            let renders = Arc::new(AtomicU32::new(0));
            let fruit = Box::new(Self {
                renders: Arc::clone(&renders),
                filtering,
                extra: Vec::new(),
            });
            (fruit, renders)
        }
    }

    impl ViewController for Fruit {
        fn title(&self) -> String {
            "Fruit".into()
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

        fn perform(&mut self, _: &str, _: &str, _: &ActionContext) -> Result<Outcome, ActionError> {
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

    #[test]
    fn refresh_at_the_root_keeps_the_bar_open() {
        assert_eq!(
            ViewHost::default().resolve(Outcome::Refresh),
            ActionOutcome::KeepOpen
        );
    }
}
