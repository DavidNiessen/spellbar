//! The window layouts file: custom window commands and multi-app layouts in a TOML document
//! users may edit by hand, read into [`CustomCommand`]s and [`WindowLayout`]s and edited in
//! place so that comments and formatting survive.
//!
//! ```toml
//! [[commands]]
//! name = "Left 60%"
//! x = "0%"
//! y = "0%"
//! width = "60%"
//! height = "100%"
//! # display = 2      # "current" (the default), "primary" or a display number
//! # gap = 8          # instead of the gap from Settings
//!
//! [[layouts]]
//! name = "Coding"
//!
//! [[layouts.slots]]
//! app = "code.desktop"      # an application: its ID or its name
//! display = "primary"
//! position = "left-half"    # a built-in layout, or x, y, width and height
//!
//! [[layouts.slots]]
//! url = "https://docs.rs"   # or file = "~/notes/today.md"
//! title = "Docs.rs"         # a window whose title contains this is used if it is open
//! position = "right-half"
//! ```
//!
//! Lengths are shares (`"60%"`, `0.6`) or units (`640`, `"640px"`), see [`Length::parse`].
//! Reading never fails as a whole once the TOML parses: an entry with a problem is left out
//! and the problem is reported, so one typo does not take every command away.

use std::fmt;

use serde::{Deserialize, Serialize};
use spellbar_config::ConfigDocument;
use spellbar_config::list::{self, ListDocument, ListError, string};
use spellbar_platform::window::geometry::Layout;
use spellbar_platform::window::{Length, Region};
use toml_edit::{ArrayOfTables, Item as TomlItem, Table, Value};

/// The key of the custom commands.
const COMMANDS: &str = "commands";
/// The key of the layouts.
const LAYOUTS: &str = "layouts";
/// The key of a layout's slots.
const SLOTS: &str = "slots";
/// The identifier of a command whose name has no letters or digits.
const FALLBACK_COMMAND: &str = "command";
/// The identifier of a layout whose name has no letters or digits.
const FALLBACK_LAYOUT: &str = "layout";
/// The most slots a layout may have.
pub const MAX_SLOTS: usize = 16;
/// The largest gap a command may set, as in Settings.
pub const MAX_GAP: u32 = 64;

/// Header of a new file.
const HEADER: &str = "\
# Spellbar window layouts. Edit this file by hand or in Settings › Window Management;
# changes apply right away.
#
# [[commands]] are window commands of your own: where the window in front goes, as
# x, y, width and height in the display's free area (\"60%\", 0.6 or \"640px\"), or a
# built-in `position` such as \"left-half\", on `display` \"current\", \"primary\" or a number.
#
# [[layouts]] arrange several windows at once. Each [[layouts.slots]] names an `app`
# (an application ID or name), a `file` or a `url`, opened when no window of it is open, and
# where its window goes. `title` picks a window by a part of its title.
";

/// Which display a command or slot uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DisplayChoice {
    /// The display the window is on.
    #[default]
    Current,
    /// The display with this number, from 1, the primary display (see
    /// [`spellbar_platform::window::region::display_numbers`]).
    Number(u32),
}

impl DisplayChoice {
    /// The primary display.
    pub const PRIMARY: Self = Self::Number(1);

    /// Parses `current`, `primary` or a display number.
    ///
    /// # Errors
    ///
    /// A message that says what a display looks like.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() || text.eq_ignore_ascii_case("current") {
            return Ok(Self::Current);
        }
        if text.eq_ignore_ascii_case("primary") || text.eq_ignore_ascii_case("main") {
            return Ok(Self::PRIMARY);
        }
        match text.parse::<u32>() {
            Ok(number) if number >= 1 => Ok(Self::Number(number)),
            _ => Err(format!(
                "“{text}” is not a display: write \"current\", \"primary\" or a number from 1"
            )),
        }
    }

    /// The notation [`DisplayChoice::parse`] reads.
    pub fn to_notation(self) -> String {
        match self {
            Self::Current => "current".into(),
            Self::PRIMARY => "primary".into(),
            Self::Number(number) => number.to_string(),
        }
    }

    /// How settings and search describe it.
    pub fn describe(self) -> String {
        match self {
            Self::Current => "Current Display".into(),
            Self::PRIMARY => "Primary Display".into(),
            Self::Number(number) => format!("Display {number}"),
        }
    }
}

