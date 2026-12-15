//! The "Search Files" screen: the file index searched as the user types, filtered by kind,
//! with details and image previews of the selected file. Before anything is typed it lists
//! recent files.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use spellbar_core::protocol::{
    EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView, SearchBar, TextRange, View,
};
use spellbar_core::{ActionContext, ActionError, Outcome, ViewController};
use spellbar_index::{IndexPhase, IndexStatus, Query};
use spellbar_platform::files::FileKind;

use super::actions::{self, FileHost as _, Place, Target};
use super::preview::{image_markdown, metadata};
use super::{FileSearch, KindFilter};

/// Most rows rendered at once; more words narrow the rest down.
const MAX_ROWS: usize = 100;
/// Recent files listed before anything is typed.
const RECENT_ROWS: usize = 30;

/// The file search screen.
#[derive(Debug)]
pub struct SearchFilesView {
    service: Arc<FileSearch>,
    filter: Option<KindFilter>,
    /// The search text it opens with.
    initial: String,
    /// The files of the latest rendering, by row ID.
    rows: HashMap<String, Target>,
}

impl SearchFilesView {
    /// A view over `service`'s index.
    pub fn new(service: Arc<FileSearch>) -> Self {
        Self {
            service,
            filter: None,
            initial: String::new(),
            rows: HashMap::new(),
        }
    }

    /// Opens with `query` in the search field, as when it runs as a fallback.
    #[must_use]
    pub fn with_query(mut self, query: &str) -> Self {
        query.clone_into(&mut self.initial);
        self
    }

    fn row(
        &mut self,
        path: &Path,
        name: String,
        is_dir: bool,
        highlights: &[std::ops::Range<u32>],
    ) -> ListItem {
        let key = path.to_string_lossy().into_owned();
        let folder = path
            .parent()
            .map(|parent| super::display_folder(parent, self.service.home()))
            .unwrap_or_default();
        let mut row = ListItem::new(key.clone(), name)
            .with_subtitle(folder.clone())
            .with_icon(Icon::File { path: key.clone() })
            .with_detail(ItemDetail {
                markdown: (!is_dir).then(|| image_markdown(path)).flatten(),
                metadata: metadata(path, &folder, is_dir),
            });
        row.actions = actions::actions(is_dir, true, self.service.services());
        row.match_ranges = highlights
            .iter()
            .map(|range| TextRange {
                start: range.start,
                end: range.end,
            })
            .collect();
        self.rows.insert(
            key,
            Target {
                path: path.to_path_buf(),
                is_dir,
            },
        );
        row
    }

    fn recent_rows(&mut self) -> Vec<ListItem> {
        let state = self.service.recent.state();
        let entries: Vec<_> = state
            .entries()
            .iter()
            .filter(|entry| self.filter.is_none_or(|filter| filter.accepts(entry.kind)))
            .take(RECENT_ROWS)
            .map(|entry| {
                (
                    entry.path.clone(),
                    entry.name.clone(),
                    entry.kind == FileKind::Folder,
                )
            })
            .collect();
        entries
            .into_iter()
            .map(|(path, name, is_dir)| self.row(&path, name, is_dir, &[]))
            .collect()
    }
}

/// `12345` as "12,345".
fn group_digits(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn empty_view(status: IndexStatus, query: &str, filtered: bool) -> EmptyView {
    let indexing = status.phase != IndexPhase::Ready;
    let (title, description) = if query.trim().is_empty() {
        (
            "Search Files".to_owned(),
            format!(
                "Type part of a name, or words from a name and its folders. {} files and \
                 folders indexed{}.",
                group_digits(status.entries),
                if indexing { " so far" } else { "" }
            ),
        )
    } else if indexing {
        (
            "Indexing Files…".to_owned(),
            format!(
                "{} files and folders indexed so far. Matches appear as they are found.",
                group_digits(status.entries)
            ),
        )
    } else if filtered {
        (
            "No Matching Files".to_owned(),
            "Try other words, or show every kind.".to_owned(),
        )
    } else {
        (
            "No Matching Files".to_owned(),
            "Try other words. Hidden files, caches and ignored files are not indexed.".to_owned(),
        )
    };
    EmptyView {
        title,
        description: Some(description),
        icon: Icon::Glyph {
            name: "file-search".into(),
        },
    }
}

impl ViewController for SearchFilesView {
    fn title(&self) -> String {
        "Search Files".into()
    }

    fn initial_query(&self) -> String {
        self.initial.clone()
    }

    fn render(&mut self, query: &str) -> View {
        self.rows.clear();
        let status = self.service.index.status();
        let text = query.trim();
        let section = if text.is_empty() {
            let items = self.recent_rows();
            ListSection {
                title: Some("Recent Files".into()),
                items,
            }
        } else {
            // The dropdown's kind wins over a `kind:` in the text.
            let mut query = Query::with_operators(text);
            if let Some(filter) = self.filter {
                query = query.with_kinds(filter.kinds());
            }
            let results = self.service.index.search(&query, MAX_ROWS);
            let items = results
                .matches
                .iter()
                .map(|found| {
                    self.row(
                        &found.path,
                        found.name.clone(),
                        found.is_dir,
                        &found.highlights,
                    )
                })
                .collect();
            ListSection {
                title: Some(match results.total {
                    1 => "1 Match".into(),
                    total if total > MAX_ROWS => {
                        format!("Best {MAX_ROWS} of {} Matches", group_digits(total))
                    }
                    total => format!("{} Matches", group_digits(total)),
                }),
                items,
            }
        };
        ListView {
            search: SearchBar {
                placeholder: Some("Search files, or filter with kind: in: modified: size:…".into()),
                filtering: false,
                dropdown: Some(KindFilter::dropdown(self.filter)),
            },
            sections: if section.items.is_empty() {
                Vec::new()
            } else {
                vec![section]
            },
            empty: Some(empty_view(status, text, self.filter.is_some())),
            show_detail: true,
            loading: status.phase != IndexPhase::Ready,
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
        let outcome = self.service.act(&target, action_id, context, Place::View)?;
        if action_id == actions::TRASH && context.confirmed {
            // Stay in the list, without the file.
            return Ok(Outcome::Refresh);
        }
        Ok(outcome)
    }

    fn set_dropdown(&mut self, value: &str) {
        self.filter = KindFilter::from_value(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_digits() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1000), "1,000");
        assert_eq!(group_digits(1_234_567), "1,234,567");
    }
}
