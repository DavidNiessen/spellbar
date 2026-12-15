//! File search (FILE-1, FILE-2): files and folders from the file index in root search and in
//! the "Search Files" view, with the file actions.
//!
//! Root search asks the index for each query of three or more characters
//! ([`FileSearch::query_items`]) and shows the matches in the "Files" section, below
//! applications and commands, only when their names match well ([`MIN_SCORE`]). Files that
//! recent files already offers there are left to it, so nothing is listed twice. Opening a
//! file from file search adds it to Spellbar's own recent files history.
//!
//! Both understand search operators (FILE-7, [`spellbar_index::operators`]): `kind:pdf`, `ext:`,
//! `in:<folder>`, `modified:<7d`, `size:>10mb`, quoted phrases and `-exclusions`. A root query
//! with operators is claimed for files alone ([`Provider::claim_query`]) and ranked by its
//! words.
//!
//! The "Search Files" view searches names and folders with every word of the query (see
//! [`spellbar_index::Query`]), filtered by kind, and shows each file's details and a preview of
//! images. The preview action opens a full preview of images, text and folders. "Open With…"
//! and "Save as Quicklink" are offered when the app passes the applications and quicklinks
//! in [`FileServices`].
//!
//! The words inside files are found through the system's index in [`contents`] (FILE-6).

mod actions;
pub mod contents;
mod filter;
mod open_with;
mod preview;
mod view;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use spellbar_core::protocol::{ArgumentSpec, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, Item, ItemId, ItemKind, Outcome, Provider, SectionKind,
};
use spellbar_index::{FileIndex, FileMatch, Query, operators};

pub use actions::FileServices;
#[cfg(test)]
pub(crate) use actions::{
    COPY_FILE, COPY_NAME, COPY_PATH, OPEN, OPEN_WITH, PREVIEW, REVEAL, SAVE_QUICKLINK,
};
pub(crate) use actions::{FileHost, Place, TRASH, Target, actions, perform, reveal_title};
pub(crate) use filter::KindFilter;
pub use preview::{MAX_IMAGE_BYTES, preview_image};
pub use view::SearchFilesView;

use crate::recent::RecentFiles;

/// Provider ID; items are `files:<path>`.
pub const PROVIDER: &str = "files";

/// Lowest score of a root search match, as for recent files: a good name match.
const MIN_SCORE: f64 = 60.0;
/// Shortest query, in characters, that searches files in root search.
const MIN_QUERY_CHARS: usize = 3;
/// Candidates handed to root search's ranking per query.
const ROOT_CANDIDATES: usize = 24;
/// Candidates in the files scope (BAR-17), where files fill the list.
const SCOPED_CANDIDATES: usize = 60;

/// Puts files on the clipboard. The app implements it with its clipboard.
pub trait FileClipboard: Send + Sync {
    /// Puts `paths` on the clipboard as files, as a file manager's Copy does.
    fn copy_files(&self, paths: &[PathBuf]) -> Result<(), String>;
}

/// File search over the file index, for root search and the "Search Files" view. Share it
/// with an `Arc`.
pub struct FileSearch {
    /// Itself, so that actions can hand the service to the views they open.
    this: Weak<FileSearch>,
    index: Arc<FileIndex>,
    recent: Arc<RecentFiles>,
    clipboard: Arc<dyn FileClipboard>,
    services: FileServices,
    home: Option<PathBuf>,
}

impl fmt::Debug for FileSearch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSearch")
            .field("index", &self.index.status())
            .finish_non_exhaustive()
    }
}

impl FileSearch {
    /// File search over `index`. Opened files are added to `recent`'s history, and files
    /// `recent` offers in root search are left to it. `services` add actions.
    pub fn new(
        index: Arc<FileIndex>,
        recent: Arc<RecentFiles>,
        clipboard: Arc<dyn FileClipboard>,
        services: FileServices,
    ) -> Arc<Self> {
        Self::with_home(index, recent, clipboard, services, std::env::home_dir())
    }

    /// File search that shows folders below `home` as `~`.
    pub(crate) fn with_home(
        index: Arc<FileIndex>,
        recent: Arc<RecentFiles>,
        clipboard: Arc<dyn FileClipboard>,
        services: FileServices,
        home: Option<PathBuf>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            index,
            recent,
            clipboard,
            services,
            home,
        })
    }

    /// The index searched.
    pub fn index(&self) -> &Arc<FileIndex> {
        &self.index
    }

    fn folder_of(&self, path: &Path) -> String {
        path.parent()
            .map(|parent| display_folder(parent, self.home.as_deref()))
            .unwrap_or_default()
    }

    fn host(&self) -> Result<Arc<dyn FileHost>, ActionError> {
        let this: Arc<Self> = self
            .this
            .upgrade()
            .ok_or_else(|| ActionError::Failed("file search has shut down".into()))?;
        Ok(this)
    }

    /// Runs a file action on a file found by file search.
    pub(crate) fn act(
        &self,
        target: &Target,
        action_id: &str,
        context: &ActionContext,
        place: Place,
    ) -> Result<Outcome, ActionError> {
        perform(&self.host()?, target, action_id, context, place)
    }

    pub(crate) fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    fn item(&self, found: &FileMatch) -> Item {
        let key = found.path.to_string_lossy();
        let mut item = Item::new(ItemId::new(PROVIDER, &key), found.name.clone())
            .with_kind(if found.is_dir {
                ItemKind::Folder
            } else {
                ItemKind::File
            })
            .with_icon(Icon::File {
                path: key.into_owned(),
            })
            .with_subtitle(self.folder_of(&found.path));
        item.actions = actions(found.is_dir, true, &self.services);
        item
    }
}