/// Where a command or slot puts a window on its display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Placement {
    /// A built-in layout, such as the left half.
    Layout(Layout),
    /// A region of the user's own.
    Region(Region),
}

impl Default for Placement {
    fn default() -> Self {
        Self::Region(Region::default())
    }
}

/// A window command of the user's own.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomCommand {
    /// Stable identifier, unique among the commands.
    pub id: String,
    /// What it is called in search.
    pub name: String,
    /// Where the window goes.
    pub placement: Placement,
    /// On which display.
    pub display: DisplayChoice,
    /// The gap around the window instead of the one from Settings.
    pub gap: Option<u32>,
}

/// What a slot of a layout opens and finds a window of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SlotTarget {
    /// An application, by the ID the launcher knows it by (a bundle ID, a desktop file ID,
    /// a Start menu entry) or by its name.
    App(String),
    /// A file or folder, as written: `~` is the home folder.
    File(String),
    /// A URL.
    Url(String),
}

impl SlotTarget {
    /// The kind, as the file and settings name it.
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::App(_) => "app",
            Self::File(_) => "file",
            Self::Url(_) => "url",
        }
    }

    /// What it names.
    pub fn value(&self) -> &str {
        match self {
            Self::App(value) | Self::File(value) | Self::Url(value) => value,
        }
    }
}

/// One window of a layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    /// What the window shows.
    pub target: SlotTarget,
    /// A part of the window's title that picks the window among the target's.
    pub title: Option<String>,
    /// Where the window goes.
    pub placement: Placement,
    /// On which display.
    pub display: DisplayChoice,
}

/// A multi-app layout.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowLayout {
    /// Stable identifier, unique among the layouts.
    pub id: String,
    /// What it is called in search.
    pub name: String,
    /// Its windows, the first one ending up in front.
    pub slots: Vec<Slot>,
}

/// An entry of the file.
#[derive(Debug, Clone, PartialEq)]
pub enum WindowEntry {
    /// A custom command.
    Command(CustomCommand),
    /// A layout.
    Layout(WindowLayout),
}

/// A command as the settings page edits it: every value in the file's notation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "WindowCommandFields")]
pub struct CommandFields {
    /// The command's identifier; empty for a new one.
    #[serde(default)]
    pub id: String,
    /// Name; must not be blank.
    pub name: String,
    /// `current`, `primary` or a display number.
    pub display: String,
    /// A built-in layout's name, or empty for the region.
    #[serde(default)]
    pub position: String,
    /// The region's left edge, top edge, width and height, when `position` is empty.
    #[serde(default)]
    pub region: RegionFields,
    /// The gap in units, or `None` for the one from Settings.
    pub gap: Option<u32>,
}

/// A region as the settings page edits it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "WindowRegionFields")]
pub struct RegionFields {
    /// Left edge: `60%`, `0.6`, `640px`.
    pub x: String,
    /// Top edge.
    pub y: String,
    /// Width.
    pub width: String,
    /// Height.
    pub height: String,
}

impl Default for RegionFields {
    fn default() -> Self {
        Self::from(&Region::default())
    }
}

impl From<&Region> for RegionFields {
    fn from(region: &Region) -> Self {
        Self {
            x: region.x.to_notation(),
            y: region.y.to_notation(),
            width: region.width.to_notation(),
            height: region.height.to_notation(),
        }
    }
}

