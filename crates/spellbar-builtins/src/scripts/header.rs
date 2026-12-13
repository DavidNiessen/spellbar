//! The metadata header of a script command: `@spellbar.` keys in comment lines near the top of
//! the file.
//!
//! ```text
//! #!/bin/bash
//! # @spellbar.schemaVersion 1
//! # @spellbar.title Say Hello
//! # @spellbar.mode full
//! # @spellbar.argument1 {"type": "text", "placeholder": "Name"}
//! ```
//!
//! Any comment syntax works: `#`, `//`, `--`, `;`, `%`, `'`, `REM` and `::` lines, and lines
//! inside `<# … #>` and `/* … */` blocks. Only the first [`MAX_HEADER_LINES`] lines are read.
//! A file without any `@spellbar.` key is not a script command. Mistakes are collected as
//! [`Problem`]s: errors keep the script from running, warnings only drop the bad setting.
//!
//! Keys with the prefix of an earlier name of the product ([`brand::PREVIOUS`]) still count,
//! with a warning, so scripts written before a rename keep working.

use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use spellbar_core::brand;

/// How many lines from the top of a file are searched for the header.
pub const MAX_HEADER_LINES: usize = 64;

/// The schema version this Spellbar reads.
pub const SCHEMA_VERSION: u32 = 1;

/// The shortest refresh interval of inline scripts.
pub const MIN_REFRESH: Duration = Duration::from_secs(10);

/// The prefix of every key.
const PREFIX: &str = "@spellbar.";

/// What a script does with its output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Mode {
    /// Show the output in a view while it runs.
    #[default]
    Full,
    /// Close the bar and show the last line of output in the HUD.
    Compact,
    /// Close the bar; show only failures.
    Silent,
    /// Show the first line of output in the command's subtitle in root search.
    Inline,
    /// Protocol adapter (EXT-9): the script prints a JSON item list, shown as a list in the
    /// bar.
    List,
    /// Protocol adapter (EXT-9): the script prints lines to choose from; the chosen line is
    /// handed to it in a second run, dmenu style.
    Dmenu,
    /// Protocol adapter (EXT-9): a long-running process that answers JSON-RPC 2.0 requests
    /// on its standard input and output.
    JsonRpc,
}

/// How a list script's items are filtered as the user types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Filter {
    /// Spellbar filters and ranks the items the script printed once.
    #[default]
    Spellbar,
    /// The script runs again for every query (as `SPELLBAR_QUERY` and its last argument)
    /// and prints the items to show.
    Script,
}

impl Mode {
    /// The mode's name in headers.
    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Compact => "compact",
            Self::Silent => "silent",
            Self::Inline => "inline",
            Self::List => "list",
            Self::Dmenu => "dmenu",
            Self::JsonRpc => "jsonrpc",
        }
    }

    /// Every mode, in the order they are offered.
    pub const ALL: [Self; 7] = [
        Self::Full,
        Self::Compact,
        Self::Silent,
        Self::Inline,
        Self::List,
        Self::Dmenu,
        Self::JsonRpc,
    ];

    /// The modes "Create Script Command" offers: all but JSON-RPC, whose server is written
    /// from the documented protocol.
    pub const OFFERED: [Self; 6] = [
        Self::Full,
        Self::Compact,
        Self::Silent,
        Self::Inline,
        Self::List,
        Self::Dmenu,
    ];

    /// Whether the mode is a protocol adapter, whose script speaks to Spellbar through its
    /// output rather than printing for the user.
    pub fn is_adapter(self) -> bool {
        matches!(self, Self::List | Self::Dmenu | Self::JsonRpc)
    }

    fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.eq_ignore_ascii_case("json-rpc") {
            return Some(Self::JsonRpc);
        }
        Self::ALL
            .into_iter()
            .find(|mode| mode.name().eq_ignore_ascii_case(text))
    }
}

/// What an argument field takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgumentType {
    /// Free text.
    Text,
    /// Masked text, never remembered.
    Password,
    /// One of the choices: (title, value).
    Dropdown(Vec<(String, String)>),
}

/// An argument the user fills in the search bar; passed to the script as `$1`…`$3`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Argument {
    /// What it takes.
    pub kind: ArgumentType,
    /// Shown in the empty field.
    pub placeholder: String,
    /// The script also runs without it (it then gets an empty string).
    pub optional: bool,
    /// Percent-encode the value before passing it, for scripts that put it into a URL.
    pub percent_encoded: bool,
}

