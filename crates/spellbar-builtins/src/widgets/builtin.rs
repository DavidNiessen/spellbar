//! Spellbar's own widgets: a clock, a world clock, the next events of the calendars, the
//! running timers, the latest clips and how busy the computer is. Each reads what the app
//! already keeps; none reaches the network.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use spellbar_core::protocol::widget::{
    ChartBody, ChartKind, ClockBody, ClockZone, GaugeBody, GaugeStyle, StatBody, Tile, TilesBody,
    TimerEntry, TimersBody, Tone, WidgetContent, WidgetInfo, WidgetListBody, WidgetListItem,
    WidgetSize,
};
use spellbar_core::{ActionOutcome, ActionSpec, Icon, ItemId};
use spellbar_store::ClipKind;

use super::{WidgetOutcome, WidgetSource};
use crate::calendar::Calendars;
use crate::clipboard::ClipboardService;
use crate::processes::ProcessSource;
use crate::timers::Timers;
use crate::timers::model::{Status, Timer};

/// Prefix of the IDs of built-in widgets: `builtin:<name>`.
pub const PREFIX: &str = "builtin:";
/// Zones of a new world clock.
const DEFAULT_ZONES: &str = "America/Los_Angeles, America/New_York, Europe/London, Asia/Tokyo";
/// Rows of the list widgets.
const ROWS: usize = 5;
/// Samples the system widget keeps for its charts.
const HISTORY: usize = 30;

/// Where the built-in widgets read from; any of them may be missing.
#[derive(Default)]
pub struct BuiltinSources {
    /// Timers and stopwatches.
    pub timers: Option<Arc<Timers>>,
    /// Clipboard history.
    pub clipboard: Option<Arc<ClipboardService>>,
    /// Calendars.
    pub calendars: Option<Arc<Calendars>>,
    /// Processes, for the system load.
    pub processes: Option<Arc<dyn ProcessSource>>,
}

impl std::fmt::Debug for BuiltinSources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuiltinSources").finish_non_exhaustive()
    }
}

/// The built-in widgets.
pub struct BuiltinWidgets {
    sources: BuiltinSources,
    /// The latest CPU and memory use, oldest first.
    load: Mutex<VecDeque<(f64, f64)>>,
}

impl std::fmt::Debug for BuiltinWidgets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuiltinWidgets").finish_non_exhaustive()
    }
}

struct Spec {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    glyph: &'static str,
    sizes: &'static [WidgetSize],
    /// How often it renders afresh; `None` when it changes only when shown.
    interval: Option<Duration>,
}

const SPECS: &[Spec] = &[
    Spec {
        name: "clock",
        title: "Clock",
        description: "The time and date here.",
        glyph: "clock",
        sizes: &[WidgetSize::Small, WidgetSize::Medium],
        interval: None,
    },
    Spec {
        name: "world-clock",
        title: "World Clock",
        description: "The time in other time zones; set them with the `zones` option.",
        glyph: "globe",
        sizes: &[WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large],
        interval: None,
    },
    Spec {
        name: "calendar",
        title: "Up Next",
        description: "The next events of your calendars.",
        glyph: "calendar",
        sizes: &[WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large],
        interval: Some(Duration::from_mins(1)),
    },
    Spec {
        name: "timers",
        title: "Timers",
        description: "Running timers and stopwatches.",
        glyph: "timer",
        sizes: &[WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large],
        interval: Some(Duration::from_secs(10)),
    },
    Spec {
        name: "clipboard",
        title: "Recent Clips",
        description: "What you copied last.",
        glyph: "clipboard",
        sizes: &[WidgetSize::Medium, WidgetSize::Large],
        interval: Some(Duration::from_secs(10)),
    },
    Spec {
        name: "system",
        title: "System",
        description: "CPU and memory use.",
        glyph: "cpu",
        sizes: &[WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large],
        interval: Some(Duration::from_secs(10)),
    },
];

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

fn open_item(id: &str, title: &str) -> ActionSpec {
    ActionSpec::new(format!("open:{id}"), title)
}

impl BuiltinWidgets {
    /// The widgets, reading from `sources`.
    pub fn new(sources: BuiltinSources) -> Self {
        Self {
            sources,
            load: Mutex::new(VecDeque::new()),
        }
    }

