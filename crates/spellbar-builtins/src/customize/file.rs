//! The commands file: the user's settings for single items, by item ID, in a TOML document
//! users may edit by hand. Edits happen in place, so comments and formatting survive.
//!
//! ```toml
//! favorites = ["apps:org.gnome.Terminal.desktop", "spellbar:emoji"]
//!
//! [commands."apps:firefox.desktop"]
//! alias = "ff"
//! hotkey = "Ctrl+Alt+F"
//! hotkey-mode = "toggle"   # apps: hide the app when it is in front; "open" by default
//! arguments = ["--new-window"]   # apps: how Open, the alias and the hotkey start it
//!
//! [commands."system:sleep"]
//! enabled = false          # leave it out of search
//! ```
//!
//! Applications can also have launch presets ([`super::launch`]).
//!
//! Reading never fails as a whole once the TOML parses: a setting with a problem is left
//! out and the problem is reported, so one typo does not undo every other setting. Keys the
//! app does not know are kept and reported, so a file written by a newer version survives.

use std::collections::{HashMap, HashSet};
use std::fmt;

use spellbar_config::ConfigDocument;
use spellbar_core::protocol::{Hotkey, HotkeyError};
use spellbar_core::{Customizations, ItemId};
use toml_edit::{Array, DocumentMut, Item, Table, Value};

use super::launch::{self, LaunchSettings};

/// The key of the favorites list.
const FAVORITES: &str = "favorites";
/// The key of the per-item tables.
const COMMANDS: &str = "commands";
const ALIAS: &str = "alias";
const HOTKEY: &str = "hotkey";
const HOTKEY_MODE: &str = "hotkey-mode";
const ENABLED: &str = "enabled";
/// The table of scope keywords (BAR-17).
const SCOPES: &str = "scopes";

/// Header of a new commands file.
const HEADER: &str = "\
# Spellbar commands: your settings for single apps and commands. Edit this file by hand or from
# Spellbar (Add to Favorites, Set Alias…, Set Hotkey… in the action panel); changes apply right
# away.
#
# `favorites` lists what the empty bar pins, top to bottom, by item ID. A [commands.\"<item ID>\"]
# table can set:
#   alias = \"ff\"            typing it ranks the item first
#   hotkey = \"Ctrl+Alt+F\"   a global hotkey that runs the item (Ctrl, Alt, Shift, Super)
#   hotkey-mode = \"toggle\"  apps only: hide the app when it is in front (\"open\" by default)
#   enabled = false         leave the item out of search
# Applications can also say how they start (used by Open, the alias and the hotkey):
#   arguments = [\"--new-window\"]           extra command-line arguments
#   environment = { LANG = \"en_GB.UTF-8\" } extra environment variables
#   working-directory = \"~/projects\"
#   run-as-administrator = true             Windows and Linux (pkexec)
# and more ways to start them, each an action in the bar:
#   [[commands.\"<item ID>\".presets]]
#   name = \"Work Profile\"
#   arguments = [\"-P\", \"work\"]
#
# A [scopes] table changes the keywords that narrow search to one source when typed with a
# space after them (`f invoice` searches files), by scope ID: files (f), apps (a), clipboard (c),
# emoji (e), snippets (s), quicklinks (q), bookmarks (b), settings (os), commands (cmd) and
# run (>). For example:
#   files = [\"f\", \"file\"]
#   clipboard = false       turn the scope off
";

/// What a hotkey does to an application that is already in front (APP-2).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum HotkeyMode {
    /// Open or bring it to the front, always.
    #[default]
    Open,
    /// Bring it to the front, or hide it when it is in front already.
    Toggle,
}

impl HotkeyMode {
    /// The value in the file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Toggle => "toggle",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "open" => Some(Self::Open),
            "toggle" => Some(Self::Toggle),
            _ => None,
        }
    }
}

/// The settings of one item that has any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSettings {
    /// The item.
    pub id: ItemId,
    /// Its alias.
    pub alias: Option<String>,
    /// Its global hotkey.
    pub hotkey: Option<Hotkey>,
    /// What the hotkey does to an app in front.
    pub hotkey_mode: HotkeyMode,
    /// Whether it shows in search.
    pub enabled: bool,
    /// How an application starts (APP-2).
    pub launch: LaunchSettings,
}

