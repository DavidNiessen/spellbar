//! The "Recent Files" screen: recent files and folders by day, searchable by name and
//! folder, filterable by kind, with details of the selected one.

use std::sync::Arc;

use glinto_core::protocol::{
    Accessory, EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView, Metadata, SearchBar,
    SearchDropdown, View,
};
use glinto_core::{ActionContext, ActionError, DropdownOption, Outcome, ViewController};

use super::{Entry, FileKind, OPEN, RecentFiles, actions, icon};
use crate::format::{absolute_time, format_bytes, local, now_ms, relative_time};

/// Most rows rendered at once. Searching finds the others.
const MAX_ROWS: usize = 250;

/// Dropdown value for every kind.
const ALL_KINDS: &str = "all";

/// The kinds the dropdown filters by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    Documents,
    Images,
    Media,
    Code,
    Archives,
    Folders,
}

impl Filter {
    const ALL: [Self; 6] = [
        Self::Documents,
        Self::Images,
        Self::Media,
        Self::Code,
        Self::Archives,
        Self::Folders,
    ];

    fn value(self) -> &'static str {
        match self {
            Self::Documents => "documents",
            Self::Images => "images",
            Self::Media => "media",
            Self::Code => "code",
            Self::Archives => "archives",
            Self::Folders => "folders",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Documents => "Documents",
            Self::Images => "Images",
            Self::Media => "Audio & Video",
            Self::Code => "Code",
            Self::Archives => "Archives",
            Self::Folders => "Folders",
        }
    }

    fn from_value(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|filter| filter.value() == value)
    }

    fn accepts(self, kind: FileKind) -> bool {
        match self {
            Self::Documents => kind == FileKind::Document,
            Self::Images => kind == FileKind::Image,
            Self::Media => matches!(kind, FileKind::Audio | FileKind::Video),
            Self::Code => kind == FileKind::Code,
            Self::Archives => kind == FileKind::Archive,
            Self::Folders => kind == FileKind::Folder,
        }
    }
}

/// The day groups of the list, newest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Day {
    Today,
    Yesterday,
    ThisWeek,
    Earlier,
}

impl Day {
    fn of(used_at: i64, now: i64) -> Self {
        let (Some(then), Some(today)) = (local(used_at), local(now)) else {
            return Self::Earlier;
        };
        let days = (today.date() - then.date()).get_days();
        match days {
            ..=0 => Self::Today,
            1 => Self::Yesterday,
            2..7 => Self::ThisWeek,
            _ => Self::Earlier,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Yesterday => "Yesterday",
            Self::ThisWeek => "Previous 7 Days",
            Self::Earlier => "Earlier",
        }
    }
}

/// The recent files screen.
#[derive(Debug)]
pub struct RecentFilesView {
    service: Arc<RecentFiles>,
    filter: Option<Filter>,
}

impl RecentFilesView {
    /// A view over `service`'s entries. Merges in what was opened from root search since
    /// the entries were last built.
    pub fn new(service: Arc<RecentFiles>) -> Self {
        service.rebuild();
        Self {
            service,
            filter: None,
        }
    }

    fn empty(&self, query: &str) -> EmptyView {
        let (title, description) = if !query.trim().is_empty() || self.filter.is_some() {
            ("No Matching Files", "Try other words, or show every kind.")
        } else if self.service.is_available() {
            (
                "No Recent Files",
                "Files and folders you open show up here.",
            )
        } else {
            (
                "No Recent Files",
                "This system keeps no list of recent files. Files you open through Glinto \
                 show up here.",
            )
        };
        EmptyView {
            title: title.into(),
            description: Some(description.into()),
            icon: Icon::Glyph {
                name: "history".into(),
            },
        }
    }
}

impl ViewController for RecentFilesView {
    fn title(&self) -> String {
        "Recent Files".into()
    }

