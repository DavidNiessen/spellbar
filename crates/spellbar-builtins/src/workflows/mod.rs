//! Workflows (FLOW-1) in the app: the workflows folder in the config folder, their triggers,
//! their commands in the bar and their run history.
//!
//! The files, the checks and the engine are in [`spellbar_flows`]. Here:
//!
//! - **Keyword and hotkey triggers**: each active workflow with one is an item
//!   `workflows:<id>` in root search, with the keyword trigger's arguments as inline
//!   arguments; the app registers the hotkeys ([`Workflows::hotkeys`]) to run the item.
//! - **Schedules**: a thread wakes at the next time any schedule is due.
//! - **File changes**: one watcher per watched folder; events settle for half a second.
//! - **Clipboard changes**: the app passes copied text to [`Workflows::clipboard_changed`].
//! - **Runs** happen on threads of their own, at most one at a time per workflow for the
//!   triggers that fire on their own; every run goes into the [`History`], also the audit
//!   log of workflows.
//! - The **Workflows** command lists them with their last runs; "Create Workflow" and
//!   "Edit" open the editor in Settings › Workflows ([`WorkflowApp::edit`]).

mod host;
mod view;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use spellbar_core::protocol::{ActionSpec as Action, ArgumentSpec as InlineArgument, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Item, ItemId, ItemKind, Outcome, Provider,
    SearchEngine, SectionKind, ViewController,
};
use spellbar_flows::{
    AiCall, Cancel, Effect, History, Library, NoObserver, Observer, Plan, RunRecord, RunStatus,
    Start, StepStatus, StepType, Trigger, TriggerType, Workflow, WorkflowSpec,
};

pub use view::{HistoryView, RunView, ShownView, WorkflowsView};

/// Provider ID; workflow items are `workflows:<id>`.
pub const PROVIDER: &str = "workflows";
/// The name of the workflows folder in the config folder.
pub const FOLDER: &str = "workflows";
/// The name of the run history in the data folder.
pub const HISTORY_FILE: &str = "workflow-runs.jsonl";

const RUN: &str = "run";
const EDIT: &str = "edit";
const REVEAL: &str = "reveal";
const HISTORY: &str = "history";

/// How long file events settle before a file trigger fires.
const FILE_SETTLE: Duration = Duration::from_millis(500);

/// What workflows need from the app.
pub trait WorkflowApp: Send + Sync {
    /// Asks the AI model.
    ///
    /// # Errors
    ///
    /// Why there is no answer, for the user.
    fn ai(&self, call: &AiCall, cancel: &Cancel, timeout: Duration) -> Result<String, String>;
    /// The clipboard's text.
    fn clipboard_text(&self) -> Option<String>;
    /// Copies text.
    ///
    /// # Errors
    ///
    /// Why it could not.
    fn copy(&self, text: &str) -> Result<(), String>;
    /// Pastes text into the application in front, the bar hidden.
    ///
    /// # Errors
    ///
    /// Why it could not.
    fn paste(&self, text: &str) -> Result<(), String>;
    /// Shows a notification.
    fn notify(&self, title: &str, body: &str);
    /// Shows a message in the HUD.
    fn hud(&self, message: &str);
    /// Shows a failure in the HUD.
    fn failure(&self, message: &str);
    /// Opens a view in the bar, showing the bar.
    fn present(&self, view: Box<dyn ViewController>);
    /// Opens the workflow editor, on one workflow or the list.
    fn edit(&self, workflow: Option<&str>);
    /// The workflows changed: hotkeys, root search and the editor need to know.
    fn changed(&self);
    /// A run ended; `audit` holds its entries for the audit log (see [`audit_entries`]).
    fn ran(&self, record: &RunRecord, audit: Vec<spellbar_broker::AuditEntry>);
}

/// A test run from the editor.
pub struct TestRun {
    /// What the editor holds, checked.
    pub plan: Plan,
    /// The trigger's input and arguments the editor gives.
    pub start: Start,
    /// Perform copy, paste, notify, open and the others (else they are only reported).
    pub perform: bool,
    /// Hears about each step.
    pub observer: Arc<dyn Observer>,
    /// Hears about each effect.
    pub effects: Arc<dyn Fn(&Effect) + Send + Sync>,
}

