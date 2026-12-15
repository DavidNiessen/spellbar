//! The bar's views of workflows: a run as it goes, what a run shows, the list of workflows
//! and the run history.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use spellbar_core::protocol::{
    ActionSpec as Action, DetailView, EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView,
    Metadata, SearchBar, View,
};
use spellbar_core::{
    Accessory, ActionContext, ActionError, ActionOutcome, Outcome, ToastStyle, ViewController,
    ViewNotifier,
};
use spellbar_flows::{
    Cancel, Effect, Observer, Plan, RunRecord, RunStatus, Shown, Start, Step, StepRecord,
    StepStatus, StepType, TriggerType, Workflow,
};

use super::{EDIT, HISTORY, REVEAL, RUN, Workflows, icon, lock};
use crate::scripts::adapters::{ActionKind, ScriptList, ViewOptions, carry_out};

const COPY: &str = "copy";
const PASTE: &str = "paste";
const STOP: &str = "stop";
const RUN_AGAIN: &str = "run-again";

type Notifier = Arc<Mutex<Option<ViewNotifier>>>;

fn notify(cell: &Notifier) {
    if let Some(notifier) = lock(cell).as_ref() {
        notifier.notify();
    }
}

/// What a `show` step shows: Markdown, or a list of rows (lines, or a JSON item list).
#[derive(Debug)]
pub struct ShownView {
    shown: Shown,
    list: ScriptList,
}

impl ShownView {
    /// A view of `shown`.
    pub fn new(shown: Shown) -> Self {
        let list = if shown.list {
            ScriptList::parse(&shown.text).unwrap_or_else(|_| lines(&shown.text))
        } else {
            ScriptList::default()
        };
        Self { shown, list }
    }

    /// Renders the view; `heading` is the title of the view it shows in, when that is not
    /// this one's own: a detail then starts with its own title, which would go unseen.
    fn render_in(&self, heading: Option<&str>) -> View {
        if self.shown.list {
            let folder = std::env::home_dir().unwrap_or_default();
            return self
                .list
                .view(
                    &folder,
                    ViewOptions {
                        filtering: true,
                        ..ViewOptions::default()
                    },
                )
                .into();
        }
        let title = self.shown.title.trim();
        let markdown = match heading {
            Some(heading) if !title.is_empty() && title != heading.trim() => {
                format!("## {title}\n\n{}", self.shown.text)
            }
            _ => self.shown.text.clone(),
        };
        DetailView {
            markdown,
            metadata: Vec::new(),
            actions: vec![
                Action::new(COPY, "Copy").with_shortcut("Enter"),
                Action::new(PASTE, "Paste").with_shortcut("mod+Enter"),
            ],
            loading: false,
        }
        .into()
    }

    fn perform(&self, item_id: &str, action_id: &str) -> Result<Outcome, ActionError> {
        if !self.shown.list {
            return match action_id {
                COPY => Ok(ActionOutcome::CopyText {
                    text: self.shown.text.clone(),
                }
                .into()),
                PASTE => Ok(ActionOutcome::PasteText {
                    text: self.shown.text.clone(),
                }
                .into()),
                other => Err(unsupported(item_id, other)),
            };
        }
        let item = self
            .list
            .get(item_id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let action = item
            .action(action_id, false)
            .ok_or_else(|| unsupported(item_id, action_id))?;
        let value = action.value.clone().unwrap_or_else(|| item.value());
        let kind = match action.kind {
            // There is no script to hand the row back to.
            ActionKind::Run => ActionKind::Copy,
            kind => kind,
        };
        let folder = std::env::home_dir().unwrap_or_default();
        carry_out(kind, value, &folder)
    }
}

impl ViewController for ShownView {
    fn title(&self) -> String {
        self.shown.title.clone()
    }

    fn render(&mut self, _query: &str) -> View {
        self.render_in(None)
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        ShownView::perform(self, item_id, action_id)
    }
}

/// One row per line with text, each copied by Enter.
fn lines(text: &str) -> ScriptList {
    ScriptList::from_value(serde_json::Value::Array(
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::Value::String(line.to_owned()))
            .collect(),
    ))
}

fn unsupported(item: &str, action: &str) -> ActionError {
    ActionError::Unsupported {
        item: item.to_owned(),
        action: action.to_owned(),
    }
}

