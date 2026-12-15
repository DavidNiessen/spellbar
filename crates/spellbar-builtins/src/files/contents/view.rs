//! The "Search File Contents" screen: files whose text holds the words typed, found by
//! Spellbar's content index and the system's index as the user types, with the matched text
//! ("why this result") and the file's details.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use spellbar_core::protocol::{
    EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView, SearchBar, TextRange, View,
};
use spellbar_core::{ActionContext, ActionError, Outcome, ViewController, ViewNotifier};
use spellbar_platform::content_search::{Availability, ContentMatch, Snippet};

use super::super::actions::{self, FileHost as _, Place, Target};
use super::super::preview::{image_markdown, metadata};
use super::{ContentSearch, Found, Request, Searcher, VIEW_LIMIT, folder_of, lock};

/// The file contents search screen.
pub struct SearchContentsView {
    service: Arc<ContentSearch>,
    searcher: Arc<Searcher>,
    notifier: Arc<Mutex<Option<ViewNotifier>>>,
    /// The last finished lookup, shown while the next one runs.
    shown: Option<Arc<Found>>,
    /// The files of the latest rendering, by row ID.
    rows: HashMap<String, Target>,
}

impl std::fmt::Debug for SearchContentsView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchContentsView")
            .field("rows", &self.rows.len())
            .finish_non_exhaustive()
    }
}

impl SearchContentsView {
    /// A view over `service`'s index.
    pub fn new(service: Arc<ContentSearch>) -> Self {
        Self {
            searcher: service.searcher(),
            service,
            notifier: Arc::new(Mutex::new(None)),
            shown: None,
            rows: HashMap::new(),
        }
    }

    fn row(&mut self, found: &ContentMatch) -> ListItem {
        let key = found.path.to_string_lossy().into_owned();
        let home = self.service.files().home();
        let folder = folder_of(&found.path, home);
        let name = found
            .path
            .file_name()
            .map_or_else(|| key.clone(), |name| name.to_string_lossy().into_owned());
        let mut row = ListItem::new(key.clone(), name)
            .with_subtitle(
                found
                    .snippet
                    .as_ref()
                    .map_or_else(|| folder.clone(), |snippet| snippet.text.clone()),
            )
            .with_icon(Icon::File { path: key.clone() })
            .with_detail(ItemDetail {
                markdown: detail_markdown(&found.path, found),
                metadata: metadata(&found.path, &folder, false),
            });
        if let Some(snippet) = &found.snippet {
            row.subtitle_ranges = super::char_ranges(snippet)
                .map(|range| TextRange {
                    start: range.start,
                    end: range.end,
                })
                .collect();
        }
        row.actions = actions::actions(false, true, self.service.files().services());
        self.rows.insert(
            key,
            Target {
                path: found.path.clone(),
                is_dir: false,
            },
        );
        row
    }

    fn notify_closure(&self) -> impl FnOnce() + Send + 'static {
        let notifier = Arc::clone(&self.notifier);
        move || {
            if let Some(notifier) = lock(&notifier).as_ref() {
                notifier.notify();
            }
        }
    }
}

/// Why the file matched: the matched text with its words in bold and where it was found;
/// and an image's picture.
fn detail_markdown(path: &Path, found: &ContentMatch) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(snippet) = &found.snippet {
        parts.push(format!("> {}", marked(snippet)));
        parts.push(
            if found.recognized {
                "*Found in the text recognized in this image.*"
            } else {
                "*Found in the text of this file.*"
            }
            .to_owned(),
        );
    }
    if let Some(image) = image_markdown(path) {
        parts.push(image);
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// The snippet as Markdown, matches in bold.
pub(crate) fn marked(snippet: &Snippet) -> String {
    let text = &snippet.text;
    let mut out = String::with_capacity(text.len() + 8 * snippet.highlights.len());
    let mut at = 0;
    for range in &snippet.highlights {
        let (Some(before), Some(word)) = (text.get(at..range.start), text.get(range.clone()))
        else {
            continue;
        };
        out.push_str(&escape(before));
        out.push_str("**");
        out.push_str(&escape(word));
        out.push_str("**");
        at = range.end;
    }
    out.push_str(&escape(text.get(at..).unwrap_or_default()));
    out
}

/// Markdown that shows `text` as it is.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '<' | '>' | '|' | '!' | '~'
        ) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

fn empty(title: &str, description: String) -> EmptyView {
    EmptyView {
        title: title.to_owned(),
        description: Some(description),
        icon: Icon::Glyph {
            name: "file-text".into(),
        },
    }
}

impl ViewController for SearchContentsView {
    fn title(&self) -> String {
        "Search File Contents".into()
    }

    fn render(&mut self, query: &str) -> View {
        self.rows.clear();
        let text = query.trim();
        let request = Request::new(text, VIEW_LIMIT);
        let mut loading = false;
        if let Some(request) = &request {
            let done = self.notify_closure();
            // While still looking, the last results stay in place.
            match self.searcher.lookup(request, done) {
                Some(found) => self.shown = Some(found),
                None => loading = true,
            }
        } else {
            self.searcher.clear();
            self.shown = None;
        }
        let found = self.shown.clone();
        let index = self.service.index_name();
        let mut sections = Vec::new();
        let empty_view = match found.as_deref() {
            None if request.is_none() => match self.service.availability() {
                Availability::Available => empty(
                    "Search File Contents",
                    format!(
                        "Type words from inside a file to find it with {index}. Filter with \
                         kind:, ext:, in:, modified: and size:."
                    ),
                ),
                Availability::Unavailable(reason) => empty("File Contents Not Available", reason),
            },
            None => empty("Searching…", format!("Looking with {index}.")),
            Some(Found::Unavailable(reason)) => {
                empty("File Contents Not Available", reason.clone())
            }
            Some(Found::Failed(message)) => empty(
                "Search Failed",
                format!("The search with {index} failed: {message}"),
            ),
            Some(Found::Matches(matches)) => {
                let items: Vec<ListItem> = matches.iter().map(|found| self.row(found)).collect();
                if !items.is_empty() {
                    sections.push(ListSection {
                        title: Some(match items.len() {
                            1 => "1 File".to_owned(),
                            count => format!("{count} Files"),
                        }),
                        items,
                    });
                }
                empty(
                    "No Matching Files",
                    format!(
                        "No file with these words was found with {index}. Files not indexed \
                         yet, and folders the index leaves out, cannot be found."
                    ),
                )
            }
        };
        ListView {
            search: SearchBar {
                placeholder: Some("Words inside files, or filter with kind: in: modified:…".into()),
                filtering: false,
                dropdown: None,
            },
            sections,
            empty: Some(empty_view),
            show_detail: true,
            loading,
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let target = self
            .rows
            .get(item_id)
            .cloned()
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let outcome = self
            .service
            .files()
            .act(&target, action_id, context, Place::View)?;
        if action_id == actions::TRASH && context.confirmed {
            // Stay in the list, without the file.
            self.searcher.clear();
            self.shown = None;
            return Ok(Outcome::Refresh);
        }
        Ok(outcome)
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        *lock(&self.notifier) = Some(notifier);
    }
}

impl Drop for SearchContentsView {
    fn drop(&mut self) {
        self.searcher.clear();
    }
}
