//! Forms: views that collect input, such as "Create Snippet".
//!
//! A [`FormView`] lists [`FormField`]s top to bottom. The bar keeps what the user enters; when
//! an action of the form runs, the values travel with it as [`FormValues`], keyed by field
//! ID. The command either accepts them or rejects them with [`FormErrors`], which the bar
//! shows next to the fields while the form stays open.
//!
//! Besides text, checkboxes, dropdowns and hotkeys, a form can ask for a date (with or
//! without a time), several tags from a list of options, or files and folders the user picks
//! with the system's dialog.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ui::{ActionSpec, DropdownOption};

/// A screen of input fields.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct FormView {
    /// Text above the fields saying what the form is for.
    pub description: Option<String>,
    /// The fields, top to bottom. IDs of input fields must be unique within the form.
    pub fields: Vec<FormField>,
    /// Actions. The first submits the form: it runs on ⌘↵ in any field and on ↵ in a
    /// single-line field, and the bar checks required fields before it runs. The others are
    /// listed in the action panel; they receive the values too, but unchecked.
    pub actions: Vec<ActionSpec>,
    /// Whether more content is on its way; shows the progress indicator.
    pub loading: bool,
}

impl FormView {
    /// A form with these fields and actions.
    pub fn new(fields: Vec<FormField>, actions: Vec<ActionSpec>) -> Self {
        Self {
            fields,
            actions,
            ..Self::default()
        }
    }

    /// Sets the description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// The action that submits the form: the first one.
    pub fn submit_action(&self) -> Option<&ActionSpec> {
        self.actions.first()
    }

    /// The input fields, in order (descriptions and separators left out).
    pub fn inputs(&self) -> impl Iterator<Item = &FormField> {
        self.fields.iter().filter(|field| field.id().is_some())
    }
}

/// One entry of a form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum FormField {
    /// A single line of text.
    TextField(TextField),
    /// A single line of text that is masked while typing.
    PasswordField(TextField),
    /// Several lines of text; ↵ starts a new line.
    TextArea(TextArea),
    /// An on/off choice.
    Checkbox(Checkbox),
    /// One of a fixed list of options.
    Dropdown(Dropdown),
    /// A key chord, recorded by pressing it. Its value is the chord's text (see
    /// [`Hotkey`](crate::Hotkey)), or empty.
    HotkeyField(HotkeyField),
    /// A date, or a date and time. Its value is `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM` in local
    /// time, or empty.
    DatePicker(DatePicker),
    /// Any number of tags from a list of options. Its value is a list of option values.
    TagPicker(TagPicker),
    /// Files or folders, picked with the system's dialog. Its value is a list of absolute
    /// paths.
    FilePicker(FilePicker),
    /// Read-only text between the fields, such as a hint about the fields below.
    Description {
        /// Label in the label column, if any.
        title: Option<String>,
        /// The text.
        text: String,
    },
    /// A thin line between groups of fields.
    Separator,
}

impl FormField {
    /// The field's ID; `None` for descriptions and separators, which take no input.
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::TextField(field) | Self::PasswordField(field) => Some(&field.id),
            Self::TextArea(field) => Some(&field.id),
            Self::Checkbox(field) => Some(&field.id),
            Self::Dropdown(field) => Some(&field.id),
            Self::HotkeyField(field) => Some(&field.id),
            Self::DatePicker(field) => Some(&field.id),
            Self::TagPicker(field) => Some(&field.id),
            Self::FilePicker(field) => Some(&field.id),
            Self::Description { .. } | Self::Separator => None,
        }
    }

    /// The field's label; empty for descriptions and separators.
    pub fn title(&self) -> &str {
        match self {
            Self::TextField(field) | Self::PasswordField(field) => &field.title,
            Self::TextArea(field) => &field.title,
            Self::Checkbox(field) => &field.title,
            Self::Dropdown(field) => &field.title,
            Self::HotkeyField(field) => &field.title,
            Self::DatePicker(field) => &field.title,
            Self::TagPicker(field) => &field.title,
            Self::FilePicker(field) => &field.title,
            Self::Description { .. } | Self::Separator => "",
        }
    }

    /// Whether the form can only be submitted once the field has a value.
    pub fn is_required(&self) -> bool {
        match self {
            Self::TextField(field) | Self::PasswordField(field) => field.required,
            Self::TextArea(field) => field.required,
            Self::Dropdown(field) => field.required,
            Self::HotkeyField(field) => field.required,
            Self::DatePicker(field) => field.required,
            Self::TagPicker(field) => field.required,
            Self::FilePicker(field) => field.required,
            Self::Checkbox(_) | Self::Description { .. } | Self::Separator => false,
        }
    }

    /// The value the field starts with; `None` for fields that take no input. An empty
    /// dropdown starts with the empty text.
    pub fn default_value(&self) -> Option<FormValue> {
        match self {
            Self::TextField(field) | Self::PasswordField(field) => {
                Some(FormValue::Text(field.default_value.clone()))
            }
            Self::TextArea(field) => Some(FormValue::Text(field.default_value.clone())),
            Self::Checkbox(field) => Some(FormValue::Bool(field.default_value)),
            Self::Dropdown(field) => Some(FormValue::Text(field.initial_value().to_owned())),
            Self::HotkeyField(field) => Some(FormValue::Text(field.default_value.clone())),
            Self::DatePicker(field) => Some(FormValue::Text(field.default_value.clone())),
            Self::TagPicker(field) => Some(FormValue::List(field.default_value.clone())),
            Self::FilePicker(field) => Some(FormValue::List(field.default_value.clone())),
            Self::Description { .. } | Self::Separator => None,
        }
    }
}