/// The state of a run the bar follows.
#[derive(Debug, Default)]
struct Progress {
    steps: Vec<(String, StepType, Option<StepRecord>)>,
    current: Option<usize>,
    shown: Option<ShownView>,
    record: Option<RunRecord>,
    output: String,
}

struct Follower {
    progress: Arc<Mutex<Progress>>,
    notifier: Notifier,
}

impl Observer for Follower {
    fn step_started(&self, index: usize, _step: &Step) {
        lock(&self.progress).current = Some(index);
        notify(&self.notifier);
    }

    fn step_finished(&self, index: usize, record: &StepRecord, _output: &str) {
        if let Some(step) = lock(&self.progress).steps.get_mut(index) {
            step.2 = Some(record.clone());
        }
        notify(&self.notifier);
    }
}

/// A workflow run from the bar that shows something there: its steps as they go, then what
/// it shows. Closing the view stops the run if it still goes.
pub struct RunView {
    workflows: Arc<Workflows>,
    workflow: Arc<Workflow>,
    plan: Arc<Plan>,
    start: Start,
    progress: Arc<Mutex<Progress>>,
    cancel: Cancel,
    notifier: Notifier,
}

impl std::fmt::Debug for RunView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunView")
            .field("workflow", &self.workflow.id)
            .finish_non_exhaustive()
    }
}

impl RunView {
    /// Starts `plan` and follows it.
    pub(crate) fn start(
        workflows: Arc<Workflows>,
        workflow: Arc<Workflow>,
        plan: Arc<Plan>,
        start: Start,
    ) -> Self {
        let mut view = Self {
            workflows,
            workflow,
            plan,
            start,
            progress: Arc::new(Mutex::new(Progress::default())),
            cancel: Cancel::new(),
            notifier: Arc::new(Mutex::new(None)),
        };
        view.launch();
        view
    }

    fn launch(&mut self) {
        self.cancel = Cancel::new();
        *lock(&self.progress) = Progress {
            steps: self
                .plan
                .steps
                .iter()
                .map(|step| (step.label.clone(), step.kind, None))
                .collect(),
            ..Progress::default()
        };
        let workflows = Arc::clone(&self.workflows);
        let id = self.workflow.id.clone();
        let plan = Arc::clone(&self.plan);
        let start = self.start.clone();
        let cancel = self.cancel.clone();
        let progress = Arc::clone(&self.progress);
        let notifier = Arc::clone(&self.notifier);
        let run = workflows.begin(&id, &cancel);
        let spawned = std::thread::Builder::new()
            .name("workflow-run".into())
            .spawn(move || {
                let shown = Arc::downgrade(&progress);
                let shown_notifier = Arc::clone(&notifier);
                let performer = Arc::downgrade(&workflows);
                let host = workflows.host(move |effect| match effect {
                    // Shown here, in place of the run's steps.
                    Effect::Show(shown_text) => {
                        if let Some(progress) = shown.upgrade() {
                            lock(&progress).shown = Some(ShownView::new(shown_text));
                            notify(&shown_notifier);
                        }
                        Ok(())
                    }
                    effect => match performer.upgrade() {
                        Some(workflows) => workflows.perform_effect(effect),
                        None => Err("Spellbar is shutting down".into()),
                    },
                });
                let follower = Follower {
                    progress: Arc::clone(&progress),
                    notifier: Arc::clone(&notifier),
                };
                let outcome = spellbar_flows::run(&id, &plan, &start, &host, &follower, &cancel);
                {
                    let mut progress = lock(&progress);
                    progress.current = None;
                    progress.record = Some(outcome.record.clone());
                    progress.output = outcome.output;
                }
                notify(&notifier);
                workflows.end(&id, run, &outcome.record, true);
            });
        if let Err(error) = spawned {
            log::warn!("could not run workflow {}: {error}", self.workflow.id);
        }
    }