/// A slot as the settings page edits it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "WindowSlotFields")]
pub struct SlotFields {
    /// `app`, `file` or `url`.
    pub kind: String,
    /// The application, file or URL.
    pub target: String,
    /// A part of the window's title; empty for any window.
    #[serde(default)]
    pub title: String,
    /// `current`, `primary` or a display number.
    pub display: String,
    /// A built-in layout's name, or empty for the region.
    #[serde(default)]
    pub position: String,
    /// The region, when `position` is empty.
    #[serde(default)]
    pub region: RegionFields,
}

/// A layout as the settings page edits it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "WindowLayoutFields")]
pub struct LayoutFields {
    /// The layout's identifier; empty for a new one.
    #[serde(default)]
    pub id: String,
    /// Name; must not be blank.
    pub name: String,
    /// Its windows.
    pub slots: Vec<SlotFields>,
}

fn placement_fields(placement: &Placement) -> (String, RegionFields) {
    match placement {
        Placement::Layout(layout) => (
            super::super::layout_name(*layout)
                .unwrap_or_default()
                .into(),
            RegionFields::default(),
        ),
        Placement::Region(region) => (String::new(), RegionFields::from(region)),
    }
}

impl From<&CustomCommand> for CommandFields {
    fn from(command: &CustomCommand) -> Self {
        let (position, region) = placement_fields(&command.placement);
        Self {
            id: command.id.clone(),
            name: command.name.clone(),
            display: command.display.to_notation(),
            position,
            region,
            gap: command.gap,
        }
    }
}

impl From<&Slot> for SlotFields {
    fn from(slot: &Slot) -> Self {
        let (position, region) = placement_fields(&slot.placement);
        Self {
            kind: slot.target.kind().into(),
            target: slot.target.value().into(),
            title: slot.title.clone().unwrap_or_default(),
            display: slot.display.to_notation(),
            position,
            region,
        }
    }
}

impl From<&WindowLayout> for LayoutFields {
    fn from(layout: &WindowLayout) -> Self {
        Self {
            id: layout.id.clone(),
            name: layout.name.clone(),
            slots: layout.slots.iter().map(SlotFields::from).collect(),
        }
    }
}

/// Something wrong in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "WindowLayoutsProblem")]
pub struct Problem {
    /// `commands` or `layouts`; empty for the file as a whole.
    pub list: String,
    /// The entry's name, or its place in the list.
    pub entry: String,
    /// What is wrong.
    pub message: String,
}

impl Problem {
    pub(crate) fn file(message: impl Into<String>) -> Self {
        Self {
            list: String::new(),
            entry: String::new(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.entry.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.entry, self.message)
        }
    }
}

