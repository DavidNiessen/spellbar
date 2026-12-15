//! Running a plan: steps in order, each one's output a variable for the next, within the
//! run's time limit, until the end, a condition stops it, a step fails or the run is
//! cancelled.
//!
//! # Variables
//!
//! | Name | Value |
//! | --- | --- |
//! | `input` | What the trigger brought: the arguments (joined by spaces), the copied text, the file's path |
//! | `output` | The previous step's output (`input` before the first step) |
//! | `steps.<id>` | The output of an earlier step (also `steps.<id>.output`) |
//! | `arguments.<name>`, `arguments.1` … `3` | The keyword trigger's arguments |
//! | `trigger.type`, `trigger.path`, `trigger.event`, `trigger.text` | What started the run |
//! | `workflow.name`, `workflow.id` | The workflow |
//! | `clipboard` | The clipboard's text, read when used |
//! | `date`, `time`, `now` | The local date (`2026-12-13`), time (`09:30`) and both in ISO 8601 |
//!
//! Everything a step does outside Spellbar goes through a [`Host`]: commands (built-in and
//! plugin ones, which go through the plugin broker like any other run), scripts, the AI
//! model, the clipboard, notifications and the bar. Only writing a file is done here.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use crate::compile::{Action, Condition, Plan, Step};
use crate::spec::{StepType, TriggerType};
use crate::template::Template;

/// Outputs longer than this are cut, so one step cannot fill the memory.
pub const MAX_OUTPUT_CHARS: usize = 1_000_000;

/// Stops a run from another thread, and tells steps that wait whether to give up.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// A token that is not cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancels.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether it was cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// A script to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptCall {
    /// A script file, `~` expanded.
    pub path: Option<std::path::PathBuf>,
    /// Or a command line for the user's shell.
    pub shell: Option<String>,
    /// Its arguments.
    pub arguments: Vec<String>,
    /// Written to its standard input.
    pub input: String,
}

/// A question for the AI model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCall {
    /// The prompt.
    pub prompt: String,
    /// Instructions.
    pub system: Option<String>,
    /// The preset to answer with.
    pub preset: Option<String>,
}

/// Text for the bar to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Shown {
    /// The view's title.
    pub title: String,
    /// A list (one row per line, or a JSON item list) rather than Markdown.
    pub list: bool,
    /// The text.
    pub text: String,
}

/// Something a step does outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Copy the text.
    Copy(String),
    /// Paste the text into the application in front.
    Paste(String),
    /// A notification.
    Notify {
        /// Its title.
        title: String,
        /// Its text.
        body: String,
    },
    /// A message in the HUD.
    Hud(String),
    /// Open a link, file or folder.
    Open(String),
    /// Show text in the bar.
    Show(Shown),
}

/// What the engine needs from the app. Calls block until done; long ones check `cancel`.
pub trait Host: Send + Sync {
    /// Runs a command of the bar by its item ID, with its primary action or `action`, and
    /// answers its text (what it copies or pastes, shows, or says).
    ///
    /// # Errors
    ///
    /// Why it failed, for the user.
    fn command(
        &self,
        command: &str,
        action: Option<&str>,
        arguments: &[String],
        cancel: &Cancel,
        timeout: Duration,
    ) -> Result<String, String>;

    /// Runs a script and answers its standard output.
    ///
    /// # Errors
    ///
    /// Why it failed (its last line of errors, its exit code), for the user.
    fn script(
        &self,
        call: &ScriptCall,
        cancel: &Cancel,
        timeout: Duration,
    ) -> Result<String, String>;

    /// Asks the AI model and answers its reply.
    ///
    /// # Errors
    ///
    /// Why there is no answer, for the user.
    fn ai(&self, call: &AiCall, cancel: &Cancel, timeout: Duration) -> Result<String, String>;

    /// The clipboard's text.
    fn clipboard(&self) -> Option<String>;

    /// Does something outside.
    ///
    /// # Errors
    ///
    /// Why it could not, for the user.
    fn effect(&self, effect: Effect) -> Result<(), String>;
}

/// Hears about a run as it goes, such as the editor's test run.
pub trait Observer: Send + Sync {
    /// A step starts.
    fn step_started(&self, _index: usize, _step: &Step) {}
    /// A step ended; `output` is all of it, unlike the record's preview.
    fn step_finished(&self, _index: usize, _record: &StepRecord, _output: &str) {}
}

