//! Checking a workflow file and turning it into a [`Plan`] the engine runs.

use std::path::PathBuf;
use std::time::Duration;

use globset::{Glob, GlobMatcher};
use regex::Regex;

use crate::schedule::{self, Cron, Schedule};
use crate::spec::{ConditionSpec, StepSpec, StepType, TriggerSpec, TriggerType, WorkflowSpec};
use crate::template::Template;
use crate::transform::{CompareOp, JsonPath, RegexMode, TextOp};

/// How long a run may take when the file does not say.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_mins(5);
/// Reads a hotkey, where `mod` is Command on macOS and Control elsewhere, as in the bar's
/// own shortcuts. Answers the hotkey in its normal spelling, such as `Ctrl+Shift+K`.
///
/// # Errors
///
/// When the text is not a hotkey, for the user.
pub fn hotkey(text: &str) -> Result<String, spellbar_protocol::HotkeyError> {
    let primary = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    text.trim()
        .split('+')
        .map(|token| {
            if token.trim().eq_ignore_ascii_case("mod") {
                primary
            } else {
                token
            }
        })
        .collect::<Vec<_>>()
        .join("+")
        .parse::<spellbar_protocol::Hotkey>()
        .map(|hotkey| hotkey.to_string())
}

/// The most arguments a keyword trigger takes.
pub const MAX_ARGUMENTS: usize = 3;

/// How bad a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "ProblemSeverity")] // Its name in the app's TypeScript bindings.
pub enum Severity {
    /// Something is ignored or may not do what was meant; the workflow still runs.
    Warning,
    /// The workflow cannot run until it is fixed.
    Error,
}

/// A mistake in a workflow file.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "WorkflowProblem")] // Its name in the app's TypeScript bindings.
pub struct Problem {
    /// How bad it is.
    pub severity: Severity,
    /// The trigger it is about, counted from 0.
    pub trigger: Option<u32>,
    /// The step it is about, counted from 0.
    pub step: Option<u32>,
    /// What is wrong, for the user.
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.trigger, self.step) {
            (Some(index), _) => write!(f, "Trigger {}: {}", index + 1, self.message),
            (_, Some(index)) => write!(f, "Step {}: {}", index + 1, self.message),
            _ => f.write_str(&self.message),
        }
    }
}

/// File events a file trigger listens for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FileEvents {
    /// A file appeared.
    pub created: bool,
    /// A file's contents changed.
    pub changed: bool,
    /// A file went away.
    pub removed: bool,
}

/// A checked trigger.
#[derive(Debug, Clone)]
pub enum Trigger {
    /// In the bar.
    Keyword {
        /// An extra word it is found by; may be empty.
        keyword: String,
        /// Its arguments.
        arguments: Vec<crate::spec::ArgumentSpec>,
    },
    /// A global hotkey, as written (`mod+shift+k`).
    Hotkey(String),
    /// A time.
    Schedule(Schedule),
    /// A file in a folder.
    File {
        /// The folder, with `~` expanded.
        folder: PathBuf,
        /// The file names that count; all when `None`.
        pattern: Option<GlobMatcher>,
        /// Which events count.
        events: FileEvents,
        /// Also the folders inside.
        recursive: bool,
    },
    /// A copy, of text matching the expression when there is one.
    Clipboard(Option<Regex>),
}

impl Trigger {
    /// The kind.
    pub fn kind(&self) -> TriggerType {
        match self {
            Self::Keyword { .. } => TriggerType::Keyword,
            Self::Hotkey(_) => TriggerType::Hotkey,
            Self::Schedule(_) => TriggerType::Schedule,
            Self::File { .. } => TriggerType::File,
            Self::Clipboard(_) => TriggerType::Clipboard,
        }
    }
}

/// A checked condition.
#[derive(Debug, Clone)]
pub struct Condition {
    pub(crate) value: Template,
    pub(crate) op: CompareOp,
    pub(crate) operand: Template,
    pub(crate) negate: bool,
}