/// Why a change to the file was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// A value is not allowed; what is wrong, for the user.
    Field(String),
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
            Self::Field(message) => f.write_str(message),
            Self::List(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for EditError {}

/// The parsed file, ready to read and edit.
#[derive(Debug, Clone)]
pub struct WindowLayoutsFile {
    list: ListDocument,
    entries: Vec<WindowEntry>,
    problems: Vec<Problem>,
}

impl Default for WindowLayoutsFile {
    fn default() -> Self {
        Self::from_list(ListDocument::new(COMMANDS, FALLBACK_COMMAND, HEADER))
    }
}

impl ConfigDocument for WindowLayoutsFile {
    type Entry = WindowEntry;

    fn parse(text: &str) -> Result<Self, String> {
        Self::parse(text)
    }

    fn to_text(&self) -> String {
        self.to_text()
    }

    fn entries(&self) -> &[WindowEntry] {
        &self.entries
    }

    fn warnings(&self) -> Vec<String> {
        self.problems.iter().map(ToString::to_string).collect()
    }
}

impl WindowLayoutsFile {
    /// Parses the file's text.
    ///
    /// # Errors
    ///
    /// Fails when the text is not valid TOML; the message says where.
    pub fn parse(text: &str) -> Result<Self, String> {
        ListDocument::parse(COMMANDS, FALLBACK_COMMAND, text).map(Self::from_list)
    }

    fn from_list(list: ListDocument) -> Self {
        let mut file = Self {
            list,
            entries: Vec::new(),
            problems: Vec::new(),
        };
        file.read();
        file
    }

    /// The text to write back.
    pub fn to_text(&self) -> String {
        self.list.to_text()
    }

    /// What is wrong in the file.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// The commands that could be read, in the order of the file.
    pub fn commands(&self) -> impl Iterator<Item = &CustomCommand> {
        self.entries.iter().filter_map(|entry| match entry {
            WindowEntry::Command(command) => Some(command),
            WindowEntry::Layout(_) => None,
        })
    }

    /// The layouts that could be read, in the order of the file.
    pub fn layouts(&self) -> impl Iterator<Item = &WindowLayout> {
        self.entries.iter().filter_map(|entry| match entry {
            WindowEntry::Layout(layout) => Some(layout),
            WindowEntry::Command(_) => None,
        })
    }

    fn commands_list(&mut self) -> &mut ListDocument {
        self.list.select(COMMANDS, FALLBACK_COMMAND)
    }

    fn layouts_list(&mut self) -> &mut ListDocument {
        self.list.select(LAYOUTS, FALLBACK_LAYOUT)
    }

    /// Adds a command, or changes the one `fields.id` names, keeping comments and keys the
    /// fields do not cover. Returns the saved command.
    ///
    /// # Errors
    ///
    /// Refuses a blank name, invalid lengths, an unknown position or display, a gap above
    /// [`MAX_GAP`], and an unknown `id`.
    pub fn save_command(&mut self, fields: &CommandFields) -> Result<CustomCommand, EditError> {
        let command = check_command(fields)?;
        let id = if fields.id.trim().is_empty() {
            let mut table = Table::new();
            write_command(&mut table, &command);
            self.commands_list().push(&command.name, table)?
        } else {
            let id = fields.id.trim();
            write_command(self.commands_list().table_mut(id)?, &command);
            id.to_owned()
        };
        self.read();
        self.commands()
            .find(|command| command.id == id)
            .cloned()
            .ok_or(EditError::List(ListError::NotFound(id)))
    }

    /// Adds a layout, or changes the one `fields.id` names. Returns the saved layout.
    ///
    /// # Errors
    ///
    /// Refuses a blank name, no slots or more than [`MAX_SLOTS`], a slot without a target or
    /// with invalid values, and an unknown `id`.
    pub fn save_layout(&mut self, fields: &LayoutFields) -> Result<WindowLayout, EditError> {
        let layout = check_layout(fields)?;
        let id = if fields.id.trim().is_empty() {
            let mut table = Table::new();
            write_layout(&mut table, &layout);
            self.layouts_list().push(&layout.name, table)?
        } else {
            let id = fields.id.trim();
            write_layout(self.layouts_list().table_mut(id)?, &layout);
            id.to_owned()
        };
        self.read();
        self.layouts()
            .find(|layout| layout.id == id)
            .cloned()
            .ok_or(EditError::List(ListError::NotFound(id)))
    }

    /// Deletes command `id`.
    ///
    /// # Errors
    ///
    /// Fails for an unknown `id`.
    pub fn remove_command(&mut self, id: &str) -> Result<(), EditError> {
        self.commands_list().remove(id)?;
        self.read();
        Ok(())
    }

    /// Deletes layout `id`.
    ///
    /// # Errors
    ///
    /// Fails for an unknown `id`.
    pub fn remove_layout(&mut self, id: &str) -> Result<(), EditError> {
        self.layouts_list().remove(id)?;
        self.read();
        Ok(())
    }

    fn read(&mut self) {
        self.problems.clear();
        self.entries.clear();
        for (key, fallback) in [(COMMANDS, FALLBACK_COMMAND), (LAYOUTS, FALLBACK_LAYOUT)] {
            let list = self.list.select(key, fallback);
            let Ok(entries) = list.entries() else {
                self.problems.push(Problem::file(format!(
                    "`{key}` must be a list of [[{key}]] tables"
                )));
                continue;
            };
            let mut read = Vec::new();
            let mut problems = Vec::new();
            for (index, (id, table)) in entries.into_iter().enumerate() {
                let name = string(table, "name")
                    .map(str::trim)
                    .filter(|name| !name.is_empty());
                let entry = name.map_or_else(
                    || format!("{} {}", singular(key), index + 1),
                    |name| format!("“{name}”"),
                );
                let result = match (id, name) {
                    (None, _) => Err(format!("its `id` is used by an earlier {}", singular(key))),
                    (Some(_), None) => Err("needs a `name`".to_owned()),
                    (Some(id), Some(name)) if key == COMMANDS => {
                        read_command(table).map(|(placement, display, gap)| {
                            WindowEntry::Command(CustomCommand {
                                id,
                                name: name.to_owned(),
                                placement,
                                display,
                                gap,
                            })
                        })
                    }
                    (Some(id), Some(name)) => read_slots(table).map(|slots| {
                        WindowEntry::Layout(WindowLayout {
                            id,
                            name: name.to_owned(),
                            slots,
                        })
                    }),
                };
                match result {
                    Ok(entry) => read.push(entry),
                    Err(message) => problems.push(Problem {
                        list: key.into(),
                        entry,
                        message,
                    }),
                }
            }
            self.entries.extend(read);
            self.problems.extend(problems);
        }
        self.list.select(COMMANDS, FALLBACK_COMMAND);
    }
}

fn singular(key: &str) -> &'static str {
    if key == COMMANDS { "command" } else { "layout" }
}