impl std::fmt::Debug for TestRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestRun")
            .field("plan", &self.plan.name)
            .field("perform", &self.perform)
            .finish_non_exhaustive()
    }
}

/// A run in progress, which can be stopped.
#[derive(Debug, Clone)]
struct Running {
    run: u64,
    cancel: Cancel,
}

/// The next time of each schedule: (workflow, trigger index) → when.
type Due = HashMap<(String, usize), (String, jiff::ZonedDateTime)>;

/// Everything workflows share. Create it with [`Workflows::new`].
pub struct Workflows {
    library: Arc<Library>,
    history: History,
    app: Arc<dyn WorkflowApp>,
    engine: Weak<SearchEngine>,
    running: Mutex<HashMap<String, Vec<Running>>>,
    next_run: AtomicU64,
    due: Mutex<Due>,
    wake: Arc<(Mutex<bool>, Condvar)>,
    watchers: Mutex<Vec<notify::RecommendedWatcher>>,
    /// Text a workflow copied, so copying it does not start clipboard workflows again.
    copied: Mutex<Option<String>>,
    items: Mutex<(usize, Arc<[Item]>)>,
}

impl std::fmt::Debug for Workflows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workflows")
            .field("folder", &self.library.folder())
            .finish_non_exhaustive()
    }
}

impl Workflows {
    /// Workflows from `library`, with their history in `history`. Starts the schedule thread
    /// and the file watchers, which end when the returned value is dropped.
    pub fn new(
        library: Arc<Library>,
        history: &Path,
        app: Arc<dyn WorkflowApp>,
        engine: &Arc<SearchEngine>,
    ) -> Arc<Self> {
        let workflows = Arc::new(Self {
            library,
            history: History::open(history),
            app,
            engine: Arc::downgrade(engine),
            running: Mutex::new(HashMap::new()),
            next_run: AtomicU64::new(1),
            due: Mutex::new(HashMap::new()),
            wake: Arc::new((Mutex::new(false), Condvar::new())),
            watchers: Mutex::new(Vec::new()),
            copied: Mutex::new(None),
            items: Mutex::new((0, Arc::from([]))),
        });
        let weak = Arc::downgrade(&workflows);
        workflows.library.on_change(move || {
            if let Some(workflows) = weak.upgrade() {
                workflows.library_changed();
            }
        });
        workflows.library_changed();
        let weak = Arc::downgrade(&workflows);
        let wake = Arc::clone(&workflows.wake);
        let spawned = std::thread::Builder::new()
            .name("workflow-schedule".into())
            .spawn(move || schedule_loop(&weak, &wake));
        if let Err(error) = spawned {
            log::warn!("scheduled workflows will not run: {error}");
        }
        workflows
    }

    /// The workflows folder.
    pub fn library(&self) -> &Arc<Library> {
        &self.library
    }

    /// The run history.
    pub fn history(&self) -> &History {
        &self.history
    }

    fn library_changed(self: &Arc<Self>) {
        self.reschedule();
        self.watch_files();
        self.app.changed();
    }

    /// The workflows that triggers may start, with their plans.
    fn active(&self) -> Vec<(Arc<Workflow>, Arc<Plan>)> {
        self.library
            .workflows()
            .iter()
            .filter(|workflow| workflow.is_active())
            .filter_map(|workflow| Some((Arc::clone(workflow), workflow.plan.clone()?)))
            .collect()
    }