/// What `@spellbar.icon` names, before it is resolved against the script's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconSpec {
    /// An emoji or other short text.
    Emoji(String),
    /// A glyph of Spellbar's icon set.
    Glyph(String),
    /// An image file, absolute or relative to the script.
    Image(String),
}

/// A script's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// The command's name.
    pub title: String,
    /// What happens with the output.
    pub mode: Mode,
    /// A group name shown as subtitle, such as "Developer Tools".
    pub package_name: Option<String>,
    /// The icon.
    pub icon: Option<IconSpec>,
    /// What the script does.
    pub description: Option<String>,
    /// Who wrote it.
    pub author: Option<String>,
    /// A link about the author.
    pub author_url: Option<String>,
    /// Up to three arguments.
    pub arguments: Vec<Argument>,
    /// How often an inline script runs again.
    pub refresh: Option<Duration>,
    /// Ask before running.
    pub needs_confirmation: bool,
    /// The folder the script runs in, as written: `~/…`, absolute or relative to the script.
    pub current_directory: Option<String>,
    /// More words the command is found by.
    pub keywords: Vec<String>,
    /// How a list script's items are filtered.
    pub filter: Filter,
}

/// How bad a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// A setting was ignored; the script still runs.
    Warning,
    /// The script cannot run until it is fixed.
    Error,
}

/// A mistake in a header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// How bad it is.
    pub severity: Severity,
    /// The line, counted from 1, when the problem belongs to one.
    pub line: Option<usize>,
    /// What is wrong, for the user.
    pub message: String,
}

impl Problem {
    fn error(line: Option<usize>, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            line,
            message: message.into(),
        }
    }

    fn warning(line: Option<usize>, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "Line {line}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

/// What a script's header says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// The settings; `None` when an error keeps the script from running.
    pub header: Option<Header>,
    /// Errors and warnings: those of single lines in line order, then the others.
    pub problems: Vec<Problem>,
}

/// One `@spellbar.key value` line.
struct Entry<'a> {
    line: usize,
    key: &'a str,
    value: &'a str,
    /// The slug of an earlier name of the product, when the line's prefix is made of it.
    legacy: Option<&'static str>,
}

/// Parses the header at the top of `text`; `None` when it has no `@spellbar.` keys, so the
/// file is not a script command.
pub fn parse(text: &str) -> Option<Parsed> {
    let entries = entries(text);
    if entries.is_empty() {
        return None;
    }
    let mut problems = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut values = Values::default();
    if let Some(entry) = entries.iter().find(|entry| entry.legacy.is_some()) {
        problems.push(Problem::warning(
            Some(entry.line),
            format!(
                "@{}.… keys are from an earlier name of the app; rename them to {PREFIX}…",
                entry.legacy.unwrap_or_default()
            ),
        ));
    }
    for entry in &entries {
        let key = entry.key.to_ascii_lowercase();
        if seen.contains(&key) {
            problems.push(Problem::warning(
                Some(entry.line),
                format!("{PREFIX}{} is set twice; the first value counts", entry.key),
            ));
            continue;
        }
        seen.push(key.clone());
        values.read(&key, entry, &mut problems);
    }
    let header = values.finish(&mut problems);
    // Problems of single lines first, in order, then those of the header as a whole.
    problems.sort_by_key(|problem| problem.line.unwrap_or(usize::MAX));
    Some(Parsed { header, problems })
}

/// The `@spellbar.` entries of the comment lines among the first [`MAX_HEADER_LINES`].
fn entries(text: &str) -> Vec<Entry<'_>> {
    let mut entries = Vec::new();
    let mut block: Option<&str> = None;
    for (index, line) in text.lines().take(MAX_HEADER_LINES).enumerate() {
        let (comment, closes) = comment_text(line.trim(), &mut block);
        if let Some(body) = comment
            && let Some((rest, legacy)) = strip_prefix(body.trim_start())
        {
            let rest = strip_closer(rest, closes);
            let (key, value) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            if !key.is_empty() {
                entries.push(Entry {
                    line: index + 1,
                    key,
                    value: value.trim(),
                    legacy,
                });
            }
        }
    }
    entries
}

