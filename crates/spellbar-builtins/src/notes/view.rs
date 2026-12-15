//! Search Notes: every note, pinned and recent first, searched by title and text, with the
//! note's Markdown in the detail pane. Typing a title that no note has offers to create it.

use std::sync::Arc;

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView,
    Metadata, SearchBar, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, ViewController, ViewNotifier,
};

use super::{NoteSummary, Notes, markdown, note_actions};

/// Row ID of the "Create Note" row.
const CREATE: &str = "\u{0}create";
/// Most notes listed.
const LIMIT: usize = 200;
/// Longest Markdown shown in the detail pane, in characters.
const DETAIL_CHARS: usize = 6_000;

/// The Search Notes list.
#[derive(Debug)]
pub struct SearchNotesView {
    notes: Arc<Notes>,
}

impl SearchNotesView {
    /// A list of `notes`.
    pub fn new(notes: Arc<Notes>) -> Self {
        Self { notes }
    }

    fn row(&self, note: &NoteSummary, line: Option<String>) -> ListItem {
        let icon = Icon::Glyph {
            name: if note.daily {
                "calendar-days"
            } else {
                "sticky-note"
            }
            .into(),
        };
        let mut row = ListItem::new(note.id.clone(), note.title.clone()).with_icon(icon);
        if let Some(line) =
            line.or_else(|| (!note.excerpt.is_empty()).then(|| note.excerpt.clone()))
        {
            row = row.with_subtitle(line);
        }
        if note.pinned {
            row = row.with_accessory(Accessory::Tag {
                text: "Pinned".into(),
            });
        }
        if note.tasks_total > 0 {
            row = row.with_accessory(Accessory::Text {
                text: format!("☑ {}/{}", note.tasks_done, note.tasks_total),
            });
        }
        row = row.with_accessory(Accessory::Text {
            text: crate::format::relative_time(note.modified_ms, crate::format::now_ms()),
        });
        for action in note_actions(note.pinned) {
            row = row.with_action(action);
        }
        row.detail = Some(self.detail(note));
        row
    }

    fn detail(&self, note: &NoteSummary) -> ItemDetail {
        let text = self.notes.library.text(&note.id).unwrap_or_default();
        let shown: String = if text.chars().count() > DETAIL_CHARS {
            let mut cut: String = text.chars().take(DETAIL_CHARS).collect();
            cut.push_str("\n\n…");
            cut
        } else {
            text.clone()
        };
        let mut metadata = vec![
            Metadata::Label {
                title: "Modified".into(),
                text: crate::format::absolute_time(note.modified_ms),
            },
            Metadata::Label {
                title: "Words".into(),
                text: markdown::word_count(&text).to_string(),
            },
        ];
        if note.tasks_total > 0 {
            metadata.push(Metadata::Label {
                title: "Tasks".into(),
                text: format!("{} of {} done", note.tasks_done, note.tasks_total),
            });
        }
        metadata.push(Metadata::Label {
            title: "File".into(),
            text: note.id.clone(),
        });
        ItemDetail {
            markdown: Some(shown),
            metadata,
        }
    }
}

impl ViewController for SearchNotesView {
    fn title(&self) -> String {
        "Search Notes".into()
    }

    fn render(&mut self, query: &str) -> View {
        let query = query.trim();
        let found = self.notes.library.search(query, LIMIT);
        // Only notes have a preview: beside a lone Create row the pane would stay empty.
        let show_detail = !found.is_empty();
        let mut sections = Vec::new();
        if query.is_empty() {
            let (pinned, rest): (Vec<_>, Vec<_>) =
                found.into_iter().partition(|(note, _)| note.pinned);
            for (title, notes) in [("Pinned", pinned), ("Notes", rest)] {
                if notes.is_empty() {
                    continue;
                }
                sections.push(ListSection {
                    title: Some(title.into()),
                    items: notes
                        .into_iter()
                        .map(|(note, line)| self.row(&note, line))
                        .collect(),
                });
            }
        } else {
            let exact = found
                .iter()
                .any(|(note, _)| note.title.eq_ignore_ascii_case(query));
            let mut items: Vec<ListItem> = found
                .into_iter()
                .map(|(note, line)| self.row(&note, line))
                .collect();
            if !exact {
                items.push(
                    ListItem::new(CREATE, format!("Create Note “{query}”"))
                        .with_icon(Icon::Glyph {
                            name: "square-pen".into(),
                        })
                        .with_action(Action::new("create", "Create Note").with_shortcut("Enter")),
                );
            }
            sections.push(ListSection { title: None, items });
        }
        ListView {
            search: SearchBar {
                placeholder: Some("Search notes, or type a title to create one…".into()),
                filtering: false,
                dropdown: None,
            },
            sections,
            empty: Some(EmptyView {
                title: "No Notes Yet".into(),
                description: Some("Type a title and press ↵ to write your first note.".into()),
                icon: Icon::Glyph {
                    name: "sticky-note".into(),
                },
            }),
            show_detail,
            loading: false,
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
        if item_id == CREATE {
            let title = context.query.trim();
            let file = self
                .notes
                .create((!title.is_empty()).then_some(title), "")
                .map_err(ActionError::Failed)?;
            self.notes.host.open(Some(&file.summary.id), false);
            return Ok(ActionOutcome::Close.into());
        }
        self.notes.perform(item_id, action_id, context)
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.notes.attach(notifier);
    }
}