    fn clock(size: WidgetSize) -> WidgetContent {
        WidgetContent::new(ClockBody {
            zones: vec![ClockZone {
                label: "Local".into(),
                zone: None,
            }],
            seconds: size != WidgetSize::Small,
        })
    }

    fn world_clock(options: &BTreeMap<String, String>, size: WidgetSize) -> WidgetContent {
        let text = options.get("zones").map_or(DEFAULT_ZONES, String::as_str);
        let shown = match size {
            WidgetSize::Small => 2,
            WidgetSize::Medium => 4,
            WidgetSize::Large => 8,
        };
        let zones: Vec<ClockZone> = text
            .split(',')
            .map(str::trim)
            .filter(|zone| jiff::tz::TimeZone::get(zone).is_ok())
            .take(shown)
            .map(|zone| ClockZone {
                label: zone.rsplit('/').next().unwrap_or(zone).replace('_', " "),
                zone: Some(zone.to_owned()),
            })
            .collect();
        if zones.is_empty() {
            return WidgetContent::message(
                "Set time zones such as “Europe/Berlin” in widgets.toml",
                glyph("globe"),
            );
        }
        WidgetContent::new(ClockBody {
            zones,
            seconds: false,
        })
    }

    fn calendar(&self, size: WidgetSize, now: Timestamp) -> WidgetContent {
        let Some(calendars) = &self.sources.calendars else {
            return WidgetContent::message("Calendars are not available", glyph("calendar"));
        };
        if !calendars.enabled() {
            return WidgetContent::message(
                "Turn on calendars in Settings › Contacts & Calendar",
                glyph("calendar"),
            )
            .with_action(ActionSpec::new(
                "settings:contacts-calendar",
                "Open Settings",
            ));
        }
        let schedule = calendars.schedule();
        let mut upcoming: Vec<_> = schedule
            .events
            .iter()
            .filter(|event| event.end > now)
            .collect();
        upcoming.sort_by_key(|event| event.start);
        let zone = schedule.zone.clone();
        let time = |stamp: Timestamp, all_day: bool| {
            if all_day {
                return "All day".to_owned();
            }
            let local = stamp.to_zoned_datetime(zone.clone());
            let today = now.to_zoned_datetime(zone.clone()).date();
            if local.date() == today {
                local.strftime("%H:%M").to_string()
            } else {
                local.strftime("%a %H:%M").to_string()
            }
        };
        let actions = |content: WidgetContent| {
            content
                .with_action(open_item("calendar:schedule", "Open My Schedule"))
                .with_action(open_item("calendar:join-next-meeting", "Join Next Meeting"))
                .with_title("Up Next")
        };
        if size == WidgetSize::Small {
            let Some(next) = upcoming.first() else {
                return actions(WidgetContent::message(
                    "Nothing coming up",
                    glyph("calendar"),
                ));
            };
            return actions(WidgetContent::new(StatBody {
                value: time(next.start, next.all_day),
                label: Some(next.title.clone()),
                icon: glyph("calendar"),
                ..StatBody::default()
            }));
        }
        let items = upcoming
            .iter()
            .take(if size == WidgetSize::Large {
                ROWS * 2
            } else {
                ROWS
            })
            .map(|event| {
                let mut item = WidgetListItem::new(event.id.clone(), event.title.clone());
                item.accessory = Some(time(event.start, event.all_day));
                item.subtitle = (!event.location.is_empty()).then(|| event.location.clone());
                item.icon = schedule
                    .calendar_of(event)
                    .and_then(|calendar| calendar.color.clone())
                    .map_or_else(|| glyph("calendar"), |color| Icon::Color { color });
                item.actions = vec![open_item("calendar:schedule", "Open My Schedule")];
                item
            })
            .collect();
        actions(WidgetContent::new(WidgetListBody {
            items,
            empty: Some("Nothing coming up".into()),
        }))
    }

