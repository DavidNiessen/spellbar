//! Providers feed items into search.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use spellbar_protocol::{FormErrors, FormValues, View};

use crate::item::Item;
use crate::scope::ScopeSpec;
use crate::views::{ViewController, ViewHandle};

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
    /// Items the user picks in the current context (empty state, BAR-15).
    Suggested,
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
    /// Browser bookmarks and, when the user wants it, browser history.
    Bookmarks,
    /// People from the address book.
    Contacts,
    /// Snippets.
    Snippets,
    /// Notes (NOTE-1).
    Notes,
    /// Settings pages.
    Settings,
    /// Files and folders.
    Files,
    /// Items from plugin search providers.
    Plugins,
    /// Fallback commands that run with the query, listed after the results (BAR-7).
    Fallback,
}

impl SectionKind {
    /// English section heading.
    pub fn title(self) -> &'static str {
        match self {
            Self::Answer => "Answer",
            Self::TopResult => "Top Result",
            Self::Favorites => "Favorites",
            Self::Suggested => "Suggested",
            Self::Recent => "Recent",
            Self::Applications => "Applications",
            Self::Commands => "Commands",
            Self::SystemCommands => "System",
            Self::Quicklinks => "Quicklinks",
            Self::Bookmarks => "Bookmarks",
            Self::Contacts => "Contacts",
            Self::Snippets => "Snippets",
            Self::Notes => "Notes",
            Self::Settings => "Settings",
            Self::Files => "Files",
            Self::Plugins => "Plugins",
            Self::Fallback => "Use Query With",
        }
    }
}

/// What the app should do after an action ran.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Done; close the bar and confirm with a short message in the HUD, such as
    /// "Trash Emptied".
    Hud {
        /// The message.
        message: String,
    },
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
    /// Show a new view on top of the current one.
    Push {
        /// The view, already rendered for an empty query.
        view: ViewHandle,
    },
    /// Close the current view and return to the one below it.
    Pop,
    /// The current view changed; show this rendering instead.
    Update {
        /// The new rendering, for the view's current query.
        view: View,
    },
    /// Keep the bar open and show a short message in the footer.
    Toast {
        /// Success or failure.
        style: ToastStyle,
        /// The message.
        message: String,
    },
    /// Ask the user first; run the same action again with
    /// [`ActionContext::confirmed`] set if they agree.
    Confirm {
        /// What to ask.
        confirmation: Confirmation,
    },
    /// Replace the search text of the current view with `query` and search again, for
    /// completions (the run dialog completes a program or path with Tab).
    SetQuery {
        /// The new search text.
        query: String,
    },
    /// The values of a form were not accepted: keep the form open with what the user entered
    /// and show the messages under their fields. Outside a form, the bar shows the general
    /// message (or the first field's) as a failure toast.
    Invalid {
        /// What is wrong.
        errors: FormErrors,
    },
}

/// The look of a toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum ToastStyle {
    /// Something worked.
    Success,
    /// Something failed.
    Failure,
}

/// A question to confirm before an action with consequences, such as restarting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Confirmation {
    /// The question, for example "Restart your computer?".
    pub title: String,
    /// Consequences, for example "Unsaved work in open apps may be lost."
    pub message: Option<String>,
    /// Label of the confirming button, for example "Restart".
    pub confirm_title: String,
    /// Draw the confirming button as destructive.
    pub destructive: bool,
}

/// What an action runs with, besides the item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActionContext {
    /// The search text when the action ran (root search or the current view).
    pub query: String,
    /// Values of the item's inline arguments, in declaration order. Missing trailing values
    /// may be left out.
    pub arguments: Vec<String>,
    /// The user confirmed a [`ActionOutcome::Confirm`] question for this action.
    pub confirmed: bool,
    /// Inside a form view: the values of its fields, checked by the
    /// [`ViewHost`](crate::ViewHost) against the form's latest rendering. There is exactly one
    /// value per input field, of the field's kind (text, or a boolean for checkboxes), and
    /// dropdown values are among the options or empty. For the form's submit action (its
    /// first), required fields are filled. `None` outside form views.
    pub form: Option<FormValues>,
}

impl ActionContext {
    /// A context with only the query set.
    pub fn with_query(query: impl Into<String>) -> Self {
        Self {
            query: query.into(),
            ..Self::default()
        }
    }
}

