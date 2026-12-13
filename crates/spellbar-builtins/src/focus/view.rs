//! Focus History: what was focused on today, this week and before, with the totals on top.

use std::sync::Arc;

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView,
    Metadata, SearchBar, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, Outcome, ViewController, ViewNotifier,
};

use super::{Focus, Session, model};

const AGAIN: &str = "again";
const FORGET: &str = "forget";
const CLEAR: &str = "clear";
/// Row IDs of the summary rows start with this.
const SUMMARY: &str = "summary:";

/// The Focus History list.
#[derive(Debug)]
pub struct FocusHistoryView {
    focus: Arc<Focus>,
}

impl FocusHistoryView {
    /// The history of `focus`.
    pub fn new(focus: Arc<Focus>) -> Self {
        Self { focus }
    }
}

/// The local date of `ms`, as `YYYY-MM-DD` for grouping.
fn day(ms: i64) -> Option<jiff::civil::Date> {
    crate::format::local(ms).map(|time| time.date())
}

fn totals(sessions: &[&Session], now: i64) -> (u64, usize, usize) {
    let focused = sessions.iter().map(|session| session.focused_ms(now)).sum();
    let completed = sessions.iter().filter(|session| session.completed).count();
    (focused, sessions.len(), completed)
}

fn summary_row(id: &str, title: &str, sessions: &[&Session], now: i64) -> ListItem {
    let (focused, count, completed) = totals(sessions, now);
    let distractions: u32 = sessions.iter().map(|session| session.distractions).sum();
    let mut item = ListItem::new(format!("{SUMMARY}{id}"), title)
        .with_subtitle(format!(
            "{} session{}, {completed} completed · {distractions} distraction{}",
            count,
            if count == 1 { "" } else { "s" },
            if distractions == 1 { "" } else { "s" }
        ))
        .with_icon(Icon::Glyph {
            name: "activity".into(),
        })
        .with_accessory(Accessory::Text {
            text: model::describe(focused),
        });
    let average = u64::try_from(count)
        .ok()
        .filter(|count| *count > 0)
        .map_or(0, |count| focused / count);
    let detail = ItemDetail {
        markdown: Some(format!("## {} focused", model::describe(focused))),
        metadata: vec![
            Metadata::Label {
                title: "Sessions".into(),
                text: count.to_string(),
            },
            Metadata::Label {
                title: "Completed".into(),
                text: completed.to_string(),
            },
            Metadata::Label {
                title: "Average Session".into(),
                text: model::describe(average),
            },
            Metadata::Label {
                title: "Distractions".into(),
                text: distractions.to_string(),
            },
        ],
    };
    item.detail = Some(detail);
    item
}

fn row(session: &Session, now: i64) -> ListItem {
    let focused = session.focused_ms(now);
    let mut parts = vec![format!(
        "{} of {}",
        model::describe(focused),
        model::describe(session.planned_ms)
    )];
    if let Some(preset) = &session.preset_name {
        parts.push(preset.clone());
    }
    if session.distractions > 0 {
        parts.push(format!(
            "{} distraction{}",
            session.distractions,
            if session.distractions == 1 { "" } else { "s" }
        ));
    }
    // Today's sessions by their time, earlier ones by their day; the detail has both.
    let today = day(session.started_ms) == day(now);
    let when = crate::format::local(session.started_ms)
        .map(|at| {
            at.strftime(if today { "%H:%M" } else { "%b %-d" })
                .to_string()
        })
        .unwrap_or_default();
    let mut item = ListItem::new(session.id.to_string(), session.title())
        .with_subtitle(parts.join(" · "))
        .with_icon(Icon::Glyph {
            name: "target".into(),
        })
        .with_keywords([session.preset_name.clone().unwrap_or_default()])
        .with_accessory(Accessory::Tag {
            text: if session.completed {
                "Completed"
            } else {
                "Ended Early"
            }
            .into(),
        })
        .with_accessory(Accessory::Text { text: when })
        .with_action(Action::new(AGAIN, "Start Again").with_shortcut("Enter"))
        .with_action(
            Action::new(FORGET, "Remove From History")
                .with_shortcut("ctrl+x")
                .destructive(),
        )
        .with_action(Action::new(CLEAR, "Clear History").destructive());
    let mut metadata = vec![
        Metadata::Label {
            title: "Started".into(),
            text: crate::format::absolute_time(session.started_ms),
        },
        Metadata::Label {
            title: "Focused".into(),
            text: model::describe(focused),
        },
        Metadata::Label {
            title: "Planned".into(),
            text: model::describe(session.planned_ms),
        },
        Metadata::Label {
            title: "Paused".into(),
            text: model::describe(session.paused_ms),
        },
        Metadata::Label {
            title: "Distractions".into(),
            text: session.distractions.to_string(),
        },
    ];
    if let Some(preset) = &session.preset_name {
        metadata.push(Metadata::Label {
            title: "Preset".into(),
            text: preset.clone(),
        });
    }
    item.detail = Some(ItemDetail {
        markdown: None,
        metadata,
    });
    item
}

