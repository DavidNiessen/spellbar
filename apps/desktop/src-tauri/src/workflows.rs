//! Workflows in the desktop app (FLOW-1): the workflows folder followed on disk, what runs
//! ask of the app (the clipboard, the AI model, the HUD, the bar), their hotkeys and the
//! clipboard watch, and the editor in Settings › Workflows.
//!
//! The editor edits the same TOML files the folder holds: it reads a file as a
//! [`WorkflowSpec`], checks it as it changes ([`workflows_check`]), saves it back
//! ([`workflows_save`]) or saves the raw text ([`workflows_save_source`]). A test run
//! ([`workflows_test`]) runs what the editor holds, saved or not, and reports each step as
//! [`WorkflowTestEvent`]s; copy, paste, open and the other effects are only reported unless
//! the editor asks to perform them.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use spellbar_ai::ipc::{Message, Outcome as AiOutcome, Role};
use spellbar_ai::{Sink, StreamEvent};
use spellbar_builtins::ai::Request;
use spellbar_builtins::clipboard::ClipboardService;
use spellbar_builtins::workflows::{self, TestRun, WorkflowApp, Workflows, WorkflowsProvider};
use spellbar_config::FileWatch;
use spellbar_core::protocol::{Hotkey, Icon};
use spellbar_core::{ItemId, SearchEngine, ViewController};
use spellbar_flows::{
    AiCall, Cancel, Effect, Library, Observer, Problem, RunRecord, RunStatus, Severity, Start,
    Step, StepRecord, TriggerType, Workflow, WorkflowSpec,
};
use spellbar_platform::clipboard::Watcher as ClipboardWatcher;
use tauri::{AppHandle, Manager, State};

use crate::error::CommandError;
use crate::ipc::PresentedView;
use crate::notifications::{self, Notice};
use crate::state::AppState;
use crate::{bar, hud, settings};

/// The settings page of the editor.
const PAGE: &str = "workflows";
/// The most output a test run sends the editor per step.
const MAX_TEST_OUTPUT: usize = 20_000;
/// The most runs the history page asks for.
const MAX_HISTORY: u32 = 500;

/// The workflows changed: their files, or a run started or ended.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct WorkflowsChanged;

/// The editor should show the workflow [`workflows_take_target`] answers.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct ShowWorkflow;

/// What happened in a test run.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTestEvent {
    /// The run, as the editor numbered it.
    pub run: u32,
    /// What happened.
    pub update: TestUpdate,
}

/// One thing that happened in a test run.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TestUpdate {
    /// A step started.
    #[serde(rename_all = "camelCase")]
    StepStarted {
        /// The step, counted from 0.
        index: u32,
    },
    /// A step ended.
    #[serde(rename_all = "camelCase")]
    StepFinished {
        /// The step, counted from 0.
        index: u32,
        /// How it went.
        record: StepRecord,
        /// What it gave, cut at 20,000 characters.
        output: String,
        /// Whether `output` was cut.
        truncated: bool,
    },
    /// A step did (or, when not performing, would have done) something outside.
    #[serde(rename_all = "camelCase")]
    Effect {
        /// The step, counted from 0.
        index: u32,
        /// `copy`, `paste`, `notify`, `hud`, `open` or `show`.
        effect: String,
        /// A notification's or a view's title.
        title: String,
        /// The text, link or path.
        text: String,
        /// Whether it was carried out.
        performed: bool,
    },
    /// The run ended.
    #[serde(rename_all = "camelCase")]
    Finished {
        /// The run, as the history keeps it.
        record: RunRecord,
        /// The last step's output, cut at 20,000 characters.
        output: String,
        /// Whether `output` was cut.
        truncated: bool,
    },
}

/// How a workflow ran last.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LastRun {
    /// When it started, in milliseconds since 1970.
    pub started: f64,
    /// How it ended.
    pub status: RunStatus,
    /// Why it failed.
    pub error: Option<String>,
}

