//! How an application starts (APP-2): arguments, environment variables, working folder and
//! administrator rights, kept per application in the commands file.
//!
//! ```toml
//! [commands."apps:firefox.desktop"]
//! arguments = ["--new-window"]          # used by Open, the alias and the hotkey
//! environment = { MOZ_ENABLE_WAYLAND = "1" }
//! working-directory = "~/projects"
//! run-as-administrator = false
//!
//! [[commands."apps:firefox.desktop".presets]]   # more ways to start it, each an action
//! name = "Work Profile"
//! arguments = ["-P", "work"]
//! ```
//!
//! The keys at the top of an application's table are its default preset: Open, its alias and
//! its hotkey start it that way. Each named preset adds an "Open with …" action.

use serde::{Deserialize, Serialize};
use toml_edit::{Array, ArrayOfTables, InlineTable, Item, Table, Value};

pub(crate) const ARGUMENTS: &str = "arguments";
pub(crate) const ENVIRONMENT: &str = "environment";
pub(crate) const WORKING_DIRECTORY: &str = "working-directory";
pub(crate) const ADMINISTRATOR: &str = "run-as-administrator";
pub(crate) const PRESETS: &str = "presets";
const NAME: &str = "name";

/// The most named presets an application may have.
pub const MAX_PRESETS: usize = 20;

/// One environment variable of a preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct EnvVar {
    /// Its name, such as `LANG`.
    pub name: String,
    /// Its value.
    pub value: String,
}

/// A way to start an application.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct LaunchPreset {
    /// The preset's name; `None` for the default preset.
    pub name: Option<String>,
    /// Extra command-line arguments.
    pub arguments: Vec<String>,
    /// Environment variables set on top of Spellbar's.
    pub environment: Vec<EnvVar>,
    /// The working folder (absolute, or starting with `~`).
    pub working_directory: Option<String>,
    /// Start it with administrator rights.
    pub administrator: bool,
}

impl LaunchPreset {
    /// True when it starts the application as Open would without it.
    pub fn is_plain(&self) -> bool {
        self.arguments.is_empty()
            && self.environment.is_empty()
            && self.working_directory.is_none()
            && !self.administrator
    }

    /// Checks a preset before it is saved. Returns it with names and paths trimmed.
    ///
    /// # Errors
    ///
    /// A message for the user: a named preset without a name, a variable name that the
    /// operating system would not accept, or a working folder that is not absolute.
    pub fn checked(mut self, named: bool) -> Result<Self, String> {
        if named {
            let name = self.name.as_deref().map(str::trim).unwrap_or_default();
            if name.is_empty() {
                return Err("Give the preset a name".into());
            }
            self.name = Some(name.to_owned());
        } else {
            self.name = None;
        }
        for variable in &mut self.environment {
            variable.name = variable.name.trim().to_owned();
            check_variable(&variable.name)?;
        }
        let mut seen = std::collections::HashSet::new();
        if let Some(twice) = self
            .environment
            .iter()
            .find(|variable| !seen.insert(variable.name.clone()))
        {
            return Err(format!("{} is set twice", twice.name));
        }
        self.working_directory = self
            .working_directory
            .map(|folder| folder.trim().to_owned())
            .filter(|folder| !folder.is_empty());
        if let Some(folder) = &self.working_directory
            && !(folder.starts_with('~') || std::path::Path::new(folder).is_absolute())
        {
            return Err(format!(
                "The working folder must be a full path or start with ~, not “{folder}”"
            ));
        }
        Ok(self)
    }

    /// The working folder with `~` expanded.
    pub fn working_directory_path(&self) -> Option<std::path::PathBuf> {
        let folder = self.working_directory.as_deref()?;
        let home = || std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        if folder == "~" {
            return home().map(Into::into);
        }
        if let Some(rest) = folder
            .strip_prefix("~/")
            .or_else(|| folder.strip_prefix("~\\"))
        {
            return home().map(|home| std::path::PathBuf::from(home).join(rest));
        }
        Some(folder.into())
    }
}

impl LaunchPreset {
    /// The options the platform layer starts the application with.
    pub fn options(&self) -> spellbar_platform::apps::LaunchOptions {
        spellbar_platform::apps::LaunchOptions {
            args: self.arguments.clone(),
            env: self
                .environment
                .iter()
                .map(|variable| (variable.name.clone(), variable.value.clone()))
                .collect(),
            working_dir: self.working_directory_path(),
            elevated: self.administrator,
        }
    }
}

/// An application's presets: the default, and the named ones in the file's order.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct LaunchSettings {
    /// How Open, the alias and the hotkey start it.
    pub default: LaunchPreset,
    /// More ways to start it, each an "Open with …" action.
    pub presets: Vec<LaunchPreset>,
}

impl LaunchSettings {
    /// True when nothing is set.
    pub fn is_empty(&self) -> bool {
        self.default.is_plain() && self.presets.is_empty()
    }

    /// What the applications provider runs.
    pub fn app_launch(&self) -> spellbar_core::providers::AppLaunch {
        spellbar_core::providers::AppLaunch {
            default: self.default.options(),
            presets: self
                .presets
                .iter()
                .map(|preset| (preset.name.clone().unwrap_or_default(), preset.options()))
                .collect(),
        }
    }