    fn timers(&self, size: WidgetSize) -> WidgetContent {
        let Some(timers) = &self.sources.timers else {
            return WidgetContent::message("Timers are not available", glyph("timer"));
        };
        let now = timers.now();
        let shown = match size {
            WidgetSize::Small => 1,
            WidgetSize::Medium => 3,
            WidgetSize::Large => 6,
        };
        let entries = timers
            .list()
            .into_iter()
            .filter(|timer| timer.status() != Status::Finished)
            .take(shown)
            .map(|timer| timer_entry(&timer, now))
            .collect();
        WidgetContent::new(TimersBody {
            timers: entries,
            empty: Some("No timers running".into()),
        })
        .with_title("Timers")
        .with_action(open_item("timers:list", "Open Timers"))
    }

    fn clipboard(&self, size: WidgetSize) -> WidgetContent {
        let Some(clipboard) = &self.sources.clipboard else {
            return WidgetContent::message("Clipboard history is turned off", glyph("clipboard"));
        };
        let rows = if size == WidgetSize::Large {
            ROWS * 2
        } else {
            ROWS
        };
        let items = clipboard
            .recent(rows)
            .into_iter()
            .map(|(id, title, kind)| {
                let mut item = WidgetListItem::new(id.to_string(), title);
                item.icon = glyph(match kind {
                    ClipKind::Link => "link",
                    ClipKind::Image => "image",
                    ClipKind::Files => "file",
                    ClipKind::Color => "palette",
                    ClipKind::Text | ClipKind::Html => "text",
                });
                if matches!(kind, ClipKind::Image | ClipKind::Files) {
                    item.actions = vec![open_item("clipboard:history", "Open Clipboard History")];
                } else {
                    item.actions = vec![
                        ActionSpec::new("copy", "Copy to Clipboard"),
                        open_item("clipboard:history", "Open Clipboard History"),
                    ];
                }
                item
            })
            .collect();
        WidgetContent::new(WidgetListBody {
            items,
            empty: Some("Nothing copied yet".into()),
        })
        .with_title("Recent Clips")
        .with_action(open_item("clipboard:history", "Open Clipboard History"))
    }

    fn system(&self, size: WidgetSize, fresh: bool) -> WidgetContent {
        let Some(processes) = &self.sources.processes else {
            return WidgetContent::message("The system load cannot be read", glyph("cpu"));
        };
        let history = {
            let mut history = self.load.lock().unwrap_or_else(PoisonError::into_inner);
            if (fresh || history.is_empty())
                && let Some(load) = processes.load()
            {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "memory in bytes stays far below 2^52"
                )]
                let memory = if load.memory_total == 0 {
                    0.0
                } else {
                    load.memory_used as f64 / load.memory_total as f64 * 100.0
                };
                history.push_back((f64::from(load.cpu), memory));
                while history.len() > HISTORY {
                    history.pop_front();
                }
            }
            history.clone()
        };
        let Some(&(cpu, memory)) = history.back() else {
            return WidgetContent::message("Measuring…", glyph("cpu"));
        };
        let tone = |percent: f64| {
            if percent >= 90.0 {
                Tone::Danger
            } else if percent >= 70.0 {
                Tone::Warning
            } else {
                Tone::Accent
            }
        };
        let percent = |value: f64| format!("{value:.0} %");
        let content = match size {
            WidgetSize::Small => WidgetContent::new(GaugeBody {
                value: cpu,
                min: 0.0,
                max: 100.0,
                label: Some("CPU".into()),
                text: Some(percent(cpu)),
                style: GaugeStyle::Ring,
                tone: tone(cpu),
            }),
            WidgetSize::Medium => WidgetContent::new(TilesBody {
                tiles: vec![
                    Tile {
                        value: percent(cpu),
                        label: "CPU".into(),
                        icon: glyph("cpu"),
                        tone: tone(cpu),
                    },
                    Tile {
                        value: percent(memory),
                        label: "Memory".into(),
                        icon: glyph("hard-drive"),
                        tone: tone(memory),
                    },
                ],
            }),
            WidgetSize::Large => WidgetContent::new(ChartBody {
                kind: ChartKind::Sparkline,
                points: history.iter().map(|(cpu, _)| *cpu).collect(),
                labels: Vec::new(),
                value: Some(percent(cpu)),
                label: Some(format!("CPU · memory {}", percent(memory))),
                tone: tone(cpu),
            }),
        };
        content
            .with_title("System")
            .with_action(open_item("processes:list", "Open Processes"))
    }

    fn timer_action(&self, row: &str, action: &str) -> Option<WidgetOutcome> {
        let timers = self.sources.timers.as_ref()?;
        let id: u64 = row.parse().ok()?;
        let done = match action {
            "pause" => timers.update(id, Timer::pause),
            "resume" => timers.update(id, Timer::resume),
            "remove" => timers.remove(id),
            _ => return None,
        };
        done.then_some(WidgetOutcome::Changed)
    }
}