/// What a step does, checked.
#[derive(Debug, Clone)]
pub(crate) enum Action {
    Command {
        command: String,
        action: Option<String>,
        arguments: Vec<Template>,
    },
    Script {
        path: Option<Template>,
        shell: Option<Template>,
        arguments: Vec<Template>,
        input: Template,
    },
    Ai {
        prompt: Template,
        system: Option<Template>,
        preset: Option<String>,
    },
    Text {
        op: TextOp,
        input: Template,
    },
    Regex {
        regex: Regex,
        mode: RegexMode,
        replace: Template,
        input: Template,
    },
    Json {
        path: JsonPath,
        input: Template,
    },
    Template(Template),
    Filter {
        regex: Regex,
        keep: bool,
        input: Template,
    },
    Condition {
        condition: Condition,
        fail: bool,
        message: Template,
    },
    Copy(Template),
    Paste(Template),
    Notify {
        title: Template,
        text: Template,
    },
    Hud(Template),
    Open(Template),
    WriteFile {
        path: Template,
        text: Template,
        append: bool,
    },
    Show {
        list: bool,
        title: Template,
        text: Template,
    },
}

/// A checked step.
#[derive(Debug, Clone)]
pub struct Step {
    /// The name of its output (`steps.<id>`).
    pub id: String,
    /// What the log calls it.
    pub label: String,
    /// The kind.
    pub kind: StepType,
    pub(crate) when: Option<Condition>,
    pub(crate) timeout: Option<Duration>,
    pub(crate) continue_on_error: bool,
    pub(crate) action: Action,
}

/// A workflow ready to run.
#[derive(Debug, Clone)]
pub struct Plan {
    /// Its name.
    pub name: String,
    /// The longest a run may take.
    pub timeout: Duration,
    /// What starts it.
    pub triggers: Vec<Trigger>,
    /// What it does.
    pub steps: Vec<Step>,
}

impl Plan {
    /// Whether a step shows something in the bar.
    pub fn shows_in_bar(&self) -> bool {
        self.steps.iter().any(|step| step.kind == StepType::Show)
    }

    /// The keyword trigger, if it has one.
    pub fn keyword(&self) -> Option<(&str, &[crate::spec::ArgumentSpec])> {
        self.triggers.iter().find_map(|trigger| match trigger {
            Trigger::Keyword { keyword, arguments } => {
                Some((keyword.as_str(), arguments.as_slice()))
            }
            _ => None,
        })
    }
}

/// Collects problems while checking.
struct Checker {
    problems: Vec<Problem>,
    trigger: Option<u32>,
    step: Option<u32>,
}

impl Checker {
    fn push(&mut self, severity: Severity, message: impl Into<String>) {
        self.problems.push(Problem {
            severity,
            trigger: self.trigger,
            step: self.step,
            message: message.into(),
        });
    }

    fn error(&mut self, message: impl Into<String>) {
        self.push(Severity::Error, message);
    }

    fn warning(&mut self, message: impl Into<String>) {
        self.push(Severity::Warning, message);
    }

    fn has_errors(&self) -> bool {
        self.problems
            .iter()
            .any(|problem| problem.severity == Severity::Error)
    }

    /// A template; an error leaves an empty one.
    fn template(&mut self, field: &str, text: &str) -> Template {
        Template::parse(text).unwrap_or_else(|error| {
            self.error(format!("{field}: {error}"));
            Template::default()
        })
    }

    /// A template that defaults to the previous output.
    fn input(&mut self, field: &str, text: &str) -> Template {
        if text.trim().is_empty() {
            self.template(field, "{{output}}")
        } else {
            self.template(field, text)
        }
    }

    fn required<'a>(&mut self, field: &str, value: &'a str, kind: StepType) -> Option<&'a str> {
        if value.trim().is_empty() {
            self.error(format!("A {} step needs “{field}”", kind.name()));
            None
        } else {
            Some(value)
        }
    }

    fn duration(&mut self, field: &str, text: &str) -> Option<Duration> {
        if text.trim().is_empty() {
            return None;
        }
        match schedule::duration(text) {
            Ok(duration) if duration.is_zero() => {
                self.warning(format!("{field} is zero; ignored"));
                None
            }
            Ok(duration) => Some(duration),
            Err(message) => {
                self.warning(format!("{field}: {message}; ignored"));
                None
            }
        }
    }

    fn condition(&mut self, field: &str, spec: &ConditionSpec) -> Condition {
        let op = CompareOp::parse(&spec.op).unwrap_or_else(|| {
            self.error(format!(
                "{field}: unknown operator “{}”; use not-empty, empty, equals, contains, \
                 starts-with, ends-with, matches, greater or less",
                spec.op
            ));
            CompareOp::NotEmpty
        });
        if op == CompareOp::Matches
            && !spec.operand.contains("{{")
            && let Err(message) = crate::transform::regex(&spec.operand, "")
        {
            self.error(format!("{field}: {message}"));
        }
        Condition {
            value: self.input(field, &spec.value),
            op,
            operand: self.template(field, &spec.operand),
            negate: spec.negate,
        }
    }
}