    /// The hotkeys of active workflows: the item each runs and the hotkey as written.
    pub fn hotkeys(&self) -> Vec<(ItemId, String)> {
        self.active()
            .into_iter()
            .flat_map(|(workflow, plan)| {
                plan.triggers
                    .iter()
                    .filter_map(|trigger| match trigger {
                        Trigger::Hotkey(hotkey) => Some((item_id(&workflow.id), hotkey.clone())),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Whether a run of `id` is going.
    pub fn is_running(&self, id: &str) -> bool {
        lock(&self.running)
            .get(id)
            .is_some_and(|runs| !runs.is_empty())
    }

    /// Stops every run of `id`.
    pub fn stop(&self, id: &str) {
        if let Some(runs) = lock(&self.running).get(id) {
            for running in runs {
                running.cancel.cancel();
            }
        }
    }

    fn begin(&self, id: &str, cancel: &Cancel) -> u64 {
        let run = self.next_run.fetch_add(1, Ordering::AcqRel);
        lock(&self.running)
            .entry(id.to_owned())
            .or_default()
            .push(Running {
                run,
                cancel: cancel.clone(),
            });
        run
    }

    /// A run ended: forgets it, keeps it in the history and tells the app. `performed`:
    /// copy, paste and open really happened (not a test run that only reported them).
    fn end(&self, id: &str, run: u64, record: &RunRecord, performed: bool) {
        if let Some(runs) = lock(&self.running).get_mut(id) {
            runs.retain(|running| running.run != run);
        }
        if let Err(error) = self.history.add(record) {
            log::warn!("could not write the workflow run history: {error}");
        }
        self.app.ran(record, audit_entries(record, performed));
    }

    /// The host of one run; `effects` decides what happens with copy, paste, show and the
    /// others.
    fn host(
        self: &Arc<Self>,
        effects: impl Fn(Effect) -> Result<(), String> + Send + Sync + 'static,
    ) -> host::StepHost {
        host::StepHost {
            engine: self.engine.clone(),
            app: Arc::clone(&self.app),
            effects: Box::new(effects),
        }
    }

    /// Performs an effect, remembering copied text so it starts no clipboard workflow.
    fn perform_effect(&self, effect: Effect) -> Result<(), String> {
        if let Effect::Copy(text) | Effect::Paste(text) = &effect {
            *lock(&self.copied) = Some(text.clone());
        }
        host::perform(self.app.as_ref(), effect)
    }

    /// Runs `workflow` on a thread of its own, reporting failures in the HUD. A trigger that
    /// fires on its own (`exclusive`) does nothing while the workflow already runs.
    pub fn run_in_background(
        self: &Arc<Self>,
        workflow: &Arc<Workflow>,
        start: Start,
        exclusive: bool,
    ) {
        let Some(plan) = workflow.plan.clone() else {
            return;
        };
        if exclusive && self.is_running(&workflow.id) {
            log::info!(
                "workflow {} is still running; not starting it again",
                workflow.id
            );
            return;
        }
        let cancel = Cancel::new();
        let run = self.begin(&workflow.id, &cancel);
        let workflows = Arc::clone(self);
        let id = workflow.id.clone();
        let spawned = std::thread::Builder::new()
            .name("workflow-run".into())
            .spawn(move || {
                let effects = Arc::downgrade(&workflows);
                let host = workflows.host(move |effect| match effects.upgrade() {
                    Some(workflows) => workflows.perform_effect(effect),
                    None => Err("Spellbar is shutting down".into()),
                });
                let outcome = spellbar_flows::run(&id, &plan, &start, &host, &NoObserver, &cancel);
                if outcome.record.status == RunStatus::Failed
                    || outcome.record.status == RunStatus::TimedOut
                {
                    workflows.app.failure(&format!(
                        "{}: {}",
                        plan.name,
                        outcome
                            .record
                            .error
                            .clone()
                            .unwrap_or_else(|| "Failed".into())
                    ));
                }
                workflows.end(&id, run, &outcome.record, true);
            });
        if let Err(error) = spawned {
            log::warn!("could not run workflow {}: {error}", workflow.id);
            if let Some(runs) = lock(&self.running).get_mut(&workflow.id) {
                runs.retain(|running| running.run != run);
            }
        }
    }

    /// Runs `workflow` from the bar: with a view that follows it when it shows something in
    /// the bar, else in the background with the bar closed.
    pub fn run_from_bar(
        self: &Arc<Self>,
        workflow: &Arc<Workflow>,
        start: Start,
    ) -> Result<Outcome, ActionError> {
        let plan = workflow.plan.clone().ok_or_else(|| {
            ActionError::Failed(format!(
                "“{}” has problems; fix them in Settings › Workflows",
                workflow.name()
            ))
        })?;
        if plan.shows_in_bar() {
            return Ok(Outcome::Push(Box::new(RunView::start(
                Arc::clone(self),
                Arc::clone(workflow),
                plan,
                start,
            ))));
        }
        self.run_in_background(workflow, start, false);
        Ok(ActionOutcome::Close.into())
    }

    /// Runs workflow `id` because its hotkey was pressed: like [`Self::run_from_bar`], with
    /// `trigger.type` set to `hotkey`. A workflow whose keyword takes arguments is not run
    /// here; the app opens the bar on its item instead.
    ///
    /// # Errors
    ///
    /// When the workflow is gone or has problems.
    pub fn run_by_hotkey(self: &Arc<Self>, id: &str) -> Result<Outcome, ActionError> {
        let workflow = self
            .library
            .get(id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id(id).to_string()))?;
        let start = Start {
            trigger: Some(TriggerType::Hotkey),
            ..Start::default()
        };
        self.run_from_bar(&workflow, start)
    }

    /// Runs a workflow the editor holds (saved or not) as a test: `observer` hears about
    /// each step, `effects` about each effect. Effects are only performed when `perform`
    /// is set; the record goes into the history marked as a test. Answers the token that
    /// cancels it; `done` hears the end.
    pub fn test(
        self: &Arc<Self>,
        id: &str,
        test: TestRun,
        done: impl FnOnce(&spellbar_flows::Outcome) + Send + 'static,
    ) -> Cancel {
        let TestRun {
            plan,
            start,
            perform,
            observer,
            effects,
        } = test;
        let cancel = Cancel::new();
        let run = self.begin(id, &cancel);
        let workflows = Arc::clone(self);
        let id = id.to_owned();
        let name = id.clone();
        let token = cancel.clone();
        let spawned = std::thread::Builder::new()
            .name("workflow-test".into())
            .spawn(move || {
                let performer = Arc::downgrade(&workflows);
                let host = workflows.host(move |effect| {
                    effects(&effect);
                    if !perform {
                        return Ok(());
                    }
                    match performer.upgrade() {
                        Some(workflows) => workflows.perform_effect(effect),
                        None => Err("Spellbar is shutting down".into()),
                    }
                });
                let mut outcome =
                    spellbar_flows::run(&id, &plan, &start, &host, observer.as_ref(), &token);
                outcome.record.test = true;
                workflows.end(&id, run, &outcome.record, perform);
                done(&outcome);
            });
        if let Err(error) = spawned {
            log::warn!("could not test workflow {name}: {error}");
        }
        cancel
    }

    /// Text was copied: runs the clipboard workflows it matches.
    pub fn clipboard_changed(self: &Arc<Self>, text: &str) {
        if lock(&self.copied)
            .take()
            .is_some_and(|copied| copied == text)
        {
            return;
        }
        for (workflow, plan) in self.active() {
            let fires = plan.triggers.iter().any(|trigger| match trigger {
                Trigger::Clipboard(None) => !text.trim().is_empty(),
                Trigger::Clipboard(Some(regex)) => regex.is_match(text),
                _ => false,
            });
            if fires {
                let start = Start {
                    trigger: Some(TriggerType::Clipboard),
                    input: text.to_owned(),
                    ..Start::default()
                };
                self.run_in_background(&workflow, start, true);
            }
        }
    }

    /// Whether an active workflow listens to the clipboard.
    pub fn watches_clipboard(&self) -> bool {
        self.library.workflows().iter().any(|workflow| {
            workflow.is_active()
                && workflow.plan.as_ref().is_some_and(|plan| {
                    plan.triggers
                        .iter()
                        .any(|t| matches!(t, Trigger::Clipboard(_)))
                })
        })
    }

    /// Works out when each schedule fires next, keeping the times of unchanged ones.
    fn reschedule(&self) {
        let now = jiff::ZonedDateTime::now();
        let mut due = lock(&self.due);
        let mut next: Due = HashMap::new();
        for (workflow, plan) in self.active() {
            for (index, trigger) in plan.triggers.iter().enumerate() {
                let Trigger::Schedule(schedule) = trigger else {
                    continue;
                };
                let key = (workflow.id.clone(), index);
                let fingerprint = format!("{schedule:?}");
                let kept = due
                    .remove(&key)
                    .filter(|(previous, _)| *previous == fingerprint);
                if let Some(entry) = kept {
                    next.insert(key, entry);
                } else if let Some(at) = schedule.next_after(&now) {
                    next.insert(key, (fingerprint, at));
                }
            }
        }
        *due = next;
        drop(due);
        let (pending, condvar) = &*self.wake;
        *lock(pending) = true;
        condvar.notify_all();
    }

    /// Runs the schedules that are due; answers how long until the next one.
    fn run_due(self: &Arc<Self>) -> Option<Duration> {
        let now = jiff::ZonedDateTime::now();
        let mut fire = Vec::new();
        {
            let mut due = lock(&self.due);
            for ((id, index), (_, at)) in due.iter_mut() {
                if *at <= now {
                    fire.push((id.clone(), *index));
                    let schedule = self
                        .library
                        .get(id)
                        .and_then(|workflow| workflow.plan.clone())
                        .and_then(|plan| match plan.triggers.get(*index) {
                            Some(Trigger::Schedule(schedule)) => schedule.next_after(&now),
                            _ => None,
                        });
                    // Never again in the next five years: try again tomorrow.
                    *at = schedule.unwrap_or_else(|| {
                        now.checked_add(jiff::SignedDuration::from_hours(24))
                            .unwrap_or_else(|_| now.clone())
                    });
                }
            }
        }
        for (id, _) in fire {
            if let Some(workflow) = self.library.get(&id).filter(|w| w.is_active()) {
                let start = Start {
                    trigger: Some(TriggerType::Schedule),
                    ..Start::default()
                };
                self.run_in_background(&workflow, start, true);
            }
        }
        let due = lock(&self.due);
        due.values()
            .map(|(_, at)| {
                let span = now.duration_until(at);
                Duration::try_from(span).unwrap_or_default()
            })
            .min()
    }

    /// When each schedule fires next, by workflow, for the editor.
    pub fn next_runs(&self) -> HashMap<String, jiff::ZonedDateTime> {
        let mut next: HashMap<String, jiff::ZonedDateTime> = HashMap::new();
        for ((id, _), (_, at)) in lock(&self.due).iter() {
            let entry = next.entry(id.clone()).or_insert_with(|| at.clone());
            if *at < *entry {
                *entry = at.clone();
            }
        }
        next
    }

    /// Follows the folders of file triggers.
    fn watch_files(self: &Arc<Self>) {
        use notify::{RecursiveMode, Watcher as _};

        let mut watchers = Vec::new();
        for (workflow, plan) in self.active() {
            for (index, trigger) in plan.triggers.iter().enumerate() {
                let Trigger::File {
                    folder, recursive, ..
                } = trigger
                else {
                    continue;
                };
                if !folder.is_dir() {
                    log::warn!(
                        "workflow {}: {} is not a folder; its file trigger waits",
                        workflow.id,
                        folder.display()
                    );
                    continue;
                }
                let (sender, receiver) = std::sync::mpsc::channel();
                let watcher =
                    notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                        if let Ok(event) = event {
                            let _ = sender.send(event);
                        }
                    });
                let mut watcher = match watcher {
                    Ok(watcher) => watcher,
                    Err(error) => {
                        log::warn!("cannot watch {}: {error}", folder.display());
                        continue;
                    }
                };
                let mode = if *recursive {
                    RecursiveMode::Recursive
                } else {
                    RecursiveMode::NonRecursive
                };
                if let Err(error) = watcher.watch(folder, mode) {
                    log::warn!("cannot watch {}: {error}", folder.display());
                    continue;
                }
                let weak = Arc::downgrade(self);
                let id = workflow.id.clone();
                let spawned = std::thread::Builder::new()
                    .name("workflow-files".into())
                    .spawn(move || file_events(&weak, &id, index, &receiver));
                if let Err(error) = spawned {
                    log::warn!("cannot follow file events: {error}");
                    continue;
                }
                watchers.push(watcher);
            }
        }
        // Dropping the old watchers ends their threads (their channels close).
        *lock(&self.watchers) = watchers;
    }

    /// A file event settled: runs the workflow if the trigger wants it.
    fn file_changed(self: &Arc<Self>, id: &str, index: usize, path: &Path, event: &str) {
        let Some(workflow) = self.library.get(id).filter(|w| w.is_active()) else {
            return;
        };
        let Some(Trigger::File {
            pattern, events, ..
        }) = workflow
            .plan
            .as_ref()
            .and_then(|plan| plan.triggers.get(index))
        else {
            return;
        };
        let wanted = match event {
            "created" => events.created,
            "changed" => events.changed,
            _ => events.removed,
        };
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        let hidden = name.as_deref().is_some_and(|name| name.starts_with('.'));
        let matches = pattern
            .as_ref()
            .is_none_or(|pattern| name.as_deref().is_some_and(|name| pattern.is_match(name)));
        if !wanted || hidden || !matches {
            return;
        }
        let path = path.display().to_string();
        let start = Start {
            trigger: Some(TriggerType::File),
            input: path.clone(),
            path: Some(path),
            event: Some(event.to_owned()),
            ..Start::default()
        };
        self.run_in_background(&workflow, start, false);
    }

    /// The root search items, rebuilt when the workflows change.
    fn items(&self) -> Arc<[Item]> {
        let workflows = self.library.workflows();
        let key = Arc::as_ptr(&workflows).cast::<()>() as usize;
        let mut cached = lock(&self.items);
        if cached.0 != key {
            let items: Arc<[Item]> = workflows.iter().filter_map(|w| item(w)).collect();
            *cached = (key, items);
        }
        Arc::clone(&cached.1)
    }

    fn perform(
        self: &Arc<Self>,
        id: &str,
        action: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let workflow = self
            .library
            .get(id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id(id).to_string()))?;
        match action {
            RUN => {
                let arguments = workflow
                    .plan
                    .as_ref()
                    .and_then(|plan| plan.keyword())
                    .map(|(_, declared)| declared.to_vec())
                    .unwrap_or_default();
                let values: Vec<(String, String)> = arguments
                    .iter()
                    .zip(
                        context
                            .arguments
                            .iter()
                            .chain(std::iter::repeat(&String::new())),
                    )
                    .map(|(argument, value)| (argument.name.clone(), value.clone()))
                    .collect();
                let input = values
                    .iter()
                    .map(|(_, value)| value.as_str())
                    .filter(|value| !value.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                let start = Start {
                    trigger: Some(TriggerType::Keyword),
                    input,
                    arguments: values.into_iter().collect(),
                    ..Start::default()
                };
                self.run_from_bar(&workflow, start)
            }
            EDIT => {
                self.app.edit(Some(id));
                Ok(ActionOutcome::Close.into())
            }
            REVEAL => {
                spellbar_platform::shell::reveal(&workflow.path)
                    .map_err(|error| ActionError::Failed(error.to_string()))?;
                Ok(ActionOutcome::Close.into())
            }
            HISTORY => Ok(Outcome::Push(Box::new(HistoryView::new(
                Arc::clone(self),
                Some(workflow.id.clone()),
            )))),
            other => Err(ActionError::Unsupported {
                item: item_id(id).to_string(),
                action: other.to_owned(),
            }),
        }
    }

    /// Saves `spec` as workflow `id`, answering the workflow as read back.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn save(
        &self,
        id: &str,
        spec: &WorkflowSpec,
    ) -> Result<Arc<Workflow>, spellbar_flows::EditError> {
        self.library.save(id, spec)
    }
}

fn file_events(
    workflows: &Weak<Workflows>,
    id: &str,
    index: usize,
    receiver: &std::sync::mpsc::Receiver<notify::Event>,
) {
    use notify::EventKind;
    use notify::event::{ModifyKind, RenameMode};

    let mut pending: HashMap<PathBuf, (&'static str, Instant)> = HashMap::new();
    loop {
        let wait = if pending.is_empty() {
            Duration::from_hours(1)
        } else {
            FILE_SETTLE / 5
        };
        match receiver.recv_timeout(wait) {
            Ok(event) => {
                let kind = match event.kind {
                    EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(RenameMode::To)) => {
                        "created"
                    }
                    EventKind::Remove(_)
                    | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => "removed",
                    EventKind::Modify(ModifyKind::Metadata(_)) | EventKind::Access(_) => continue,
                    EventKind::Modify(_) => "changed",
                    _ => continue,
                };
                for path in event.paths {
                    if path.is_dir() {
                        continue;
                    }
                    let entry = pending.entry(path).or_insert((kind, Instant::now()));
                    // A file that was created and then written stays "created".
                    if !(entry.0 == "created" && kind == "changed") {
                        entry.0 = kind;
                    }
                    entry.1 = Instant::now();
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
        let settled: Vec<(PathBuf, &'static str)> = pending
            .iter()
            .filter(|(_, (_, at))| at.elapsed() >= FILE_SETTLE)
            .map(|(path, (kind, _))| (path.clone(), *kind))
            .collect();
        for (path, kind) in settled {
            pending.remove(&path);
            let Some(workflows) = workflows.upgrade() else {
                return;
            };
            workflows.file_changed(id, index, &path, kind);
        }
    }
}

fn schedule_loop(workflows: &Weak<Workflows>, wake: &(Mutex<bool>, Condvar)) {
    loop {
        let next = match workflows.upgrade() {
            Some(workflows) => workflows.run_due(),
            None => return,
        };
        // Wake at least every minute: the clock may jump (sleep, time zone changes).
        let wait = next.map_or(Duration::from_mins(1), |next| {
            next.clamp(Duration::from_millis(200), Duration::from_mins(1))
        });
        let (pending, condvar) = wake;
        let guard = lock(pending);
        let (mut guard, _) = condvar
            .wait_timeout_while(guard, wait, |pending| !*pending)
            .unwrap_or_else(PoisonError::into_inner);
        *guard = false;
    }
}

/// The audit log's identity for workflow `id`'s steps: `workflow:<id>`.
pub fn audit_id(id: &str) -> String {
    format!("workflow:{id}")
}

/// The audit log entries for a run: one per step that reached outside Spellbar's own text
/// handling (a command, a script, the AI model, the clipboard, a file or link), whether it
/// worked or failed. Skipped steps and pure text steps are left out, and so are copy,
/// paste and open in a test run that only reported them. Entries name the target, never
/// the text.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a time in milliseconds since 1970, positive and far below 2^53"
)]
pub fn audit_entries(record: &RunRecord, performed: bool) -> Vec<spellbar_broker::AuditEntry> {
    let time = record.started.max(0.0) as u64;
    record
        .steps
        .iter()
        .filter(|step| matches!(step.status, StepStatus::Succeeded | StepStatus::Failed))
        .filter_map(|step| {
            let (capability, detail) = match step.kind {
                StepType::Command => ("workflow.command", step.target.clone()?),
                StepType::Script => ("workflow.script", step.target.clone()?),
                StepType::Ai => ("workflow.ai", step.target.clone().unwrap_or_default()),
                StepType::WriteFile => ("workflow.file", step.target.clone()?),
                StepType::Copy if performed => ("clipboard", "write".to_owned()),
                StepType::Paste if performed => ("clipboard", "paste".to_owned()),
                StepType::Open if performed => ("workflow.open", step.target.clone()?),
                _ => return None,
            };
            Some(spellbar_broker::AuditEntry {
                time,
                plugin: audit_id(&record.workflow),
                capability: capability.into(),
                detail,
                allowed: true,
                error: step.error.clone(),
                ..spellbar_broker::AuditEntry::default()
            })
        })
        .collect()
}

/// The item ID of workflow `id`.
pub fn item_id(id: &str) -> ItemId {
    ItemId::new(PROVIDER, id)
}

/// The icon a workflow names.
fn icon(spec: Option<&WorkflowSpec>) -> Icon {
    let text = spec.map(|spec| spec.icon.trim()).unwrap_or_default();
    if let Some(name) = text.strip_prefix("glyph:") {
        return Icon::Glyph {
            name: name.trim().to_owned(),
        };
    }
    if !text.is_empty() && !text.is_ascii() && text.chars().count() <= 8 {
        return Icon::Emoji {
            emoji: text.to_owned(),
        };
    }
    if !text.is_empty() && text.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
        return Icon::Glyph {
            name: text.to_owned(),
        };
    }
    Icon::Glyph {
        name: "workflow".into(),
    }
}

/// The root search item of an active workflow with a keyword or hotkey trigger.
fn item(workflow: &Workflow) -> Option<Item> {
    if !workflow.is_active() {
        return None;
    }
    let plan = workflow.plan.as_ref()?;
    let keyword = plan.keyword();
    let has_hotkey = plan
        .triggers
        .iter()
        .any(|t| t.kind() == TriggerType::Hotkey);
    if keyword.is_none() && !has_hotkey {
        return None;
    }
    let spec = workflow.spec.as_ref();
    let mut item = Item::new(item_id(&workflow.id), workflow.name());
    item.kind = ItemKind::Command;
    item.icon = icon(spec);
    item.subtitle = spec
        .map(|spec| spec.description.trim().to_owned())
        .filter(|description| !description.is_empty())
        .or_else(|| Some("Workflow".into()));
    item.keywords.push("workflow".into());
    if let Some((word, arguments)) = keyword {
        if !word.is_empty() {
            item.keywords.push(word.to_owned());
        }
        item.arguments = arguments
            .iter()
            .enumerate()
            .map(|(index, argument)| {
                let placeholder = if argument.placeholder.trim().is_empty() {
                    argument.name.clone()
                } else {
                    argument.placeholder.clone()
                };
                let spec = InlineArgument::text(format!("argument{}", index + 1), placeholder);
                if argument.optional {
                    spec.optional()
                } else {
                    spec
                }
            })
            .collect();
    }
    item.actions = vec![
        Action::new(RUN, "Run Workflow").with_shortcut("Enter"),
        Action::new(EDIT, "Edit Workflow").with_shortcut("mod+e"),
        Action::new(HISTORY, "Show Run History").with_shortcut("mod+y"),
        Action::new(REVEAL, crate::files::reveal_title()).with_shortcut("mod+shift+f"),
    ];
    Some(item)
}

/// Workflows in root search.
#[derive(Debug)]
pub struct WorkflowsProvider(Arc<Workflows>);

impl WorkflowsProvider {
    /// Items for `workflows`.
    pub fn new(workflows: &Arc<Workflows>) -> Self {
        Self(Arc::clone(workflows))
    }
}

impl Provider for WorkflowsProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        self.0.items()
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        self.0.perform(item.id.key(), action_id, context)
    }
}