/// An observer that hears nothing.
#[derive(Debug, Default)]
pub struct NoObserver;

impl Observer for NoObserver {}

/// What started a run, with what it brought.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Start {
    /// The kind of trigger; `None` for a run from the editor or the Workflows command.
    pub trigger: Option<TriggerType>,
    /// What it brought (`input`).
    pub input: String,
    /// The keyword trigger's arguments by name.
    pub arguments: BTreeMap<String, String>,
    /// The file of a file trigger.
    pub path: Option<String>,
    /// The file event (`created`, `changed`, `removed`).
    pub event: Option<String>,
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum RunStatus {
    /// Every step ran.
    Succeeded,
    /// A condition ended it early, as planned.
    Stopped,
    /// A step failed.
    Failed,
    /// It was cancelled.
    Cancelled,
    /// It ran out of time.
    TimedOut,
}

/// How a step went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum StepStatus {
    /// It ran.
    Succeeded,
    /// Its `when` did not hold.
    Skipped,
    /// It failed.
    Failed,
    /// It ended the run as planned (a condition).
    Stopped,
}

/// One step of a run, for the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct StepRecord {
    /// Its ID.
    pub id: String,
    /// Its label.
    pub label: String,
    /// Its type.
    pub kind: StepType,
    /// How it went.
    pub status: StepStatus,
    /// Why it failed.
    pub error: Option<String>,
    /// How long it took, in milliseconds.
    pub millis: u32,
    /// How many characters it gave.
    pub output_chars: u32,
    /// What it acted on (the command, the script, the file), for the audit log.
    pub target: Option<String>,
}

/// One run, for the history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct RunRecord {
    /// The workflow's ID.
    pub workflow: String,
    /// Its name then.
    pub name: String,
    /// What started it; `None`: the user ran it by hand.
    pub trigger: Option<TriggerType>,
    /// When it started, in milliseconds since 1970.
    pub started: f64,
    /// How long it took, in milliseconds.
    pub millis: u32,
    /// How it ended.
    pub status: RunStatus,
    /// Why it failed.
    pub error: Option<String>,
    /// Its steps, as far as it got.
    pub steps: Vec<StepRecord>,
    /// A test run from the editor.
    #[serde(default)]
    pub test: bool,
}

/// A run's result: its record and its last output.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// For the history.
    pub record: RunRecord,
    /// The last step's output.
    pub output: String,
}

enum StepEnd {
    Output(String),
    Stop,
}

struct Run<'a> {
    host: &'a dyn Host,
    cancel: &'a Cancel,
    deadline: Instant,
    vars: BTreeMap<String, String>,
}