/// A workflow in the editor's list.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSummary {
    /// Its ID: the file name without `.toml`.
    pub id: String,
    /// Its name, or its ID when the file has none.
    pub name: String,
    /// What it does.
    pub description: String,
    /// Its icon as written: an emoji or a glyph name.
    pub icon: String,
    /// Whether it is on.
    pub enabled: bool,
    /// The file could be read as a workflow.
    pub readable: bool,
    /// Its triggers' types.
    pub triggers: Vec<TriggerType>,
    /// How many errors keep it from running.
    pub errors: u32,
    /// How many warnings it has.
    pub warnings: u32,
    /// Whether a run is going.
    pub running: bool,
    /// Its last run, test runs aside.
    pub last_run: Option<LastRun>,
    /// When a schedule runs it next, in milliseconds since 1970.
    pub next_run: Option<f64>,
}

/// The workflows folder and what it holds.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowsList {
    /// The folder.
    pub folder: String,
    /// The workflows, by name.
    pub workflows: Vec<WorkflowSummary>,
}

/// A workflow file, for the editor.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDocument {
    /// Its ID.
    pub id: String,
    /// The file.
    pub path: String,
    /// The file's text.
    pub source: String,
    /// What it says; `None` when it cannot be read as a workflow (see `problems`).
    pub spec: Option<WorkflowSpec>,
    /// Its mistakes.
    pub problems: Vec<Problem>,
}

/// What the editor offers.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowsMeta {
    /// The text step's operations.
    pub text_ops: Vec<String>,
    /// The key `mod` stands for in hotkeys: `Cmd` or `Ctrl`.
    pub mod_key: String,
}

/// Workflows as the app runs them. Dropping it stops following the folder.
pub struct WorkflowsRuntime {
    /// The workflows.
    pub workflows: Arc<Workflows>,
    _watch: Option<FileWatch>,
    /// The clipboard watch for clipboard triggers while clipboard history is off.
    copies: Mutex<Option<ClipboardWatcher>>,
    /// Test runs going, by the editor's run number.
    tests: Mutex<HashMap<u32, Cancel>>,
}

impl std::fmt::Debug for WorkflowsRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkflowsRuntime").finish_non_exhaustive()
    }
}

/// What the editor is to show when it opens or is asked to.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTarget {
    /// The workflow; `None`: a new one.
    pub id: Option<String>,
}

/// What the editor is to show next.
static TARGET: Mutex<Option<WorkflowTarget>> = Mutex::new(None);

/// Reads the workflows folder, registers the workflows and their commands, follows the
/// folder and hears about copies for clipboard triggers.
pub fn start(
    app: &AppHandle,
    engine: &Arc<SearchEngine>,
    clipboard: Option<&Arc<ClipboardService>>,
) -> Result<WorkflowsRuntime, Box<dyn std::error::Error>> {
    let folder = app.path().app_config_dir()?.join(workflows::FOLDER);
    std::fs::create_dir_all(&folder)?;
    let history = app.path().app_data_dir()?.join(workflows::HISTORY_FILE);
    let library = Library::open(folder);
    let watch = library
        .watch()
        .inspect_err(|error| log::warn!("not watching the workflows folder: {error}"))
        .ok();
    let workflows = Workflows::new(
        library,
        &history,
        Arc::new(DesktopApp { app: app.clone() }),
        engine,
    );
    engine.register(Arc::new(WorkflowsProvider::new(&workflows)));
    engine.register(Arc::new(workflows::commands(&workflows)));
    if let Some(service) = clipboard {
        let weak = Arc::downgrade(&workflows);
        service.on_copy(move |text| {
            if let Some(workflows) = weak.upgrade() {
                workflows.clipboard_changed(text);
            }
        });
    }
    Ok(WorkflowsRuntime {
        workflows,
        _watch: watch,
        copies: Mutex::new(None),
        tests: Mutex::new(HashMap::new()),
    })
}