/// Checks `spec` and builds its plan; `None` when an error keeps it from running. Problems
/// come in the order of the file.
pub fn compile(spec: &WorkflowSpec) -> (Option<Plan>, Vec<Problem>) {
    let mut checker = Checker {
        problems: Vec::new(),
        trigger: None,
        step: None,
    };
    if spec.name.trim().is_empty() {
        checker.error("Give the workflow a name");
    }
    let timeout = checker
        .duration("timeout", &spec.timeout)
        .unwrap_or(DEFAULT_TIMEOUT);
    let mut triggers = Vec::new();
    let mut keywords = 0;
    for (index, trigger) in spec.triggers.iter().enumerate() {
        checker.trigger = u32::try_from(index).ok();
        if trigger.kind == TriggerType::Keyword {
            keywords += 1;
            if keywords == 2 {
                checker.warning("Only the first keyword trigger counts");
            }
        }
        triggers.extend(compile_trigger(&mut checker, trigger));
    }
    checker.trigger = None;
    if spec.steps.is_empty() {
        checker.error("Add a step");
    }
    let mut steps = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    let argument_names: Vec<String> = spec
        .triggers
        .iter()
        .flat_map(|trigger| {
            trigger
                .arguments
                .iter()
                .map(|argument| argument.name.clone())
        })
        .collect();
    for (index, step) in spec.steps.iter().enumerate() {
        checker.step = u32::try_from(index).ok();
        let id = if step.id.trim().is_empty() {
            format!("step{}", index + 1)
        } else {
            step.id.trim().to_owned()
        };
        if !id
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
        {
            checker.error(format!(
                "The ID “{id}” may only have letters, digits, “-” and “_”"
            ));
        }
        if ids.contains(&id) {
            checker.error(format!("Another step has the ID “{id}”"));
        }
        let mut compiled = compile_step(&mut checker, step, id.clone());
        if step.name.trim().is_empty() && step.id.trim().is_empty() {
            // Messages and the history name a step without a name or ID by its place.
            compiled.label = format!("Step {}", index + 1);
        }
        check_names(&mut checker, &compiled, &ids, &argument_names);
        ids.push(id);
        steps.push(compiled);
    }
    checker.step = None;
    if checker.has_errors() {
        return (None, checker.problems);
    }
    let plan = Plan {
        name: spec.name.trim().to_owned(),
        timeout,
        triggers,
        steps,
    };
    (Some(plan), checker.problems)
}