    /// Checks every preset (see [`LaunchPreset::checked`]) and that no two named presets
    /// share a name.
    ///
    /// # Errors
    ///
    /// A message for the user.
    pub fn checked(self) -> Result<Self, String> {
        if self.presets.len() > MAX_PRESETS {
            return Err(format!("An app can have at most {MAX_PRESETS} presets"));
        }
        let default = self.default.checked(false)?;
        let mut presets = Vec::with_capacity(self.presets.len());
        for preset in self.presets {
            let preset = preset.checked(true)?;
            let name = preset.name.clone().unwrap_or_default();
            if presets
                .iter()
                .any(|other: &LaunchPreset| other.name.as_deref() == Some(name.as_str()))
            {
                return Err(format!("Two presets are called “{name}”"));
            }
            presets.push(preset);
        }
        Ok(Self { default, presets })
    }
}

/// Whether `name` can be an environment variable's name on every system Spellbar runs on.
fn check_variable(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("An environment variable needs a name".into());
    }
    if name.contains(['=', '\0']) || name.chars().any(char::is_whitespace) {
        return Err(format!(
            "“{name}” can't be the name of an environment variable"
        ));
    }
    Ok(())
}

/// Splits a command line as a POSIX shell would (quotes and backslashes), for the settings
/// window, which shows arguments as one line.
///
/// # Errors
///
/// When a quote is not closed.
pub fn split_arguments(line: &str) -> Result<Vec<String>, String> {
    shlex::split(line).ok_or_else(|| "A quote in the arguments is not closed".to_owned())
}