impl CommandSettings {
    fn new(id: ItemId) -> Self {
        Self {
            id,
            alias: None,
            hotkey: None,
            hotkey_mode: HotkeyMode::Open,
            enabled: true,
            launch: LaunchSettings::default(),
        }
    }
}

/// Why a change to the file was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The alias is empty or has spaces.
    InvalidAlias(String),
    /// Another item has this alias.
    AliasTaken(ItemId),
    /// Another item has this hotkey.
    HotkeyTaken(ItemId),
    /// Part of the file is not shaped as expected and has to be fixed by hand first.
    Malformed(String),
    /// Launch settings that do not pass their checks.
    InvalidLaunch(String),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidAlias(message)
            | Self::Malformed(message)
            | Self::InvalidLaunch(message) => f.write_str(message),
            Self::AliasTaken(id) => write!(f, "{id} already has this alias"),
            Self::HotkeyTaken(id) => write!(f, "{id} already has this hotkey"),
        }
    }
}

impl std::error::Error for EditError {}

/// Checks an alias: not empty and without spaces. Returns it trimmed.
///
/// # Errors
///
/// A message for the user.
pub fn check_alias(alias: &str) -> Result<&str, EditError> {
    let alias = alias.trim();
    if alias.is_empty() {
        return Err(EditError::InvalidAlias("Enter an alias".into()));
    }
    if alias.chars().any(char::is_whitespace) {
        return Err(EditError::InvalidAlias(
            "An alias can't contain spaces".into(),
        ));
    }
    Ok(alias)
}

/// The parsed file, ready to read and edit.
#[derive(Debug, Clone)]
pub struct CommandsFile {
    document: DocumentMut,
    favorites: Vec<ItemId>,
    commands: Vec<CommandSettings>,
    scopes: HashMap<String, Vec<String>>,
    problems: Vec<String>,
}

impl Default for CommandsFile {
    fn default() -> Self {
        Self::from_document(HEADER.parse().expect("the header is valid TOML"))
    }
}

impl ConfigDocument for CommandsFile {
    type Entry = CommandSettings;

    fn parse(text: &str) -> Result<Self, String> {
        Self::parse(text)
    }

    fn to_text(&self) -> String {
        self.document.to_string()
    }

    fn entries(&self) -> &[CommandSettings] {
        &self.commands
    }

    fn warnings(&self) -> Vec<String> {
        self.problems.clone()
    }
}

impl CommandsFile {
    /// Parses the file's text.
    ///
    /// # Errors
    ///
    /// Fails when the text is not valid TOML; the message says where.
    pub fn parse(text: &str) -> Result<Self, String> {
        text.parse::<DocumentMut>()
            .map(Self::from_document)
            .map_err(|error| error.to_string())
    }

    fn from_document(document: DocumentMut) -> Self {
        let mut file = Self {
            document,
            favorites: Vec::new(),
            commands: Vec::new(),
            scopes: HashMap::new(),
            problems: Vec::new(),
        };
        file.read();
        file
    }

    /// The favorites, in order.
    pub fn favorites(&self) -> &[ItemId] {
        &self.favorites
    }

    /// The items with settings, in the order of the file.
    pub fn commands(&self) -> &[CommandSettings] {
        &self.commands
    }

    /// The settings of an item, if it has any.
    pub fn command(&self, id: &ItemId) -> Option<&CommandSettings> {
        self.commands.iter().find(|command| command.id == *id)
    }

    /// The item whose hotkey is `hotkey`.
    pub fn hotkey_owner(&self, hotkey: &Hotkey) -> Option<&ItemId> {
        self.commands
            .iter()
            .find(|command| command.hotkey.as_ref() == Some(hotkey))
            .map(|command| &command.id)
    }