impl From<TextArea> for FormField {
    fn from(field: TextArea) -> Self {
        Self::TextArea(field)
    }
}

impl From<Checkbox> for FormField {
    fn from(field: Checkbox) -> Self {
        Self::Checkbox(field)
    }
}

impl From<Dropdown> for FormField {
    fn from(field: Dropdown) -> Self {
        Self::Dropdown(field)
    }
}

impl From<HotkeyField> for FormField {
    fn from(field: HotkeyField) -> Self {
        Self::HotkeyField(field)
    }
}

impl From<DatePicker> for FormField {
    fn from(field: DatePicker) -> Self {
        Self::DatePicker(field)
    }
}

impl From<TagPicker> for FormField {
    fn from(field: TagPicker) -> Self {
        Self::TagPicker(field)
    }
}

impl From<FilePicker> for FormField {
    fn from(field: FilePicker) -> Self {
        Self::FilePicker(field)
    }
}

/// A single-line text or password field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TextField {
    /// Identifies the field within its form; values are keyed by it.
    pub id: String,
    /// Label.
    pub title: String,
    /// Shown in the empty field.
    pub placeholder: Option<String>,
    /// A hint shown under the field.
    pub info: Option<String>,
    /// The text the field starts with.
    pub default_value: String,
    /// Whether the form can only be submitted once the field has a value (other than
    /// spaces).
    pub required: bool,
}

impl TextField {
    /// An empty, optional field.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            placeholder: None,
            info: None,
            default_value: String::new(),
            required: false,
        }
    }

    /// Sets the placeholder.
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Sets the hint under the field.
    #[must_use]
    pub fn with_info(mut self, info: impl Into<String>) -> Self {
        self.info = Some(info.into());
        self
    }

    /// Sets the text the field starts with.
    #[must_use]
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.default_value = value.into();
        self
    }

    /// Makes the field required.
    #[must_use]
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// The field as plain text input.
    pub fn text(self) -> FormField {
        FormField::TextField(self)
    }

    /// The field as masked password input.
    pub fn password(self) -> FormField {
        FormField::PasswordField(self)
    }
}

/// A multi-line text field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TextArea {
    /// Identifies the field within its form; values are keyed by it.
    pub id: String,
    /// Label.
    pub title: String,
    /// Shown in the empty field.
    pub placeholder: Option<String>,
    /// A hint shown under the field.
    pub info: Option<String>,
    /// The text the field starts with.
    pub default_value: String,
    /// Whether the form can only be submitted once the field has a value (other than
    /// whitespace).
    pub required: bool,
    /// Use a monospace font, for code and snippets whose spacing matters.
    pub monospace: bool,
}