    fn markdown(progress: &Progress) -> String {
        let mut text = String::new();
        for (index, (label, kind, record)) in progress.steps.iter().enumerate() {
            let mark = match record.as_ref().map(|record| record.status) {
                Some(StepStatus::Succeeded) => "✓",
                Some(StepStatus::Skipped) => "–",
                Some(StepStatus::Failed) => "✗",
                Some(StepStatus::Stopped) => "■",
                None if progress.current == Some(index) => "…",
                None => "○",
            };
            let _ = write!(text, "{mark} **{label}** · {}", kind.name());
            if let Some(record) = record {
                let _ = write!(text, " · {} ms", record.millis);
                if let Some(error) = &record.error {
                    let _ = write!(text, "\n  {error}");
                }
            }
            text.push_str("\n\n");
        }
        if let Some(record) = &progress.record
            && !progress.output.trim().is_empty()
            && record.status == RunStatus::Succeeded
        {
            text.push_str("---\n\n");
            text.push_str(&crate::scripts::output::code_block(&progress.output));
        }
        text
    }
}

impl Drop for RunView {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl ViewController for RunView {
    fn title(&self) -> String {
        self.workflow.name()
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        *lock(&self.notifier) = Some(notifier);
    }

    fn render(&mut self, _query: &str) -> View {
        let progress = lock(&self.progress);
        if let Some(shown) = &progress.shown {
            return shown.render_in(Some(&self.workflow.name()));
        }
        let running = progress.record.is_none();
        let mut metadata = vec![Metadata::Label {
            title: "Status".into(),
            text: progress.record.as_ref().map_or_else(
                || "Running".to_owned(),
                |record| status_label(record.status).to_owned(),
            ),
        }];
        if let Some(error) = progress
            .record
            .as_ref()
            .and_then(|record| record.error.clone())
        {
            metadata.push(Metadata::Label {
                title: "Problem".into(),
                text: error,
            });
        }
        let mut actions = vec![Action::new(COPY, "Copy Output").with_shortcut("Enter")];
        if running {
            actions.push(Action::new(STOP, "Stop Workflow").with_shortcut("mod+."));
        } else {
            actions.push(Action::new(RUN_AGAIN, "Run Again").with_shortcut("mod+r"));
        }
        actions.push(Action::new(EDIT, "Edit Workflow").with_shortcut("mod+e"));
        DetailView {
            markdown: Self::markdown(&progress),
            metadata,
            actions,
            loading: running,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        {
            let progress = lock(&self.progress);
            if let Some(shown) = &progress.shown {
                return shown.perform(item_id, action_id);
            }
        }
        match action_id {
            COPY => {
                let output = lock(&self.progress).output.clone();
                if output.trim().is_empty() {
                    return Ok(ActionOutcome::Toast {
                        style: ToastStyle::Failure,
                        message: "There Is No Output Yet".into(),
                    }
                    .into());
                }
                Ok(ActionOutcome::CopyText { text: output }.into())
            }
            STOP => {
                self.cancel.cancel();
                Ok(Outcome::Refresh)
            }
            RUN_AGAIN => {
                self.launch();
                Ok(Outcome::Refresh)
            }
            EDIT => {
                self.workflows.app.edit(Some(&self.workflow.id));
                Ok(ActionOutcome::Close.into())
            }
            other => Err(unsupported(item_id, other)),
        }
    }
}

fn status_label(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Succeeded => "Finished",
        RunStatus::Stopped => "Stopped by a condition",
        RunStatus::Failed => "Failed",
        RunStatus::Cancelled => "Stopped",
        RunStatus::TimedOut => "Timed Out",
    }
}

fn trigger_label(trigger: Option<TriggerType>) -> &'static str {
    match trigger {
        None => "By hand",
        Some(TriggerType::Keyword) => "From the bar",
        Some(TriggerType::Hotkey) => "Hotkey",
        Some(TriggerType::Schedule) => "Schedule",
        Some(TriggerType::File) => "File change",
        Some(TriggerType::Clipboard) => "Clipboard",
    }
}

/// `Dec 13 at 09:30`, or `09:30` today.
fn when(started_ms: f64) -> String {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "milliseconds since 1970 fit"
    )]
    let ms = started_ms as i64;
    crate::format::relative_time(ms, crate::format::now_ms())
}

/// The Workflows command: every workflow with its triggers, state and last run.
pub struct WorkflowsView {
    workflows: Arc<Workflows>,
    notifier: Notifier,
}

impl std::fmt::Debug for WorkflowsView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkflowsView").finish_non_exhaustive()
    }
}

impl WorkflowsView {
    /// The list.
    pub fn new(workflows: Arc<Workflows>) -> Self {
        Self {
            workflows,
            notifier: Arc::new(Mutex::new(None)),
        }
    }
}