    /// How applications start, by app ID (the item ID without `apps:`), for the
    /// applications provider.
    pub fn app_launch(&self) -> HashMap<String, spellbar_core::providers::AppLaunch> {
        self.commands
            .iter()
            .filter(|command| is_app(&command.id) && !command.launch.is_empty())
            .map(|command| (command.id.key().to_owned(), command.launch.app_launch()))
            .collect()
    }

    /// What is wrong in the file.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// What the search engine applies.
    pub fn customizations(&self) -> Customizations {
        let mut customizations = Customizations {
            favorites: self.favorites.clone(),
            scopes: self.scopes.clone(),
            ..Customizations::default()
        };
        for command in &self.commands {
            if let Some(alias) = &command.alias {
                customizations
                    .aliases
                    .insert(command.id.clone(), alias.clone());
            }
            if let Some(hotkey) = &command.hotkey {
                customizations
                    .hotkeys
                    .insert(command.id.clone(), hotkey.to_string());
            }
            if !command.enabled {
                customizations.disabled.insert(command.id.clone());
            }
        }
        customizations
    }

    /// Reads the settings out of the document, collecting problems.
    fn read(&mut self) {
        self.favorites.clear();
        self.commands.clear();
        self.problems.clear();
        self.scopes.clear();
        self.read_favorites();
        self.read_commands();
        self.read_scopes();
    }

    /// The user's scope keywords, by scope ID; an empty list turns a scope off.
    pub fn scopes(&self) -> &HashMap<String, Vec<String>> {
        &self.scopes
    }

    fn read_scopes(&mut self) {
        let Some(item) = self.document.get(SCOPES) else {
            return;
        };
        let Some(table) = item.as_table_like() else {
            self.problems
                .push(format!("`{SCOPES}` must be a table of scope keywords"));
            return;
        };
        for (id, value) in table.iter() {
            let keywords: Option<Vec<String>> = if value.as_bool() == Some(false) {
                Some(Vec::new())
            } else if let Some(keyword) = value.as_str() {
                Some(vec![keyword.to_owned()])
            } else {
                value.as_array().and_then(|array| {
                    array
                        .iter()
                        .map(|keyword| keyword.as_str().map(str::to_owned))
                        .collect()
                })
            };
            let Some(keywords) = keywords else {
                self.problems.push(format!(
                    "`{SCOPES}.{id}` must be a keyword, a list of keywords or false, not {}",
                    show(value)
                ));
                continue;
            };
            let keywords: Vec<String> = keywords
                .into_iter()
                .map(|keyword| keyword.trim().to_owned())
                .filter(|keyword| !keyword.is_empty())
                .collect();
            if let Some(bad) = keywords.iter().find(|k| k.chars().any(char::is_whitespace)) {
                self.problems.push(format!(
                    "`{SCOPES}.{id}`: the keyword “{bad}” has spaces, so it can't be typed"
                ));
                continue;
            }
            self.scopes.insert(id.to_owned(), keywords);
        }
    }

    fn read_favorites(&mut self) {
        let Some(item) = self.document.get(FAVORITES) else {
            return;
        };
        let Some(array) = item.as_array() else {
            self.problems
                .push(format!("`{FAVORITES}` must be a list of item IDs"));
            return;
        };
        let mut seen = HashSet::new();
        for value in array {
            match value.as_str().map(str::trim) {
                Some(id) if !id.is_empty() => {
                    if !seen.insert(id.to_owned()) {
                        self.problems
                            .push(format!("“{id}” is listed twice in `{FAVORITES}`"));
                        continue;
                    }
                    self.favorites.push(ItemId::from(id));
                }
                _ => self.problems.push(format!(
                    "`{FAVORITES}` holds {}, which is not an item ID",
                    value.to_string().trim()
                )),
            }
        }
    }