fn compile_trigger(checker: &mut Checker, spec: &TriggerSpec) -> Option<Trigger> {
    match spec.kind {
        TriggerType::Keyword => {
            if spec.arguments.len() > MAX_ARGUMENTS {
                checker.warning("A keyword takes at most three arguments; the others are ignored");
            }
            let arguments: Vec<_> = spec.arguments.iter().take(MAX_ARGUMENTS).cloned().collect();
            for argument in &arguments {
                let name = argument.name.trim();
                if name.is_empty()
                    || !name
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
                {
                    checker.error(format!(
                        "“{name}” is not an argument name: use letters, digits, “-” and “_”"
                    ));
                }
            }
            Some(Trigger::Keyword {
                keyword: spec.keyword.trim().to_owned(),
                arguments,
            })
        }
        TriggerType::Hotkey => {
            if spec.hotkey.trim().is_empty() {
                checker.error("A hotkey trigger needs a hotkey, such as mod+shift+k");
                return None;
            }
            match hotkey(&spec.hotkey) {
                Ok(hotkey) => Some(Trigger::Hotkey(hotkey)),
                Err(error) => {
                    checker.error(format!("“{}” is not a hotkey: {error}", spec.hotkey.trim()));
                    None
                }
            }
        }
        TriggerType::Schedule => compile_schedule(checker, spec).map(Trigger::Schedule),
        TriggerType::File => {
            if spec.folder.trim().is_empty() {
                checker.error("A file trigger needs a folder");
                return None;
            }
            let pattern = if spec.pattern.trim().is_empty() {
                None
            } else {
                match Glob::new(spec.pattern.trim()) {
                    Ok(glob) => Some(glob.compile_matcher()),
                    Err(error) => {
                        checker.error(format!("“{}” is not a file pattern: {error}", spec.pattern));
                        None
                    }
                }
            };
            let mut events = FileEvents::default();
            for event in &spec.events {
                match event.trim() {
                    "created" => events.created = true,
                    "changed" => events.changed = true,
                    "removed" => events.removed = true,
                    other => checker.warning(format!(
                        "Unknown event “{other}”; use created, changed or removed"
                    )),
                }
            }
            if events == FileEvents::default() {
                events.created = true;
                events.changed = true;
            }
            Some(Trigger::File {
                folder: expand_home(spec.folder.trim()),
                pattern,
                events,
                recursive: spec.recursive,
            })
        }
        TriggerType::Clipboard => {
            if spec.pattern.trim().is_empty() {
                return Some(Trigger::Clipboard(None));
            }
            match crate::transform::regex(&spec.pattern, "") {
                Ok(regex) => Some(Trigger::Clipboard(Some(regex))),
                Err(message) => {
                    checker.error(message);
                    None
                }
            }
        }
    }
}

fn compile_schedule(checker: &mut Checker, spec: &TriggerSpec) -> Option<Schedule> {
    let given = [
        !spec.every.trim().is_empty(),
        !spec.at.trim().is_empty(),
        !spec.cron.trim().is_empty(),
    ]
    .iter()
    .filter(|given| **given)
    .count();
    if given != 1 {
        checker.error("A schedule needs exactly one of “every”, “at” or “cron”");
        return None;
    }
    if !spec.every.trim().is_empty() {
        return match schedule::duration(&spec.every) {
            Ok(interval) if interval < schedule::MIN_INTERVAL => {
                checker.warning("Schedules run at most once a minute; using 1m");
                Some(Schedule::Every(schedule::MIN_INTERVAL))
            }
            Ok(interval) => Some(Schedule::Every(interval)),
            Err(message) => {
                checker.error(message);
                None
            }
        };
    }
    if !spec.at.trim().is_empty() {
        let time = match schedule::time_of_day(&spec.at) {
            Ok(time) => time,
            Err(message) => {
                checker.error(message);
                return None;
            }
        };
        let mut days = Vec::new();
        for day in &spec.days {
            match schedule::weekday(day) {
                Some(weekday) => days.push(weekday),
                None => checker.error(format!("“{day}” is not a day; use mon, tue … sun")),
            }
        }
        return Some(Schedule::At { time, days });
    }
    match Cron::parse(&spec.cron) {
        Ok(cron) => Some(Schedule::Cron(Box::new(cron))),
        Err(message) => {
            checker.error(message);
            None
        }
    }
}