impl WorkflowsRuntime {
    /// Registers the workflows' hotkeys with the item hotkeys.
    pub fn sync_hotkeys(&self, state: &AppState, report: bool) {
        let Some(hotkeys) = state.hotkeys() else {
            return;
        };
        let wanted = self
            .workflows
            .hotkeys()
            .into_iter()
            .filter_map(
                |(item, text): (ItemId, String)| match text.parse::<Hotkey>() {
                    Ok(hotkey) => {
                        Some((item, hotkey, spellbar_builtins::customize::HotkeyMode::Open))
                    }
                    Err(error) => {
                        log::warn!("{item} has the hotkey {text}, which is not one: {error}");
                        None
                    }
                },
            )
            .collect();
        hotkeys.set_extra(wanted, report);
    }

    /// Watches the clipboard for clipboard triggers when clipboard history does not (it
    /// tells copies to the workflows itself), and stops when no workflow needs it.
    pub fn sync_clipboard(&self, service: &Arc<ClipboardService>, history: bool) {
        let wanted = !history && self.workflows.watches_clipboard();
        let mut copies = lock(&self.copies);
        match (wanted, copies.is_some()) {
            (true, false) => {
                *copies = service
                    .watch_copies()
                    .inspect_err(|error| {
                        log::warn!("clipboard triggers will not fire: {error}");
                    })
                    .ok();
            }
            (false, true) => *copies = None,
            _ => {}
        }
    }
}

/// After the workflows changed: their hotkeys, the clipboard watch, the bar's results and
/// the editor. Does nothing before the app state exists (while it is being made).
fn changed(app: &AppHandle, report: bool) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let Some(runtime) = &state.workflows else {
        return;
    };
    runtime.sync_hotkeys(&state, report);
    if let Some(service) = &state.clipboard {
        runtime.sync_clipboard(service, state.settings().clipboard.history);
    }
    bar::results_changed(app);
    emit(app, &WorkflowsChanged);
}

fn emit<E: tauri_specta::Event + Serialize + Clone>(app: &AppHandle, event: &E) {
    if app.get_webview_window(settings::LABEL).is_some()
        && let Err(error) = event.emit_to(app, settings::LABEL)
    {
        log::debug!("could not tell the settings window about workflows: {error}");
    }
}

/// Carries out what workflows ask of the app.
struct DesktopApp {
    app: AppHandle,
}

impl DesktopApp {
    fn state(&self) -> Result<State<'_, AppState>, String> {
        self.app
            .try_state::<AppState>()
            .ok_or_else(|| "Spellbar is still starting".to_owned())
    }
}

impl WorkflowApp for DesktopApp {
    fn ai(&self, call: &AiCall, cancel: &Cancel, timeout: Duration) -> Result<String, String> {
        let state = self.state()?;
        let ai = state
            .ai
            .clone()
            .ok_or_else(|| "The AI model is not available".to_owned())?;
        let mut messages = Vec::new();
        if let Some(system) = call
            .system
            .as_deref()
            .filter(|text| !text.trim().is_empty())
        {
            messages.push(Message::new(Role::System, system));
        }
        messages.push(Message::new(Role::User, call.prompt.as_str()));
        let request = Request {
            preset: call.preset.clone(),
            feature: Some("commands".into()),
            ..Request::new(messages, 0x5eed)
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        let sink: Sink = Box::new(move |event| {
            let _ = sender.send(event);
        });
        let id = ai.generate(request, sink)?;
        let deadline = Instant::now() + timeout;
        let mut answer = String::new();
        loop {
            if cancel.is_cancelled() {
                ai.cancel(id);
                return Err("Cancelled".into());
            }
            if Instant::now() >= deadline {
                ai.cancel(id);
                return Err("The AI model took too long".into());
            }
            match receiver.recv_timeout(Duration::from_millis(100)) {
                Ok(StreamEvent::Token(token)) => answer.push_str(&token),
                Ok(StreamEvent::Done(AiOutcome::Finished { .. })) => {
                    return Ok(answer.trim().to_owned());
                }
                Ok(StreamEvent::Done(AiOutcome::Failed { error })) => return Err(error),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("The AI model stopped answering".into());
                }
            }
        }
    }

