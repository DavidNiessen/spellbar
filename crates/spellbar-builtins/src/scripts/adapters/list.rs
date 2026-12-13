//! The list of a `list` or `dmenu` script.

use std::sync::{Arc, Mutex};

use spellbar_core::protocol::View;
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, ViewController, ViewNotifier,
};

use super::items::{ActionKind, ScriptAction, ScriptItem, ScriptList, ViewOptions};
use super::{ACTION_TIMEOUT, LIST_TIMEOUT, carry_out, failure, run_once};
use crate::scripts::header::Filter;
use crate::scripts::run::{Event, Invocation, ScriptRun, Status};
use crate::scripts::{Script, ViewCell, invocation, lock};

/// What the script prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// A JSON item list (`list` mode).
    Json,
    /// One choice per line (`dmenu` mode).
    Lines,
}

impl Format {
    fn adapter(self) -> &'static str {
        match self {
            Self::Json => "list",
            Self::Lines => "dmenu",
        }
    }

    /// The list in `text`.
    fn parse(self, text: &str) -> Result<ScriptList, String> {
        match self {
            Self::Json => ScriptList::parse(text),
            Self::Lines => Ok(lines(text)),
        }
    }
}

/// The rows of a dmenu script's output: one per line with text, each handing its line back.
fn lines(text: &str) -> ScriptList {
    ScriptList {
        items: text
            .lines()
            .map(|line| line.trim_end_matches('\r'))
            .filter(|line| !line.trim().is_empty())
            .take(super::items::MAX_ITEMS)
            .map(|line| ScriptItem {
                title: line.to_owned(),
                arg: Some(line.to_owned()),
                actions: vec![ScriptAction {
                    title: "Choose".into(),
                    kind: ActionKind::Run,
                    value: None,
                    shortcut: None,
                }],
                ..ScriptItem::default()
            })
            .collect(),
        ..ScriptList::default()
    }
}

#[derive(Debug, Default)]
struct State {
    list: ScriptList,
    failure: Option<String>,
    loading: bool,
    /// Counts runs, so a late answer to an older query is ignored.
    generation: u64,
}

/// The rows a `list` or `dmenu` script printed. Closing the view stops a script still
/// printing.
pub struct AdapterListView {
    script: Arc<Script>,
    args: Vec<String>,
    format: Format,
    filter: Filter,
    title: String,
    state: Arc<Mutex<State>>,
    run: Option<Arc<ScriptRun>>,
    /// The query the script last ran with (`filter script`); `None` before the first run.
    query: Option<String>,
    /// The rows were given (the answer to a chosen row), so the script is not run.
    fixed: bool,
    notifier: Arc<ViewCell>,
}

impl std::fmt::Debug for AdapterListView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdapterListView")
            .field("script", &self.script.path)
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

impl AdapterListView {
    /// The list of `script`, run with `args` when the view opens.
    pub fn new(script: Arc<Script>, args: Vec<String>, format: Format) -> Self {
        let filter = match format {
            Format::Json => script.header.as_ref().map(|h| h.filter).unwrap_or_default(),
            Format::Lines => Filter::Spellbar,
        };
        Self {
            title: script.title(),
            script,
            args,
            format,
            filter,
            state: Arc::new(Mutex::new(State {
                loading: true,
                ..State::default()
            })),
            run: None,
            query: None,
            fixed: false,
            notifier: Arc::new(Mutex::new(None)),
        }
    }

    /// Rows the script already printed, such as its answer to a chosen row.
    fn with_list(
        script: Arc<Script>,
        args: Vec<String>,
        format: Format,
        title: String,
        list: ScriptList,
    ) -> Self {
        let mut view = Self::new(script, args, format);
        view.title = title;
        view.filter = Filter::Spellbar;
        view.fixed = true;
        *lock(&view.state) = State {
            list,
            ..State::default()
        };
        view
    }

    fn invocation(&self, extra: Option<&str>, env: Vec<(String, String)>) -> Invocation {
        let mut args = self.args.clone();
        args.extend(extra.map(ToOwned::to_owned));
        let mut invocation = invocation(&self.script, args);
        invocation
            .env
            .push(("SPELLBAR_ADAPTER".into(), self.format.adapter().into()));
        invocation.env.extend(env);
        invocation
    }

