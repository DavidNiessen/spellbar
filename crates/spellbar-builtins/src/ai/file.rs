//! The user's AI commands (AI-4): `ai-commands.toml` in the config folder, read into
//! [`AiCommand`]s and edited in place so that comments and formatting survive.
//!
//! ```toml
//! [[commands]]
//! name = "Reply Politely"
//! prompt = "Write a short, polite reply to this email:\n\n{selection}"
//! # system = "You write in British English."   # instructions for the model
//! # output = "view"     # "view" (default), "replace" the selection, or "copy"
//! # icon = "✉️"          # an emoji
//! ```
//!
//! Prompts use the shared placeholders: `{selection}`, `{clipboard}`, `{argument name=…}`
//! (asked in the search bar), `{date}` and the rest.

use std::fmt;

use spellbar_config::ConfigDocument;
use spellbar_config::list::{self, ListDocument, ListError, string};
use spellbar_placeholders::{Severity, Template};
use toml_edit::Table;

const KEY: &str = "commands";
const FALLBACK_ID: &str = "ai-command";

const HEADER: &str = "\
# Spellbar AI commands. Edit this file by hand or in Settings › AI; changes apply right away.
#
# Each [[commands]] entry needs a name and a prompt. Placeholders such as {selection},
# {clipboard} and {argument name=\"Tone\" options=\"friendly,formal\"} are filled in when the
# command runs. `output` is \"view\" (show the answer in the bar), \"replace\" (paste it over
# the selection) or \"copy\". `system` gives the model instructions; `icon` is an emoji.
";

/// What happens with a command's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum Output {
    /// Shown in the bar, with Replace, Paste and Copy actions.
    #[default]
    View,
    /// Pasted over the selection right away.
    Replace,
    /// Copied, with a HUD.
    Copy,
}

impl Output {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "view" => Some(Self::View),
            "replace" => Some(Self::Replace),
            "copy" => Some(Self::Copy),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Replace => "replace",
            Self::Copy => "copy",
        }
    }
}

/// One AI command of the user's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCommand {
    /// Stable identifier, unique in the file.
    pub id: String,
    /// What it is called in search.
    pub name: String,
    /// The prompt, with placeholders.
    pub prompt: String,
    /// Instructions for the model; the default ones when empty.
    pub system: String,
    /// What happens with the answer.
    pub output: Output,
    /// An emoji.
    pub icon: Option<String>,
}

/// What to store for a new or edited command.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct AiCommandFields {
    /// Name; must not be blank.
    pub name: String,
    /// Prompt; must not be blank, and its placeholders must be valid.
    pub prompt: String,
    /// Instructions; may be blank.
    pub system: String,
    /// What happens with the answer.
    pub output: Output,
    /// Emoji; blank for the default icon.
    pub icon: String,
}

impl From<&AiCommand> for AiCommandFields {
    fn from(command: &AiCommand) -> Self {
        Self {
            name: command.name.clone(),
            prompt: command.prompt.clone(),
            system: command.system.clone(),
            output: command.output,
            icon: command.icon.clone().unwrap_or_default(),
        }
    }
}

/// Something wrong in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Which entry, counted from 1; `None` for the file as a whole.
    pub entry: Option<usize>,
    /// The entry's name, when it has one.
    pub name: Option<String>,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.name, self.entry) {
            (Some(name), _) => write!(f, "“{name}”: {}", self.message),
            (None, Some(entry)) => write!(f, "AI command {entry}: {}", self.message),
            (None, None) => f.write_str(&self.message),
        }
    }
}

/// Why a change to the file was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// A field's value is not allowed: the field (`name`, `prompt`, `icon`) and why.
    Field(&'static str, String),
    /// The file's list cannot be edited.
    List(ListError),
}

impl From<ListError> for EditError {
    fn from(error: ListError) -> Self {
        Self::List(error)
    }
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Field(_, message) => f.write_str(message),
            Self::List(error) => error.fmt(f),
        }
    }
}

/// The parsed file.
#[derive(Debug, Clone)]
pub struct AiCommandFile {
    list: ListDocument,
    commands: Vec<AiCommand>,
    problems: Vec<Problem>,
}

impl Default for AiCommandFile {
    fn default() -> Self {
        Self::from_list(ListDocument::new(KEY, FALLBACK_ID, HEADER))
    }
}

