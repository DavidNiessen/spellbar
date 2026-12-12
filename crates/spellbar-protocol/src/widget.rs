//! Widgets (EXT-5): small live cards the bar shows in its widget row, and the desktop and the
//! dock show in windows of their own.
//!
//! A widget renders a [`WidgetContent`]: an optional title, one template [`WidgetBody`] and the
//! actions of the card. Built-in widgets produce it in Rust and plugins from `@spellbar/api`'s
//! `Widget` components; every surface draws it with Spellbar's own components, so widgets are
//! themed and accessible and none can inject markup. Only [`WidgetBody::Canvas`] shows content
//! the widget draws itself, in a sandboxed frame (see the extensions spec, section 5).
//!
//! Times are milliseconds since the Unix epoch as `f64`, which TypeScript reads as a number.

use serde::{Deserialize, Serialize};

use crate::ui::{ActionSpec, Icon};

/// The size of a widget in the 12-column widget row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum WidgetSize {
    /// 3 columns.
    Small,
    /// 6 columns.
    Medium,
    /// 12 columns.
    Large,
}

impl WidgetSize {
    /// Every size, smallest first.
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    /// Columns of the 12-column row it takes.
    pub fn columns(self) -> u8 {
        match self {
            Self::Small => 3,
            Self::Medium => 6,
            Self::Large => 12,
        }
    }

    /// The manifest and file spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }
}

/// The color role a value is drawn in; themes decide the colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum Tone {
    /// The text color.
    #[default]
    Neutral,
    /// The accent color.
    Accent,
    /// Good news.
    Success,
    /// Needs attention.
    Warning,
    /// Something is wrong.
    Danger,
}

/// What a widget shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct WidgetContent {
    /// The card's heading; the widget's title from the catalogue when left out.
    pub title: Option<String>,
    /// The template and its data.
    pub body: WidgetBody,
    /// Actions of the card: the first runs on ↵ or a click, the others are in its menu.
    pub actions: Vec<ActionSpec>,
}

impl WidgetContent {
    /// Content with `body` and nothing else.
    pub fn new(body: impl Into<WidgetBody>) -> Self {
        Self {
            title: None,
            body: body.into(),
            actions: Vec::new(),
        }
    }

    /// Sets the heading.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Adds an action.
    #[must_use]
    pub fn with_action(mut self, action: ActionSpec) -> Self {
        self.actions.push(action);
        self
    }

    /// A card that says why the widget cannot show anything.
    pub fn message(message: impl Into<String>, icon: Icon) -> Self {
        Self::new(EmptyBody {
            message: message.into(),
            icon,
        })
    }
}

/// The templates (extensions spec, section 5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum WidgetBody {
    /// One big number with a label.
    Stat(StatBody),
    /// A grid of small labelled values.
    Tiles(TilesBody),
    /// A value within a range, as a ring or a bar.
    Gauge(GaugeBody),
    /// A series of numbers as a line, bars or a sparkline.
    Chart(ChartBody),
    /// A few rows, each with its own actions.
    List(WidgetListBody),
    /// An image of the plugin, or a `media:` image of the app.
    Image(ImageBody),
    /// Markdown text, rendered without raw HTML.
    Text(TextBody),
    /// The time in one or more time zones; the surface ticks it.
    Clock(ClockBody),
    /// Countdowns and stopwatches; the surface ticks them.
    Timers(TimersBody),
    /// Nothing to show, with the reason.
    Empty(EmptyBody),
    /// Content the widget draws itself in a sandboxed frame.
    Canvas(CanvasBody),
}

macro_rules! body_from {
    ($($variant:ident($body:ty)),* $(,)?) => {
        $(impl From<$body> for WidgetBody {
            fn from(body: $body) -> Self {
                Self::$variant(body)
            }
        })*
    };
}

body_from!(
    Stat(StatBody),
    Tiles(TilesBody),
    Gauge(GaugeBody),
    Chart(ChartBody),
    List(WidgetListBody),
    Image(ImageBody),
    Text(TextBody),
    Clock(ClockBody),
    Timers(TimersBody),
    Empty(EmptyBody),
    Canvas(CanvasBody),
);

/// Which way a value went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum TrendDirection {
    /// Up.
    Up,
    /// Down.
    Down,
    /// Unchanged.
    Flat,
}

/// A change shown under a value, such as "+12 % this week".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Trend {
    /// Which way.
    pub direction: TrendDirection,
    /// What changed.
    pub text: String,
    /// Whether the change is good news, bad news or neither.
    pub tone: Tone,
}

/// One big number with a label.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct StatBody {
    /// The value, formatted: "42", "3.4 GB".
    pub value: String,
    /// What it counts.
    pub label: Option<String>,
    /// A unit drawn smaller after the value.
    pub unit: Option<String>,
    /// How it changed.
    pub trend: Option<Trend>,
    /// An icon beside the label.
    pub icon: Icon,
    /// The value's color.
    pub tone: Tone,
}

