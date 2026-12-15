//! The workflow file: what the user writes and the editor saves, field for field.
//!
//! The types are deliberately flat (every step has every field, most of them empty) so that
//! the file reads naturally, the editor can switch a step's type without losing what was
//! typed, and the same types travel to the settings window. [`crate::compile`] checks a spec
//! and turns it into a plan the engine runs; it reports what is missing or wrong as
//! [`Problem`](crate::Problem)s.

use serde::{Deserialize, Serialize};

/// A workflow file (`<id>.toml` in the workflows folder).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct WorkflowSpec {
    /// The name shown in the bar and in settings.
    pub name: String,
    /// What it does.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// An emoji or a glyph (`glyph:name`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Off: no trigger starts it, and it is not in the bar.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// The longest a run may take, such as `2m`; five minutes when empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub timeout: String,
    /// What starts it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<TriggerSpec>,
    /// What it does, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<StepSpec>,
}

impl WorkflowSpec {
    /// An empty, enabled workflow called `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            enabled: true,
            ..Self::default()
        }
    }
}

fn default_true() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if passes a reference.
fn is_true(value: &bool) -> bool {
    *value
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if passes a reference.
fn is_false(value: &bool) -> bool {
    !*value
}

/// Kinds of trigger.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum TriggerType {
    /// A command in the bar, found by its name and keyword, with arguments.
    #[default]
    Keyword,
    /// A global hotkey.
    Hotkey,
    /// A time: every interval, at a time of day, or a cron expression.
    Schedule,
    /// A file in a folder was created, changed or removed.
    File,
    /// Text was copied.
    Clipboard,
}

impl TriggerType {
    /// Its name in files.
    pub fn name(self) -> &'static str {
        match self {
            Self::Keyword => "keyword",
            Self::Hotkey => "hotkey",
            Self::Schedule => "schedule",
            Self::File => "file",
            Self::Clipboard => "clipboard",
        }
    }
}

/// What starts a workflow. Which fields count depends on `type`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TriggerSpec {
    /// The kind.
    #[serde(rename = "type")]
    pub kind: TriggerType,
    /// keyword: a word that finds it in the bar besides its name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub keyword: String,
    /// keyword: up to three arguments typed after it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<ArgumentSpec>,
    /// hotkey: such as `mod+shift+k`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hotkey: String,
    /// schedule: an interval such as `30m`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub every: String,
    /// schedule: a time of day, `HH:MM`, local time.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub at: String,
    /// schedule: the days `at` applies to (`mon` … `sun`); every day when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<String>,
    /// schedule: a cron expression with five fields (minute hour day month weekday).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cron: String,
    /// file: the folder to watch.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// file: a file name pattern such as `*.pdf`; clipboard: a regular expression the
    /// copied text must match.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pattern: String,
    /// file: `created`, `changed` and/or `removed`; created and changed when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
    /// file: also watch the folders inside.
    #[serde(skip_serializing_if = "is_false")]
    pub recursive: bool,
}

/// An argument of a keyword trigger.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "WorkflowArgument")] // Its name in the app's TypeScript bindings.
pub struct ArgumentSpec {
    /// Its variable: `{{arguments.name}}`.
    pub name: String,
    /// Shown in the empty field.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub placeholder: String,
    /// The workflow also runs without it.
    #[serde(skip_serializing_if = "is_false")]
    pub optional: bool,
}

/// Kinds of step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum StepType {
    /// Run a command of the bar (built-in or plugin) by its ID.
    Command,
    /// Run a script file, or a shell command line.
    Script,
    /// Ask the AI model.
    Ai,
    /// A text operation such as `upper`, `trim` or `sort-lines`.
    Text,
    /// A regular expression: match, find all, replace, split or test.
    Regex,
    /// Pick values out of JSON with a path such as `$.items[*].title`.
    Json,
    /// Text with `{{placeholders}}`.
    #[default]
    Template,
    /// Keep (or drop) the lines that match a pattern.
    Filter,
    /// Go on only when a condition holds; otherwise stop or fail.
    Condition,
    /// Copy text.
    Copy,
    /// Paste text into the application in front.
    Paste,
    /// Show a notification.
    Notify,
    /// Show a short message in the HUD.
    Hud,
    /// Open a link, file or folder.
    Open,
    /// Write (or append to) a file.
    WriteFile,
    /// Show text in the bar, as a detail view or a list.
    Show,
}

impl StepType {
    /// Every type, in the order the editor offers them.
    pub const ALL: [Self; 16] = [
        Self::Command,
        Self::Script,
        Self::Ai,
        Self::Text,
        Self::Regex,
        Self::Json,
        Self::Template,
        Self::Filter,
        Self::Condition,
        Self::Copy,
        Self::Paste,
        Self::Notify,
        Self::Hud,
        Self::Open,
        Self::WriteFile,
        Self::Show,
    ];

