//! Views of `view` commands in the bar: the latest tree the plugin rendered, checked and
//! shown like any built-in view, with its actions and callbacks run in the plugin.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value};
use spellbar_core::protocol::DetailView;
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, ToastStyle, View, ViewController, ViewId,
    ViewNotifier,
};
use spellbar_plugin::PluginId;

use super::view::{PluginView, RowAction, parse_view};
use super::{Plugins, lock};

/// Where a view is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewKind {
    /// In the bar.
    Bar,
    /// As the menu of a tray icon.
    Tray,
    /// As a widget's card.
    Widget,
}

/// The latest content of a view the app shows; the plugin replaces it when it renders again.
pub(super) struct ViewState {
    content: Mutex<Value>,
    changed: AtomicBool,
    notifier: Mutex<Option<ViewNotifier>>,
    pub kind: ViewKind,
    /// The plugin's folder, where its images are.
    pub root: PathBuf,
}

impl ViewState {
    pub fn new(content: Value, kind: ViewKind, root: PathBuf) -> Self {
        Self {
            content: Mutex::new(content),
            changed: AtomicBool::new(true),
            notifier: Mutex::new(None),
            kind,
            root,
        }
    }

    /// The plugin rendered again.
    pub fn set(&self, content: Value) {
        *lock(&self.content) = content;
        self.changed.store(true, Ordering::Release);
        if let Some(notifier) = lock(&self.notifier).as_ref() {
            notifier.notify();
        }
    }

    pub fn content(&self) -> Value {
        lock(&self.content).clone()
    }

    /// Whether the content changed since the last call.
    fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }

    fn attach(&self, notifier: ViewNotifier) {
        *lock(&self.notifier) = Some(notifier);
    }

    /// Shows a toast with the view, if the bar shows it; see [`ViewNotifier::toast`].
    pub fn toast(&self, toast: Option<(ToastStyle, &str)>) -> bool {
        lock(&self.notifier)
            .clone()
            .is_some_and(|notifier| notifier.toast(toast))
    }
}

/// A view of a plugin open in the bar, bound to the plugin's view that renders it. A reload
/// of the plugin binds it to a new rendering in the new runtime, or marks it gone.
pub(super) struct LiveView {
    pub plugin: PluginId,
    pub command: String,
    /// The arguments of the run that opened it; `None` for views a plugin pushed, which
    /// cannot be opened again.
    pub launch: Option<Map<String, Value>>,
    binding: Mutex<(u64, Arc<ViewState>)>,
    /// The bar's view, once it opened.
    notifier: Mutex<Option<ViewNotifier>>,
    /// Counts rebindings.
    generation: AtomicU64,
    /// The plugin was reloaded and this view could not be shown again.
    gone: AtomicBool,
}

impl LiveView {
    pub fn new(
        plugin: PluginId,
        command: &str,
        launch: Option<Map<String, Value>>,
        view: u64,
        state: Arc<ViewState>,
    ) -> Self {
        Self {
            plugin,
            command: command.to_owned(),
            launch,
            binding: Mutex::new((view, state)),
            notifier: Mutex::new(None),
            generation: AtomicU64::new(0),
            gone: AtomicBool::new(false),
        }
    }

    /// The plugin's view number.
    pub fn view(&self) -> u64 {
        lock(&self.binding).0
    }

    fn state(&self) -> Arc<ViewState> {
        Arc::clone(&lock(&self.binding).1)
    }

    /// The bar's view, once it opened.
    pub fn bar_view(&self) -> Option<ViewId> {
        lock(&self.notifier).as_ref().map(ViewNotifier::id)
    }

    /// Shows the plugin's new rendering `view` in place of the old one.
    pub fn rebind(&self, view: u64, state: Arc<ViewState>) {
        let notifier = lock(&self.notifier).clone();
        if let Some(notifier) = &notifier {
            state.attach(notifier.clone());
        }
        *lock(&self.binding) = (view, state);
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Some(notifier) = notifier {
            notifier.notify();
        }
    }

    /// The view cannot be shown again; the bar closes it.
    pub fn set_gone(&self) {
        self.gone.store(true, Ordering::Release);
    }

    pub fn is_gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }
}

/// A view a plugin rendered, open in the bar. Closing it lets the plugin unmount it.
pub(super) struct PluginViewController {
    plugins: Plugins,
    live: Arc<LiveView>,
    title: String,
    parsed: Result<PluginView, String>,
    /// The search text the plugin was last told about.
    query: String,
    /// The binding of `live` that `parsed` and `query` belong to.
    generation: u64,
}

impl PluginViewController {
    pub fn new(plugins: Plugins, live: Arc<LiveView>, title: &str) -> Self {
        let mut controller = Self {
            plugins,
            live,
            title: title.to_owned(),
            parsed: Err(String::new()),
            query: String::new(),
            generation: 0,
        };
        controller.refresh();
        controller
    }