/// What an action leads to, before views are registered with the
/// [`ViewHost`](crate::ViewHost).
pub enum Outcome {
    /// A finished outcome for the app.
    Action(ActionOutcome),
    /// Open a view.
    Push(Box<dyn ViewController>),
    /// Inside a view: the view's state changed and it should be rendered again.
    Refresh,
}

impl fmt::Debug for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Action(outcome) => f.debug_tuple("Action").field(outcome).finish(),
            Self::Push(view) => f.debug_tuple("Push").field(&view.title()).finish(),
            Self::Refresh => f.write_str("Refresh"),
        }
    }
}

impl Outcome {
    /// The finished outcome, or `None` for a push or refresh.
    pub fn into_action(self) -> Option<ActionOutcome> {
        match self {
            Self::Action(outcome) => Some(outcome),
            Self::Push(_) | Self::Refresh => None,
        }
    }
}

impl From<ActionOutcome> for Outcome {
    fn from(outcome: ActionOutcome) -> Self {
        Self::Action(outcome)
    }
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
    Platform(#[from] spellbar_platform::Error),
    /// Anything else.
    #[error("{0}")]
    Failed(String),
    /// The view was closed or never existed.
    #[error("no open view with ID {0}")]
    ViewNotFound(u32),
    /// An argument value is missing or not allowed.
    #[error("{reason}")]
    InvalidArgument {
        /// The argument's name.
        argument: String,
        /// What is wrong, for the user.
        reason: String,
    },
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

    /// The lowest score (see [`crate::ranking`]) at which this provider's items appear in
    /// root search. Providers with many items of little weight each, such as recent files,
    /// raise it so that only good matches show up next to applications and commands; what
    /// the user picked before still counts, since learned points are part of the score.
    fn min_score(&self) -> f64 {
        0.0
    }

    /// The shortest query, in characters, for which this provider's items are matched in
    /// root search. A single letter matches the start of almost any name.
    fn min_query_chars(&self) -> usize {
        1
    }

    /// Items for one query, for providers with too many items to hand out as a snapshot, such
    /// as the file index. Called on every root search whose query has at least
    /// [`min_query_chars`](Self::min_query_chars) characters, with the trimmed query, on the
    /// searching thread: answer within a few milliseconds and with a few dozen candidates at
    /// most. The engine matches, scores and ranks them like snapshot items (with
    /// [`min_score`](Self::min_score)), and keeps the latest ones so that their actions can
    /// run.
    fn query_items(&self, _query: &str) -> Vec<Item> {
        Vec::new()
    }

    /// Items for one query inside this provider's scope (BAR-17), where the user asked for
    /// this source alone and expects more of it: the same as
    /// [`query_items`](Self::query_items) unless the provider has more candidates to give.
    fn scoped_query_items(&self, query: &str) -> Vec<Item> {
        self.query_items(query)
    }

    /// Whether the items from [`query_items`](Self::query_items) come ranked by the provider,
    /// so that matches the engine finds equally good keep the provider's order: their title
    /// length is not counted, and ties go by their position in the returned list. The file
    /// index puts the most recently modified file first, so root search and the files scope
    /// list equal matches as the Search Files screen does.
    fn ranks_query_items(&self) -> bool {
        false
    }

    /// Claims a query that is meant for this provider alone, such as one with file search
    /// operators (`kind:pdf invoice`, FILE-7): root search then searches only this provider,
    /// hands it the whole query in [`query_items`](Self::query_items), and matches and ranks
    /// its items against the returned text (`invoice`). When that text is empty, the items
    /// keep the provider's order. Called on every root search; must be fast.
    fn claim_query(&self, _query: &str) -> Option<String> {
        None
    }

    /// The scopes this provider offers (BAR-17), with their default keywords: one that
    /// narrows root search to its items, or ones that search the views of its commands.
    fn scopes(&self) -> Vec<ScopeSpec> {
        Vec::new()
    }

    /// Items offered when a query matches nothing (BAR-7), such as "Search the Web". They run
    /// with the query as their first argument.
    fn fallbacks(&self) -> Vec<Item> {
        Vec::new()
    }

    /// An inline answer for the query, such as the result of a calculation. Called on every
    /// search with the trimmed, non-empty query; must be fast (microseconds).
    fn answer(&self, _query: &str) -> Option<Item> {
        None
    }

    /// Runs an action of one of this provider's items. May block briefly (launching an app);
    /// call it off the UI thread.
    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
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