    fn clipboard_text(&self) -> Option<String> {
        self.state().ok()?.output.read_text().ok().flatten()
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        self.state()?.output.copy_text(text)
    }

    fn paste(&self, text: &str) -> Result<(), String> {
        bar::hide(&self.app);
        self.state()?.output.paste_text(text)
    }

    fn notify(&self, title: &str, body: &str) {
        notifications::notify(
            &self.app,
            Notice {
                title: title.to_owned(),
                body: body.to_owned(),
                sound: false,
                action: None,
            },
        );
    }

    fn hud(&self, message: &str) {
        hud::show(&self.app, message);
    }

    fn failure(&self, message: &str) {
        hud::show_failure(&self.app, message);
    }

    fn present(&self, view: Box<dyn ViewController>) {
        let Ok(state) = self.state() else {
            return;
        };
        let view = state.engine.views().open(view);
        bar::present(
            &self.app,
            PresentedView {
                view,
                icon: Icon::Glyph {
                    name: "workflow".into(),
                },
            },
        );
    }

    fn edit(&self, workflow: Option<&str>) {
        *lock(&TARGET) = Some(WorkflowTarget {
            id: workflow.map(ToOwned::to_owned),
        });
        let app = self.app.clone();
        // Windows are made on the main thread; this may run on the bar's worker.
        let _ = self.app.run_on_main_thread(move || {
            let existed = app.get_webview_window(settings::LABEL).is_some();
            settings::open(&app, Some(PAGE));
            if existed {
                emit(&app, &ShowWorkflow);
            }
        });
    }

    fn changed(&self) {
        changed(&self.app, true);
    }

    fn ran(&self, _record: &RunRecord, audit: Vec<spellbar_broker::AuditEntry>) {
        if let Ok(state) = self.state()
            && let Some(plugins) = &state.plugins
        {
            for entry in &audit {
                plugins.record_audit(entry);
            }
        }
        emit(&self.app, &WorkflowsChanged);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn runtime(state: &AppState) -> Result<Arc<Workflows>, CommandError> {
    state
        .workflows
        .as_ref()
        .map(|runtime| Arc::clone(&runtime.workflows))
        .ok_or_else(|| CommandError::Unsupported("Workflows are not available".into()))
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| CommandError::Failed(error.to_string()))?
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "called with whatever error a step returns"
)]
fn failed(error: impl ToString) -> CommandError {
    CommandError::Failed(error.to_string())
}

/// `text` cut at `MAX_TEST_OUTPUT` characters, and whether it was cut.
fn cut(text: &str) -> (String, bool) {
    match text.char_indices().nth(MAX_TEST_OUTPUT) {
        Some((end, _)) => (text[..end].to_owned(), true),
        None => (text.to_owned(), false),
    }
}

fn count(problems: &[Problem], severity: Severity) -> u32 {
    u32::try_from(
        problems
            .iter()
            .filter(|problem| problem.severity == severity)
            .count(),
    )
    .unwrap_or(u32::MAX)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "milliseconds since 1970 stay far below 2^53"
)]
fn summary(
    workflows: &Workflows,
    workflow: &Workflow,
    last: Option<&RunRecord>,
    next: Option<i64>,
) -> WorkflowSummary {
    let spec = workflow.spec.as_ref();
    WorkflowSummary {
        id: workflow.id.clone(),
        name: workflow.name(),
        description: spec
            .map(|spec| spec.description.clone())
            .unwrap_or_default(),
        icon: spec.map(|spec| spec.icon.clone()).unwrap_or_default(),
        enabled: spec.is_some_and(|spec| spec.enabled),
        readable: spec.is_some(),
        triggers: spec
            .map(|spec| spec.triggers.iter().map(|trigger| trigger.kind).collect())
            .unwrap_or_default(),
        errors: count(&workflow.problems, Severity::Error),
        warnings: count(&workflow.problems, Severity::Warning),
        running: workflows.is_running(&workflow.id),
        last_run: last.map(|record| LastRun {
            started: record.started,
            status: record.status,
            error: record.error.clone(),
        }),
        next_run: next.map(|millis| millis as f64),
    }
}