    /// Checks the latest content if it changed.
    fn refresh(&mut self) {
        let generation = self.live.generation.load(Ordering::Acquire);
        if generation != self.generation {
            // A new runtime renders the view: it has not been told the search text yet.
            self.generation = generation;
            self.query.clear();
        }
        let state = self.live.state();
        if !state.take_changed() {
            return;
        }
        self.parsed = parse_view(&state.content(), &state.root).map_err(|error| {
            log::warn!(
                "plugin {} rendered a view with a problem: {error}",
                self.live.plugin
            );
            error.to_string()
        });
    }

    /// Runs a handler of the view with `args`, then turns what the plugin asked for into an
    /// outcome.
    fn run_handler(&mut self, handler: u64, args: Vec<Value>) -> Outcome {
        if self.live.is_gone() {
            return ActionOutcome::KeepOpen.into();
        }
        let state = self.live.state();
        let changed_before = state.changed.load(Ordering::Acquire);
        let outcome = self.plugins.run_in_view(
            &self.live.plugin,
            &self.live.command,
            self.live.view(),
            handler,
            args,
        );
        match outcome {
            Some(outcome) => outcome,
            None if changed_before || state.changed.load(Ordering::Acquire) => Outcome::Refresh,
            None => ActionOutcome::KeepOpen.into(),
        }
    }
}

impl ViewController for PluginViewController {
    fn title(&self) -> String {
        self.parsed
            .as_ref()
            .ok()
            .and_then(|view| view.title.clone())
            .unwrap_or_else(|| self.title.clone())
    }

    fn render(&mut self, query: &str) -> View {
        self.refresh();
        let on_search = self
            .parsed
            .as_ref()
            .ok()
            .and_then(|view| view.callbacks.search_text);
        if let Some(handler) = on_search
            && query != self.query
        {
            query.clone_into(&mut self.query);
            // What the plugin asks for while it filters (a toast) is shown with its view.
            let _ = self.run_handler(handler, vec![Value::String(query.to_owned())]);
        }
        self.refresh();
        match &self.parsed {
            Ok(view) => view.view.clone(),
            Err(problem) => DetailView {
                markdown: format!(
                    "# This view cannot be shown\n\n{}\n\nThe plugin's view has a problem; \
                     its developer can fix it.",
                    problem.replace('\n', " ")
                ),
                ..DetailView::default()
            }
            .into(),
        }
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let unsupported = || ActionError::Unsupported {
            item: item_id.to_owned(),
            action: action_id.to_owned(),
        };
        let target = self
            .parsed
            .as_ref()
            .ok()
            .and_then(|view| {
                view.actions
                    .get(&(item_id.to_owned(), action_id.to_owned()))
                    .cloned()
            })
            .ok_or_else(unsupported)?;
        Ok(match target {
            RowAction::Copy(text) => ActionOutcome::CopyText { text }.into(),
            RowAction::Paste(text) => ActionOutcome::PasteText { text }.into(),
            RowAction::OpenUrl(target) | RowAction::Open(target) => {
                self.plugins
                    .open_for(&self.live.plugin, &self.live.command, &target, false)
            }
            RowAction::Reveal(target) => {
                self.plugins
                    .open_for(&self.live.plugin, &self.live.command, &target, true)
            }
            RowAction::Handler(handler) => {
                let args = match &context.form {
                    Some(values) => vec![serde_json::to_value(values).unwrap_or(Value::Null)],
                    None => Vec::new(),
                };
                self.run_handler(handler, args)
            }
        })
    }

    fn set_dropdown(&mut self, value: &str) {
        let on_change = self
            .parsed
            .as_ref()
            .ok()
            .and_then(|view| view.callbacks.dropdown);
        if let Some(handler) = on_change {
            let _ = self.run_handler(handler, vec![Value::String(value.to_owned())]);
            self.refresh();
        }
    }

    fn set_selection(&mut self, item_id: Option<&str>) {
        let on_selection = self
            .parsed
            .as_ref()
            .ok()
            .and_then(|view| view.callbacks.selection);
        if let Some(handler) = on_selection {
            let id = item_id.map_or(Value::Null, |id| Value::String(id.to_owned()));
            let _ = self.run_handler(handler, vec![id]);
        }
    }

    fn load_more(&mut self) {
        let on_load_more = self
            .parsed
            .as_ref()
            .ok()
            .and_then(|view| view.callbacks.load_more);
        if let Some(handler) = on_load_more {
            let _ = self.run_handler(handler, Vec::new());
            self.refresh();
        }
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.live.state().attach(notifier.clone());
        *lock(&self.live.notifier) = Some(notifier);
    }
}

impl Drop for PluginViewController {
    fn drop(&mut self) {
        // A view gone with a reload belonged to the runtime that was dropped.
        if !self.live.is_gone() {
            self.plugins.close_view(&self.live.plugin, self.live.view());
        }
    }
}