impl ConfigDocument for AiCommandFile {
    type Entry = AiCommand;

    fn parse(text: &str) -> Result<Self, String> {
        Self::parse(text)
    }

    fn to_text(&self) -> String {
        self.list.to_text()
    }

    fn entries(&self) -> &[AiCommand] {
        &self.commands
    }

    fn warnings(&self) -> Vec<String> {
        self.problems.iter().map(ToString::to_string).collect()
    }
}

impl AiCommandFile {
    /// Parses the file's text.
    ///
    /// # Errors
    ///
    /// When it is not valid TOML.
    pub fn parse(text: &str) -> Result<Self, String> {
        ListDocument::parse(KEY, FALLBACK_ID, text).map(Self::from_list)
    }

    fn from_list(list: ListDocument) -> Self {
        let mut file = Self {
            list,
            commands: Vec::new(),
            problems: Vec::new(),
        };
        file.read();
        file
    }

    /// The commands that could be read.
    pub fn commands(&self) -> &[AiCommand] {
        &self.commands
    }

    /// What is wrong in the file.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// The command with `id`.
    pub fn get(&self, id: &str) -> Option<&AiCommand> {
        self.commands.iter().find(|command| command.id == id)
    }

    /// Adds a command at the end.
    ///
    /// # Errors
    ///
    /// Refuses a blank name or prompt, broken placeholders or an icon that is not an emoji.
    pub fn add(&mut self, fields: &AiCommandFields) -> Result<AiCommand, EditError> {
        let fields = check(fields)?;
        let mut table = Table::new();
        write_fields(&mut table, &fields);
        let id = self.list.push(&fields.name, table)?;
        self.read();
        self.get(&id)
            .cloned()
            .ok_or(EditError::List(ListError::NotFound(id)))
    }

    /// Changes command `id`.
    ///
    /// # Errors
    ///
    /// Refuses what [`add`](Self::add) refuses, and an unknown `id`.
    pub fn update(&mut self, id: &str, fields: &AiCommandFields) -> Result<AiCommand, EditError> {
        let fields = check(fields)?;
        write_fields(self.list.table_mut(id)?, &fields);
        self.read();
        self.get(id)
            .cloned()
            .ok_or_else(|| EditError::List(ListError::NotFound(id.to_owned())))
    }

    /// Deletes command `id`.
    ///
    /// # Errors
    ///
    /// For an unknown `id`.
    pub fn remove(&mut self, id: &str) -> Result<AiCommand, EditError> {
        let removed = self
            .get(id)
            .cloned()
            .ok_or_else(|| EditError::List(ListError::NotFound(id.to_owned())))?;
        self.list.remove(id)?;
        self.read();
        Ok(removed)
    }

    fn read(&mut self) {
        self.problems.clear();
        self.commands.clear();
        let Ok(entries) = self.list.entries() else {
            self.problems.push(Problem {
                entry: None,
                name: None,
                message: "`commands` must be a list of [[commands]] tables".into(),
            });
            return;
        };
        for (index, (id, table)) in entries.into_iter().enumerate() {
            let name = string(table, "name")
                .map(str::trim)
                .filter(|name| !name.is_empty());
            let mut problem = |message: &str| {
                self.problems.push(Problem {
                    entry: Some(index + 1),
                    name: name.map(ToOwned::to_owned),
                    message: message.to_owned(),
                });
            };
            let Some(id) = id else {
                problem("its `id` is used by an earlier command");
                continue;
            };
            let prompt = string(table, "prompt").filter(|prompt| !prompt.trim().is_empty());
            let (Some(name), Some(prompt)) = (name, prompt) else {
                problem("needs a `name` and a `prompt`");
                continue;
            };
            let output = match string(table, "output").map(str::trim) {
                None | Some("") => Output::View,
                Some(text) => Output::parse(text).unwrap_or_else(|| {
                    problem("`output` must be \"view\", \"replace\" or \"copy\"; showing it");
                    Output::View
                }),
            };
            let mut icon = string(table, "icon")
                .map(str::trim)
                .filter(|icon| !icon.is_empty())
                .map(ToOwned::to_owned);
            if icon
                .as_deref()
                .is_some_and(|icon| icon_problem(icon).is_some())
            {
                problem("icon ignored: Use an emoji as the icon");
                icon = None;
            }
            self.commands.push(AiCommand {
                id,
                name: name.to_owned(),
                prompt: prompt.to_owned(),
                system: string(table, "system")
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                output,
                icon,
            });
        }
    }
}