#[expect(clippy::too_many_lines, reason = "one arm per step type")]
fn compile_step(checker: &mut Checker, spec: &StepSpec, id: String) -> Step {
    let kind = spec.kind;
    let label = if spec.name.trim().is_empty() {
        id.clone()
    } else {
        spec.name.trim().to_owned()
    };
    let when = spec
        .when
        .as_ref()
        .map(|condition| checker.condition("when", condition));
    let timeout = checker.duration("timeout", &spec.timeout);
    let regex = |checker: &mut Checker| {
        checker
            .required("pattern", &spec.pattern, kind)
            .and_then(
                |pattern| match crate::transform::regex(pattern, &spec.flags) {
                    Ok(regex) => Some(regex),
                    Err(message) => {
                        checker.error(message);
                        None
                    }
                },
            )
            .unwrap_or_else(|| Regex::new("$^").expect("a valid expression"))
    };
    let action = match kind {
        StepType::Command => {
            checker.required("command", &spec.command, kind);
            Action::Command {
                command: spec.command.trim().to_owned(),
                action: Some(spec.action.trim().to_owned()).filter(|action| !action.is_empty()),
                arguments: spec
                    .arguments
                    .iter()
                    .map(|argument| checker.template("arguments", argument))
                    .collect(),
            }
        }
        StepType::Script => {
            let has_path = !spec.path.trim().is_empty();
            let has_shell = !spec.shell.trim().is_empty();
            if has_path == has_shell {
                checker.error(
                    "A script step needs either “path” (a script file) or “shell” (a command line)",
                );
            }
            Action::Script {
                path: has_path.then(|| checker.template("path", &spec.path)),
                shell: has_shell.then(|| checker.template("shell", &spec.shell)),
                arguments: spec
                    .arguments
                    .iter()
                    .map(|argument| checker.template("arguments", argument))
                    .collect(),
                input: checker.input("input", &spec.input),
            }
        }
        StepType::Ai => {
            checker.required("prompt", &spec.prompt, kind);
            Action::Ai {
                prompt: checker.template("prompt", &spec.prompt),
                system: (!spec.system.trim().is_empty())
                    .then(|| checker.template("system", &spec.system)),
                preset: Some(spec.preset.trim().to_owned()).filter(|preset| !preset.is_empty()),
            }
        }
        StepType::Text => {
            let op = checker
                .required("op", &spec.op, kind)
                .and_then(|name| {
                    let op = TextOp::parse(name);
                    if op.is_none() {
                        let known: Vec<&str> = TextOp::ALL.iter().map(|(_, name)| *name).collect();
                        checker.error(format!(
                            "Unknown text operation “{name}”; use {}",
                            known.join(", ")
                        ));
                    }
                    op
                })
                .unwrap_or(TextOp::Trim);
            Action::Text {
                op,
                input: checker.input("input", &spec.input),
            }
        }
        StepType::Regex => {
            let mode = RegexMode::parse(&spec.mode).unwrap_or_else(|| {
                checker.error(format!(
                    "Unknown mode “{}”; use match, all, replace, split or test",
                    spec.mode
                ));
                RegexMode::Match
            });
            Action::Regex {
                regex: regex(checker),
                mode,
                replace: checker.template("replace", &spec.replace),
                input: checker.input("input", &spec.input),
            }
        }
        StepType::Json => {
            let path = checker
                .required("query", &spec.query, kind)
                .and_then(|query| match JsonPath::parse(query) {
                    Ok(path) => Some(path),
                    Err(message) => {
                        checker.error(message);
                        None
                    }
                })
                .unwrap_or_else(|| JsonPath::parse("$").expect("the root"));
            Action::Json {
                path,
                input: checker.input("input", &spec.input),
            }
        }
        StepType::Template => {
            checker.required("text", &spec.text, kind);
            Action::Template(checker.template("text", &spec.text))
        }
        StepType::Filter => {
            let keep = match spec.mode.trim() {
                "" | "keep" => true,
                "drop" => false,
                other => {
                    checker.error(format!("Unknown mode “{other}”; use keep or drop"));
                    true
                }
            };
            Action::Filter {
                regex: regex(checker),
                keep,
                input: checker.input("input", &spec.input),
            }
        }
        StepType::Condition => {
            let condition = match &spec.condition {
                Some(condition) => checker.condition("condition", condition),
                None => checker.condition("condition", &ConditionSpec::default()),
            };
            let fail = match spec.otherwise.trim() {
                "" | "stop" => false,
                "fail" => true,
                other => {
                    checker.error(format!("Unknown “otherwise” “{other}”; use stop or fail"));
                    false
                }
            };
            Action::Condition {
                condition,
                fail,
                message: checker.template("message", &spec.message),
            }
        }
        StepType::Copy => Action::Copy(checker.input("text", &spec.text)),
        StepType::Paste => Action::Paste(checker.input("text", &spec.text)),
        StepType::Notify => Action::Notify {
            title: if spec.title.trim().is_empty() {
                checker.template("title", "{{workflow.name}}")
            } else {
                checker.template("title", &spec.title)
            },
            text: checker.input("text", &spec.text),
        },
        StepType::Hud => Action::Hud(checker.input("text", &spec.text)),
        StepType::Open => Action::Open(checker.input("target", &spec.target)),
        StepType::WriteFile => {
            checker.required("path", &spec.path, kind);
            Action::WriteFile {
                path: checker.template("path", &spec.path),
                text: checker.input("text", &spec.text),
                append: spec.append,
            }
        }
        StepType::Show => {
            let list = match spec.view.trim() {
                "" | "detail" => false,
                "list" => true,
                other => {
                    checker.error(format!("Unknown view “{other}”; use detail or list"));
                    false
                }
            };
            Action::Show {
                list,
                title: if spec.title.trim().is_empty() {
                    checker.template("title", "{{workflow.name}}")
                } else {
                    checker.template("title", &spec.title)
                },
                text: checker.input("text", &spec.text),
            }
        }
    };
    Step {
        id,
        label,
        kind,
        when,
        timeout,
        continue_on_error: spec.continue_on_error,
        action,
    }
}