const NEW: &str = "new";
const STOP_RUNS: &str = "stop-runs";
const OPEN_FOLDER: &str = "open-folder";

impl ViewController for WorkflowsView {
    fn title(&self) -> String {
        "Workflows".into()
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        *lock(&self.notifier) = Some(notifier);
    }

    fn render(&mut self, _query: &str) -> View {
        let mut items = Vec::new();
        for workflow in self.workflows.library.workflows().iter() {
            let mut row = ListItem::new(workflow.id.clone(), workflow.name())
                .with_icon(icon(workflow.spec.as_ref()));
            let triggers: Vec<&'static str> = workflow
                .spec
                .iter()
                .flat_map(|spec| spec.triggers.iter())
                .map(|trigger| trigger.kind.name())
                .collect();
            row.subtitle = Some(if triggers.is_empty() {
                "No trigger; run it from here".into()
            } else {
                triggers.join(", ")
            });
            let enabled = workflow.spec.as_ref().is_some_and(|spec| spec.enabled);
            let running = self.workflows.is_running(&workflow.id);
            if running {
                row = row.with_accessory(Accessory::Tag {
                    text: "Running".into(),
                });
            } else if workflow.plan.is_none() {
                row = row.with_accessory(Accessory::Tag {
                    text: "Error".into(),
                });
            } else if !enabled {
                row = row.with_accessory(Accessory::Tag { text: "Off".into() });
            }
            let last = self.workflows.history.runs(Some(&workflow.id), 1);
            if let Some(last) = last.first() {
                row = row.with_accessory(Accessory::Text {
                    text: format!("{} · {}", status_label(last.status), when(last.started)),
                });
            }
            let mut metadata = vec![Metadata::Label {
                title: "File".into(),
                text: workflow.path.display().to_string(),
            }];
            for problem in &workflow.problems {
                metadata.push(Metadata::Label {
                    title: match problem.severity {
                        spellbar_flows::Severity::Error => "Error".into(),
                        spellbar_flows::Severity::Warning => "Warning".into(),
                    },
                    text: problem.to_string(),
                });
            }
            row.detail = Some(ItemDetail {
                markdown: workflow
                    .spec
                    .as_ref()
                    .map(|spec| spec.description.clone())
                    .filter(|text| !text.is_empty()),
                metadata,
            });
            if workflow.plan.is_some() {
                row = row.with_action(Action::new(RUN, "Run Workflow").with_shortcut("Enter"));
            }
            row = row
                .with_action(Action::new(EDIT, "Edit Workflow").with_shortcut("mod+e"))
                .with_action(Action::new(HISTORY, "Show Run History").with_shortcut("mod+y"));
            if running {
                row = row.with_action(Action::new(STOP_RUNS, "Stop Runs").with_shortcut("mod+."));
            }
            row = row
                .with_action(
                    Action::new(REVEAL, crate::files::reveal_title()).with_shortcut("mod+shift+f"),
                )
                .with_action(Action::new(NEW, "Create Workflow").with_shortcut("mod+n"))
                .with_action(Action::new(OPEN_FOLDER, "Open Workflows Folder"));
            items.push(row);
        }
        ListView {
            search: SearchBar {
                placeholder: Some("Search workflows".into()),
                filtering: true,
                dropdown: None,
            },
            sections: vec![ListSection { title: None, items }],
            empty: Some(EmptyView {
                title: "No Workflows Yet".into(),
                description: Some(
                    "Create one with “Create Workflow”, or put a .toml file in the workflows folder."
                        .into(),
                ),
                icon: Icon::Glyph {
                    name: "workflow".into(),
                },
            }),
            show_detail: true,
            ..ListView::default()
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        match action_id {
            NEW => {
                self.workflows.app.edit(None);
                Ok(ActionOutcome::Close.into())
            }
            OPEN_FOLDER => {
                spellbar_platform::shell::open_path(self.workflows.library.folder())
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(ActionOutcome::Close.into())
            }
            STOP_RUNS => {
                self.workflows.stop(item_id);
                Ok(Outcome::Refresh)
            }
            RUN => {
                // From the list, keyword arguments start empty.
                let context = ActionContext {
                    arguments: Vec::new(),
                    ..context.clone()
                };
                self.workflows.perform(item_id, RUN, &context)
            }
            other => self.workflows.perform(item_id, other, context),
        }
    }
}

/// The run history, of one workflow or all: when, how it was started, how it went, and
/// each step.
pub struct HistoryView {
    workflows: Arc<Workflows>,
    workflow: Option<String>,
}

impl std::fmt::Debug for HistoryView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HistoryView")
            .field("workflow", &self.workflow)
            .finish_non_exhaustive()
    }
}