/// A value of a length key: a string in the notation of [`Length::parse`], an integer
/// (units) or a float (a share).
fn length(table: &Table, key: &str, default: Length) -> Result<Length, String> {
    let Some(item) = table.get(key) else {
        return Ok(default);
    };
    let invalid = || format!("`{key}` must be a length such as \"60%\", 0.6 or 640");
    match item.as_value() {
        Some(Value::String(text)) => {
            Length::parse(text.value()).map_err(|error| format!("`{key}`: {error}"))
        }
        Some(Value::Integer(units)) => i32::try_from(*units.value())
            .ok()
            .filter(|units| *units >= 0)
            .map(Length::Pixels)
            .ok_or_else(invalid),
        Some(Value::Float(share)) => Length::fraction(*share.value()).ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

/// The placement of a command or slot: `position`, or the region keys.
fn read_placement(table: &Table) -> Result<Placement, String> {
    if let Some(position) = string(table, "position")
        .map(str::trim)
        .filter(|position| !position.is_empty())
    {
        return super::super::layout_by_name(position)
            .map(Placement::Layout)
            .ok_or_else(|| {
                format!("“{position}” is not a built-in position such as \"left-half\"")
            });
    }
    let defaults = Region::default();
    Ok(Placement::Region(Region {
        x: length(table, "x", defaults.x)?,
        y: length(table, "y", defaults.y)?,
        width: length(table, "width", defaults.width)?,
        height: length(table, "height", defaults.height)?,
    }))
}

fn read_display(table: &Table, default: DisplayChoice) -> Result<DisplayChoice, String> {
    match table.get("display").and_then(TomlItem::as_value) {
        None => Ok(default),
        Some(Value::String(text)) => {
            DisplayChoice::parse(text.value()).map_err(|error| format!("`display`: {error}"))
        }
        Some(Value::Integer(number)) => u32::try_from(*number.value())
            .ok()
            .filter(|number| *number >= 1)
            .map(DisplayChoice::Number)
            .ok_or_else(|| "`display` must be \"current\", \"primary\" or a number from 1".into()),
        Some(_) => Err("`display` must be \"current\", \"primary\" or a number from 1".into()),
    }
}

fn read_command(table: &Table) -> Result<(Placement, DisplayChoice, Option<u32>), String> {
    let placement = read_placement(table)?;
    let display = read_display(table, DisplayChoice::Current)?;
    let gap = match table.get("gap").and_then(TomlItem::as_integer) {
        None if table.contains_key("gap") => return Err("`gap` must be a whole number".into()),
        None => None,
        Some(gap) => Some(
            u32::try_from(gap)
                .ok()
                .filter(|gap| *gap <= MAX_GAP)
                .ok_or_else(|| format!("`gap` must be from 0 to {MAX_GAP}"))?,
        ),
    };
    Ok((placement, display, gap))
}

fn read_slots(table: &Table) -> Result<Vec<Slot>, String> {
    let Some(item) = table.get(SLOTS) else {
        return Err("has no [[layouts.slots]]".into());
    };
    let Some(slots) = item.as_array_of_tables() else {
        return Err("`slots` must be a list of [[layouts.slots]] tables".into());
    };
    if slots.is_empty() {
        return Err("has no [[layouts.slots]]".into());
    }
    if slots.len() > MAX_SLOTS {
        return Err(format!("has more than {MAX_SLOTS} slots"));
    }
    slots
        .iter()
        .enumerate()
        .map(|(index, slot)| {
            read_slot(slot).map_err(|error| format!("slot {}: {error}", index + 1))
        })
        .collect()
}

fn read_slot(table: &Table) -> Result<Slot, String> {
    let value = |key: &str| {
        string(table, key)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
    };
    let targets: Vec<SlotTarget> = [
        value("app").map(SlotTarget::App),
        value("file").map(SlotTarget::File),
        value("url").map(SlotTarget::Url),
    ]
    .into_iter()
    .flatten()
    .collect();
    let target = match <[SlotTarget; 1]>::try_from(targets) {
        Ok([target]) => target,
        Err(targets) if targets.is_empty() => {
            return Err("needs an `app`, a `file` or a `url`".into());
        }
        Err(_) => return Err("names more than one of `app`, `file` and `url`".into()),
    };
    Ok(Slot {
        target,
        title: value("title"),
        placement: read_placement(table)?,
        display: read_display(table, DisplayChoice::PRIMARY)?,
    })
}

fn check_placement(position: &str, region: &RegionFields) -> Result<Placement, EditError> {
    let position = position.trim();
    if !position.is_empty() {
        return super::super::layout_by_name(position)
            .map(Placement::Layout)
            .ok_or_else(|| EditError::Field(format!("“{position}” is not a built-in position")));
    }
    let parse = |label: &str, text: &str| {
        Length::parse(text).map_err(|error| EditError::Field(format!("{label}: {error}")))
    };
    Ok(Placement::Region(Region {
        x: parse("Left", &region.x)?,
        y: parse("Top", &region.y)?,
        width: parse("Width", &region.width)?,
        height: parse("Height", &region.height)?,
    }))
}

fn check_display(text: &str) -> Result<DisplayChoice, EditError> {
    DisplayChoice::parse(text).map_err(EditError::Field)
}

fn check_name(name: &str, what: &str) -> Result<String, EditError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(EditError::Field(format!("Give the {what} a name")));
    }
    if name.contains(['\n', '\r']) {
        return Err(EditError::Field("A name must fit on one line".into()));
    }
    Ok(name.to_owned())
}

