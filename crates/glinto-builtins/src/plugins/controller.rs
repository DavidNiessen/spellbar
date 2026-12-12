//! Views of `view` commands in the bar: the latest tree the plugin rendered, checked and
//! shown like any built-in view, with its actions and callbacks run in the plugin.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use glinto_core::protocol::DetailView;
use glinto_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, ToastStyle, View, ViewController,
    ViewNotifier,
};
use glinto_plugin::PluginId;
use serde_json::Value;

use super::view::{PluginView, RowAction, parse_view};
use super::{Plugins, lock};

/// Where a view is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewKind {
    /// In the bar.
    Bar,
    /// As the menu of a tray icon.
    Tray,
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

/// A view a plugin rendered, open in the bar. Closing it lets the plugin unmount it.
pub(super) struct PluginViewController {
    plugins: Plugins,
    plugin: PluginId,
    command: String,
    title: String,
    view: u64,
    state: Arc<ViewState>,
    parsed: Result<PluginView, String>,
    /// The search text the plugin was last told about.
    query: String,
}

impl PluginViewController {
    pub fn new(
        plugins: Plugins,
        plugin: PluginId,
        command: &str,
        title: &str,
        view: u64,
        state: Arc<ViewState>,
    ) -> Self {
        let mut controller = Self {
            plugins,
            plugin,
            command: command.to_owned(),
            title: title.to_owned(),
            view,
            state,
            parsed: Err(String::new()),
            query: String::new(),
        };
        controller.refresh();
        controller
    }

    /// Checks the latest content if it changed.
    fn refresh(&mut self) {
        if !self.state.take_changed() {
            return;
        }
        self.parsed = parse_view(&self.state.content(), &self.state.root).map_err(|error| {
            log::warn!(
                "plugin {} rendered a view with a problem: {error}",
                self.plugin
            );
            error.to_string()
        });
    }

    /// Runs a handler of the view with `args`, then turns what the plugin asked for into an
    /// outcome.
    fn run_handler(&mut self, handler: u64, args: Vec<Value>) -> Outcome {
        let changed_before = self.state.changed.load(Ordering::Acquire);
        let outcome =
            self.plugins
                .run_in_view(&self.plugin, &self.command, self.view, handler, args);
        match outcome {
            Some(outcome) => outcome,
            None if changed_before || self.state.changed.load(Ordering::Acquire) => {
                Outcome::Refresh
            }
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
                    .open_for(&self.plugin, &self.command, &target, false)
            }
            RowAction::Reveal(target) => {
                self.plugins
                    .open_for(&self.plugin, &self.command, &target, true)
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
        self.state.attach(notifier);
    }
}

impl Drop for PluginViewController {
    fn drop(&mut self) {
        self.plugins.close_view(&self.plugin, self.view);
    }
}