impl TextArea {
    /// An empty, optional text area in the regular font.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            placeholder: None,
            info: None,
            default_value: String::new(),
            required: false,
            monospace: false,
        }
    }

    /// Sets the placeholder.
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Sets the hint under the field.
    #[must_use]
    pub fn with_info(mut self, info: impl Into<String>) -> Self {
        self.info = Some(info.into());
        self
    }

    /// Sets the text the field starts with.
    #[must_use]
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.default_value = value.into();
        self
    }

    /// Makes the field required.
    #[must_use]
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// Shows the text in a monospace font.
    #[must_use]
    pub fn monospace(mut self) -> Self {
        self.monospace = true;
        self
    }
}

/// An on/off choice with a label of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Checkbox {
    /// Identifies the field within its form; values are keyed by it.
    pub id: String,
    /// Label in the label column, naming a group of checkboxes; may be empty.
    pub title: String,
    /// Text beside the box, which also toggles it.
    pub label: String,
    /// A hint shown under the checkbox.
    pub info: Option<String>,
    /// Whether the box starts checked.
    pub default_value: bool,
}

impl Checkbox {
    /// An unchecked box.
    pub fn new(id: impl Into<String>, title: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            label: label.into(),
            info: None,
            default_value: false,
        }
    }

    /// Sets the hint under the checkbox.
    #[must_use]
    pub fn with_info(mut self, info: impl Into<String>) -> Self {
        self.info = Some(info.into());
        self
    }

    /// Sets whether the box starts checked.
    #[must_use]
    pub fn checked(mut self, checked: bool) -> Self {
        self.default_value = checked;
        self
    }
}

/// A choice of one option, optionally in titled sections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Dropdown {
    /// Identifies the field within its form; values are keyed by it.
    pub id: String,
    /// Label.
    pub title: String,
    /// With a placeholder the dropdown can be left empty (its value is then the empty
    /// text); without one, an option is always chosen.
    pub placeholder: Option<String>,
    /// A hint shown under the field.
    pub info: Option<String>,
    /// Value of the option chosen at first. When absent or unknown: nothing if there is a
    /// placeholder, otherwise the first option.
    pub default_value: Option<String>,
    /// Whether the form can only be submitted once an option is chosen. Only matters with a
    /// placeholder.
    pub required: bool,
    /// The options. Sections without a title are shown without a heading.
    pub sections: Vec<DropdownSection>,
}

impl Dropdown {
    /// A dropdown with these options, in one untitled section; the first is chosen.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        options: Vec<DropdownOption>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            placeholder: None,
            info: None,
            default_value: None,
            required: false,
            sections: vec![DropdownSection {
                title: None,
                options,
            }],
        }
    }

    /// Replaces the options with titled sections.
    #[must_use]
    pub fn with_sections(mut self, sections: Vec<DropdownSection>) -> Self {
        self.sections = sections;
        self
    }

    /// Lets the dropdown start empty, showing `placeholder`.
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Sets the hint under the field.
    #[must_use]
    pub fn with_info(mut self, info: impl Into<String>) -> Self {
        self.info = Some(info.into());
        self
    }

    /// Chooses an option at first, by value.
    #[must_use]
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.default_value = Some(value.into());
        self
    }

    /// Makes choosing an option required.
    #[must_use]
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// Every option, in display order.
    pub fn options(&self) -> impl Iterator<Item = &DropdownOption> {
        self.sections.iter().flat_map(|section| &section.options)
    }

    /// Whether `value` is one of the options.
    pub fn has_option(&self, value: &str) -> bool {
        self.options().any(|option| option.value == value)
    }

    /// The value chosen when the form opens, following the rules of
    /// [`default_value`](Self::default_value).
    pub fn initial_value(&self) -> &str {
        match &self.default_value {
            Some(value) if self.has_option(value) => value,
            _ if self.placeholder.is_some() => "",
            _ => self.options().next().map_or("", |option| &option.value),
        }
    }
}

/// A key chord recorder: the user focuses it and presses the chord, Backspace clears it.
///
/// The value is the chord's canonical text, such as `Ctrl+Alt+T` (see
/// [`Hotkey`](crate::Hotkey)), or empty. The host checks that a submitted value parses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct HotkeyField {
    /// Identifies the field within its form; values are keyed by it.
    pub id: String,
    /// Label.
    pub title: String,
    /// Shown while the field is empty, such as "Press a key combination".
    pub placeholder: Option<String>,
    /// A hint shown under the field.
    pub info: Option<String>,
    /// The chord the field starts with; empty for none.
    pub default_value: String,
    /// Whether the form can only be submitted once a chord is recorded.
    pub required: bool,
}