/// One tile of a [`TilesBody`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Tile {
    /// The value, formatted.
    pub value: String,
    /// What it is.
    pub label: String,
    /// An icon beside the label.
    pub icon: Icon,
    /// The value's color.
    pub tone: Tone,
}

/// A grid of small labelled values.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TilesBody {
    /// The tiles, row by row.
    pub tiles: Vec<Tile>,
}

/// How a gauge is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum GaugeStyle {
    /// A ring that fills clockwise.
    #[default]
    Ring,
    /// A horizontal progress bar.
    Bar,
}

/// A value within a range.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct GaugeBody {
    /// The value.
    pub value: f64,
    /// The empty end of the range.
    pub min: f64,
    /// The full end of the range.
    pub max: f64,
    /// What it measures.
    pub label: Option<String>,
    /// The value as text, such as "72 %"; the surface formats `value` when left out.
    pub text: Option<String>,
    /// Ring or bar.
    pub style: GaugeStyle,
    /// The filled part's color.
    pub tone: Tone,
}

impl GaugeBody {
    /// How full the gauge is, from 0 to 1.
    pub fn fraction(&self) -> f64 {
        let span = self.max - self.min;
        if span <= 0.0 || !span.is_finite() || !self.value.is_finite() {
            return 0.0;
        }
        ((self.value - self.min) / span).clamp(0.0, 1.0)
    }
}

/// How a chart is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum ChartKind {
    /// A line with a soft fill under it, without axes.
    #[default]
    Sparkline,
    /// A line with its first and last labels.
    Line,
    /// Bars with labels under them.
    Bar,
}

/// A series of numbers.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ChartBody {
    /// Line, bars or sparkline.
    pub kind: ChartKind,
    /// The values, oldest first.
    pub points: Vec<f64>,
    /// A label per point, for bars and the ends of a line; may be empty.
    pub labels: Vec<String>,
    /// The current value as text, shown large beside the chart.
    pub value: Option<String>,
    /// What the chart shows.
    pub label: Option<String>,
    /// The line's or bars' color.
    pub tone: Tone,
}

/// A row of a [`WidgetListBody`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct WidgetListItem {
    /// Unique among the rows; actions are run with it.
    pub id: String,
    /// The row's text.
    pub title: String,
    /// Secondary text.
    pub subtitle: Option<String>,
    /// Icon at the start.
    pub icon: Icon,
    /// Short text at the end, such as a time.
    pub accessory: Option<String>,
    /// The row's actions: the first runs on ↵ or a click.
    pub actions: Vec<ActionSpec>,
}

impl WidgetListItem {
    /// A row with a title and nothing else.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            icon: Icon::None,
            accessory: None,
            actions: Vec::new(),
        }
    }
}

/// A few rows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct WidgetListBody {
    /// The rows; the surface shows as many as fit.
    pub items: Vec<WidgetListItem>,
    /// Text shown when there are no rows.
    pub empty: Option<String>,
}

/// How an image fills the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum ImageFit {
    /// The whole image, letterboxed.
    #[default]
    Contain,
    /// Fills the card, cropped.
    Cover,
}

/// An image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ImageBody {
    /// The image: [`Icon::Image`] of the plugin or app.
    pub image: Icon,
    /// What it shows, for screen readers.
    pub alt: String,
    /// How it fills the card.
    pub fit: ImageFit,
}

/// Markdown text.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TextBody {
    /// Markdown, rendered without raw HTML; only `data:` images load.
    pub markdown: String,
}

/// A time zone a clock shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ClockZone {
    /// The name shown, such as a city.
    pub label: String,
    /// The IANA time zone, such as `Europe/Berlin`; `None` for the computer's own.
    pub zone: Option<String>,
}

/// The time in one or more zones.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ClockBody {
    /// The zones, the first one large.
    pub zones: Vec<ClockZone>,
    /// Shows seconds.
    pub seconds: bool,
}

/// A countdown or stopwatch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TimerEntry {
    /// Unique among the timers; actions are run with it.
    pub id: String,
    /// What it times.
    pub label: String,
    /// When a countdown ends, or `None` for a stopwatch.
    pub ends_at_ms: Option<f64>,
    /// When a running stopwatch started (its elapsed time is counted from here).
    pub started_at_ms: Option<f64>,
    /// While paused, the time left (countdown) or elapsed (stopwatch); the surface does not
    /// tick it.
    pub paused_ms: Option<f64>,
    /// The whole length of a countdown, for its progress.
    pub total_ms: Option<f64>,
    /// The timer's actions: the first runs on ↵ or a click.
    pub actions: Vec<ActionSpec>,
}

/// Countdowns and stopwatches the surface ticks.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TimersBody {
    /// The timers.
    pub timers: Vec<TimerEntry>,
    /// Text shown when there are none.
    pub empty: Option<String>,
}

/// Nothing to show.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct EmptyBody {
    /// Why, or what to do.
    pub message: String,
    /// An icon above the message.
    pub icon: Icon,
}

