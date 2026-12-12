//! The "Recent Files" screen: recent files and folders by day, searchable by name and
//! folder, filterable by kind, with details of the selected one.

use std::sync::Arc;

use spellbar_core::protocol::{
    Accessory, EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView, Metadata, SearchBar,
    View,
};
use spellbar_core::{ActionContext, ActionError, Outcome, ViewController};

use super::{Entry, FileKind, RecentFiles, actions, icon};
use crate::files::{FileHost as _, FileServices, KindFilter as Filter, Place};
use crate::format::{absolute_time, format_bytes, local, now_ms, relative_time};

/// Most rows rendered at once. Searching finds the others.
const MAX_ROWS: usize = 250;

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
                "This system keeps no list of recent files. Files you open through Spellbar \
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
            let row = row(entry, now, self.service.services());
            match sections.last_mut() {
                Some((last, rows)) if *last == day => rows.push(row),
                _ => sections.push((day, vec![row])),
            }
        }
        ListView {
            search: SearchBar {
                placeholder: Some("Search recent files…".into()),
                filtering: false,
                dropdown: Some(Filter::dropdown(self.filter)),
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
        let state = self.service.state();
        let entry = state
            .get(item_id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let outcome = self.service.act(entry, action_id, context, Place::View)?;
        if action_id == crate::files::TRASH && context.confirmed {
            // Stay in the list, without the file.
            return Ok(Outcome::Refresh);
        }
        Ok(outcome)
    }

    fn set_dropdown(&mut self, value: &str) {
        self.filter = Filter::from_value(value);
    }
}

fn row(entry: &Entry, now: i64, services: &FileServices) -> ListItem {
    let mut item = ListItem::new(entry.key.clone(), entry.name.clone())
        .with_subtitle(entry.folder.clone())
        .with_icon(icon(entry))
        .with_accessory(Accessory::Text {
            text: relative_time(entry.used_at, now),
        })
        .with_detail(detail(entry));
    item.actions = actions(entry, services);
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
    metadata.push(label("Last Used", absolute_time(entry.used_at)));
    if !entry.applications.is_empty() {
        metadata.push(Metadata::Tags {
            title: "Opened With".into(),
            tags: entry.applications.clone(),
        });
    }
    if entry.opened_in_spellbar > 0 {
        metadata.push(label(
            "Opened in Spellbar",
            match entry.opened_in_spellbar {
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
}