impl HistoryView {
    /// The history of `workflow`, or of all workflows.
    pub fn new(workflows: Arc<Workflows>, workflow: Option<String>) -> Self {
        Self {
            workflows,
            workflow,
        }
    }
}

const CLEAR: &str = "clear";

/// A step of a run, as a list item of the history's detail. A step's problem goes on a line of
/// its own (a hard break, since Markdown would run it into the line above), in place of the
/// characters it gave, which a failed step has none of.
pub(super) fn step_line(step: &StepRecord) -> String {
    let mut line = format!(
        "- **{}** ({}) {:?} in {} ms",
        step.label,
        step.kind.name(),
        step.status,
        step.millis
    );
    if step.error.is_none() {
        let _ = write!(line, ", {} characters", step.output_chars);
    }
    if let Some(target) = &step.target {
        let _ = write!(line, " · `{target}`");
    }
    if let Some(error) = &step.error {
        let _ = write!(line, "\\\n  {error}");
    }
    line.push('\n');
    line
}

impl ViewController for HistoryView {
    fn title(&self) -> String {
        match &self.workflow {
            Some(id) => format!(
                "{} · History",
                self.workflows
                    .library
                    .get(id)
                    .map_or_else(|| id.clone(), |workflow| workflow.name())
            ),
            None => "Workflow Run History".into(),
        }
    }

    fn render(&mut self, _query: &str) -> View {
        let runs = self.workflows.history.runs(self.workflow.as_deref(), 200);
        let items = runs
            .iter()
            .enumerate()
            .map(|(index, run)| {
                let mut row =
                    ListItem::new(index.to_string(), run.name.clone()).with_icon(Icon::Glyph {
                        name: match run.status {
                            RunStatus::Succeeded | RunStatus::Stopped => "check",
                            RunStatus::Cancelled => "stop",
                            RunStatus::Failed | RunStatus::TimedOut => "warning",
                        }
                        .into(),
                    });
                row.subtitle = Some(format!(
                    "{}{} · {}",
                    trigger_label(run.trigger),
                    if run.test { " (test)" } else { "" },
                    status_label(run.status)
                ));
                row = row.with_accessory(Accessory::Text {
                    text: when(run.started),
                });
                let markdown: String = run.steps.iter().map(step_line).collect();
                let mut metadata = vec![Metadata::Label {
                    title: "Took".into(),
                    text: format!("{} ms", run.millis),
                }];
                if let Some(error) = &run.error {
                    metadata.push(Metadata::Label {
                        title: "Problem".into(),
                        text: error.clone(),
                    });
                }
                row.detail = Some(ItemDetail {
                    markdown: Some(markdown),
                    metadata,
                });
                row.with_action(Action::new(EDIT, "Edit Workflow").with_shortcut("Enter"))
                    .with_action(Action::new(CLEAR, "Clear History").destructive())
            })
            .collect();
        ListView {
            search: SearchBar {
                placeholder: Some("Search runs".into()),
                filtering: true,
                dropdown: None,
            },
            sections: vec![ListSection { title: None, items }],
            empty: Some(EmptyView {
                title: "No Runs Yet".into(),
                description: Some("Runs show here with each step and how it went.".into()),
                icon: Icon::Glyph {
                    name: "history".into(),
                },
            }),
            show_detail: true,
            ..ListView::default()
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let runs = self.workflows.history.runs(self.workflow.as_deref(), 200);
        let run = item_id
            .parse::<usize>()
            .ok()
            .and_then(|index| runs.get(index))
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        match action_id {
            EDIT => {
                self.workflows.app.edit(Some(&run.workflow));
                Ok(ActionOutcome::Close.into())
            }
            CLEAR => {
                self.workflows
                    .history
                    .clear(self.workflow.as_deref())
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(Outcome::Refresh)
            }
            other => Err(unsupported(item_id, other)),
        }
    }
}