impl HotkeyField {
    /// An empty, optional recorder.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            placeholder: None,
            info: None,
            default_value: String::new(),
            required: false,
        }
    }

    /// Sets the placeholder.
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Sets the hint under the field.
    #[must_use]
    pub fn with_info(mut self, info: impl Into<String>) -> Self {
        self.info = Some(info.into());
        self
    }

    /// Sets the chord the field starts with.
    #[must_use]
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.default_value = value.into();
        self
    }

    /// Makes the field required.
    #[must_use]
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

/// Whether a [`DatePicker`] asks for a time too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum DateKind {
    /// A day: `YYYY-MM-DD`.
    #[default]
    Date,
    /// A day and a time of day: `YYYY-MM-DDTHH:MM`.
    DateTime,
}

/// A date field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DatePicker {
    /// Identifies the field within its form; values are keyed by it.
    pub id: String,
    /// Label.
    pub title: String,
    /// A hint shown under the field.
    pub info: Option<String>,
    /// A date alone, or with a time.
    pub kind: DateKind,
    /// The value the field starts with, in the format of its kind; empty for none.
    pub default_value: String,
    /// Whether the form can only be submitted once a date is chosen.
    pub required: bool,
}

impl DatePicker {
    /// An empty, optional date field.
    pub fn new(id: impl Into<String>, title: impl Into<String>, kind: DateKind) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            info: None,
            kind,
            default_value: String::new(),
            required: false,
        }
    }

    /// Sets the value the field starts with.
    #[must_use]
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.default_value = value.into();
        self
    }

    /// Sets the hint under the field.
    #[must_use]
    pub fn with_info(mut self, info: impl Into<String>) -> Self {
        self.info = Some(info.into());
        self
    }

    /// Makes the field required.
    #[must_use]
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

/// A field for several tags, each one of the options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TagPicker {
    /// Identifies the field within its form; values are keyed by it.
    pub id: String,
    /// Label.
    pub title: String,
    /// Shown while no tag is chosen.
    pub placeholder: Option<String>,
    /// A hint shown under the field.
    pub info: Option<String>,
    /// The tags that can be chosen.
    pub options: Vec<DropdownOption>,
    /// Values of the tags chosen at first; unknown ones are left out.
    pub default_value: Vec<String>,
    /// Whether the form can only be submitted once a tag is chosen.
    pub required: bool,
}

impl TagPicker {
    /// A tag field with these options and none chosen.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        options: Vec<DropdownOption>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            placeholder: None,
            info: None,
            options,
            default_value: Vec::new(),
            required: false,
        }
    }

    /// Chooses tags at first, by value.
    #[must_use]
    pub fn with_value(mut self, values: Vec<String>) -> Self {
        self.default_value = values;
        self
    }

    /// Sets the placeholder.
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Whether `value` is one of the options.
    pub fn has_option(&self, value: &str) -> bool {
        self.options.iter().any(|option| option.value == value)
    }
}

/// A field for files or folders, picked with the system's dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct FilePicker {
    /// Identifies the field within its form; values are keyed by it.
    pub id: String,
    /// Label.
    pub title: String,
    /// A hint shown under the field.
    pub info: Option<String>,
    /// Whether several can be picked.
    pub multiple: bool,
    /// Pick folders instead of files.
    pub directories: bool,
    /// The paths the field starts with.
    pub default_value: Vec<String>,
    /// Whether the form can only be submitted once something is picked.
    pub required: bool,
}

impl FilePicker {
    /// A field for one file, empty.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            info: None,
            multiple: false,
            directories: false,
            default_value: Vec::new(),
            required: false,
        }
    }

    /// Lets the user pick several.
    #[must_use]
    pub fn multiple(mut self) -> Self {
        self.multiple = true;
        self
    }

    /// Picks folders instead of files.
    #[must_use]
    pub fn directories(mut self) -> Self {
        self.directories = true;
        self
    }

    /// Sets the paths the field starts with.
    #[must_use]
    pub fn with_value(mut self, paths: Vec<String>) -> Self {
        self.default_value = paths;
        self
    }

    /// Sets the hint under the field.
    #[must_use]
    pub fn with_info(mut self, info: impl Into<String>) -> Self {
        self.info = Some(info.into());
        self
    }

    /// Makes the field required.
    #[must_use]
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

