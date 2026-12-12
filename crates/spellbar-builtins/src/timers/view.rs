//! The Timers list: running, paused and finished timers, counting live. Typing a duration
//! offers to start a timer for it.

use std::sync::Arc;

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, EmptyView, Icon, ListItem, ListSection, ListView, SearchBar,
    View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, ViewController, ViewNotifier,
};

use super::model::{self, Status, Timer};
use super::{Timers, face, parse, parse_id, started_message};

const TOGGLE: &str = "toggle";
const RESTART: &str = "restart";
const CANCEL: &str = "cancel";
const CLEAR_FINISHED: &str = "clear-finished";
const START: &str = "start";
/// Row ID of the "Start … Timer" row for a typed duration.
const NEW: &str = "new";

/// The Timers list.
#[derive(Debug)]
pub struct TimersView {
    timers: Arc<Timers>,
}

impl TimersView {
    /// A list of `timers`.
    pub fn new(timers: Arc<Timers>) -> Self {
        Self { timers }
    }
}

fn row(timer: &Timer, now: i64) -> ListItem {
    let status = timer.status();
    let kind = if timer.is_stopwatch() {
        // An unlabelled stopwatch is already titled "Stopwatch".
        if timer.label.is_empty() {
            "Counting up"
        } else {
            "Stopwatch"
        }
        .to_owned()
    } else {
        timer
            .total_ms
            .map(|total| format!("{} timer", model::describe(total)))
            .unwrap_or_default()
    };
    let subtitle = match status {
        Status::Running => match timer.ends_at_ms().and_then(crate::format::local) {
            Some(end) => format!("{kind} · ends at {}", end.strftime("%H:%M")),
            None => kind,
        },
        Status::Paused => format!("{kind} · paused"),
        Status::Finished => match timer.finished_at_ms.and_then(crate::format::local) {
            Some(end) => format!("{kind} · ended at {}", end.strftime("%H:%M")),
            None => kind,
        },
    };
    let mut item = ListItem::new(timer.id.to_string(), timer.title())
        .with_subtitle(subtitle)
        .with_icon(Icon::Glyph {
            name: if timer.pomodoro { "hourglass" } else { "timer" }.into(),
        })
        .with_keywords([timer.label.clone()])
        .with_accessory(Accessory::Text {
            text: face(timer, now),
        });
    if status == Status::Paused {
        item = item.with_accessory(Accessory::Tag {
            text: "Paused".into(),
        });
    }
    let toggle = match status {
        Status::Running => Some("Pause"),
        Status::Paused => Some("Resume"),
        Status::Finished => None,
    };
    if let Some(title) = toggle {
        item = item.with_action(Action::new(TOGGLE, title).with_shortcut("Enter"));
    }
    let restart = Action::new(RESTART, "Restart");
    item = item.with_action(if toggle.is_some() {
        restart.with_shortcut("mod+r")
    } else {
        restart.with_shortcut("Enter")
    });
    let cancel = Action::new(
        CANCEL,
        if status == Status::Finished {
            "Dismiss"
        } else {
            "Cancel"
        },
    )
    .with_shortcut("ctrl+x")
    .destructive();
    item = item.with_action(cancel);
    if status == Status::Finished {
        item = item.with_action(Action::new(CLEAR_FINISHED, "Dismiss All Finished"));
    }
    item
}

impl ViewController for TimersView {
    fn title(&self) -> String {
        "Timers".into()
    }

    fn render(&mut self, query: &str) -> View {
        let now = self.timers.now();
        let needle = query.trim().to_lowercase();
        let mut sections = Vec::new();
        if let Some(request) = parse::parse(query) {
            let title = match request.when {
                parse::When::In(duration) => format!(
                    "Start {} Timer",
                    model::describe(u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
                ),
                parse::When::At { hour, minute } => {
                    format!("Start Timer Until {hour:02}:{minute:02}")
                }
            };
            let mut new = ListItem::new(NEW, title)
                .with_icon(Icon::Glyph {
                    name: "plus".into(),
                })
                .with_action(Action::new(START, "Start Timer").with_shortcut("Enter"));
            if !request.label.is_empty() {
                new = new.with_subtitle(request.label);
            }
            sections.push(ListSection {
                title: None,
                items: vec![new],
            });
        }
        let timers = self.timers.list();
        // A typed duration lists every timer below the row that starts it.
        let starts_one = !sections.is_empty();
        let matches = |timer: &&Timer| {
            needle.is_empty() || starts_one || timer.title().to_lowercase().contains(&needle)
        };
        for (status, title) in [
            (Status::Running, "Running"),
            (Status::Paused, "Paused"),
            (Status::Finished, "Finished"),
        ] {
            let items: Vec<ListItem> = timers
                .iter()
                .filter(|timer| timer.status() == status)
                .filter(matches)
                .map(|timer| row(timer, now))
                .collect();
            if !items.is_empty() {
                sections.push(ListSection {
                    title: Some(title.into()),
                    items,
                });
            }
        }
        ListView {
            search: SearchBar {
                placeholder: Some("Search timers, or type 5m to start one…".into()),
                filtering: false,
                dropdown: None,
            },
            sections,
            empty: Some(EmptyView {
                title: "No Timers".into(),
                description: Some(
                    "Type a duration such as 10m tea or at 14:30 to start one.".into(),
                ),
                icon: Icon::Glyph {
                    name: "timer".into(),
                },
            }),
            show_detail: false,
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
        if item_id == NEW {
            let request = parse::parse(&context.query)
                .ok_or_else(|| ActionError::Failed(super::NOT_A_DURATION.into()))?;
            let timer = self.timers.start(&request).map_err(ActionError::Failed)?;
            return Ok(ActionOutcome::Hud {
                message: started_message(&timer),
            }
            .into());
        }
        let id = parse_id(item_id).ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
        if action_id == CLEAR_FINISHED {
            self.timers.clear_finished();
            return Ok(Outcome::Refresh);
        }
        let found = match action_id {
            TOGGLE => self.timers.update(id, |timer, now| match timer.status() {
                Status::Running => timer.pause(now),
                Status::Paused => timer.resume(now),
                Status::Finished => {}
            }),
            RESTART => self.timers.update(id, Timer::restart),
            CANCEL => self.timers.remove(id),
            other => {
                return Err(ActionError::Unsupported {
                    item: item_id.into(),
                    action: other.into(),
                });
            }
        };
        if found {
            Ok(Outcome::Refresh)
        } else {
            Err(ActionError::ItemNotFound(item_id.into()))
        }
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.timers.attach(notifier);
    }
}