/// `text` without the key prefix, and the earlier name's slug when it used one.
fn strip_prefix(text: &str) -> Option<(&str, Option<&'static str>)> {
    if let Some(rest) = text.strip_prefix(PREFIX) {
        return Some((rest, None));
    }
    brand::PREVIOUS.iter().find_map(|previous| {
        text.strip_prefix('@')?
            .strip_prefix(previous.slug)?
            .strip_prefix('.')
            .map(|rest| (rest, Some(previous.slug)))
    })
}

/// The text of a comment line without its marker, tracking block comments in `block` (the
/// closing marker of the open block). Also returns the closer to strip from the line's end.
fn comment_text<'a>(
    line: &'a str,
    block: &mut Option<&'static str>,
) -> (Option<&'a str>, Option<&'static str>) {
    if let Some(closer) = *block {
        if line.contains(closer) {
            *block = None;
        }
        let body = line.strip_prefix('*').unwrap_or(line);
        return (Some(body), Some(closer));
    }
    for (opener, closer) in [("<#", "#>"), ("/*", "*/")] {
        if let Some(rest) = line.strip_prefix(opener) {
            if !rest.contains(closer) {
                *block = Some(closer);
            }
            let rest = rest.strip_prefix('*').unwrap_or(rest);
            return (Some(rest), Some(closer));
        }
    }
    for marker in ["//", "--", "::", "#", ";", "%", "'"] {
        if let Some(rest) = line.strip_prefix(marker) {
            return (Some(rest), None);
        }
    }
    let upper = line.get(..3).map(str::to_ascii_uppercase);
    if upper.as_deref() == Some("REM") {
        let rest = &line[3..];
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            return (Some(rest), None);
        }
    }
    (None, None)
}

fn strip_closer<'a>(text: &'a str, closer: Option<&str>) -> &'a str {
    let text = text.trim_end();
    closer
        .and_then(|closer| text.strip_suffix(closer))
        .unwrap_or(text)
}

/// The values read so far.
#[derive(Default)]
struct Values {
    schema: Option<(usize, String)>,
    title: Option<String>,
    mode: Option<Mode>,
    mode_line: Option<usize>,
    /// The mode was given but not understood, which is reported already.
    mode_error: bool,
    package_name: Option<String>,
    icon: Option<IconSpec>,
    description: Option<String>,
    author: Option<String>,
    author_url: Option<String>,
    arguments: [Option<(usize, Argument)>; 3],
    argument_error: bool,
    refresh: Option<(usize, Duration)>,
    needs_confirmation: bool,
    current_directory: Option<String>,
    keywords: Vec<String>,
    filter: Option<(usize, Filter)>,
}

impl Values {
    fn read(&mut self, key: &str, entry: &Entry<'_>, problems: &mut Vec<Problem>) {
        let line = Some(entry.line);
        let value = entry.value;
        let text = || (!value.is_empty()).then(|| value.to_owned());
        if value.is_empty() && key != "needsconfirmation" {
            problems.push(Problem::warning(
                line,
                format!("{PREFIX}{} has no value", entry.key),
            ));
            if key != "title" {
                return;
            }
        }
        match key {
            "schemaversion" => self.schema = Some((entry.line, value.to_owned())),
            "title" => self.title = text(),
            "mode" => {
                if let Some(mode) = Mode::parse(value) {
                    self.mode = Some(mode);
                    self.mode_line = line;
                } else {
                    self.mode_error = true;
                    problems.push(Problem::error(
                        line,
                        format!(
                            "Unknown mode “{value}”; use full, compact, silent, inline, list, \
                             dmenu or jsonrpc"
                        ),
                    ));
                }
            }
            "packagename" => self.package_name = text(),
            "icon" => self.icon = icon(value, entry.line, problems),
            "description" => self.description = text(),
            "author" => self.author = text(),
            "authorurl" => {
                if is_link(value) {
                    self.author_url = text();
                } else {
                    problems.push(Problem::warning(
                        line,
                        "@spellbar.authorURL must be a web or mail link",
                    ));
                }
            }
            "argument1" | "argument2" | "argument3" => {
                let index = usize::from(key.as_bytes()[8] - b'1');
                match argument(value, index + 1) {
                    Ok(argument) => self.arguments[index] = Some((entry.line, argument)),
                    Err(message) => {
                        self.argument_error = true;
                        problems.push(Problem::error(line, message));
                    }
                }
            }
            "refreshtime" => match duration(value) {
                Some(interval) => self.refresh = Some((entry.line, interval)),
                None => problems.push(Problem::warning(
                    line,
                    format!("“{value}” is not a refresh time; write it like 30s, 5m, 1h or 1d"),
                )),
            },
            "needsconfirmation" => match value.to_ascii_lowercase().as_str() {
                "" | "true" | "yes" => self.needs_confirmation = true,
                "false" | "no" => self.needs_confirmation = false,
                _ => problems.push(Problem::warning(
                    line,
                    "@spellbar.needsConfirmation is true or false",
                )),
            },
            "currentdirectorypath" => self.current_directory = text(),
            "keywords" => self.keywords = keywords(value),
            "filter" => match value.to_ascii_lowercase().as_str() {
                "spellbar" | "client" => self.filter = Some((entry.line, Filter::Spellbar)),
                "script" | "rerun" => self.filter = Some((entry.line, Filter::Script)),
                _ => problems.push(Problem::warning(
                    line,
                    format!("Unknown filter “{value}”; use spellbar or script"),
                )),
            },
            _ => problems.push(Problem::warning(
                line,
                format!("Unknown key {PREFIX}{}", entry.key),
            )),
        }
    }