impl Run<'_> {
    fn lookup(&self, name: &str) -> Option<String> {
        if let Some(value) = self.vars.get(name) {
            return Some(value.clone());
        }
        if let Some(id) = name
            .strip_prefix("steps.")
            .and_then(|rest| rest.strip_suffix(".output"))
        {
            return self.vars.get(&format!("steps.{id}")).cloned();
        }
        match name {
            "clipboard" => self.host.clipboard(),
            "date" | "time" | "now" => {
                let now = jiff::ZonedDateTime::now();
                Some(match name {
                    "date" => now.date().to_string(),
                    "time" => now.strftime("%H:%M").to_string(),
                    _ => now.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string(),
                })
            }
            _ => None,
        }
    }

    fn render(&self, template: &Template) -> String {
        template.render(&|name| self.lookup(name))
    }

    fn test(&self, condition: &Condition) -> Result<bool, String> {
        let value = self.render(&condition.value);
        let operand = self.render(&condition.operand);
        Ok(condition.op.test(&value, &operand)? != condition.negate)
    }

    fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    /// Runs one step; `Ok(Stop)` when a condition ends the run.
    #[expect(clippy::too_many_lines, reason = "one arm per step type")]
    fn step(&self, step: &Step, target: &mut Option<String>) -> Result<StepEnd, String> {
        let output = self.vars.get("output").cloned().unwrap_or_default();
        let timeout = step
            .timeout
            .map_or_else(|| self.remaining(), |limit| limit.min(self.remaining()));
        let effect = |effect: Effect| self.host.effect(effect).map(|()| output.clone());
        let text = match &step.action {
            Action::Command {
                command,
                action,
                arguments,
            } => {
                *target = Some(command.clone());
                let arguments: Vec<String> = arguments
                    .iter()
                    .map(|argument| self.render(argument))
                    .collect();
                self.host
                    .command(command, action.as_deref(), &arguments, self.cancel, timeout)?
            }
            Action::Script {
                path,
                shell,
                arguments,
                input,
            } => {
                let call = ScriptCall {
                    path: path
                        .as_ref()
                        .map(|path| crate::compile::expand_home(self.render(path).trim())),
                    shell: shell.as_ref().map(|shell| self.render(shell)),
                    arguments: arguments
                        .iter()
                        .map(|argument| self.render(argument))
                        .collect(),
                    input: self.render(input),
                };
                *target = call
                    .path
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .or_else(|| call.shell.clone());
                self.host.script(&call, self.cancel, timeout)?
            }
            Action::Ai {
                prompt,
                system,
                preset,
            } => {
                // Which model answers without a preset is up to the host's settings.
                target.clone_from(preset);
                let call = AiCall {
                    prompt: self.render(prompt),
                    system: system.as_ref().map(|system| self.render(system)),
                    preset: preset.clone(),
                };
                self.host.ai(&call, self.cancel, timeout)?
            }
            Action::Text { op, input } => op.apply(&self.render(input))?,
            Action::Regex {
                regex,
                mode,
                replace,
                input,
            } => mode.apply(regex, &self.render(input), &self.render(replace)),
            Action::Json { path, input } => path.apply(&self.render(input))?,
            Action::Template(text) => self.render(text),
            Action::Filter { regex, keep, input } => {
                crate::transform::filter_lines(regex, &self.render(input), *keep)
            }
            Action::Condition {
                condition,
                fail,
                message,
            } => {
                if self.test(condition)? {
                    output
                } else if *fail {
                    let message = self.render(message);
                    return Err(if message.trim().is_empty() {
                        "The condition did not hold".into()
                    } else {
                        message
                    });
                } else {
                    return Ok(StepEnd::Stop);
                }
            }
            Action::Copy(text) => effect(Effect::Copy(self.render(text)))?,
            Action::Paste(text) => effect(Effect::Paste(self.render(text)))?,
            Action::Notify { title, text } => effect(Effect::Notify {
                title: self.render(title),
                body: self.render(text),
            })?,
            Action::Hud(text) => effect(Effect::Hud(self.render(text)))?,
            Action::Open(target_text) => {
                let opened = self.render(target_text).trim().to_owned();
                *target = Some(opened.clone());
                effect(Effect::Open(opened))?
            }
            Action::WriteFile { path, text, append } => {
                let path = crate::compile::expand_home(self.render(path).trim());
                *target = Some(path.display().to_string());
                write_file(&path, &self.render(text), *append)?;
                output
            }
            Action::Show { list, title, text } => effect(Effect::Show(Shown {
                title: self.render(title),
                list: *list,
                text: self.render(text),
            }))?,
        };
        Ok(StepEnd::Output(cap(text)))
    }
}

fn cap(mut text: String) -> String {
    if text.len() > MAX_OUTPUT_CHARS
        && let Some((index, _)) = text.char_indices().nth(MAX_OUTPUT_CHARS)
    {
        text.truncate(index);
    }
    text
}

fn write_file(path: &std::path::Path, text: &str, append: bool) -> Result<(), String> {
    use std::io::Write as _;
    if path.as_os_str().is_empty() || path.is_relative() {
        return Err(format!(
            "“{}” is not a full path; start it with / or ~/",
            path.display()
        ));
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|error| format!("Could not make {}: {error}", folder.display()))?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(path)
        .map_err(|error| format!("Could not open {}: {error}", path.display()))?;
    file.write_all(text.as_bytes())
        .and_then(|()| {
            if append && !text.ends_with('\n') {
                file.write_all(b"\n")
            } else {
                Ok(())
            }
        })
        .map_err(|error| format!("Could not write {}: {error}", path.display()))
}

fn millis(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}

