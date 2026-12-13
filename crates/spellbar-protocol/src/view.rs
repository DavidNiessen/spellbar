//! Views: the screens a command pushes onto the bar.
//!
//! A view is a plain, serialisable tree. Built-in commands produce it in Rust and plugins will
//! produce it from their sandbox; the bar renders both with the same native components, so
//! every command looks and behaves alike and none can inject markup into the bar.

use serde::{Deserialize, Serialize};

use crate::form::FormView;
use crate::ui::{Accessory, ActionSpec, DropdownOption, Icon};

/// A screen of the bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum View {
    /// A searchable list of rows, optionally with a detail pane.
    List(Box<ListView>),
    /// A searchable grid of tiles.
    Grid(Box<GridView>),
    /// A full Markdown document with metadata.
    Detail(Box<DetailView>),
    /// Input fields, submitted with the form's first action.
    Form(Box<FormView>),
}

// The variants are boxed so that a `View` stays one pointer wide wherever it is passed around
// (outcomes, caches, IPC replies); the serialised form is the same as unboxed.
impl From<ListView> for View {
    fn from(view: ListView) -> Self {
        Self::List(Box::new(view))
    }
}

impl From<GridView> for View {
    fn from(view: GridView) -> Self {
        Self::Grid(Box::new(view))
    }
}

impl From<DetailView> for View {
    fn from(view: DetailView) -> Self {
        Self::Detail(Box::new(view))
    }
}

impl From<FormView> for View {
    fn from(view: FormView) -> Self {
        Self::Form(Box::new(view))
    }
}

impl View {
    /// The search bar settings, for views that have a search bar.
    pub fn search(&self) -> Option<&SearchBar> {
        match self {
            Self::List(list) => Some(&list.search),
            Self::Grid(grid) => Some(&grid.search),
            Self::Detail(_) | Self::Form(_) => None,
        }
    }
}

/// How a view's search bar behaves.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SearchBar {
    /// Placeholder of the empty search field.
    pub placeholder: Option<String>,
    /// `true`: the host filters and ranks the view's items by their titles and keywords as
    /// the user types. `false`: the command receives the text and answers with a new view,
    /// for commands that search a source of their own.
    pub filtering: bool,
    /// An optional dropdown next to the search field, for example to pick a category.
    pub dropdown: Option<SearchDropdown>,
}

/// A dropdown in the search bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SearchDropdown {
    /// Accessible label and tooltip.
    pub tooltip: String,
    /// The options.
    pub options: Vec<DropdownOption>,
    /// The selected option's value.
    pub value: String,
}

/// Shown when a list or grid has nothing to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct EmptyView {
    /// Headline.
    pub title: String,
    /// Explanation or hint.
    pub description: Option<String>,
    /// Icon above the headline.
    pub icon: Icon,
}

/// A list of rows in sections.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ListView {
    /// Search bar settings.
    pub search: SearchBar,
    /// The rows, in sections. Sections without a title are shown without a header.
    pub sections: Vec<ListSection>,
    /// Shown when there are no rows. When the host filters the view and nothing matches,
    /// the bar shows its own "no results" state instead.
    pub empty: Option<EmptyView>,
    /// Show the selected row's [`ListItem::detail`] in a pane beside the list.
    pub show_detail: bool,
    /// Whether more content is on its way; shows the progress indicator.
    pub loading: bool,
    /// The row to select, by ID. The first row when absent or unknown.
    pub selected: Option<String>,
    /// Set when the rows come in pages: the bar asks for the next one as the user scrolls
    /// near the end.
    pub pagination: Option<Pagination>,
}

/// A titled group of rows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ListSection {
    /// Header text.
    pub title: Option<String>,
    /// The rows.
    pub items: Vec<ListItem>,
}

/// A row of a list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ListItem {
    /// Identifies the row within its view; actions refer to rows by it.
    pub id: String,
    /// Main text.
    pub title: String,
    /// Secondary text after the title.
    pub subtitle: Option<String>,
    /// Icon at the start of the row.
    pub icon: Icon,
    /// Extra words the host's filtering matches.
    pub keywords: Vec<String>,
    /// Information at the end of the row.
    pub accessories: Vec<Accessory>,
    /// Actions; the first runs on ↵, the second on ⌘↵.
    pub actions: Vec<ActionSpec>,
    /// Content of the detail pane while this row is selected.
    pub detail: Option<ItemDetail>,
    /// Character ranges of the title that matched the search, set by the host when it
    /// filters.
    pub match_ranges: Vec<TextRange>,
    /// Character ranges of the subtitle to highlight, such as the words a search found in a
    /// file's text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitle_ranges: Vec<TextRange>,
}