fn check(fields: &AiCommandFields) -> Result<AiCommandFields, EditError> {
    let name = fields.name.trim();
    if name.is_empty() {
        return Err(EditError::Field("name", "Give the command a name".into()));
    }
    let prompt = fields.prompt.trim();
    if prompt.is_empty() {
        return Err(EditError::Field(
            "prompt",
            "Write what the model should do".into(),
        ));
    }
    let errors: Vec<String> = Template::parse(prompt)
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    if !errors.is_empty() {
        return Err(EditError::Field("prompt", errors.join("; ")));
    }
    let icon = fields.icon.trim();
    if let Some(message) = icon_problem(icon).filter(|_| !icon.is_empty()) {
        return Err(EditError::Field("icon", message));
    }
    Ok(AiCommandFields {
        name: name.to_owned(),
        prompt: prompt.to_owned(),
        system: fields.system.trim().to_owned(),
        output: fields.output,
        icon: icon.to_owned(),
    })
}

fn icon_problem(icon: &str) -> Option<String> {
    (icon.chars().count() > 8 || icon.chars().any(char::is_whitespace))
        .then(|| "Use an emoji as the icon".into())
}

fn write_fields(table: &mut Table, fields: &AiCommandFields) {
    list::set(table, "name", fields.name.as_str());
    list::set(table, "prompt", fields.prompt.as_str());
    list::set_or_remove(table, "system", &fields.system);
    let output = if fields.output == Output::View {
        ""
    } else {
        fields.output.as_str()
    };
    list::set_or_remove(table, "output", output);
    list::set_or_remove(table, "icon", &fields.icon);
}

#[cfg(test)]
mod tests {
    use super::*;

    const HAND_WRITTEN: &str = r#"# mine
[[commands]]
name = "Reply"   # emails
prompt = """
Reply politely to:
{selection}"""
output = "replace"

[[commands]]
name = "No prompt"

[[commands]]
name = "Odd"
prompt = "x"
output = "shout"
"#;

    #[test]
    fn hand_written_files_are_read_with_their_problems() {
        let file = AiCommandFile::parse(HAND_WRITTEN).expect("valid TOML");
        let commands = file.commands();
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].id, "reply");
        assert_eq!(commands[0].output, Output::Replace);
        assert!(commands[0].prompt.ends_with("{selection}"));
        assert_eq!(commands[1].output, Output::View);
        let problems: Vec<_> = file.problems().iter().map(ToString::to_string).collect();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("needs a `name` and a `prompt`"));
    }

    #[test]
    fn edits_keep_comments_and_check_fields() {
        let mut file = AiCommandFile::parse(HAND_WRITTEN).expect("valid TOML");
        let changed = file
            .update(
                "reply",
                &AiCommandFields {
                    name: "Reply Kindly".into(),
                    prompt: "Reply kindly to:\n{selection}".into(),
                    system: String::new(),
                    output: Output::View,
                    icon: "✉️".into(),
                },
            )
            .expect("updated");
        assert_eq!(changed.output, Output::View);
        let text = file.to_text();
        assert!(
            text.contains("name = \"Reply Kindly\"   # emails"),
            "{text}"
        );
        assert!(!text.contains("output = \"replace\""), "{text}");

        let mut empty = AiCommandFile::default();
        assert!(matches!(
            empty.add(&AiCommandFields::default()),
            Err(EditError::Field("name", _))
        ));
        assert!(matches!(
            empty.add(&AiCommandFields {
                name: "x".into(),
                prompt: "{date format=%Y}".into(),
                ..AiCommandFields::default()
            }),
            Err(EditError::Field("prompt", _))
        ));
        let added = empty
            .add(&AiCommandFields {
                name: "Haiku".into(),
                prompt: "A haiku about {argument name=Topic}".into(),
                ..AiCommandFields::default()
            })
            .expect("added");
        assert_eq!(added.id, "haiku");
        assert!(empty.to_text().starts_with("# Spellbar AI commands."));
        empty.remove("haiku").expect("removed");
        assert!(empty.commands().is_empty());
    }
}