/// Runs `plan` (the workflow `workflow_id`) started by `start`. Blocks until it ends; cancel
/// it with `cancel` from another thread.
#[expect(
    clippy::too_many_lines,
    reason = "the run's steps, recorded as they go"
)]
pub fn run(
    workflow_id: &str,
    plan: &Plan,
    start: &Start,
    host: &dyn Host,
    observer: &dyn Observer,
    cancel: &Cancel,
) -> Outcome {
    let started_at = Instant::now();
    let started = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0)
        .floor();
    let mut vars = BTreeMap::new();
    vars.insert("input".to_owned(), start.input.clone());
    vars.insert("output".to_owned(), start.input.clone());
    vars.insert("workflow.name".to_owned(), plan.name.clone());
    vars.insert("workflow.id".to_owned(), workflow_id.to_owned());
    vars.insert(
        "trigger.type".to_owned(),
        start.trigger.map_or("manual", TriggerType::name).to_owned(),
    );
    vars.insert("trigger.text".to_owned(), start.input.clone());
    vars.extend(
        start
            .path
            .clone()
            .map(|path| ("trigger.path".to_owned(), path)),
    );
    vars.extend(
        start
            .event
            .clone()
            .map(|event| ("trigger.event".to_owned(), event)),
    );
    if let Some((_, declared)) = plan.keyword() {
        for (index, argument) in declared.iter().enumerate() {
            let value = start
                .arguments
                .get(&argument.name)
                .cloned()
                .unwrap_or_default();
            vars.insert(format!("arguments.{}", index + 1), value.clone());
            vars.insert(format!("arguments.{}", argument.name), value);
        }
    }
    let mut run = Run {
        host,
        cancel,
        deadline: started_at + plan.timeout,
        vars,
    };
    let mut steps = Vec::new();
    let mut status = RunStatus::Succeeded;
    let mut error = None;
    for (index, step) in plan.steps.iter().enumerate() {
        if cancel.is_cancelled() {
            status = RunStatus::Cancelled;
            break;
        }
        if run.remaining().is_zero() {
            status = RunStatus::TimedOut;
            error = Some(format!(
                "The run took longer than {}",
                describe(plan.timeout)
            ));
            break;
        }
        observer.step_started(index, step);
        let step_started = Instant::now();
        let mut target = None;
        let skip = match &step.when {
            Some(condition) => match run.test(condition) {
                Ok(holds) => Ok(!holds),
                Err(message) => Err(message),
            },
            None => Ok(false),
        };
        let result = match skip {
            Ok(true) => None,
            Ok(false) => Some(run.step(step, &mut target)),
            Err(message) => Some(Err(message)),
        };
        let input = run.vars.get("output").cloned().unwrap_or_default();
        let (step_status, output, step_error) = match result {
            None => (StepStatus::Skipped, input, None),
            Some(Ok(StepEnd::Output(output))) => (StepStatus::Succeeded, output, None),
            Some(Ok(StepEnd::Stop)) => (StepStatus::Stopped, input, None),
            Some(Err(message)) => {
                let message = if cancel.is_cancelled() {
                    "Cancelled".to_owned()
                } else if run.remaining().is_zero() {
                    format!("The run took longer than {}", describe(plan.timeout))
                } else {
                    message
                };
                (StepStatus::Failed, String::new(), Some(message))
            }
        };
        let record = StepRecord {
            id: step.id.clone(),
            label: step.label.clone(),
            kind: step.kind,
            status: step_status,
            error: step_error.clone(),
            millis: millis(step_started.elapsed()),
            output_chars: u32::try_from(output.chars().count()).unwrap_or(u32::MAX),
            target,
        };
        observer.step_finished(index, &record, &output);
        steps.push(record);
        run.vars
            .insert(format!("steps.{}", step.id), output.clone());
        // `{{input}}` and `{{output}}` are both the previous step's output.
        run.vars.insert("input".to_owned(), output.clone());
        run.vars.insert("output".to_owned(), output);
        match step_status {
            StepStatus::Stopped => {
                status = RunStatus::Stopped;
                break;
            }
            StepStatus::Failed if !step.continue_on_error => {
                status = if cancel.is_cancelled() {
                    RunStatus::Cancelled
                } else if run.remaining().is_zero() {
                    RunStatus::TimedOut
                } else {
                    RunStatus::Failed
                };
                error = step_error.map(|message| format!("{}: {message}", step.label));
                break;
            }
            _ => {}
        }
    }
    let output = run.vars.remove("output").unwrap_or_default();
    Outcome {
        record: RunRecord {
            workflow: workflow_id.to_owned(),
            name: plan.name.clone(),
            trigger: start.trigger,
            started,
            millis: millis(started_at.elapsed()),
            status,
            error,
            steps,
            test: false,
        },
        output,
    }
}

/// `90s`, `5m`, `1h 30m`.
pub fn describe(duration: Duration) -> String {
    let seconds = duration.as_secs();
    match (seconds / 3600, seconds % 3600 / 60, seconds % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, 0) => format!("{m}m"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, 0, _) => format!("{h}h"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}