/// The workflows' own commands: the list, creating one, the run history.
pub fn commands(workflows: &Arc<Workflows>) -> CommandsProvider {
    let list = Arc::clone(workflows);
    let create = Arc::clone(workflows);
    let history = Arc::clone(workflows);
    let commands = vec![
        Command::new("manage", "Workflows", move |_: &str, _: &ActionContext| {
            Ok(Outcome::Push(Box::new(WorkflowsView::new(Arc::clone(
                &list,
            )))))
        })
        .with_subtitle("Run, edit and follow your workflows")
        .with_icon(Icon::Glyph {
            name: "workflow".into(),
        })
        .with_keywords(&["workflow", "automation", "flow", "trigger", "pipeline"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
        Command::new(
            "create",
            "Create Workflow",
            move |_: &str, _: &ActionContext| {
                create.app.edit(None);
                Ok(ActionOutcome::Close.into())
            },
        )
        .with_subtitle("Chain a trigger, steps and actions in the editor")
        .with_icon(Icon::Glyph {
            name: "plus".into(),
        })
        .with_keywords(&["workflow", "new", "automation", "flow"]),
        Command::new(
            "history",
            "Workflow Run History",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(HistoryView::new(
                    Arc::clone(&history),
                    None,
                ))))
            },
        )
        .with_subtitle("What your workflows did, step by step")
        .with_icon(Icon::Glyph {
            name: "history".into(),
        })
        .with_keywords(&["workflow", "runs", "log", "audit"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter")),
    ];
    CommandsProvider::new("workflow-commands", SectionKind::Commands, commands)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