    fn read_commands(&mut self) {
        let Some(item) = self.document.get(COMMANDS) else {
            return;
        };
        let Some(tables) = item.as_table_like() else {
            self.problems.push(format!(
                "`{COMMANDS}` must hold [{COMMANDS}.\"<item ID>\"] tables"
            ));
            return;
        };
        let mut aliases: HashMap<String, ItemId> = HashMap::new();
        let mut hotkeys: HashMap<Hotkey, ItemId> = HashMap::new();
        let mut commands = Vec::new();
        let mut problems = Vec::new();
        for (key, item) in tables.iter() {
            let id = ItemId::from(key);
            let Some(table) = item.as_table_like() else {
                problems.push(format!("“{key}”: expected a table of settings"));
                continue;
            };
            let mut command = CommandSettings::new(id.clone());
            for (setting, value) in table.iter() {
                let problem = match setting {
                    ALIAS => read_alias(value, &id, &mut aliases).map(|alias| {
                        command.alias = Some(alias);
                    }),
                    HOTKEY => read_hotkey(value, &id, &mut hotkeys).map(|hotkey| {
                        command.hotkey = Some(hotkey);
                    }),
                    HOTKEY_MODE => match value.as_str().and_then(HotkeyMode::parse) {
                        Some(mode) => {
                            command.hotkey_mode = mode;
                            Ok(())
                        }
                        None => Err(format!(
                            "`{HOTKEY_MODE}` must be \"open\" or \"toggle\", not {}",
                            show(value)
                        )),
                    },
                    ENABLED => match value.as_bool() {
                        Some(enabled) => {
                            command.enabled = enabled;
                            Ok(())
                        }
                        None => Err(format!(
                            "`{ENABLED}` must be true or false, not {}",
                            show(value)
                        )),
                    },
                    launch::ARGUMENTS
                    | launch::ENVIRONMENT
                    | launch::WORKING_DIRECTORY
                    | launch::ADMINISTRATOR
                        if is_app(&id) =>
                    {
                        launch::read_key(&mut command.launch.default, setting, value)
                    }
                    launch::PRESETS if is_app(&id) => {
                        let mut found = Vec::new();
                        command.launch.presets = launch::read_presets(value, &mut found);
                        problems.extend(
                            found
                                .into_iter()
                                .map(|problem| format!("“{key}”: {problem}")),
                        );
                        Ok(())
                    }
                    launch::ARGUMENTS
                    | launch::ENVIRONMENT
                    | launch::WORKING_DIRECTORY
                    | launch::ADMINISTRATOR
                    | launch::PRESETS => Err(format!(
                        "`{setting}` applies to applications only, left as it is"
                    )),
                    other => Err(format!("unknown setting `{other}`, left as it is")),
                };
                if let Err(problem) = problem {
                    problems.push(format!("“{key}”: {problem}"));
                }
            }
            commands.push(command);
        }
        self.commands = commands;
        self.problems.extend(problems);
    }

    /// Adds an item to the end of the favorites or removes it. Returns whether anything
    /// changed.
    ///
    /// # Errors
    ///
    /// Fails when `favorites` is not a list.
    pub fn set_favorite(&mut self, id: &ItemId, favorite: bool) -> Result<bool, EditError> {
        let array = self.favorites_mut()?;
        let mut list = FavoriteList::read(array);
        let position = list.position(id);
        let changed = match (position, favorite) {
            (None, true) => {
                list.elements.push(Element {
                    value: Value::from(id.as_str()),
                    comment: String::new(),
                    above: String::new(),
                });
                true
            }
            (Some(index), false) => {
                list.elements.remove(index);
                true
            }
            _ => false,
        };
        list.write(array);
        self.read();
        Ok(changed)
    }

    /// Moves a favorite one place up (`-1`) or down (`1`). Returns whether it moved.
    ///
    /// # Errors
    ///
    /// Fails when `favorites` is not a list.
    pub fn move_favorite(&mut self, id: &ItemId, offset: isize) -> Result<bool, EditError> {
        let array = self.favorites_mut()?;
        let mut list = FavoriteList::read(array);
        let Some(from) = list.position(id) else {
            return Ok(false);
        };
        let Some(to) = from
            .checked_add_signed(offset)
            .filter(|to| *to < list.elements.len())
        else {
            return Ok(false);
        };
        // Comments belong to their value and move with it.
        let element = list.elements.remove(from);
        list.elements.insert(to, element);
        list.write(array);
        self.read();
        Ok(true)
    }