    fn finish(self, problems: &mut Vec<Problem>) -> Option<Header> {
        let mut fatal =
            self.argument_error || problems.iter().any(|p| p.severity == Severity::Error);
        match &self.schema {
            None => {
                fatal = true;
                problems.push(Problem::error(
                    None,
                    format!("Add “{PREFIX}schemaVersion {SCHEMA_VERSION}” to the header"),
                ));
            }
            Some((line, version)) if version.parse::<u32>().ok() != Some(SCHEMA_VERSION) => {
                fatal = true;
                problems.push(Problem::error(
                    Some(*line),
                    format!(
                        "Schema version “{version}” is not supported; this version of Spellbar reads version {SCHEMA_VERSION}"
                    ),
                ));
            }
            Some(_) => {}
        }
        if self.title.is_none() {
            fatal = true;
            problems.push(Problem::error(
                None,
                format!("Add a title: “{PREFIX}title My Command”"),
            ));
        }
        // Arguments must be numbered without gaps.
        let mut arguments = Vec::new();
        let mut gap = false;
        for (index, slot) in self.arguments.into_iter().enumerate() {
            match slot {
                Some((line, argument)) if gap => {
                    fatal = true;
                    problems.push(Problem::error(
                        Some(line),
                        format!(
                            "{PREFIX}argument{} needs {PREFIX}argument{index} before it",
                            index + 1
                        ),
                    ));
                    let _ = argument;
                }
                Some((_, argument)) => arguments.push(argument),
                None => gap = true,
            }
        }
        let mode = self.mode.unwrap_or_default();
        if mode == Mode::Inline && !arguments.is_empty() {
            fatal = true;
            problems.push(Problem::error(
                self.mode_line,
                "Inline scripts run on their own, so they cannot take arguments",
            ));
        }
        let filter = filter(self.filter, mode, self.mode_error, problems);
        let refresh = match self.refresh {
            Some((line, _)) if mode != Mode::Inline => {
                if !self.mode_error {
                    problems.push(Problem::warning(
                        Some(line),
                        "@spellbar.refreshTime only applies to inline scripts",
                    ));
                }
                None
            }
            Some((line, interval)) if interval < MIN_REFRESH => {
                problems.push(Problem::warning(
                    Some(line),
                    "Inline scripts refresh at most every 10 seconds; using 10s",
                ));
                Some(MIN_REFRESH)
            }
            other => other.map(|(_, interval)| interval),
        };
        if fatal {
            return None;
        }
        Some(Header {
            title: self.title?,
            mode,
            package_name: self.package_name,
            icon: self.icon,
            description: self.description,
            author: self.author,
            author_url: self.author_url,
            arguments,
            refresh,
            needs_confirmation: self.needs_confirmation,
            current_directory: self.current_directory,
            keywords: self.keywords,
            filter,
        })
    }
}