/// Warns about placeholders that will always be empty: unknown variables, steps that come
/// later, arguments nobody declared.
fn check_names(checker: &mut Checker, step: &Step, earlier: &[String], arguments: &[String]) {
    let mut names: Vec<String> = Vec::new();
    step.templates(&mut |template| names.extend(template.names().map(ToOwned::to_owned)));
    for name in names {
        let known = match name.split_once('.') {
            None => matches!(
                name.as_str(),
                "input" | "output" | "clipboard" | "date" | "time" | "now"
            ),
            Some(("steps", rest)) => {
                let id = rest.strip_suffix(".output").unwrap_or(rest);
                if earlier.iter().any(|earlier| earlier == id) {
                    true
                } else {
                    checker.warning(format!(
                        "{{{{{name}}}}} names no earlier step; it will be empty"
                    ));
                    continue;
                }
            }
            Some(("arguments", rest)) => {
                arguments.iter().any(|argument| argument == rest)
                    || rest
                        .parse::<usize>()
                        .is_ok_and(|n| (1..=MAX_ARGUMENTS).contains(&n))
            }
            Some(("trigger", rest)) => matches!(rest, "type" | "path" | "event" | "text"),
            Some(("workflow", rest)) => matches!(rest, "name" | "id"),
            Some(_) => false,
        };
        if !known {
            checker.warning(format!(
                "{{{{{name}}}}} is not a known variable; it will be empty"
            ));
        }
    }
}

impl Step {
    /// Calls `visit` with each of its templates.
    fn templates(&self, visit: &mut dyn FnMut(&Template)) {
        if let Some(condition) = &self.when {
            visit(&condition.value);
            visit(&condition.operand);
        }
        match &self.action {
            Action::Command { arguments, .. } => arguments.iter().for_each(&mut *visit),
            Action::Script {
                path,
                shell,
                arguments,
                input,
            } => {
                path.iter().chain(shell.iter()).for_each(&mut *visit);
                arguments.iter().for_each(&mut *visit);
                visit(input);
            }
            Action::Ai { prompt, system, .. } => {
                visit(prompt);
                system.iter().for_each(visit);
            }
            Action::Text { input, .. }
            | Action::Json { input, .. }
            | Action::Filter { input, .. } => visit(input),
            Action::Regex { replace, input, .. } => {
                visit(replace);
                visit(input);
            }
            Action::Template(text)
            | Action::Copy(text)
            | Action::Paste(text)
            | Action::Hud(text)
            | Action::Open(text) => visit(text),
            Action::Condition {
                condition, message, ..
            } => {
                visit(&condition.value);
                visit(&condition.operand);
                visit(message);
            }
            Action::Notify { title, text } | Action::Show { title, text, .. } => {
                visit(title);
                visit(text);
            }
            Action::WriteFile { path, text, .. } => {
                visit(path);
                visit(text);
            }
        }
    }
}

/// `~` and `~/…` start at the home folder.
pub fn expand_home(text: &str) -> PathBuf {
    let home = std::env::home_dir();
    match (text, home) {
        ("~", Some(home)) => home,
        (text, Some(home)) if text.starts_with("~/") || text.starts_with("~\\") => {
            home.join(&text[2..])
        }
        (text, _) => PathBuf::from(text),
    }
}