/// Joins arguments into one line that [`split_arguments`] reads back.
pub fn join_arguments(arguments: &[String]) -> String {
    arguments
        .iter()
        .map(|argument| {
            shlex::try_quote(argument).map_or_else(
                // Only a NUL byte cannot be quoted, and the file cannot hold one either.
                |_| argument.replace('\0', ""),
                std::borrow::Cow::into_owned,
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Reads one launch key of a table into `preset`.
///
/// # Errors
///
/// What is wrong with the value.
pub(crate) fn read_key(preset: &mut LaunchPreset, key: &str, value: &Item) -> Result<(), String> {
    match key {
        ARGUMENTS => {
            let array = value
                .as_array()
                .ok_or_else(|| format!("`{ARGUMENTS}` must be a list of text"))?;
            preset.arguments = array
                .iter()
                .map(|argument| argument.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| format!("`{ARGUMENTS}` must be a list of text"))?;
        }
        ENVIRONMENT => {
            let table = value
                .as_table_like()
                .ok_or_else(|| format!("`{ENVIRONMENT}` must be a table of NAME = \"value\""))?;
            let mut environment = Vec::new();
            for (name, value) in table.iter() {
                let value = value
                    .as_str()
                    .ok_or_else(|| format!("`{ENVIRONMENT}.{name}` must be text"))?;
                check_variable(name)?;
                environment.push(EnvVar {
                    name: name.to_owned(),
                    value: value.to_owned(),
                });
            }
            preset.environment = environment;
        }
        WORKING_DIRECTORY => {
            let folder = value
                .as_str()
                .ok_or_else(|| format!("`{WORKING_DIRECTORY}` must be a path"))?;
            let checked = LaunchPreset {
                working_directory: Some(folder.to_owned()),
                ..LaunchPreset::default()
            }
            .checked(false)?;
            preset.working_directory = checked.working_directory;
        }
        ADMINISTRATOR => {
            preset.administrator = value
                .as_bool()
                .ok_or_else(|| format!("`{ADMINISTRATOR}` must be true or false"))?;
        }
        _ => return Err(format!("unknown setting `{key}`, left as it is")),
    }
    Ok(())
}

/// Reads the `presets` array of an application's table.
pub(crate) fn read_presets(value: &Item, problems: &mut Vec<String>) -> Vec<LaunchPreset> {
    let tables: Vec<&dyn toml_edit::TableLike> = match value {
        Item::ArrayOfTables(array) => array
            .iter()
            .map(|t| t as &dyn toml_edit::TableLike)
            .collect(),
        Item::Value(Value::Array(array)) => {
            let mut tables = Vec::new();
            for value in array {
                match value.as_inline_table() {
                    Some(table) => tables.push(table as &dyn toml_edit::TableLike),
                    None => problems.push(format!("`{PRESETS}` must be a list of tables")),
                }
            }
            tables
        }
        _ => {
            problems.push(format!("`{PRESETS}` must be a list of tables"));
            return Vec::new();
        }
    };
    let mut presets: Vec<LaunchPreset> = Vec::new();
    for table in tables {
        let mut preset = LaunchPreset::default();
        let mut bad = false;
        for (key, value) in table.iter() {
            let result = if key == NAME {
                match value
                    .as_str()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                {
                    Some(name) => {
                        preset.name = Some(name.to_owned());
                        Ok(())
                    }
                    None => Err(format!("a preset's `{NAME}` must be text")),
                }
            } else {
                read_key(&mut preset, key, value)
            };
            if let Err(problem) = result {
                problems.push(format!("preset: {problem}"));
                bad |= key != NAME || preset.name.is_none();
            }
        }
        let Some(name) = preset.name.clone() else {
            problems.push(format!("a preset has no `{NAME}`, left out"));
            continue;
        };
        if presets.iter().any(|other| other.name == preset.name) {
            problems.push(format!(
                "two presets are called “{name}”; the second is left out"
            ));
            continue;
        }
        if bad {
            log::debug!("preset “{name}” is used without its broken settings");
        }
        presets.push(preset);
    }
    presets
}

/// Writes a preset's keys into `table`, removing the ones it leaves unset.
pub(crate) fn write_keys(table: &mut dyn toml_edit::TableLike, preset: &LaunchPreset) {
    if preset.arguments.is_empty() {
        table.remove(ARGUMENTS);
    } else {
        let array: Array = preset.arguments.iter().map(String::as_str).collect();
        table.insert(ARGUMENTS, Item::Value(Value::Array(array)));
    }
    if preset.environment.is_empty() {
        table.remove(ENVIRONMENT);
    } else {
        let mut inline = InlineTable::new();
        for variable in &preset.environment {
            inline.insert(&variable.name, Value::from(variable.value.as_str()));
        }
        table.insert(ENVIRONMENT, Item::Value(Value::InlineTable(inline)));
    }
    match &preset.working_directory {
        Some(folder) => {
            table.insert(WORKING_DIRECTORY, Item::Value(Value::from(folder.as_str())));
        }
        None => {
            table.remove(WORKING_DIRECTORY);
        }
    }
    if preset.administrator {
        table.insert(ADMINISTRATOR, Item::Value(Value::from(true)));
    } else {
        table.remove(ADMINISTRATOR);
    }
}

/// Writes the settings into an application's table: the default preset's keys and the
/// `presets` array (removed when there are none).
pub(crate) fn write(table: &mut Table, settings: &LaunchSettings) {
    write_keys(table, &settings.default);
    if settings.presets.is_empty() {
        table.remove(PRESETS);
        return;
    }
    let mut array = ArrayOfTables::new();
    for preset in &settings.presets {
        let mut entry = Table::new();
        entry.insert(
            NAME,
            Item::Value(Value::from(preset.name.as_deref().unwrap_or_default())),
        );
        write_keys(&mut entry, preset);
        array.push(entry);
    }
    table.insert(PRESETS, Item::ArrayOfTables(array));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_round_trip_through_one_line() {
        let arguments = vec![
            "--profile".to_owned(),
            "My Work".to_owned(),
            "it's".to_owned(),
            String::new(),
        ];
        let line = join_arguments(&arguments);
        assert_eq!(split_arguments(&line).expect("splits"), arguments);
        assert_eq!(
            split_arguments(r#"-P "two words" plain"#).expect("splits"),
            ["-P", "two words", "plain"]
        );
        assert!(split_arguments("\"open").is_err());
    }

    #[test]
    fn checks_names_variables_and_folders() {
        let preset = LaunchPreset {
            name: Some("  Work ".into()),
            environment: vec![EnvVar {
                name: " LANG ".into(),
                value: "de_DE.UTF-8".into(),
            }],
            working_directory: Some(" ~/src ".into()),
            ..LaunchPreset::default()
        };
        let checked = preset.clone().checked(true).expect("valid");
        assert_eq!(checked.name.as_deref(), Some("Work"));
        assert_eq!(checked.environment[0].name, "LANG");
        assert_eq!(checked.working_directory.as_deref(), Some("~/src"));
        // The default preset has no name.
        assert_eq!(preset.clone().checked(false).expect("valid").name, None);

        let unnamed = LaunchPreset::default();
        assert_eq!(
            unnamed.checked(true).expect_err("no name"),
            "Give the preset a name"
        );
        let bad_variable = LaunchPreset {
            environment: vec![EnvVar {
                name: "A=B".into(),
                value: String::new(),
            }],
            ..LaunchPreset::default()
        };
        assert!(bad_variable.checked(false).is_err());
        let relative = LaunchPreset {
            working_directory: Some("src".into()),
            ..LaunchPreset::default()
        };
        assert!(relative.checked(false).is_err());
        let twice = LaunchSettings {
            default: LaunchPreset::default(),
            presets: vec![
                LaunchPreset {
                    name: Some("A".into()),
                    ..LaunchPreset::default()
                },
                LaunchPreset {
                    name: Some("A".into()),
                    ..LaunchPreset::default()
                },
            ],
        };
        assert_eq!(
            twice.checked().expect_err("same name"),
            "Two presets are called “A”"
        );
    }

    #[test]
    fn expands_the_home_folder() {
        let preset = LaunchPreset {
            working_directory: Some("~/src".into()),
            ..LaunchPreset::default()
        };
        let path = preset.working_directory_path().expect("a path");
        assert!(path.ends_with("src"));
        assert!(path.is_absolute() || std::env::var_os("HOME").is_none());
    }
}