/// The filter of a list script; the key is ignored, with a warning, in other modes.
fn filter(
    filter: Option<(usize, Filter)>,
    mode: Mode,
    mode_error: bool,
    problems: &mut Vec<Problem>,
) -> Filter {
    match filter {
        Some((line, _)) if mode != Mode::List => {
            if !mode_error {
                problems.push(Problem::warning(
                    Some(line),
                    "@spellbar.filter only applies to list scripts",
                ));
            }
            Filter::default()
        }
        other => other.map(|(_, filter)| filter).unwrap_or_default(),
    }
}

fn is_link(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
        && !value.contains(char::is_whitespace)
}

/// What an icon text names (as in `@spellbar.icon`), for icons that come from elsewhere,
/// such as the items a list script prints.
pub(super) fn icon_spec(value: &str, problems: &mut Vec<Problem>) -> Option<IconSpec> {
    icon(value, 0, problems)
}

fn icon(value: &str, line: usize, problems: &mut Vec<Problem>) -> Option<IconSpec> {
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        problems.push(Problem::warning(
            Some(line),
            "Icons are never downloaded; save the image next to the script and name the file",
        ));
        return None;
    }
    if let Some(name) = value.strip_prefix("glyph:") {
        return Some(IconSpec::Glyph(name.trim().to_owned()));
    }
    let is_path =
        value.contains(['/', '\\']) || [".png", ".svg"].iter().any(|ext| lower.ends_with(ext));
    if is_path {
        return Some(IconSpec::Image(value.to_owned()));
    }
    if value.is_ascii() {
        if value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Some(IconSpec::Glyph(value.to_owned()));
        }
        problems.push(Problem::warning(
            Some(line),
            format!("“{value}” is not an icon; use an emoji, a glyph name or an image file"),
        ));
        return None;
    }
    if value.chars().count() > 8 {
        problems.push(Problem::warning(
            Some(line),
            "An emoji icon is one emoji or a few characters",
        ));
        return None;
    }
    Some(IconSpec::Emoji(value.to_owned()))
}

/// The JSON of `@spellbar.argumentN`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ArgumentJson {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    placeholder: Option<String>,
    #[serde(default)]
    optional: bool,
    #[serde(default)]
    percent_encoded: bool,
    #[serde(default)]
    data: Option<Vec<Choice>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    title: String,
    value: String,
}

fn argument(value: &str, number: usize) -> Result<Argument, String> {
    let key = format!("{PREFIX}argument{number}");
    let json: ArgumentJson =
        serde_json::from_str(value).map_err(|error| format!("{key} is not valid: {error}"))?;
    let kind = match json.kind.as_str() {
        "text" => ArgumentType::Text,
        "password" => ArgumentType::Password,
        "dropdown" => {
            let choices = json.data.unwrap_or_default();
            if choices.is_empty() {
                return Err(format!(
                    "{key} is a dropdown, so it needs choices: \"data\": [{{\"title\": \"…\", \"value\": \"…\"}}]"
                ));
            }
            ArgumentType::Dropdown(
                choices
                    .into_iter()
                    .map(|choice| (choice.title, choice.value))
                    .collect(),
            )
        }
        other => {
            return Err(format!(
                "{key} has the type “{other}”; use text, password or dropdown"
            ));
        }
    };
    let placeholder = json
        .placeholder
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| format!("Argument {number}"));
    Ok(Argument {
        kind,
        placeholder,
        optional: json.optional,
        percent_encoded: json.percent_encoded,
    })
}

/// `30s`, `5m`, `1h` or `1d`.
fn duration(value: &str) -> Option<Duration> {
    let value = value.trim();
    let unit = value.chars().last()?;
    let amount: u64 = value[..value.len() - unit.len_utf8()].trim().parse().ok()?;
    let seconds = match unit {
        's' => amount,
        'm' => amount.checked_mul(60)?,
        'h' => amount.checked_mul(3600)?,
        'd' => amount.checked_mul(86_400)?,
        _ => return None,
    };
    (seconds > 0).then(|| Duration::from_secs(seconds))
}