    /// Runs the script for its rows; `query` is passed when the script filters.
    fn start(&mut self, query: &str) {
        if let Some(run) = self.run.take() {
            run.stop();
        }
        let generation = {
            let mut state = lock(&self.state);
            state.generation += 1;
            state.loading = true;
            state.generation
        };
        let filtering_script = self.filter == Filter::Script;
        let invocation = if filtering_script {
            self.invocation(
                Some(query),
                vec![("SPELLBAR_QUERY".into(), query.to_owned())],
            )
        } else {
            self.invocation(None, Vec::new())
        };
        let state = Arc::downgrade(&self.state);
        let notifier = Arc::downgrade(&self.notifier);
        let format = self.format;
        self.run = Some(ScriptRun::start(
            invocation,
            Some(LIST_TIMEOUT),
            move |run, event| {
                if event != Event::Finished {
                    return;
                }
                let Some(state) = state.upgrade() else {
                    return;
                };
                let mut state = lock(&state);
                if state.generation != generation {
                    return;
                }
                state.loading = false;
                let summary = run.summary();
                if summary.status == Status::Succeeded {
                    match format.parse(&run.stdout().0) {
                        Ok(list) => {
                            state.list = list;
                            state.failure = None;
                        }
                        Err(message) => {
                            state.list = ScriptList::default();
                            state.failure = Some(message);
                        }
                    }
                } else if summary.status != Status::Stopped {
                    state.list = ScriptList::default();
                    state.failure = Some(summary.failure());
                }
                drop(state);
                if let Some(cell) = notifier.upgrade()
                    && let Some(notifier) = lock(&cell).as_ref()
                {
                    notifier.notify();
                }
            },
        ));
    }

    /// Hands a chosen row's value back to the script and shows what it answers.
    fn run_row(&self, item: &ScriptItem, value: &str) -> Outcome {
        let env = match self.format {
            Format::Lines => vec![("SPELLBAR_CHOICE".into(), value.to_owned())],
            Format::Json => vec![
                ("SPELLBAR_ACTION".into(), "run".into()),
                ("SPELLBAR_ARG".into(), value.to_owned()),
            ],
        };
        let mut invocation = self.invocation(Some(value), env);
        if self.format == Format::Lines {
            // dmenu programs write the choice to standard output; the script may read it.
            invocation.stdin = Some(format!("{value}\n"));
        }
        let output = match run_once(invocation, ACTION_TIMEOUT) {
            Ok(output) => output,
            Err(message) => return failure(message),
        };
        if output.trim().is_empty() {
            return ActionOutcome::Close.into();
        }
        // One line from a dmenu script is a message; more lines are the next choices.
        let lines = output
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count();
        let message = self.format == Format::Lines && lines == 1;
        if !message && let Ok(list) = self.format.parse(&output) {
            return Outcome::Push(Box::new(Self::with_list(
                Arc::clone(&self.script),
                self.args.clone(),
                self.format,
                item.title.clone(),
                list,
            )));
        }
        // Not a list: a message for the user, such as "Done".
        let line = output
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default();
        ActionOutcome::Hud {
            message: crate::scripts::output::shorten(line, 80),
        }
        .into()
    }
}

impl Drop for AdapterListView {
    fn drop(&mut self) {
        if let Some(run) = &self.run {
            run.stop();
        }
    }
}

impl ViewController for AdapterListView {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        *lock(&self.notifier) = Some(notifier);
    }

    fn render(&mut self, query: &str) -> View {
        if !self.fixed {
            let wanted = match self.filter {
                Filter::Spellbar => "",
                Filter::Script => query,
            };
            if self.query.as_deref() != Some(wanted) {
                self.query = Some(wanted.to_owned());
                self.start(wanted);
            }
        }
        let state = lock(&self.state);
        state
            .list
            .view(
                self.script.folder(),
                ViewOptions {
                    filtering: self.filter == Filter::Spellbar,
                    loading: state.loading,
                    failure: state.failure.as_deref(),
                    run_first: false,
                },
            )
            .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let item = lock(&self.state)
            .list
            .get(item_id)
            .cloned()
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let action = item
            .action(action_id, false)
            .ok_or_else(|| ActionError::Unsupported {
                item: item_id.to_owned(),
                action: action_id.to_owned(),
            })?;
        let value = action.value.clone().unwrap_or_else(|| item.value());
        match action.kind {
            ActionKind::Run => Ok(self.run_row(&item, &value)),
            kind => carry_out(kind, value, self.script.folder()),
        }
    }
}