/// Checks the fields of a command and reads them.
///
/// # Errors
///
/// What is wrong, for the user.
pub fn check_command(fields: &CommandFields) -> Result<CustomCommand, EditError> {
    if fields.gap.is_some_and(|gap| gap > MAX_GAP) {
        return Err(EditError::Field(format!(
            "The gap must be from 0 to {MAX_GAP}"
        )));
    }
    Ok(CustomCommand {
        id: fields.id.trim().to_owned(),
        name: check_name(&fields.name, "command")?,
        placement: check_placement(&fields.position, &fields.region)?,
        display: check_display(&fields.display)?,
        gap: fields.gap,
    })
}

/// Checks the fields of a layout and reads them.
///
/// # Errors
///
/// What is wrong, for the user.
pub fn check_layout(fields: &LayoutFields) -> Result<WindowLayout, EditError> {
    let name = check_name(&fields.name, "layout")?;
    if fields.slots.is_empty() {
        return Err(EditError::Field("Add at least one window".into()));
    }
    if fields.slots.len() > MAX_SLOTS {
        return Err(EditError::Field(format!(
            "A layout has at most {MAX_SLOTS} windows"
        )));
    }
    let slots = fields
        .slots
        .iter()
        .enumerate()
        .map(|(index, slot)| {
            check_slot(slot)
                .map_err(|error| EditError::Field(format!("Window {}: {error}", index + 1)))
        })
        .collect::<Result<_, _>>()?;
    Ok(WindowLayout {
        id: fields.id.trim().to_owned(),
        name,
        slots,
    })
}