fn document(workflows: &Workflows, workflow: &Workflow) -> WorkflowDocument {
    WorkflowDocument {
        id: workflow.id.clone(),
        path: workflow.path.display().to_string(),
        source: workflows.library().source(&workflow.id).unwrap_or_default(),
        spec: workflow.spec.clone(),
        problems: workflow.problems.clone(),
    }
}

/// The workflow the editor should show, once: after it opened and after [`ShowWorkflow`].
/// `None`: nothing in particular.
#[tauri::command]
pub async fn workflows_take_target() -> Result<Option<WorkflowTarget>, CommandError> {
    Ok(lock(&TARGET).take())
}

/// The workflows folder and its workflows.
#[tauri::command]
pub async fn workflows_list(state: State<'_, AppState>) -> Result<WorkflowsList, CommandError> {
    let workflows = runtime(&state)?;
    blocking(move || {
        let mut last: HashMap<String, RunRecord> = HashMap::new();
        for record in workflows.history().runs(None, MAX_HISTORY as usize) {
            if !record.test {
                last.entry(record.workflow.clone()).or_insert(record);
            }
        }
        let next = workflows.next_runs();
        Ok(WorkflowsList {
            folder: workflows.library().folder().display().to_string(),
            workflows: workflows
                .library()
                .workflows()
                .iter()
                .map(|workflow| {
                    summary(
                        &workflows,
                        workflow,
                        last.get(&workflow.id),
                        next.get(&workflow.id)
                            .map(|when| when.timestamp().as_millisecond()),
                    )
                })
                .collect(),
        })
    })
    .await
}

/// What the editor offers.
#[tauri::command]
pub async fn workflows_meta() -> Result<WorkflowsMeta, CommandError> {
    Ok(WorkflowsMeta {
        text_ops: spellbar_flows::transform::TextOp::ALL
            .iter()
            .map(|(_, name)| (*name).to_owned())
            .collect(),
        mod_key: if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        }
        .into(),
    })
}

/// Workflow `id`'s file.
#[tauri::command]
pub async fn workflows_get(
    state: State<'_, AppState>,
    id: String,
) -> Result<WorkflowDocument, CommandError> {
    let workflows = runtime(&state)?;
    blocking(move || {
        let workflow = workflows
            .library()
            .get(&id)
            .ok_or_else(|| CommandError::NotFound(format!("There is no workflow “{id}”")))?;
        Ok(document(&workflows, &workflow))
    })
    .await
}

/// The problems of `spec`, as the editor holds it.
#[tauri::command]
pub async fn workflows_check(spec: WorkflowSpec) -> Result<Vec<Problem>, CommandError> {
    Ok(spellbar_flows::compile(&spec).1)
}

/// Saves `spec` as workflow `id`; answers the file as read back.
#[tauri::command]
pub async fn workflows_save(
    state: State<'_, AppState>,
    id: String,
    spec: WorkflowSpec,
) -> Result<WorkflowDocument, CommandError> {
    let workflows = runtime(&state)?;
    blocking(move || {
        let workflow = workflows.save(&id, &spec).map_err(failed)?;
        Ok(document(&workflows, &workflow))
    })
    .await
}

/// Saves `source` as workflow `id`'s file, as typed; answers the file as read back.
#[tauri::command]
pub async fn workflows_save_source(
    state: State<'_, AppState>,
    id: String,
    source: String,
) -> Result<WorkflowDocument, CommandError> {
    let workflows = runtime(&state)?;
    blocking(move || {
        let workflow = workflows
            .library()
            .save_source(&id, &source)
            .map_err(failed)?;
        Ok(document(&workflows, &workflow))
    })
    .await
}

/// Makes a workflow called `name` with a keyword trigger and a first step.
#[tauri::command]
pub async fn workflows_create(
    state: State<'_, AppState>,
    name: String,
) -> Result<WorkflowDocument, CommandError> {
    let workflows = runtime(&state)?;
    blocking(move || {
        let workflow = workflows.library().create(&name).map_err(failed)?;
        Ok(document(&workflows, &workflow))
    })
    .await
}