impl FileHost for FileSearch {
    fn services(&self) -> &FileServices {
        &self.services
    }

    fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    fn copy_files(&self, paths: &[PathBuf]) -> Result<(), String> {
        self.clipboard.copy_files(paths)
    }

    fn opened(&self, path: &Path, query: &str, _place: Place) {
        // Root search learns `files:<path>` by itself; recent files learn the same choice
        // under their own ID, so the file shows up there and in the empty state.
        self.recent.record_opened(path, query);
    }

    fn trashed(&self, path: &Path) {
        self.index.forget(path);
        self.recent.rebuild();
    }
}

impl Provider for FileSearch {
    fn id(&self) -> &'static str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Files
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::new([])
    }

    fn min_score(&self) -> f64 {
        MIN_SCORE
    }

    fn scopes(&self) -> Vec<spellbar_core::ScopeSpec> {
        // Recent files come along: they are what an empty files scope shows.
        vec![
            spellbar_core::ScopeSpec::new(
                "files",
                "Files",
                &["f"],
                spellbar_core::ScopeTarget::Search {
                    providers: vec![PROVIDER.to_owned(), crate::recent::PROVIDER.to_owned()],
                    sections: Vec::new(),
                },
            )
            .with_icon(Icon::Glyph {
                name: "file-search".into(),
            })
            .with_placeholder("Search files…"),
        ]
    }

    fn min_query_chars(&self) -> usize {
        MIN_QUERY_CHARS
    }

    fn ranks_query_items(&self) -> bool {
        // The index puts equally good matches newest first, then by name, as Search Files
        // lists them.
        true
    }

    fn query_items(&self, query: &str) -> Vec<Item> {
        let results = self
            .index
            .search(&Query::with_operators(query), ROOT_CANDIDATES);
        results
            .matches
            .iter()
            .filter(|found| !self.recent.offers(&found.path))
            .map(|found| self.item(found))
            .collect()
    }

    fn scoped_query_items(&self, query: &str) -> Vec<Item> {
        // Recent files are searched next to these in the files scope, so they are left to it
        // as in root search.
        let results = self
            .index
            .search(&Query::with_operators(query), SCOPED_CANDIDATES);
        results
            .matches
            .iter()
            .filter(|found| !self.recent.offers(&found.path))
            .map(|found| self.item(found))
            .collect()
    }

    fn claim_query(&self, query: &str) -> Option<String> {
        // Only queries that name a filter: they mean files and nothing else. Queries with
        // `content:` are for the contents index (FILE-6).
        if !query.contains([':', '"', '-']) {
            return None;
        }
        let parsed = operators::parse(query);
        (parsed.has_operators() && parsed.contents.is_empty()).then(|| parsed.text())
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let target = Target {
            path: PathBuf::from(item.id.key()),
            is_dir: item.kind == ItemKind::Folder,
        };
        self.act(&target, action_id, context, Place::Root)
    }
}

/// `folder` with the home folder shown as `~`.
pub(crate) fn display_folder(folder: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home
        && let Ok(rest) = folder.strip_prefix(home)
    {
        let rest = rest.to_string_lossy();
        return if rest.is_empty() {
            "~".to_owned()
        } else {
            format!("~{}{rest}", std::path::MAIN_SEPARATOR)
        };
    }
    folder.to_string_lossy().into_owned()
}

/// The "Search Files" command, which takes an optional file name to start with and is one of
/// the default fallbacks.
pub fn commands(service: &Arc<FileSearch>) -> CommandsProvider {
    let open = Arc::clone(service);
    let command = Command::new(
        "search",
        "Search Files",
        move |_: &str, context: &ActionContext| {
            // As a fallback (BAR-7) it runs with the query, which the screen starts with.
            let query = context.arguments.first().map_or("", |text| text.trim());
            Ok(Outcome::Push(Box::new(
                SearchFilesView::new(Arc::clone(&open)).with_query(query),
            )))
        },
    )
    .with_subtitle("Find files and folders by name")
    .with_icon(Icon::Glyph {
        name: "file-search".into(),
    })
    .with_keywords(&[
        "files",
        "find",
        "folders",
        "documents",
        "locate",
        "search",
        "open",
    ])
    .with_argument(ArgumentSpec::text("query", "File name").optional())
    .with_action(spellbar_core::ActionSpec::new("open", "Open Command").with_shortcut("Enter"))
    // After Search the Web, which registers first.
    .as_fallback();
    CommandsProvider::new("search-files", SectionKind::Commands, vec![command])
}

#[cfg(test)]
mod tests;