fn check_slot(fields: &SlotFields) -> Result<Slot, EditError> {
    let value = fields.target.trim().to_owned();
    if value.is_empty() || value.contains(['\n', '\r']) {
        return Err(EditError::Field(match fields.kind.as_str() {
            "file" => "Choose a file or folder".into(),
            "url" => "Enter a URL".into(),
            _ => "Choose an application".into(),
        }));
    }
    let target = match fields.kind.as_str() {
        "app" => SlotTarget::App(value),
        "file" => SlotTarget::File(value),
        "url" => {
            if !value.contains(':') {
                return Err(EditError::Field(
                    "Enter a whole URL, such as https://example.com".into(),
                ));
            }
            SlotTarget::Url(value)
        }
        other => {
            return Err(EditError::Field(format!(
                "“{other}” is not a kind of window"
            )));
        }
    };
    let title = fields.title.trim();
    Ok(Slot {
        target,
        title: (!title.is_empty()).then(|| title.to_owned()),
        placement: check_placement(&fields.position, &fields.region)?,
        display: check_display(&fields.display)?,
    })
}

/// Writes the placement keys, removing those of the other kind of placement.
fn write_placement(table: &mut Table, placement: &Placement) {
    match placement {
        Placement::Layout(layout) => {
            for key in ["x", "y", "width", "height"] {
                table.remove(key);
            }
            list::set(
                table,
                "position",
                super::super::layout_name(*layout).unwrap_or_default(),
            );
        }
        Placement::Region(region) => {
            table.remove("position");
            list::set(table, "x", region.x.to_notation());
            list::set(table, "y", region.y.to_notation());
            list::set(table, "width", region.width.to_notation());
            list::set(table, "height", region.height.to_notation());
        }
    }
}

/// Writes `display`, leaving the key out when it is `default` and was not written before.
fn write_display(table: &mut Table, display: DisplayChoice, default: Option<DisplayChoice>) {
    if Some(display) == default && table.get("display").is_none() {
        return;
    }
    match display {
        DisplayChoice::Number(number) if display != DisplayChoice::PRIMARY => {
            list::set(table, "display", i64::from(number));
        }
        _ => list::set(table, "display", display.to_notation()),
    }
}

fn write_command(table: &mut Table, command: &CustomCommand) {
    list::set(table, "name", command.name.as_str());
    write_placement(table, &command.placement);
    write_display(table, command.display, Some(DisplayChoice::Current));
    match command.gap {
        Some(gap) => list::set(table, "gap", i64::from(gap)),
        None => {
            table.remove("gap");
        }
    }
}

fn write_layout(table: &mut Table, layout: &WindowLayout) {
    list::set(table, "name", layout.name.as_str());
    // Slots are rewritten whole: their number and order change in the editor.
    let mut slots = ArrayOfTables::new();
    for slot in &layout.slots {
        let mut entry = Table::new();
        list::set(&mut entry, slot.target.kind(), slot.target.value());
        if let Some(title) = &slot.title {
            list::set(&mut entry, "title", title.as_str());
        }
        write_display(&mut entry, slot.display, None);
        write_placement(&mut entry, &slot.placement);
        slots.push(entry);
    }
    table.insert(SLOTS, TomlItem::ArrayOfTables(slots));
}
