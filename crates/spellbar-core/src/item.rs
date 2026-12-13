//! What search shows: items, their icons, accessories and actions.

use std::fmt;
use std::sync::Arc;

pub use spellbar_protocol::{Accessory, ActionSpec, ActionStyle, ArgumentSpec, Icon};

use serde::{Deserialize, Serialize};

/// Stable identifier of an item: `"<provider>:<key>"`, for example `"apps:org.gnome.Terminal"`.
///
/// IDs key frecency, favorites, aliases and hotkeys, so a provider must produce the same ID
/// for the same thing across restarts and refreshes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "specta", specta(transparent))]
pub struct ItemId(String);

impl ItemId {
    /// Builds `"<provider>:<key>"`.
    pub fn new(provider: &str, key: &str) -> Self {
        let mut id = String::with_capacity(provider.len() + 1 + key.len());
        id.push_str(provider);
        id.push(':');
        id.push_str(key);
        Self(id)
    }

    /// The whole ID.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The provider part, before the first `:`.
    pub fn provider(&self) -> &str {
        self.0.split_once(':').map_or(self.0.as_str(), |(p, _)| p)
    }

    /// The provider-specific part, after the first `:`.
    pub fn key(&self) -> &str {
        self.0.split_once(':').map_or("", |(_, k)| k)
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for ItemId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

impl From<&str> for ItemId {
    fn from(id: &str) -> Self {
        Self(id.to_owned())
    }
}

impl AsRef<str> for ItemId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// What an item is. Decides default icons and lets the UI and filters treat kinds differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum ItemKind {
    /// An installed application.
    Application,
    /// A built-in or plugin command.
    Command,
    /// A file.
    File,
    /// A folder.
    Folder,
    /// A saved link or templated URL.
    Quicklink,
    /// A browser bookmark.
    Bookmark,
    /// A person from the address book.
    Contact,
    /// A text snippet.
    Snippet,
    /// A note (NOTE-1).
    Note,
    /// A settings page, Spellbar's or the operating system's.
    Setting,
    /// Lock, sleep, empty trash and similar.
    SystemCommand,
    /// An inline answer such as a calculation.
    Answer,
    /// Anything else.
    Other,
}

/// One searchable thing: an app, a command, a file, an answer...
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Item {
    /// Stable identifier.
    pub id: ItemId,
    /// Main text, matched with the highest weight and highlighted.
    pub title: String,
    /// Secondary text, matched with a low weight.
    pub subtitle: Option<String>,
    /// Parts of the subtitle to highlight, as half-open ranges of Unicode scalar values
    /// (chars), sorted: the words a content search found, for example.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitle_ranges: Vec<std::ops::Range<u32>>,
    /// Icon.
    pub icon: Icon,
    /// What the item is.
    pub kind: ItemKind,
    /// Other names to match, with a lower weight than the title. Not shown.
    pub keywords: Vec<String>,
    /// Short name that ranks the item first when typed exactly (BAR-8). In search results
    /// this is the effective alias, including one set by the user.
    pub alias: Option<String>,
    /// The global hotkey the user gave the item (BAR-8), such as `Ctrl+Alt+T`. Set by the
    /// engine in search results; providers leave it `None`.
    pub hotkey: Option<String>,
    /// Shown at the right edge.
    pub accessories: Vec<Accessory>,
    /// Available actions; the first is the primary action (↵).
    pub actions: Vec<ActionSpec>,
    /// Inline fields the user fills in the search bar before the item runs (BAR-6).
    pub arguments: Vec<ArgumentSpec>,
    /// Data for the provider's own use when performing actions. Never sent to the UI.
    #[serde(skip)]
    #[cfg_attr(feature = "specta", specta(skip))]
    pub payload: Option<Arc<str>>,
}

impl Item {
    /// An item with a title and defaults for everything else: no subtitle, no icon,
    /// [`ItemKind::Other`], no keywords, alias, accessories, actions or payload.
    pub fn new(id: impl Into<ItemId>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            subtitle_ranges: Vec::new(),
            icon: Icon::None,
            kind: ItemKind::Other,
            keywords: Vec::new(),
            alias: None,
            hotkey: None,
            accessories: Vec::new(),
            actions: Vec::new(),
            arguments: Vec::new(),
            payload: None,
        }
    }

    /// Sets the subtitle.
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets the kind.
    #[must_use]
    pub fn with_kind(mut self, kind: ItemKind) -> Self {
        self.kind = kind;
        self
    }

    /// Sets the icon.
    #[must_use]
    pub fn with_icon(mut self, icon: Icon) -> Self {
        self.icon = icon;
        self
    }

    /// Sets the keywords.
    #[must_use]
    pub fn with_keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the alias.
    #[must_use]
    pub fn with_alias(mut self, alias: impl Into<String>) -> Self {
        self.alias = Some(alias.into());
        self
    }

    /// Appends an action.
    #[must_use]
    pub fn with_action(mut self, action: ActionSpec) -> Self {
        self.actions.push(action);
        self
    }

    /// Adds an inline argument.
    #[must_use]
    pub fn with_argument(mut self, argument: ArgumentSpec) -> Self {
        self.arguments.push(argument);
        self
    }

    /// The primary action, if any.
    pub fn primary_action(&self) -> Option<&ActionSpec> {
        self.actions.first()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_id_parts() {
        let id = ItemId::new("apps", "org.example.Term:2");
        assert_eq!(id.as_str(), "apps:org.example.Term:2");
        assert_eq!(id.provider(), "apps");
        assert_eq!(id.key(), "org.example.Term:2");
        let bare = ItemId::from("bare");
        assert_eq!(bare.provider(), "bare");
        assert_eq!(bare.key(), "");
    }

    #[test]
    fn serializes_camel_case_and_hides_payload() {
        let mut item = Item::new("apps:term", "Terminal")
            .with_kind(ItemKind::SystemCommand)
            .with_icon(Icon::App {
                app_id: "term.desktop".into(),
            })
            .with_action(ActionSpec::new("open", "Open").with_shortcut("Enter"));
        item.payload = Some("secret".into());
        item.accessories.push(Accessory::Tag {
            text: "Flatpak".into(),
        });
        let json = serde_json::to_value(&item).expect("serialize");
        assert_eq!(json["id"], "apps:term");
        assert_eq!(json["kind"], "systemCommand");
        assert_eq!(json["icon"]["type"], "app");
        assert_eq!(json["icon"]["appId"], "term.desktop");
        assert_eq!(json["accessories"][0]["type"], "tag");
        assert_eq!(json["actions"][0]["style"], "regular");
        assert!(json.get("payload").is_none());
    }
}