/// A frame the widget draws itself.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct CanvasBody {
    /// The frame's document: a path under the app's canvas scheme, such as
    /// `acme.clock/assets/clock.html`, which the surface turns into a URL of that scheme.
    pub path: String,
}

/// A widget the user can add, from the app or a plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct WidgetInfo {
    /// `builtin:<name>` or `plugin:<plugin ID>/<name>`.
    pub id: String,
    /// Its name in the gallery.
    pub title: String,
    /// What it shows.
    pub description: Option<String>,
    /// Who provides it: "Spellbar" or the plugin's name.
    pub source: String,
    /// The sizes it supports, smallest first.
    pub sizes: Vec<WidgetSize>,
    /// An icon in the gallery.
    pub icon: Icon,
    /// It draws itself in a sandboxed frame.
    pub canvas: bool,
}

/// A widget on a surface: which widget, at which size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct WidgetPlacement {
    /// Unique among every placed widget; survives reordering and resizing.
    pub instance: String,
    /// The widget, as [`WidgetInfo::id`].
    pub widget: String,
    /// Its size.
    pub size: WidgetSize,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn content_serializes_with_a_type_tag() {
        let content = WidgetContent::new(GaugeBody {
            value: 3.0,
            min: 0.0,
            max: 4.0,
            label: Some("Memory".into()),
            ..GaugeBody::default()
        })
        .with_title("System")
        .with_action(ActionSpec::new("open", "Open Processes"));
        let value = serde_json::to_value(&content).expect("serialize");
        assert_eq!(value["body"]["type"], "gauge");
        assert_eq!(value["body"]["style"], "ring");
        assert_eq!(value["body"]["tone"], "neutral");
        assert_eq!(value["actions"][0]["id"], "open");
        let back: WidgetContent = serde_json::from_value(value).expect("deserialize");
        assert_eq!(back, content);
    }

    #[test]
    fn every_template_round_trips() {
        let bodies: Vec<WidgetBody> = vec![
            StatBody {
                value: "42".into(),
                trend: Some(Trend {
                    direction: TrendDirection::Up,
                    text: "+3".into(),
                    tone: Tone::Success,
                }),
                ..StatBody::default()
            }
            .into(),
            TilesBody {
                tiles: vec![Tile {
                    value: "1".into(),
                    label: "Open".into(),
                    ..Tile::default()
                }],
            }
            .into(),
            ChartBody {
                kind: ChartKind::Bar,
                points: vec![1.0, 2.5],
                labels: vec!["Mo".into(), "Tu".into()],
                ..ChartBody::default()
            }
            .into(),
            WidgetListBody {
                items: vec![WidgetListItem::new("a", "Alpha")],
                empty: None,
            }
            .into(),
            ImageBody {
                image: Icon::Glyph {
                    name: "image".into(),
                },
                alt: "A picture".into(),
                fit: ImageFit::Cover,
            }
            .into(),
            TextBody {
                markdown: "**Hi**".into(),
            }
            .into(),
            ClockBody {
                zones: vec![ClockZone {
                    label: "Berlin".into(),
                    zone: Some("Europe/Berlin".into()),
                }],
                seconds: true,
            }
            .into(),
            TimersBody {
                timers: vec![TimerEntry {
                    id: "1".into(),
                    label: "Tea".into(),
                    ends_at_ms: Some(1.0e12),
                    started_at_ms: None,
                    paused_ms: None,
                    total_ms: Some(180_000.0),
                    actions: Vec::new(),
                }],
                empty: None,
            }
            .into(),
            CanvasBody {
                path: "acme.clock/assets/clock.html".into(),
            }
            .into(),
        ];
        for body in bodies {
            let value = serde_json::to_value(&body).expect("serialize");
            let back: WidgetBody = serde_json::from_value(value).expect("deserialize");
            assert_eq!(back, body);
        }
    }

    #[test]
    fn placements_and_sizes() {
        let placement = WidgetPlacement {
            instance: "w1".into(),
            widget: "builtin:clock".into(),
            size: WidgetSize::Medium,
        };
        assert_eq!(
            serde_json::to_value(&placement).expect("serialize"),
            json!({ "instance": "w1", "widget": "builtin:clock", "size": "medium" })
        );
        let columns: Vec<u8> = WidgetSize::ALL.iter().map(|size| size.columns()).collect();
        assert_eq!(columns, [3, 6, 12]);
    }

    #[test]
    fn gauges_clamp_their_fraction() {
        let gauge = |value, min, max| GaugeBody {
            value,
            min,
            max,
            ..GaugeBody::default()
        };
        assert!((gauge(5.0, 0.0, 10.0).fraction() - 0.5).abs() < f64::EPSILON);
        assert!((gauge(15.0, 0.0, 10.0).fraction() - 1.0).abs() < f64::EPSILON);
        assert!(gauge(1.0, 2.0, 2.0).fraction().abs() < f64::EPSILON);
        assert!(gauge(f64::NAN, 0.0, 1.0).fraction().abs() < f64::EPSILON);
    }
}