    /// Sets the alias of an item, or removes it with `None`.
    ///
    /// # Errors
    ///
    /// Fails for an empty alias or one with spaces, an alias another item in the file has,
    /// or a file whose `commands` is not shaped as expected.
    pub fn set_alias(&mut self, id: &ItemId, alias: Option<&str>) -> Result<(), EditError> {
        match alias {
            Some(alias) => {
                let alias = check_alias(alias)?;
                if let Some(owner) = self.commands.iter().find(|command| {
                    command.id != *id
                        && command
                            .alias
                            .as_deref()
                            .is_some_and(|other| other.to_lowercase() == alias.to_lowercase())
                }) {
                    return Err(EditError::AliasTaken(owner.id.clone()));
                }
                spellbar_config::list::set(self.command_mut(id)?, ALIAS, alias);
            }
            None => self.remove_setting(id, ALIAS)?,
        }
        self.read();
        Ok(())
    }

    /// Sets the hotkey of an item and what it does to an app in front, or removes both with
    /// `None`.
    ///
    /// # Errors
    ///
    /// Fails for a hotkey another item in the file has, or a file whose `commands` is not
    /// shaped as expected.
    pub fn set_hotkey(
        &mut self,
        id: &ItemId,
        hotkey: Option<(&Hotkey, HotkeyMode)>,
    ) -> Result<(), EditError> {
        if let Some((hotkey, mode)) = hotkey {
            if let Some(owner) = self.hotkey_owner(hotkey).filter(|owner| *owner != id) {
                return Err(EditError::HotkeyTaken(owner.clone()));
            }
            let table = self.command_mut(id)?;
            spellbar_config::list::set(table, HOTKEY, hotkey.to_string());
            if mode == HotkeyMode::Open {
                table.remove(HOTKEY_MODE);
            } else {
                spellbar_config::list::set(table, HOTKEY_MODE, mode.as_str());
            }
        } else {
            self.remove_setting(id, HOTKEY)?;
            self.remove_setting(id, HOTKEY_MODE)?;
        }
        self.read();
        Ok(())
    }

    /// Sets how an application starts: its default preset and its named presets. Empty
    /// settings remove the keys.
    ///
    /// # Errors
    ///
    /// Fails for an item that is not an application, settings that do not pass
    /// [`LaunchSettings::checked`], or a file whose `commands` is not shaped as expected.
    pub fn set_launch(&mut self, id: &ItemId, settings: LaunchSettings) -> Result<(), EditError> {
        if !is_app(id) {
            return Err(EditError::Malformed(
                "Only applications have launch settings".into(),
            ));
        }
        let settings = settings.checked().map_err(EditError::InvalidLaunch)?;
        if settings.is_empty() {
            for key in [
                launch::ARGUMENTS,
                launch::ENVIRONMENT,
                launch::WORKING_DIRECTORY,
                launch::ADMINISTRATOR,
                launch::PRESETS,
            ] {
                self.remove_setting(id, key)?;
            }
        } else {
            launch::write(self.command_mut(id)?, &settings);
        }
        self.read();
        Ok(())
    }

    /// Shows or hides an item in search.
    ///
    /// # Errors
    ///
    /// Fails when `commands` is not shaped as expected.
    pub fn set_enabled(&mut self, id: &ItemId, enabled: bool) -> Result<(), EditError> {
        if enabled {
            self.remove_setting(id, ENABLED)?;
        } else {
            spellbar_config::list::set(self.command_mut(id)?, ENABLED, false);
        }
        self.read();
        Ok(())
    }

