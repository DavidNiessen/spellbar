//! Building blocks shared by search results and views: icons, accessories, actions and
//! command arguments.

use serde::{Deserialize, Serialize};

/// How to draw an item's icon. The UI resolves each variant to an image.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum Icon {
    /// No icon; the UI shows the default for the item's kind.
    #[default]
    None,
    /// An application icon, loaded on demand through the applications provider by app ID.
    App {
        /// The platform app ID (`spellbar_platform::apps::AppId`).
        app_id: String,
    },
    /// A named glyph from Spellbar's icon set, such as `"calculator"`.
    Glyph {
        /// Glyph name.
        name: String,
    },
    /// An emoji or other short text. A string, not a `char`: many emoji are several code
    /// points.
    Emoji {
        /// The emoji.
        emoji: String,
    },
    /// The favicon of a URL.
    Url {
        /// The URL.
        url: String,
    },
    /// The file manager icon of a path.
    File {
        /// The path.
        path: String,
    },
    /// An image file on this computer (PNG everywhere, SVG on Linux), drawn at icon size.
    /// Never a URL: icons do not make network requests.
    Image {
        /// Absolute path of the image.
        path: String,
    },
    /// A swatch of a color.
    Color {
        /// The color as `#rrggbb` or `#rrggbbaa`.
        color: String,
    },
}

/// Extra information shown at the right edge of a row.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum Accessory {
    /// Plain secondary text.
    Text {
        /// The text.
        text: String,
    },
    /// A small pill, for example `"Flatpak"`.
    Tag {
        /// The text.
        text: String,
    },
}

/// How an action is presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum ActionStyle {
    /// A regular action.
    #[default]
    Regular,
    /// Deletes or otherwise destroys something; shown in red and may ask for confirmation.
    Destructive,
}

/// An action offered for an item or a view row. The first action of an item runs on ↵, the
/// second on ⌘↵; all of them are listed in the action panel.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ActionSpec {
    /// Identifier, unique within the item, passed back to the provider: `"open"`.
    pub id: String,
    /// Label: `"Open"`.
    pub title: String,
    /// Default shortcut in Spellbar's notation (`"mod+Enter"`, `"mod+shift+c"`), if any.
    /// `mod` is ⌘ on macOS and Ctrl elsewhere.
    pub shortcut: Option<String>,
    /// Presentation.
    pub style: ActionStyle,
}

impl ActionSpec {
    /// A regular action without shortcut.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            shortcut: None,
            style: ActionStyle::Regular,
        }
    }

    /// Sets the default shortcut.
    #[must_use]
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Marks the action destructive.
    #[must_use]
    pub fn destructive(mut self) -> Self {
        self.style = ActionStyle::Destructive;
        self
    }
}

/// What kind of value a command argument takes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum ArgumentKind {
    /// Free text.
    Text,
    /// Text that is masked while typing and never remembered.
    Password,
    /// One of a fixed list of options.
    Dropdown {
        /// The options, in display order.
        options: Vec<DropdownOption>,
    },
}

/// One option of a dropdown.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DropdownOption {
    /// The value passed to the command.
    pub value: String,
    /// What the user sees.
    pub title: String,
}

impl DropdownOption {
    /// An option whose title is shown and whose value is passed on.
    pub fn new(value: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            title: title.into(),
        }
    }
}

/// An inline field the user fills in the search bar before running a command (up to three
/// per command).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ArgumentSpec {
    /// Name of the argument, unique within its command.
    pub name: String,
    /// Placeholder shown in the empty field.
    pub placeholder: String,
    /// What kind of value it takes.
    pub kind: ArgumentKind,
    /// Whether the command can only run once it has a value.
    pub required: bool,
}

impl ArgumentSpec {
    /// The most arguments a command may declare.
    pub const MAX_PER_COMMAND: usize = 3;

    /// A required text argument.
    pub fn text(name: impl Into<String>, placeholder: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            placeholder: placeholder.into(),
            kind: ArgumentKind::Text,
            required: true,
        }
    }

    /// Makes the argument optional.
    #[must_use]
    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    /// Changes the kind of value the argument takes.
    #[must_use]
    pub fn with_kind(mut self, kind: ArgumentKind) -> Self {
        self.kind = kind;
        self
    }
}