/// A JSON list of strings, or words separated by commas.
fn keywords(value: &str) -> Vec<String> {
    let words: Vec<String> = match serde_json::from_str::<Vec<String>>(value) {
        Ok(list) => list,
        Err(_) => value.split(',').map(ToOwned::to_owned).collect(),
    };
    words
        .into_iter()
        .map(|word| word.trim().to_owned())
        .filter(|word| !word.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(text: &str) -> (Header, Vec<Problem>) {
        match parse(text) {
            Some(Parsed {
                header: Some(header),
                problems,
            }) => (header, problems),
            other => panic!("not a valid script: {other:?}"),
        }
    }

    fn errors(text: &str) -> Vec<String> {
        match parse(text) {
            Some(Parsed {
                header: None,
                problems,
            }) => problems
                .into_iter()
                .filter(|p| p.severity == Severity::Error)
                .map(|p| p.to_string())
                .collect(),
            other => panic!("expected errors: {other:?}"),
        }
    }

    const BASH: &str = r#"#!/bin/bash

# Required parameters:
# @spellbar.schemaVersion 1
# @spellbar.title Say Hello
# @spellbar.mode compact
#
# Optional parameters:
# @spellbar.icon 👋
# @spellbar.packageName Greetings
# @spellbar.argument1 { "type": "text", "placeholder": "Name" }
# @spellbar.argument2 { "type": "dropdown", "placeholder": "Tone", "optional": true, "data": [{"title": "Warm", "value": "warm"}, {"title": "Dry", "value": "dry"}] }
# @spellbar.argument3 { "type": "password", "percentEncoded": true }
# @spellbar.needsConfirmation true
# @spellbar.currentDirectoryPath ~/work
# @spellbar.keywords greet, hi
# @spellbar.description Greets someone
# @spellbar.author Ann
# @spellbar.authorURL https://example.com/ann

echo "Hello $1"
"#;

    #[test]
    fn reads_every_key() {
        let (header, problems) = header(BASH);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(header.title, "Say Hello");
        assert_eq!(header.mode, Mode::Compact);
        assert_eq!(header.icon, Some(IconSpec::Emoji("👋".into())));
        assert_eq!(header.package_name.as_deref(), Some("Greetings"));
        assert_eq!(header.arguments.len(), 3);
        assert_eq!(header.arguments[0].placeholder, "Name");
        assert!(!header.arguments[0].optional);
        assert_eq!(
            header.arguments[1].kind,
            ArgumentType::Dropdown(vec![
                ("Warm".into(), "warm".into()),
                ("Dry".into(), "dry".into())
            ])
        );
        assert!(header.arguments[1].optional);
        assert_eq!(header.arguments[2].kind, ArgumentType::Password);
        assert_eq!(header.arguments[2].placeholder, "Argument 3");
        assert!(header.arguments[2].percent_encoded);
        assert!(header.needs_confirmation);
        assert_eq!(header.current_directory.as_deref(), Some("~/work"));
        assert_eq!(header.keywords, ["greet", "hi"]);
        assert_eq!(header.description.as_deref(), Some("Greets someone"));
        assert_eq!(header.author.as_deref(), Some("Ann"));
        assert_eq!(
            header.author_url.as_deref(),
            Some("https://example.com/ann")
        );
        assert_eq!(header.refresh, None);
    }

    #[test]
    fn keys_of_an_earlier_name_still_count_with_a_warning() {
        for previous in brand::PREVIOUS {
            let legacy = format!("@{}.", previous.slug);
            let text = BASH.replace(PREFIX, &legacy);
            let first = text.lines().position(|line| line.contains(&legacy));
            let (header, problems) = header(&text);
            assert_eq!(header.title, "Say Hello");
            assert_eq!(header.arguments.len(), 3);
            assert_eq!(problems.len(), 1, "{problems:?}");
            assert_eq!(problems[0].severity, Severity::Warning);
            assert_eq!(problems[0].line, first.map(|index| index + 1));
            assert!(problems[0].message.contains(PREFIX));
        }
        // A prefix that only starts like an earlier name is no key.
        for previous in brand::PREVIOUS {
            assert_eq!(parse(&format!("# @{}x.title Hi\n", previous.slug)), None);
        }
    }

    #[test]
    fn files_without_keys_are_not_scripts() {
        assert_eq!(parse("#!/bin/sh\necho hi\n"), None);
        assert_eq!(parse(""), None);
        // Keys outside comments do not count.
        assert_eq!(parse("echo '@spellbar.title x'\n"), None);
    }

    #[test]
    fn every_comment_syntax_works() {
        for (text, title) in [
            (
                "// @spellbar.schemaVersion 1\n// @spellbar.title JS\n",
                "JS",
            ),
            (
                "-- @spellbar.schemaVersion 1\n-- @spellbar.title Lua\n",
                "Lua",
            ),
            (
                "; @spellbar.schemaVersion 1\n; @spellbar.title Lisp\n",
                "Lisp",
            ),
            (
                "@echo off\nREM @spellbar.schemaVersion 1\nrem @spellbar.title Batch\n",
                "Batch",
            ),
            (
                ":: @spellbar.schemaVersion 1\n:: @spellbar.title Colons\n",
                "Colons",
            ),
            (
                "<#\n@spellbar.schemaVersion 1\n@spellbar.title PowerShell\n#>\nWrite-Output hi\n",
                "PowerShell",
            ),
            (
                "<# @spellbar.schemaVersion 1 #>\n<# @spellbar.title Inline Block #>\n",
                "Inline Block",
            ),
            (
                "/**\n * @spellbar.schemaVersion 1\n * @spellbar.title Doc Block\n */\n",
                "Doc Block",
            ),
            (
                "% @spellbar.schemaVersion 1\n% @spellbar.title Percent\n",
                "Percent",
            ),
            (
                "' @spellbar.schemaVersion 1\n' @spellbar.title Quote\n",
                "Quote",
            ),
        ] {
            assert_eq!(header(text).0.title, title, "{text}");
        }
        // After a block closes, plain lines are code again.
        assert_eq!(
            header(
                "<#\n@spellbar.schemaVersion 1\n#>\n@spellbar.title Code\n# @spellbar.title Real\n"
            )
            .0
            .title,
            "Real"
        );
    }

    #[test]
    fn only_the_top_of_the_file_is_read() {
        let mut text = "#!/bin/sh\n# @spellbar.schemaVersion 1\n".to_owned();
        text.push_str(&"echo\n".repeat(MAX_HEADER_LINES));
        text.push_str("# @spellbar.title Too Late\n");
        assert_eq!(errors(&text), ["Add a title: “@spellbar.title My Command”"]);
    }

    #[test]
    fn missing_or_unknown_essentials_are_errors() {
        assert_eq!(
            errors("# @spellbar.title X\n"),
            ["Add “@spellbar.schemaVersion 1” to the header"]
        );
        assert_eq!(
            errors("# @spellbar.schemaVersion 2\n# @spellbar.title X\n"),
            [
                "Line 1: Schema version “2” is not supported; this version of Spellbar reads version 1"
            ]
        );
        assert_eq!(
            errors("# @spellbar.schemaVersion 1\n# @spellbar.title X\n# @spellbar.mode loud\n"),
            [
                "Line 3: Unknown mode “loud”; use full, compact, silent, inline, list, dmenu or jsonrpc"
            ]
        );
        let broken = errors(
            "# @spellbar.schemaVersion 1\n# @spellbar.title X\n# @spellbar.argument1 {\"type\": \"number\"}\n# @spellbar.argument2 not json\n",
        );
        assert_eq!(broken.len(), 2);
        assert!(
            broken[0].contains("use text, password or dropdown"),
            "{broken:?}"
        );
        assert!(
            broken[1].starts_with("Line 4: @spellbar.argument2 is not valid"),
            "{broken:?}"
        );
        assert!(errors(
            "# @spellbar.schemaVersion 1\n# @spellbar.title X\n# @spellbar.argument1 {\"type\": \"dropdown\"}\n"
        )[0]
            .contains("needs choices"));
    }

    #[test]
    fn arguments_have_no_gaps_and_inline_scripts_take_none() {
        assert_eq!(
            errors(
                "# @spellbar.schemaVersion 1\n# @spellbar.title X\n# @spellbar.argument2 {\"type\": \"text\"}\n"
            ),
            ["Line 3: @spellbar.argument2 needs @spellbar.argument1 before it"]
        );
        assert_eq!(
            errors(
                "# @spellbar.schemaVersion 1\n# @spellbar.title X\n# @spellbar.mode inline\n# @spellbar.argument1 {\"type\": \"text\"}\n"
            ),
            ["Line 3: Inline scripts run on their own, so they cannot take arguments"]
        );
    }

    #[test]
    fn mistakes_in_optional_keys_are_warnings() {
        let (header, problems) = header(
            "# @spellbar.schemaVersion 1\n# @spellbar.title X\n# @spellbar.title Y\n# @spellbar.colour red\n# @spellbar.icon https://example.com/a.png\n# @spellbar.authorURL example.com\n# @spellbar.refreshTime 5m\n# @spellbar.needsConfirmation maybe\n",
        );
        assert_eq!(header.title, "X");
        assert_eq!(header.icon, None);
        assert_eq!(header.refresh, None);
        let messages: Vec<_> = problems.iter().map(ToString::to_string).collect();
        assert_eq!(
            messages,
            [
                "Line 3: @spellbar.title is set twice; the first value counts",
                "Line 4: Unknown key @spellbar.colour",
                "Line 5: Icons are never downloaded; save the image next to the script and name the file",
                "Line 6: @spellbar.authorURL must be a web or mail link",
                "Line 7: @spellbar.refreshTime only applies to inline scripts",
                "Line 8: @spellbar.needsConfirmation is true or false",
            ]
        );
        assert!(problems.iter().all(|p| p.severity == Severity::Warning));
    }

    #[test]
    fn refresh_times_have_a_minimum() {
        let inline = "# @spellbar.schemaVersion 1\n# @spellbar.title X\n# @spellbar.mode inline\n";
        let with = |time: &str| header(&format!("{inline}# @spellbar.refreshTime {time}\n"));
        assert_eq!(with("30s").0.refresh, Some(Duration::from_secs(30)));
        assert_eq!(with("5m").0.refresh, Some(Duration::from_mins(5)));
        assert_eq!(with("2h").0.refresh, Some(Duration::from_hours(2)));
        assert_eq!(with("1d").0.refresh, Some(Duration::from_hours(24)));
        let (fast, problems) = with("1s");
        assert_eq!(fast.refresh, Some(MIN_REFRESH));
        assert_eq!(problems.len(), 1);
        let (bad, problems) = with("often");
        assert_eq!(bad.refresh, None);
        assert_eq!(problems.len(), 1);
        assert_eq!(with("0s").0.refresh, None);
        assert_eq!(header(inline).0.refresh, None);
    }

    #[test]
    fn refresh_times_of_other_modes_get_one_problem() {
        let base = "# @spellbar.schemaVersion 1\n# @spellbar.title X\n# @spellbar.refreshTime 1s\n";
        let (compact, problems) = header(&format!("{base}# @spellbar.mode compact\n"));
        assert_eq!(compact.refresh, None);
        let messages: Vec<_> = problems.iter().map(ToString::to_string).collect();
        assert_eq!(
            messages,
            ["Line 3: @spellbar.refreshTime only applies to inline scripts"]
        );
        let unknown = parse(&format!("{base}# @spellbar.mode turbo\n")).expect("a header");
        let messages: Vec<_> = unknown.problems.iter().map(ToString::to_string).collect();
        assert_eq!(
            messages,
            [
                "Line 4: Unknown mode “turbo”; use full, compact, silent, inline, list, dmenu or jsonrpc"
            ]
        );
    }

    #[test]
    fn icons_are_emoji_glyphs_or_images() {
        let base = "# @spellbar.schemaVersion 1\n# @spellbar.title X\n";
        let icon = |value: &str| header(&format!("{base}# @spellbar.icon {value}\n")).0.icon;
        assert_eq!(icon("🚀"), Some(IconSpec::Emoji("🚀".into())));
        assert_eq!(icon("terminal"), Some(IconSpec::Glyph("terminal".into())));
        assert_eq!(
            icon("glyph:file-code"),
            Some(IconSpec::Glyph("file-code".into()))
        );
        assert_eq!(
            icon("images/logo.png"),
            Some(IconSpec::Image("images/logo.png".into()))
        );
        assert_eq!(icon("logo.svg"), Some(IconSpec::Image("logo.svg".into())));
        assert_eq!(icon("Not An Icon"), None);
    }

    #[test]
    fn keywords_are_a_list_or_comma_separated() {
        assert_eq!(keywords(r#"["a b", "c"]"#), ["a b", "c"]);
        assert_eq!(keywords("a, b ,,c"), ["a", "b", "c"]);
    }
}