    /// The favorites list, created (with the header kept on top) when missing.
    fn favorites_mut(&mut self) -> Result<&mut Array, EditError> {
        if self.document.get(FAVORITES).is_none() {
            let mut value = Value::Array(Array::new());
            // A file of only comments keeps them above the list.
            let trailing = self.document.trailing().as_str().unwrap_or("").to_owned();
            if self.document.is_empty() && !trailing.trim().is_empty() {
                value
                    .decor_mut()
                    .set_prefix(format!("{}\n", trailing.trim_end()) + "\n");
                self.document.set_trailing("");
            }
            let mut key = toml_edit::Key::new(FAVORITES);
            if let Some(prefix) = value.decor().prefix().and_then(|p| p.as_str()) {
                key.leaf_decor_mut().set_prefix(prefix.to_owned());
                value.decor_mut().set_prefix(" ");
            }
            self.document
                .as_table_mut()
                .insert_formatted(&key, Item::Value(value));
        }
        self.document
            .get_mut(FAVORITES)
            .and_then(Item::as_array_mut)
            .ok_or_else(|| {
                EditError::Malformed(format!(
                    "`{FAVORITES}` in the file is not a list; fix it by hand first"
                ))
            })
    }

    /// The table of an item's settings, created when missing.
    fn command_mut(&mut self, id: &ItemId) -> Result<&mut Table, EditError> {
        let malformed = || {
            EditError::Malformed(format!(
                "`{COMMANDS}` in the file is not shaped as [{COMMANDS}.\"<item ID>\"] tables; fix \
                 it by hand first"
            ))
        };
        // A file of only comments (the header) keeps them above the first table.
        let trailing = self.document.trailing().as_str().unwrap_or("").to_owned();
        let header = (self.document.is_empty() && !trailing.trim().is_empty())
            .then(|| format!("{}\n\n", trailing.trim_end()));
        if header.is_some() {
            self.document.set_trailing("");
        }
        if self.document.get(COMMANDS).is_none() {
            let mut commands = Table::new();
            commands.set_implicit(true);
            self.document.insert(COMMANDS, Item::Table(commands));
        }
        let commands = self
            .document
            .get_mut(COMMANDS)
            .and_then(Item::as_table_mut)
            .ok_or_else(malformed)?;
        if commands.get(id.as_str()).is_none() {
            let mut table = Table::new();
            table.decor_mut().set_prefix("\n");
            if let Some(header) = &header {
                table.decor_mut().set_prefix(header.clone());
            }
            commands.insert(id.as_str(), Item::Table(table));
        }

        commands
            .get_mut(id.as_str())
            .and_then(Item::as_table_mut)
            .ok_or_else(malformed)
    }

    /// Removes a setting of an item, and the item's table once it holds nothing.
    fn remove_setting(&mut self, id: &ItemId, key: &str) -> Result<(), EditError> {
        let Some(commands) = self.document.get_mut(COMMANDS) else {
            return Ok(());
        };
        let Some(commands) = commands.as_table_like_mut() else {
            return Err(EditError::Malformed(format!(
                "`{COMMANDS}` in the file is not a table; fix it by hand first"
            )));
        };
        let Some(table) = commands
            .get_mut(id.as_str())
            .and_then(Item::as_table_like_mut)
        else {
            return Ok(());
        };
        table.remove(key);
        if table.is_empty() {
            commands.remove(id.as_str());
        }
        Ok(())
    }
}

fn read_alias(
    value: &Item,
    id: &ItemId,
    seen: &mut HashMap<String, ItemId>,
) -> Result<String, String> {
    let alias = value
        .as_str()
        .ok_or_else(|| format!("`{ALIAS}` must be text, not {}", show(value)))?;
    let alias = check_alias(alias).map_err(|error| error.to_string())?;
    let folded = alias.to_lowercase();
    if let Some(owner) = seen.get(&folded) {
        return Err(format!("the alias “{alias}” is already used by “{owner}”"));
    }
    seen.insert(folded, id.clone());
    Ok(alias.to_owned())
}

fn read_hotkey(
    value: &Item,
    id: &ItemId,
    seen: &mut HashMap<Hotkey, ItemId>,
) -> Result<Hotkey, String> {
    let text = value
        .as_str()
        .ok_or_else(|| format!("`{HOTKEY}` must be text, not {}", show(value)))?;
    let hotkey: Hotkey = text
        .parse()
        .map_err(|error: HotkeyError| format!("hotkey “{text}”: {error}"))?;
    if let Some(owner) = seen.get(&hotkey) {
        return Err(format!("the hotkey {hotkey} is already used by “{owner}”"));
    }
    seen.insert(hotkey.clone(), id.clone());
    Ok(hotkey)
}