    /// Its name in files.
    pub fn name(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Script => "script",
            Self::Ai => "ai",
            Self::Text => "text",
            Self::Regex => "regex",
            Self::Json => "json",
            Self::Template => "template",
            Self::Filter => "filter",
            Self::Condition => "condition",
            Self::Copy => "copy",
            Self::Paste => "paste",
            Self::Notify => "notify",
            Self::Hud => "hud",
            Self::Open => "open",
            Self::WriteFile => "write-file",
            Self::Show => "show",
        }
    }

    /// Whether the step acts on the outside world (copy, paste, notify, open, write, show)
    /// rather than producing text; its output is its input, passed on.
    pub fn is_action(self) -> bool {
        matches!(
            self,
            Self::Copy
                | Self::Paste
                | Self::Notify
                | Self::Hud
                | Self::Open
                | Self::WriteFile
                | Self::Show
        )
    }
}

/// One step. Which fields count depends on `type`; templates may use `{{placeholders}}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct StepSpec {
    /// The kind.
    #[serde(rename = "type")]
    pub kind: StepType,
    /// A name for its output: `{{steps.<id>}}`. `step1`, `step2`… when empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// A label for the editor and the run log.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Run the step only when this holds; skipped steps pass their input on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<ConditionSpec>,
    /// The longest the step may take, such as `30s`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub timeout: String,
    /// A failure does not end the run; the step's output is then empty.
    #[serde(skip_serializing_if = "is_false")]
    pub continue_on_error: bool,

    /// command: the command's ID, as Settings › Commands shows it (`provider:command`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// command: the action to run instead of the primary one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub action: String,
    /// command and script: the arguments (templates).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<String>,
    /// script: the script file; write-file: the file to write (templates).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// script: a command line for the user's shell, instead of a file (template).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub shell: String,
    /// The text the step works on (template); the previous step's output when empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub input: String,
    /// ai: the prompt (template).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub prompt: String,
    /// ai: instructions for the model (template).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub system: String,
    /// ai: the AI preset to answer with; the default model when empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub preset: String,
    /// text: the operation.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub op: String,
    /// regex and filter: the regular expression.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pattern: String,
    /// regex: `match` (default), `all`, `replace`, `split` or `test`; filter: `keep`
    /// (default) or `drop`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// regex: the replacement, with `$1` or `${name}` for groups.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub replace: String,
    /// regex and filter: `i` ignores case, `m` makes `^` and `$` match at line breaks, `s`
    /// lets `.` match line breaks.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub flags: String,
    /// json: the path, such as `$.items[0].title` or `items[*].name`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub query: String,
    /// template, copy, paste, notify, hud, write-file and show: the text (template); the
    /// previous step's output when empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// notify and show: the title (template).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// open: the link, file or folder (template); the previous output when empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target: String,
    /// write-file: add to the end instead of replacing the file.
    #[serde(skip_serializing_if = "is_false")]
    pub append: bool,
    /// show: `detail` (Markdown, the default) or `list` (one row per line, or a JSON item
    /// list).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub view: String,
    /// condition: what must hold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<ConditionSpec>,
    /// condition: `stop` (end the run quietly, the default) or `fail`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub otherwise: String,
    /// condition: the failure message (template).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
}

impl StepSpec {
    /// An empty step of `kind`.
    pub fn new(kind: StepType) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }
}

/// A test on a value, for conditions and `when`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ConditionSpec {
    /// What is tested (template); the previous step's output when empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// `not-empty` (the default), `empty`, `equals`, `contains`, `starts-with`,
    /// `ends-with`, `matches` (a regular expression), `greater` or `less` (numbers).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub op: String,
    /// What the value is compared with (template).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub operand: String,
    /// Turn the result around.
    #[serde(skip_serializing_if = "is_false")]
    pub negate: bool,
}

/// Why a workflow file could not be read at all.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ParseError(pub String);

/// Reads a workflow file. Unknown keys are ignored; mistakes in values are reported by
/// [`crate::compile`].
///
/// # Errors
///
/// When the text is not TOML or a value has the wrong shape.
pub fn parse(text: &str) -> Result<WorkflowSpec, ParseError> {
    toml_edit::de::from_str(text).map_err(|error| ParseError(describe(&error, text)))
}

/// A TOML error in one line: where it is, then the parser's message without the quoted
/// source and caret it spreads over several lines.
fn describe(error: &toml_edit::de::Error, text: &str) -> String {
    let message = clean(error.message());
    let Some(span) = error.span() else {
        return message;
    };
    let before = text.get(..span.start).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count()
        + 1;
    format!("Line {line}, column {column}: {message}")
}

/// The text of a workflow file, as the editor saves it.
///
/// # Errors
///
/// Never in practice: every value of the spec has a TOML form.
pub fn to_toml(spec: &WorkflowSpec) -> Result<String, ParseError> {
    toml_edit::ser::to_string_pretty(spec).map_err(|error| ParseError(error.to_string()))
}

/// A TOML error in one paragraph: the parser's message spans several lines with a caret.
fn clean(message: &str) -> String {
    message
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('|') && !line.starts_with('^'))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod parse_tests {
    #[test]
    fn toml_errors_fit_on_one_line() {
        let error = super::parse("name = \"Shout\nicon = 1\n").expect_err("not TOML");
        assert_eq!(
            error.0,
            "Line 1, column 14: invalid basic string, expected `\"`"
        );
        let error = super::parse("name = 1\n").expect_err("wrong shape");
        assert!(error.0.starts_with("Line 1, column 8: "), "{}", error.0);
    }
}