impl ListItem {
    /// A row with a title and nothing else.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            icon: Icon::None,
            keywords: Vec::new(),
            accessories: Vec::new(),
            actions: Vec::new(),
            detail: None,
            match_ranges: Vec::new(),
            subtitle_ranges: Vec::new(),
        }
    }

    /// Sets the subtitle.
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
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

    /// Adds an accessory.
    #[must_use]
    pub fn with_accessory(mut self, accessory: Accessory) -> Self {
        self.accessories.push(accessory);
        self
    }

    /// Adds an action.
    #[must_use]
    pub fn with_action(mut self, action: ActionSpec) -> Self {
        self.actions.push(action);
        self
    }

    /// Sets the detail pane content.
    #[must_use]
    pub fn with_detail(mut self, detail: ItemDetail) -> Self {
        self.detail = Some(detail);
        self
    }
}

/// A half-open range of characters (Unicode scalar values) in a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TextRange {
    /// First character.
    pub start: u32,
    /// One past the last character.
    pub end: u32,
}

/// Detail pane of a list row: Markdown and/or metadata.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ItemDetail {
    /// Markdown shown at the top.
    pub markdown: Option<String>,
    /// Label and value pairs shown below it.
    pub metadata: Vec<Metadata>,
}

/// One entry of a metadata panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum Metadata {
    /// A label with a text value.
    Label {
        /// The label.
        title: String,
        /// The value.
        text: String,
    },
    /// A label with a link.
    Link {
        /// The label.
        title: String,
        /// Link text.
        text: String,
        /// Where it leads.
        url: String,
    },
    /// A label with tags.
    Tags {
        /// The label.
        title: String,
        /// The tags.
        tags: Vec<String>,
    },
    /// A thin line between groups of entries.
    Separator,
}

/// A grid of tiles in sections.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct GridView {
    /// Search bar settings.
    pub search: SearchBar,
    /// Tiles per row, from 2 to 12.
    pub columns: u8,
    /// The tiles, in sections.
    pub sections: Vec<GridSection>,
    /// Shown when there are no tiles. When the host filters the view and nothing matches,
    /// the bar shows its own "no results" state instead.
    pub empty: Option<EmptyView>,
    /// Whether more content is on its way; shows the progress indicator.
    pub loading: bool,
    /// The tile to select, by ID. The first tile when absent or unknown.
    pub selected: Option<String>,
    /// Set when the tiles come in pages: the bar asks for the next one as the user scrolls
    /// near the end.
    pub pagination: Option<Pagination>,
}

/// How a list or grid that loads in pages stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Pagination {
    /// Whether there is another page. While the view is `loading`, the bar does not ask for
    /// it again.
    pub has_more: bool,
}

/// A titled group of tiles.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct GridSection {
    /// Header text.
    pub title: Option<String>,
    /// The tiles.
    pub items: Vec<GridItem>,
}

/// A tile of a grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct GridItem {
    /// Identifies the tile within its view; actions refer to tiles by it.
    pub id: String,
    /// What the tile shows.
    pub content: GridContent,
    /// Text under the tile, and its accessible name.
    pub title: String,
    /// Secondary text.
    pub subtitle: Option<String>,
    /// Extra words the host's filtering matches.
    pub keywords: Vec<String>,
    /// Actions; the first runs on ↵, the second on ⌘↵.
    pub actions: Vec<ActionSpec>,
}

/// What a grid tile shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum GridContent {
    /// A large emoji or text symbol.
    Text {
        /// The characters.
        text: String,
    },
    /// An icon.
    Icon {
        /// The icon.
        icon: Icon,
    },
    /// A color swatch, as any CSS color.
    Color {
        /// The color.
        color: String,
    },
}

/// A full-screen Markdown document.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DetailView {
    /// The document.
    pub markdown: String,
    /// Label and value pairs in a side panel.
    pub metadata: Vec<Metadata>,
    /// Actions; the first runs on ↵, the second on ⌘↵.
    pub actions: Vec<ActionSpec>,
    /// Whether more content is on its way; shows the progress indicator.
    pub loading: bool,
}