/// A group of dropdown options.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DropdownSection {
    /// Heading.
    pub title: Option<String>,
    /// The options.
    pub options: Vec<DropdownOption>,
}

/// The value of one field: text for text fields, text areas, dropdowns (the chosen option's
/// value), hotkeys and dates, a boolean for checkboxes, a list for tags and files.
///
/// Serialised as a plain JSON string, boolean or array of strings, so values read naturally
/// on both sides.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum FormValue {
    /// Text.
    Text(String),
    /// On or off.
    Bool(bool),
    /// Several texts: tags or paths.
    List(Vec<String>),
}

impl FormValue {
    /// The text, if this is a text value.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Bool(_) | Self::List(_) => None,
        }
    }

    /// The boolean, if this is a boolean value.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            Self::Text(_) | Self::List(_) => None,
        }
    }

    /// The texts, if this is a list.
    pub fn as_list(&self) -> Option<&[String]> {
        match self {
            Self::List(list) => Some(list),
            Self::Text(_) | Self::Bool(_) => None,
        }
    }
}

impl From<String> for FormValue {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<&str> for FormValue {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<bool> for FormValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<Vec<String>> for FormValue {
    fn from(list: Vec<String>) -> Self {
        Self::List(list)
    }
}

/// The values of a form's fields, by field ID.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "specta", specta(transparent))]
pub struct FormValues(BTreeMap<String, FormValue>);

impl FormValues {
    /// No values.
    pub fn new() -> Self {
        Self::default()
    }

    /// The value of a field.
    pub fn get(&self, id: &str) -> Option<&FormValue> {
        self.0.get(id)
    }

    /// The text of a text field, text area or dropdown.
    pub fn text(&self, id: &str) -> Option<&str> {
        self.get(id).and_then(FormValue::as_text)
    }

    /// Whether a checkbox is checked.
    pub fn bool(&self, id: &str) -> Option<bool> {
        self.get(id).and_then(FormValue::as_bool)
    }

    /// The tags or paths of a tag or file picker.
    pub fn list(&self, id: &str) -> Option<&[String]> {
        self.get(id).and_then(FormValue::as_list)
    }

    /// Sets the value of a field, returning the previous one.
    pub fn insert(
        &mut self,
        id: impl Into<String>,
        value: impl Into<FormValue>,
    ) -> Option<FormValue> {
        self.0.insert(id.into(), value.into())
    }

    /// Sets the value of a field.
    #[must_use]
    pub fn with(mut self, id: impl Into<String>, value: impl Into<FormValue>) -> Self {
        self.insert(id, value);
        self
    }

    /// Every value, ordered by field ID.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &FormValue)> {
        self.0.iter().map(|(id, value)| (id.as_str(), value))
    }

    /// Number of values.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are no values.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<K: Into<String>, V: Into<FormValue>> FromIterator<(K, V)> for FormValues {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        Self(
            iter.into_iter()
                .map(|(id, value)| (id.into(), value.into()))
                .collect(),
        )
    }
}

/// Why a form's values were not accepted. The bar shows each message under its field and
/// keeps the form open with the user's values.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct FormErrors {
    /// A message about the form as a whole, such as "Could not save the snippet".
    pub message: Option<String>,
    /// Messages for single fields, in form order.
    pub fields: Vec<FieldError>,
}

impl FormErrors {
    /// No errors yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the message about the whole form.
    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Adds a message for a field.
    #[must_use]
    pub fn with_field(mut self, field: impl Into<String>, message: impl Into<String>) -> Self {
        self.push(field, message);
        self
    }

    /// Adds a message for a field.
    pub fn push(&mut self, field: impl Into<String>, message: impl Into<String>) {
        self.fields.push(FieldError {
            field: field.into(),
            message: message.into(),
        });
    }

    /// The message for a field, if it has one.
    pub fn field(&self, id: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|error| error.field == id)
            .map(|error| error.message.as_str())
    }

    /// Whether there is nothing to complain about.
    pub fn is_empty(&self) -> bool {
        self.message.is_none() && self.fields.is_empty()
    }
}

/// What is wrong with one field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct FieldError {
    /// The field's ID.
    pub field: String,
    /// What is wrong, for the user, such as "Keywords can't contain spaces".
    pub message: String,
}