impl ViewController for FocusHistoryView {
    fn title(&self) -> String {
        "Focus History".into()
    }

    fn render(&mut self, query: &str) -> View {
        let now = self.focus.now();
        let needle = query.trim().to_lowercase();
        let history = self.focus.history();
        let matching: Vec<&Session> = history
            .iter()
            .filter(|session| {
                needle.is_empty()
                    || session.title().to_lowercase().contains(&needle)
                    || session
                        .preset_name
                        .as_deref()
                        .is_some_and(|preset| preset.to_lowercase().contains(&needle))
            })
            .collect();
        let today = day(now);
        let week_start = today.and_then(|today| {
            today
                .checked_sub(
                    jiff::Span::new().days(i64::from(today.weekday().to_monday_zero_offset())),
                )
                .ok()
        });
        let in_today: Vec<&Session> = matching
            .iter()
            .copied()
            .filter(|session| day(session.started_ms) == today)
            .collect();
        let in_week: Vec<&Session> = matching
            .iter()
            .copied()
            .filter(|session| {
                day(session.started_ms)
                    .zip(week_start)
                    .is_some_and(|(date, start)| date >= start)
            })
            .collect();

        let mut sections = Vec::new();
        if !matching.is_empty() {
            sections.push(ListSection {
                title: Some("Summary".into()),
                items: vec![
                    summary_row("today", "Today", &in_today, now),
                    summary_row("week", "This Week", &in_week, now),
                    summary_row("all", "All Time", &matching, now),
                ],
            });
        }
        let earlier: Vec<&Session> = matching
            .iter()
            .copied()
            .filter(|session| day(session.started_ms) != today)
            .collect();
        for (title, sessions) in [("Today", in_today), ("Earlier", earlier)] {
            if sessions.is_empty() {
                continue;
            }
            sections.push(ListSection {
                title: Some(title.into()),
                items: sessions.iter().map(|session| row(session, now)).collect(),
            });
        }
        ListView {
            search: SearchBar {
                placeholder: Some("Search past sessions…".into()),
                filtering: false,
                dropdown: None,
            },
            sections,
            empty: Some(EmptyView {
                title: "No Focus Sessions Yet".into(),
                description: Some(
                    "Start one with Start Focus Session, or type “focus 25m” and a goal.".into(),
                ),
                icon: Icon::Glyph {
                    name: "target".into(),
                },
            }),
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
        if action_id == CLEAR {
            if !context.confirmed {
                return Ok(ActionOutcome::Confirm {
                    confirmation: Confirmation {
                        title: "Clear the focus history?".into(),
                        message: Some("Every past session is removed.".into()),
                        confirm_title: "Clear History".into(),
                        destructive: true,
                    },
                }
                .into());
            }
            self.focus.clear_history();
            return Ok(Outcome::Refresh);
        }
        let id: u64 = item_id
            .parse()
            .map_err(|_| ActionError::ItemNotFound(item_id.into()))?;
        let session = self
            .focus
            .history()
            .into_iter()
            .find(|session| session.id == id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
        match action_id {
            AGAIN => {
                let started = self
                    .focus
                    .start(
                        &session.goal,
                        Some(session.planned_ms),
                        Some(session.preset.as_deref().unwrap_or(super::NO_PRESET)),
                    )
                    .map_err(ActionError::Failed)?;
                Ok(ActionOutcome::Hud {
                    message: super::started_message(&started, self.focus.now()),
                }
                .into())
            }
            FORGET => {
                self.focus.forget(id);
                Ok(Outcome::Refresh)
            }
            other => Err(ActionError::Unsupported {
                item: item_id.into(),
                action: other.into(),
            }),
        }
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.focus.attach(notifier);
    }
}