/// Deletes workflow `id`'s file.
#[tauri::command]
pub async fn workflows_delete(state: State<'_, AppState>, id: String) -> Result<(), CommandError> {
    let workflows = runtime(&state)?;
    blocking(move || {
        workflows.stop(&id);
        workflows.library().delete(&id).map_err(failed)
    })
    .await
}

/// Turns workflow `id` on or off.
#[tauri::command]
pub async fn workflows_set_enabled(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<(), CommandError> {
    let workflows = runtime(&state)?;
    blocking(move || {
        let workflow = workflows
            .library()
            .get(&id)
            .ok_or_else(|| CommandError::NotFound(format!("There is no workflow “{id}”")))?;
        let mut spec = workflow.spec.clone().ok_or_else(|| {
            CommandError::Failed("The file cannot be read; fix it in the editor first".into())
        })?;
        spec.enabled = enabled;
        workflows.save(&id, &spec).map_err(failed)?;
        Ok(())
    })
    .await
}

/// Stops every run of workflow `id`.
#[tauri::command]
pub async fn workflows_stop(state: State<'_, AppState>, id: String) -> Result<(), CommandError> {
    runtime(&state)?.stop(&id);
    Ok(())
}

/// Tells the editor about each step of a test run.
struct TestObserver {
    app: AppHandle,
    run: u32,
    current: Arc<AtomicU32>,
}

impl Observer for TestObserver {
    fn step_started(&self, index: usize, _step: &Step) {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        self.current.store(index, Ordering::Relaxed);
        emit(
            &self.app,
            &WorkflowTestEvent {
                run: self.run,
                update: TestUpdate::StepStarted { index },
            },
        );
    }

    fn step_finished(&self, index: usize, record: &StepRecord, output: &str) {
        let (output, truncated) = cut(output);
        emit(
            &self.app,
            &WorkflowTestEvent {
                run: self.run,
                update: TestUpdate::StepFinished {
                    index: u32::try_from(index).unwrap_or(u32::MAX),
                    record: record.clone(),
                    output,
                    truncated,
                },
            },
        );
    }
}

/// An effect as the editor shows it: its kind, title and text.
fn describe(effect: &Effect) -> (&'static str, String, String) {
    match effect {
        Effect::Copy(text) => ("copy", String::new(), text.clone()),
        Effect::Paste(text) => ("paste", String::new(), text.clone()),
        Effect::Notify { title, body } => ("notify", title.clone(), body.clone()),
        Effect::Hud(text) => ("hud", String::new(), text.clone()),
        Effect::Open(target) => ("open", String::new(), target.clone()),
        Effect::Show(shown) => ("show", shown.title.clone(), shown.text.clone()),
    }
}

/// Runs what the editor holds as a test, numbered `run`: [`WorkflowTestEvent`]s follow.
/// `input` stands for the trigger's text, `arguments` for the keyword's arguments in order.
/// Copy, paste, notify, open and show are only reported unless `perform` is set; commands,
/// scripts, the AI model and file writes always run.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "a command's arguments are the fields the editor sends"
)]
pub async fn workflows_test(
    app: AppHandle,
    state: State<'_, AppState>,
    run: u32,
    id: String,
    spec: WorkflowSpec,
    input: String,
    arguments: Vec<String>,
    perform: bool,
) -> Result<(), CommandError> {
    let workflows = runtime(&state)?;
    let (plan, problems) = spellbar_flows::compile(&spec);
    let Some(plan) = plan else {
        let message = problems
            .iter()
            .filter(|problem| problem.severity == Severity::Error)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        return Err(CommandError::InvalidArgument(message));
    };
    let declared = plan
        .keyword()
        .map(|(_, declared)| declared.to_vec())
        .unwrap_or_default();
    let values: BTreeMap<String, String> = declared
        .iter()
        .zip(arguments.iter().chain(std::iter::repeat(&String::new())))
        .map(|(argument, value)| (argument.name.clone(), value.clone()))
        .collect();
    let start = Start {
        trigger: spec.triggers.first().map(|trigger| trigger.kind),
        input,
        arguments: values,
        ..Start::default()
    };
    let current = Arc::new(AtomicU32::new(0));
    let observer = Arc::new(TestObserver {
        app: app.clone(),
        run,
        current: Arc::clone(&current),
    });
    let effects_app = app.clone();
    let effects = Arc::new(move |effect: &Effect| {
        let (kind, title, text) = describe(effect);
        emit(
            &effects_app,
            &WorkflowTestEvent {
                run,
                update: TestUpdate::Effect {
                    index: current.load(Ordering::Relaxed),
                    effect: kind.into(),
                    title,
                    text: cut(&text).0,
                    performed: perform,
                },
            },
        );
    });
    let done_app = app.clone();
    let cancel = workflows.test(
        &id,
        TestRun {
            plan,
            start,
            perform,
            observer,
            effects,
        },
        move |outcome| {
            if let Some(state) = done_app.try_state::<AppState>()
                && let Some(runtime) = &state.workflows
            {
                lock(&runtime.tests).remove(&run);
            }
            let (output, truncated) = cut(&outcome.output);
            emit(
                &done_app,
                &WorkflowTestEvent {
                    run,
                    update: TestUpdate::Finished {
                        record: outcome.record.clone(),
                        output,
                        truncated,
                    },
                },
            );
        },
    );
    if let Some(runtime) = &state.workflows {
        lock(&runtime.tests).insert(run, cancel);
    }
    Ok(())
}