/// A timer as the timers widget shows it.
#[expect(
    clippy::cast_precision_loss,
    reason = "times in milliseconds stay far below 2^52"
)]
fn timer_entry(timer: &Timer, now: i64) -> TimerEntry {
    let running = timer.status() == Status::Running;
    let mut actions = vec![if running {
        ActionSpec::new("pause", "Pause")
    } else {
        ActionSpec::new("resume", "Resume")
    }];
    actions.push(ActionSpec::new("remove", "Remove").destructive());
    let (ends_at_ms, started_at_ms, paused_ms) = match (timer.total_ms, running) {
        (Some(_), true) => (timer.ends_at_ms().map(|at| at as f64), None, None),
        (Some(_), false) => (None, None, timer.remaining_ms(now).map(|left| left as f64)),
        (None, true) => (
            None,
            Some((now - i64::try_from(timer.elapsed_ms(now)).unwrap_or(0)) as f64),
            None,
        ),
        (None, false) => (None, None, Some(timer.elapsed_ms(now) as f64)),
    };
    TimerEntry {
        id: timer.id.to_string(),
        label: timer.title(),
        ends_at_ms,
        started_at_ms,
        paused_ms,
        total_ms: timer.total_ms.map(|total| total as f64),
        actions,
    }
}

impl WidgetSource for BuiltinWidgets {
    fn prefix(&self) -> &'static str {
        PREFIX
    }

    fn catalog(&self) -> Vec<WidgetInfo> {
        SPECS
            .iter()
            .filter(|spec| match spec.name {
                "calendar" => self.sources.calendars.is_some(),
                "timers" => self.sources.timers.is_some(),
                "clipboard" => self.sources.clipboard.is_some(),
                "system" => self.sources.processes.is_some(),
                _ => true,
            })
            .map(|spec| WidgetInfo {
                id: format!("{PREFIX}{}", spec.name),
                title: spec.title.into(),
                description: Some(spec.description.into()),
                source: "Spellbar".into(),
                sizes: spec.sizes.to_vec(),
                icon: glyph(spec.glyph),
                canvas: false,
            })
            .collect()
    }

    fn interval(&self, widget: &str) -> Option<Duration> {
        SPECS
            .iter()
            .find(|spec| spec.name == widget)
            .and_then(|spec| spec.interval)
    }

    fn render(
        &self,
        _instance: &str,
        widget: &str,
        size: WidgetSize,
        options: &BTreeMap<String, String>,
        fresh: bool,
    ) -> WidgetContent {
        match widget {
            "clock" => Self::clock(size),
            "world-clock" => Self::world_clock(options, size),
            "calendar" => self.calendar(size, Timestamp::now()),
            "timers" => self.timers(size),
            "clipboard" => self.clipboard(size),
            "system" => self.system(size, fresh),
            other => WidgetContent::message(
                format!("This version of Spellbar has no widget “{other}”"),
                glyph("warning"),
            ),
        }
    }

    fn action(
        &self,
        _instance: &str,
        widget: &str,
        row: &str,
        action: &str,
    ) -> Option<WidgetOutcome> {
        if let Some(item) = action.strip_prefix("open:") {
            return Some(WidgetOutcome::RunItem(ItemId::from(item.to_owned())));
        }
        if let Some(page) = action.strip_prefix("settings:") {
            return Some(WidgetOutcome::OpenSettings(page.to_owned()));
        }
        match widget {
            "timers" => self.timer_action(row, action),
            "clipboard" if action == "copy" => {
                let text = self
                    .sources
                    .clipboard
                    .as_ref()?
                    .text_of(row.parse().ok()?)?;
                Some(WidgetOutcome::Outcome(
                    ActionOutcome::CopyText { text }.into(),
                ))
            }
            _ => None,
        }
    }
}
