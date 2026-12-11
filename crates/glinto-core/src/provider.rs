//! Providers feed items into search.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::item::Item;

/// Result sections, in display order (the derived `Ord` is the display order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum SectionKind {
    /// Inline answers: calculator, conversions (BAR-4).
    Answer,
    /// The single best result when it clearly beats the rest.
    TopResult,
    /// Pinned items (empty state).
    Favorites,
    /// Recently used items (empty state).
    Recent,
    /// Applications.
    Applications,
    /// Built-in and plugin commands.
    Commands,
    /// System commands.
    SystemCommands,
    /// Quicklinks.
    Quicklinks,
    /// Snippets.
    Snippets,
    /// Settings pages.
    Settings,
    /// Files and folders.
    Files,
    /// Items from plugin search providers.
    Plugins,
    /// Fallback commands, shown when little or nothing matches (BAR-7).
    Fallback,
}

impl SectionKind {
    /// English section heading.
    pub fn title(self) -> &'static str {
        match self {
            Self::Answer => "Answer",
            Self::TopResult => "Top Result",
            Self::Favorites => "Favorites",
            Self::Recent => "Recent",
            Self::Applications => "Applications",
            Self::Commands => "Commands",
            Self::SystemCommands => "System",
            Self::Quicklinks => "Quicklinks",
            Self::Snippets => "Snippets",
            Self::Settings => "Settings",
            Self::Files => "Files",
            Self::Plugins => "Plugins",
            Self::Fallback => "Use Query With",
        }
    }
}

/// What the app should do after an action ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum ActionOutcome {
    /// Done; close the bar.
    Close,
    /// Done; keep the bar open.
    KeepOpen,
    /// Put `text` on the clipboard, then close the bar and confirm with a toast.
    CopyText {
        /// The text to copy.
        text: String,
    },
    /// Close the bar and paste `text` into the frontmost application.
    PasteText {
        /// The text to paste.
        text: String,
    },
}

/// Why an action could not run.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ActionError {
    /// The item does not exist (any more).
    #[error("no item with ID {0}")]
    ItemNotFound(String),
    /// The item has no such action, or its provider cannot perform it.
    #[error("item {item} has no action {action:?}")]
    Unsupported {
        /// The item.
        item: String,
        /// The action ID.
        action: String,
    },
    /// The operating system refused.
    #[error(transparent)]
    Platform(#[from] glinto_platform::Error),
    /// Anything else.
    #[error("{0}")]
    Failed(String),
}

/// A source of items for root search.
///
/// Providers answer from memory: [`items`](Self::items) returns a snapshot that the engine
/// indexes once and reuses for every keystroke until the provider returns a different `Arc`.
/// Refreshing (scanning disks, reading config) happens elsewhere, on a background thread,
/// and ends with swapping the snapshot.
pub trait Provider: Send + Sync {
    /// Short unique name, used as the prefix of item IDs: `"apps"`.
    fn id(&self) -> &str;

    /// The section this provider's items appear in.
    fn section(&self) -> SectionKind;

    /// The current items. Must be cheap: clone an `Arc`. Return the same `Arc` until the
    /// items change, so the engine can reuse its index.
    fn items(&self) -> Arc<[Item]>;

    /// An inline answer for the query, such as the result of a calculation. Called on every
    /// search with the trimmed, non-empty query; must be fast (microseconds).
    fn answer(&self, _query: &str) -> Option<Item> {
        None
    }

    /// Runs an action of one of this provider's items. May block briefly (launching an app);
    /// call it off the UI thread.
    fn perform(&self, item: &Item, action_id: &str) -> Result<ActionOutcome, ActionError> {
        Err(ActionError::Unsupported {
            item: item.id.to_string(),
            action: action_id.to_owned(),
        })
    }
}

/// A provider with a fixed list of items, for tests, benchmarks and simple built-in lists.
#[derive(Debug)]
pub struct StaticProvider {
    id: String,
    section: SectionKind,
    items: Arc<[Item]>,
}

impl StaticProvider {
    /// A provider that always returns `items`.
    pub fn new(id: impl Into<String>, section: SectionKind, items: Vec<Item>) -> Self {
        Self {
            id: id.into(),
            section,
            items: items.into(),
        }
    }
}

impl Provider for StaticProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn section(&self) -> SectionKind {
        self.section
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&self.items)
    }
}