    fn render(&mut self, query: &str) -> View {
        let now = now_ms();
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let state = self.service.state();
        let mut sections: Vec<(Day, Vec<ListItem>)> = Vec::new();
        for entry in state
            .entries()
            .iter()
            .filter(|entry| self.filter.is_none_or(|filter| filter.accepts(entry.kind)))
            .filter(|entry| {
                words
                    .iter()
                    .all(|word| entry.haystack.contains(word.as_str()))
            })
            .take(MAX_ROWS)
        {
            let day = Day::of(entry.used_at, now);
            let row = row(entry, now);
            match sections.last_mut() {
                Some((last, rows)) if *last == day => rows.push(row),
                _ => sections.push((day, vec![row])),
            }
        }
        ListView {
            search: SearchBar {
                placeholder: Some("Search recent files…".into()),
                filtering: false,
                dropdown: Some(SearchDropdown {
                    tooltip: "Kind".into(),
                    options: std::iter::once(DropdownOption::new(ALL_KINDS, "All Kinds"))
                        .chain(
                            Filter::ALL
                                .into_iter()
                                .map(|filter| DropdownOption::new(filter.value(), filter.title())),
                        )
                        .collect(),
                    value: self.filter.map_or(ALL_KINDS, Filter::value).into(),
                }),
            },
            sections: sections
                .into_iter()
                .map(|(day, items)| ListSection {
                    title: Some(day.title().into()),
                    items,
                })
                .collect(),
            empty: Some(self.empty(query)),
            show_detail: true,
            loading: false,
            selected: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let state = self.service.state();
        let entry = state
            .get(item_id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let outcome = self.service.act(entry, action_id)?;
        if action_id == OPEN {
            self.service.record_open(entry);
        }
        Ok(outcome.into())
    }

    fn set_dropdown(&mut self, value: &str) {
        self.filter = Filter::from_value(value);
    }
}

fn row(entry: &Entry, now: i64) -> ListItem {
    let mut item = ListItem::new(entry.key.clone(), entry.name.clone())
        .with_subtitle(entry.folder.clone())
        .with_icon(icon(entry))
        .with_accessory(Accessory::Text {
            text: relative_time(entry.used_at, now),
        })
        .with_detail(detail(entry));
    item.actions = actions(entry);
    item
}

fn detail(entry: &Entry) -> ItemDetail {
    let label = |title: &str, text: String| Metadata::Label {
        title: title.into(),
        text,
    };
    let mut metadata = vec![
        label("Name", entry.name.clone()),
        label("Where", entry.folder.clone()),
        label(
            "Kind",
            match &entry.mime_type {
                Some(mime_type) if entry.kind != FileKind::Folder => {
                    format!("{} ({mime_type})", entry.kind.label())
                }
                _ => entry.kind.label().into(),
            },
        ),
    ];
    if let Some(size) = entry.size {
        metadata.push(label("Size", format_bytes(size)));
    }
    if let Some(modified) = entry.modified {
        metadata.push(label("Modified", absolute_time(modified)));
    }
    metadata.push(Metadata::Separator);
    metadata.push(label("Last Opened", absolute_time(entry.used_at)));
    if !entry.applications.is_empty() {
        metadata.push(Metadata::Tags {
            title: "Opened With".into(),
            tags: entry.applications.clone(),
        });
    }
    if entry.opened_in_glinto > 0 {
        metadata.push(label(
            "Opened in Glinto",
            match entry.opened_in_glinto {
                1 => "Once".into(),
                n => format!("{n} times"),
            },
        ));
    }
    ItemDetail {
        markdown: None,
        metadata,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_group_by_local_calendar_day() {
        let now = jiff::Timestamp::now().as_millisecond();
        let day = 86_400_000;
        assert_eq!(Day::of(now, now), Day::Today);
        assert_eq!(Day::of(now + day, now), Day::Today);
        assert_eq!(Day::of(now - 3 * day, now), Day::ThisWeek);
        assert_eq!(Day::of(now - 30 * day, now), Day::Earlier);
        assert!(matches!(
            Day::of(now - day, now),
            Day::Yesterday | Day::ThisWeek
        ));
    }

    #[test]
    fn filters_group_kinds() {
        assert!(Filter::Media.accepts(FileKind::Audio));
        assert!(Filter::Media.accepts(FileKind::Video));
        assert!(!Filter::Documents.accepts(FileKind::Code));
        for filter in Filter::ALL {
            assert_eq!(Filter::from_value(filter.value()), Some(filter));
        }
        assert_eq!(Filter::from_value(ALL_KINDS), None);
    }
}