/// Stops test run `run`.
#[tauri::command]
pub async fn workflows_stop_test(state: State<'_, AppState>, run: u32) -> Result<(), CommandError> {
    if let Some(runtime) = &state.workflows
        && let Some(cancel) = lock(&runtime.tests).remove(&run)
    {
        cancel.cancel();
    }
    Ok(())
}

/// The newest runs, of workflow `id` or all of them.
#[tauri::command]
pub async fn workflows_history(
    state: State<'_, AppState>,
    id: Option<String>,
    limit: u32,
) -> Result<Vec<RunRecord>, CommandError> {
    let workflows = runtime(&state)?;
    blocking(move || {
        Ok(workflows
            .history()
            .runs(id.as_deref(), limit.min(MAX_HISTORY) as usize))
    })
    .await
}

/// Forgets the runs of workflow `id`, or every run.
#[tauri::command]
pub async fn workflows_clear_history(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<String>,
) -> Result<(), CommandError> {
    let workflows = runtime(&state)?;
    blocking(move || {
        workflows.history().clear(id.as_deref()).map_err(failed)?;
        emit(&app, &WorkflowsChanged);
        Ok(())
    })
    .await
}

/// Shows workflow `id`'s file, or the workflows folder, in the file manager.
#[tauri::command]
pub async fn workflows_reveal(
    state: State<'_, AppState>,
    id: Option<String>,
) -> Result<(), CommandError> {
    let workflows = runtime(&state)?;
    blocking(move || {
        let path = match id {
            Some(id) => workflows
                .library()
                .get(&id)
                .map(|workflow| workflow.path.clone())
                .ok_or_else(|| CommandError::NotFound(format!("There is no workflow “{id}”")))?,
            None => workflows.library().folder().to_path_buf(),
        };
        if path.is_dir() {
            spellbar_platform::shell::open_path(&path).map_err(failed)
        } else {
            spellbar_platform::shell::reveal(&path).map_err(failed)
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::cut;

    #[test]
    fn long_output_is_cut_on_a_character() {
        let text = "é".repeat(super::MAX_TEST_OUTPUT + 5);
        let (cut_text, truncated) = cut(&text);
        assert!(truncated);
        assert_eq!(cut_text.chars().count(), super::MAX_TEST_OUTPUT);
        assert_eq!(cut("short"), ("short".to_owned(), false));
    }
}