/// Whether the item is an application, which alone has launch settings.
fn is_app(id: &ItemId) -> bool {
    id.provider() == spellbar_core::providers::applications::PROVIDER_ID
}

/// A value as the file shows it, for messages.
fn show(value: &Item) -> String {
    value.to_string().trim().to_owned()
}

/// One favorite with the comments that belong to it.
struct Element {
    /// The value, without decoration.
    value: Value,
    /// A comment after it on its line, such as ` # the shell first`.
    comment: String,
    /// Comment lines above it, each ending with a newline.
    above: String,
}

/// The favorites list taken apart, so values can move with their comments.
///
/// In the TOML text, a comment after a value sits in the decoration of the next value (or
/// the array's end), and comment lines above a value in its own. Taking them apart and
/// putting them back attaches each comment to the value it describes.
struct FavoriteList {
    /// A comment after the opening bracket.
    opening: String,
    elements: Vec<Element>,
}

impl FavoriteList {
    fn read(array: &Array) -> Self {
        let mut opening = String::new();
        let mut elements: Vec<Element> = Vec::with_capacity(array.len());
        for (index, value) in array.iter().enumerate() {
            let prefix = value
                .decor()
                .prefix()
                .and_then(|prefix| prefix.as_str())
                .unwrap_or("");
            let (same_line, above) = split_comment(prefix);
            if index == 0 {
                opening = same_line;
            } else if let Some(previous) = elements.last_mut() {
                previous.comment = same_line;
            }
            let mut bare = value.clone();
            bare.decor_mut().clear();
            elements.push(Element {
                value: bare,
                comment: String::new(),
                above,
            });
        }
        let (same_line, _) = split_comment(array.trailing().as_str().unwrap_or(""));
        match elements.last_mut() {
            Some(last) => last.comment = same_line,
            None => opening = same_line,
        }
        Self { opening, elements }
    }

    fn position(&self, id: &ItemId) -> Option<usize> {
        self.elements
            .iter()
            .position(|element| element.value.as_str().map(str::trim) == Some(id.as_str()))
    }

    /// Writes the list back: one value per line once there are several or any comments, so
    /// they are easy to reorder by hand.
    fn write(self, array: &mut Array) {
        let commented = !self.opening.is_empty()
            || self
                .elements
                .iter()
                .any(|element| !element.comment.is_empty() || !element.above.is_empty());
        let multiline = self.elements.len() > 1 || commented;
        array.clear();
        let mut before = self.opening;
        let mut last_comment = String::new();
        for element in self.elements {
            let mut value = element.value;
            if multiline {
                value
                    .decor_mut()
                    .set_prefix(format!("{before}\n{}    ", element.above));
            } else {
                value.decor_mut().set_prefix("");
            }
            value.decor_mut().set_suffix("");
            array.push_formatted(value);
            before.clone_from(&element.comment);
            last_comment = element.comment;
        }
        if array.is_empty() {
            array.set_trailing_comma(false);
            array.set_trailing(if before.is_empty() {
                String::new()
            } else {
                format!("{before}\n")
            });
        } else if multiline {
            array.set_trailing_comma(true);
            array.set_trailing(format!("{last_comment}\n"));
        } else {
            array.set_trailing_comma(false);
            array.set_trailing("");
        }
    }
}

/// Splits a value's decoration into the comment on the line before it (the previous
/// value's) and the comment lines above it.
fn split_comment(prefix: &str) -> (String, String) {
    let (same_line, rest) = match prefix.split_once('\n') {
        Some((same_line, rest)) => (same_line, rest),
        None => (prefix, ""),
    };
    let same_line = if same_line.contains('#') {
        format!(" {}", same_line.trim())
    } else {
        String::new()
    };
    let mut above = String::new();
    for line in rest
        .lines()
        .filter(|line| line.trim_start().starts_with('#'))
    {
        above.push_str("    ");
        above.push_str(line.trim());
        above.push('\n');
    }
    (same_line, above)
}
