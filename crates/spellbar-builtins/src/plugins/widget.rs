//! Widgets from plugins (EXT-5): the `<Widget>` tree a widget module renders with
//! `@spellbar/api`, checked and turned into the protocol's [`WidgetContent`], which the app
//! draws in the bar's widget row, on the desktop and in the dock.
//!
//! ```json
//! { "type": "widget", "props": { "title": "Issues" }, "children": [
//!   { "type": "slot", "props": { "name": "actions" }, "children": [ … an action panel … ] },
//!   { "type": "widget-stat", "props": { "value": "42", "label": "Open" }, "children": [] }
//! ] }
//! ```
//!
//! A widget holds exactly one template. The limits are tighter than a view's: a card shows a
//! few rows, a few dozen tiles and a few hundred points, never pages of content. Actions
//! follow the rules of view actions; the card's are recorded under the row ID `""`, a list
//! row's or timer's under its ID.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::Value;
use spellbar_core::protocol::widget::{
    ChartBody, ChartKind, ClockBody, ClockZone, EmptyBody, GaugeBody, GaugeStyle, ImageBody,
    ImageFit, StatBody, TextBody, Tile, TilesBody, TimerEntry, TimersBody, Tone, Trend,
    TrendDirection, WidgetBody, WidgetContent, WidgetListBody, WidgetListItem,
};

use super::view::{MAX_TEXT, Node, RowAction, ViewError, parse_icon, slot_actions};

/// The most rows of a list or timers widget.
const MAX_ROWS: usize = 50;
/// The most tiles.
const MAX_TILES: usize = 24;
/// The most points of a chart.
const MAX_POINTS: usize = 500;
/// The most time zones of a clock.
const MAX_ZONES: usize = 8;
/// The longest Markdown of a text widget.
const MAX_WIDGET_MARKDOWN: usize = 4000;

type Result<T> = std::result::Result<T, ViewError>;

fn error<T>(path: &str, message: impl Into<String>) -> Result<T> {
    Err(ViewError {
        path: path.to_owned(),
        message: message.into(),
    })
}

/// A checked widget: what the app draws and what each action does, by `(row ID, action ID)`.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginWidget {
    /// The card.
    pub content: WidgetContent,
    /// The actions; the card's own under the row ID `""`.
    pub actions: HashMap<(String, String), RowAction>,
}

/// Checks a widget's tree. Images are resolved inside `root`, the plugin folder.
pub fn parse_widget(value: &Value, root: &Path) -> Result<PluginWidget> {
    let node = Node::root(value)?;
    if node.kind != "widget" {
        return error(
            &node.path,
            "a widget must render a <Widget> with one template, such as <Widget.Stat>",
        );
    }
    let mut actions = HashMap::new();
    let card_actions = slot_actions(&node, "", &mut actions)?;
    let templates = node.children()?;
    let [template] = templates.as_slice() else {
        return error(
            &node.path,
            format!(
                "must hold exactly one template, such as <Widget.Stat>, not {}",
                templates.len()
            ),
        );
    };
    let mut parser = Parser {
        root,
        actions,
        ids: HashSet::new(),
    };
    let body = parser.body(template)?;
    Ok(PluginWidget {
        content: WidgetContent {
            title: node.text("title", 200)?,
            body,
            actions: card_actions,
        },
        actions: parser.actions,
    })
}

struct Parser<'a> {
    root: &'a Path,
    actions: HashMap<(String, String), RowAction>,
    ids: HashSet<String>,
}

impl Parser<'_> {
    fn body(&mut self, node: &Node<'_>) -> Result<WidgetBody> {
        Ok(match node.kind {
            "widget-stat" => stat(node, self.root)?.into(),
            "widget-tiles" => self.tiles(node)?.into(),
            "widget-gauge" => gauge(node)?.into(),
            "widget-chart" => chart(node)?.into(),
            "widget-list" => self.list(node)?.into(),
            "widget-image" => self.image(node)?.into(),
            "widget-text" => TextBody {
                markdown: node.required_text("markdown", MAX_WIDGET_MARKDOWN)?,
            }
            .into(),
            "widget-clock" => clock(node)?.into(),
            "widget-timers" => self.timers(node)?.into(),
            "widget-empty" => EmptyBody {
                message: node.required_text("message", MAX_TEXT)?,
                icon: parse_icon(self.root, node.get("icon"), &node.at("icon"))?,
            }
            .into(),
            _ => {
                return error(
                    &node.path,
                    "is not a widget template; expected Stat, Tiles, Gauge, Chart, List, \
                     Image, Text, Clock, Timers or Empty",
                );
            }
        })
    }

    fn tiles(&self, node: &Node<'_>) -> Result<TilesBody> {
        let children = node.children()?;
        if children.len() > MAX_TILES {
            return error(&node.path, format!("has more than {MAX_TILES} tiles"));
        }
        let mut tiles = Vec::with_capacity(children.len());
        for child in &children {
            child.expect(&["widget-tile"])?;
            tiles.push(Tile {
                value: child.required_text("value", 64)?,
                label: child.required_text("label", 64)?,
                icon: parse_icon(self.root, child.get("icon"), &child.at("icon"))?,
                tone: tone(child)?,
            });
        }
        Ok(TilesBody { tiles })
    }

    /// A row ID: the one given, unique among the widget's rows, or the row's position.
    fn row_id(&mut self, node: &Node<'_>, index: usize) -> Result<String> {
        let id = node.text("id", 200)?.unwrap_or_else(|| index.to_string());
        if !self.ids.insert(id.clone()) {
            return error(&node.at("id"), format!("{id:?} is used by another row"));
        }
        Ok(id)
    }

    fn list(&mut self, node: &Node<'_>) -> Result<WidgetListBody> {
        let children = node.children()?;
        if children.len() > MAX_ROWS {
            return error(&node.path, format!("has more than {MAX_ROWS} rows"));
        }
        let mut items = Vec::with_capacity(children.len());
        for (index, child) in children.iter().enumerate() {
            child.expect(&["widget-list-item"])?;
            let id = self.row_id(child, index)?;
            let actions = slot_actions(child, &id, &mut self.actions)?;
            items.push(WidgetListItem {
                title: child.required_text("title", MAX_TEXT)?,
                subtitle: child.text("subtitle", MAX_TEXT)?,
                icon: parse_icon(self.root, child.get("icon"), &child.at("icon"))?,
                accessory: child.text("accessory", 64)?,
                actions,
                id,
            });
        }
        Ok(WidgetListBody {
            items,
            empty: node.text("empty", MAX_TEXT)?,
        })
    }

    fn image(&self, node: &Node<'_>) -> Result<ImageBody> {
        let source = node.required_text("source", 1000)?;
        let image = super::view::image(self.root, &source, &node.at("source"))?;
        Ok(ImageBody {
            image,
            alt: node.required_text("alt", MAX_TEXT)?,
            fit: match node.text("fit", 16)?.as_deref() {
                None | Some("contain") => ImageFit::Contain,
                Some("cover") => ImageFit::Cover,
                Some(_) => return error(&node.at("fit"), "must be \"contain\" or \"cover\""),
            },
        })
    }

    fn timers(&mut self, node: &Node<'_>) -> Result<TimersBody> {
        let children = node.children()?;
        if children.len() > MAX_ROWS {
            return error(&node.path, format!("has more than {MAX_ROWS} timers"));
        }
        let mut timers = Vec::with_capacity(children.len());
        for (index, child) in children.iter().enumerate() {
            child.expect(&["widget-timer"])?;
            let id = self.row_id(child, index)?;
            let ends_at_ms = optional_number(child, "endsAtMs")?;
            let started_at_ms = optional_number(child, "startedAtMs")?;
            let paused_ms = optional_number(child, "pausedMs")?;
            if ends_at_ms.is_none() && started_at_ms.is_none() && paused_ms.is_none() {
                return error(
                    &child.path,
                    "needs endsAt (a countdown), startedAt (a stopwatch) or pausedMs",
                );
            }
            let actions = slot_actions(child, &id, &mut self.actions)?;
            timers.push(TimerEntry {
                label: child.required_text("label", MAX_TEXT)?,
                ends_at_ms,
                started_at_ms,
                paused_ms,
                total_ms: optional_number(child, "totalMs")?,
                actions,
                id,
            });
        }
        Ok(TimersBody {
            timers,
            empty: node.text("empty", MAX_TEXT)?,
        })
    }
}

fn stat(node: &Node<'_>, root: &Path) -> Result<StatBody> {
    let trend = match node.get("trend") {
        None => None,
        Some(Value::Object(trend)) => {
            let at = node.at("trend");
            let direction = match trend.get("direction").and_then(Value::as_str) {
                Some("up") => TrendDirection::Up,
                Some("down") => TrendDirection::Down,
                Some("flat") => TrendDirection::Flat,
                _ => {
                    return error(
                        &format!("{at}.direction"),
                        "must be \"up\", \"down\" or \"flat\"",
                    );
                }
            };
            let text = match trend.get("text").and_then(Value::as_str) {
                Some(text) if text.chars().count() <= 64 => text.to_owned(),
                _ => return error(&format!("{at}.text"), "must be a short string"),
            };
            let tone = match trend.get("tone").and_then(Value::as_str) {
                None => Tone::Neutral,
                Some(name) => tone_named(name).ok_or_else(|| tone_error(&format!("{at}.tone")))?,
            };
            Some(Trend {
                direction,
                text,
                tone,
            })
        }
        Some(_) => return error(&node.at("trend"), "must be { direction, text }"),
    };
    Ok(StatBody {
        value: node.required_text("value", 64)?,
        label: node.text("label", MAX_TEXT)?,
        unit: node.text("unit", 16)?,
        trend,
        icon: parse_icon(root, node.get("icon"), &node.at("icon"))?,
        tone: tone(node)?,
    })
}

fn gauge(node: &Node<'_>) -> Result<GaugeBody> {
    let value = number(node, "value")?;
    let min = optional_number(node, "min")?.unwrap_or(0.0);
    let max = optional_number(node, "max")?.unwrap_or(100.0);
    if max <= min {
        return error(&node.at("max"), "must be larger than min");
    }
    Ok(GaugeBody {
        value,
        min,
        max,
        label: node.text("label", MAX_TEXT)?,
        text: node.text("text", 32)?,
        style: match node.text("style", 16)?.as_deref() {
            None | Some("ring") => GaugeStyle::Ring,
            Some("bar") => GaugeStyle::Bar,
            Some(_) => return error(&node.at("style"), "must be \"ring\" or \"bar\""),
        },
        tone: tone(node)?,
    })
}

fn chart(node: &Node<'_>) -> Result<ChartBody> {
    let Some(Value::Array(points)) = node.get("points") else {
        return error(&node.at("points"), "must be an array of numbers");
    };
    if points.len() > MAX_POINTS {
        return error(
            &node.at("points"),
            format!("has more than {MAX_POINTS} points"),
        );
    }
    let points = points
        .iter()
        .enumerate()
        .map(|(index, point)| {
            point
                .as_f64()
                .filter(|point| point.is_finite())
                .ok_or_else(|| ViewError {
                    path: format!("{}[{index}]", node.at("points")),
                    message: "must be a finite number".into(),
                })
        })
        .collect::<Result<Vec<f64>>>()?;
    let labels = node.strings("labels", 32)?;
    if labels.len() > points.len() {
        return error(&node.at("labels"), "has more labels than points");
    }
    Ok(ChartBody {
        kind: match node.text("kind", 16)?.as_deref() {
            None | Some("sparkline") => ChartKind::Sparkline,
            Some("line") => ChartKind::Line,
            Some("bar") => ChartKind::Bar,
            Some(_) => {
                return error(
                    &node.at("kind"),
                    "must be \"sparkline\", \"line\" or \"bar\"",
                );
            }
        },
        points,
        labels,
        value: node.text("value", 64)?,
        label: node.text("label", MAX_TEXT)?,
        tone: tone(node)?,
    })
}

fn clock(node: &Node<'_>) -> Result<ClockBody> {
    let zones = match node.get("zones") {
        None => vec![ClockZone {
            label: "Local".into(),
            zone: None,
        }],
        Some(Value::Array(zones)) if zones.len() <= MAX_ZONES && !zones.is_empty() => zones
            .iter()
            .enumerate()
            .map(|(index, zone)| {
                let at = format!("{}[{index}]", node.at("zones"));
                let label = zone
                    .get("label")
                    .and_then(Value::as_str)
                    .filter(|label| !label.trim().is_empty() && label.chars().count() <= 64)
                    .ok_or_else(|| ViewError {
                        path: format!("{at}.label"),
                        message: "must be a short, non-empty string".into(),
                    })?;
                let zone = match zone.get("zone") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(name)) if is_zone_name(name) => Some(name.clone()),
                    Some(_) => {
                        return Err(ViewError {
                            path: format!("{at}.zone"),
                            message: "must be an IANA time zone, such as \"Europe/Berlin\"".into(),
                        });
                    }
                };
                Ok(ClockZone {
                    label: label.to_owned(),
                    zone,
                })
            })
            .collect::<Result<Vec<_>>>()?,
        Some(_) => {
            return error(
                &node.at("zones"),
                format!("must be a list of 1 to {MAX_ZONES} {{ label, zone }}"),
            );
        }
    };
    Ok(ClockBody {
        zones,
        seconds: node.flag("seconds")?,
    })
}

/// `Europe/Berlin`, `UTC`, `America/Argentina/Buenos_Aires`: the shape of a zone name, which
/// the surface's own time zone data then knows or not.
fn is_zone_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.split('/').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_+-".contains(&byte))
        })
}

fn number(node: &Node<'_>, key: &str) -> Result<f64> {
    optional_number(node, key)?.map_or_else(|| error(&node.at(key), "must be a number"), Ok)
}

fn optional_number(node: &Node<'_>, key: &str) -> Result<Option<f64>> {
    match node.get(key) {
        None => Ok(None),
        Some(value) => match value.as_f64().filter(|number| number.is_finite()) {
            Some(number) => Ok(Some(number)),
            None => error(&node.at(key), "must be a finite number"),
        },
    }
}

fn tone_named(name: &str) -> Option<Tone> {
    Some(match name {
        "neutral" => Tone::Neutral,
        "accent" => Tone::Accent,
        "success" => Tone::Success,
        "warning" => Tone::Warning,
        "danger" => Tone::Danger,
        _ => return None,
    })
}

fn tone_error(path: &str) -> ViewError {
    ViewError {
        path: path.to_owned(),
        message: "must be \"neutral\", \"accent\", \"success\", \"warning\" or \"danger\"".into(),
    }
}

fn tone(node: &Node<'_>) -> Result<Tone> {
    match node.text("tone", 16)? {
        None => Ok(Tone::Neutral),
        Some(name) => tone_named(&name).ok_or_else(|| tone_error(&node.at("tone"))),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn element(kind: &str, props: Value, children: Vec<Value>) -> Value {
        let mut node = json!({ "type": kind });
        node["props"] = props;
        node["children"] = Value::Array(children);
        node
    }

    fn widget(children: Vec<Value>) -> Value {
        element("widget", json!({ "title": "Board" }), children)
    }

    fn actions(list: Vec<Value>) -> Value {
        element(
            "slot",
            json!({ "name": "actions" }),
            vec![element("action-panel", json!({}), list)],
        )
    }

    fn parse(value: &Value) -> Result<PluginWidget> {
        parse_widget(value, Path::new("/nonexistent"))
    }

    #[test]
    fn a_stat_with_card_actions() {
        let tree = widget(vec![
            actions(vec![
                element(
                    "action",
                    json!({ "kind": "custom", "title": "Refresh", "onAction": 7 }),
                    vec![],
                ),
                element(
                    "action",
                    json!({ "kind": "openUrl", "title": "Open", "url": "https://example.com" }),
                    vec![],
                ),
            ]),
            element(
                "widget-stat",
                json!({ "value": "42", "label": "Open", "tone": "danger",
                        "trend": { "direction": "up", "text": "+3", "tone": "danger" } }),
                vec![],
            ),
        ]);
        let parsed = parse(&tree).expect("valid");
        assert_eq!(parsed.content.title.as_deref(), Some("Board"));
        let WidgetBody::Stat(stat) = &parsed.content.body else {
            panic!("a stat");
        };
        assert_eq!(stat.value, "42");
        assert_eq!(stat.tone, Tone::Danger);
        assert_eq!(
            stat.trend.as_ref().map(|t| t.direction),
            Some(TrendDirection::Up)
        );
        let ids: Vec<&str> = parsed
            .content
            .actions
            .iter()
            .map(|a| a.id.as_str())
            .collect();
        assert_eq!(ids, ["h7", "a1"]);
        assert_eq!(
            parsed.actions.get(&(String::new(), "h7".into())),
            Some(&RowAction::Handler(7))
        );
    }

    #[test]
    fn list_rows_keep_their_actions() {
        let tree = widget(vec![element(
            "widget-list",
            json!({ "empty": "Nothing" }),
            vec![
                element(
                    "widget-list-item",
                    json!({ "id": "a", "title": "Alpha", "accessory": "9:00" }),
                    vec![actions(vec![element(
                        "action",
                        json!({ "kind": "copy", "title": "Copy", "content": "alpha" }),
                        vec![],
                    )])],
                ),
                element("widget-list-item", json!({ "title": "Second" }), vec![]),
            ],
        )]);
        let parsed = parse(&tree).expect("valid");
        let WidgetBody::List(list) = &parsed.content.body else {
            panic!("a list");
        };
        assert_eq!(list.items[0].id, "a");
        assert_eq!(list.items[1].id, "1");
        assert_eq!(
            parsed.actions.get(&("a".into(), "a0".into())),
            Some(&RowAction::Copy("alpha".into()))
        );
    }

    #[test]
    fn gauges_charts_clocks_and_timers() {
        let gauge = parse(&widget(vec![element(
            "widget-gauge",
            json!({ "value": 30, "min": 0, "max": 50, "style": "bar" }),
            vec![],
        )]))
        .expect("gauge");
        assert!(
            matches!(gauge.content.body, WidgetBody::Gauge(ref g) if g.style == GaugeStyle::Bar)
        );
        let chart = parse(&widget(vec![element(
            "widget-chart",
            json!({ "kind": "bar", "points": [1, 2.5, 3], "labels": ["a", "b", "c"] }),
            vec![],
        )]))
        .expect("chart");
        assert!(matches!(chart.content.body, WidgetBody::Chart(ref c) if c.points.len() == 3));
        let clock = parse(&widget(vec![element(
            "widget-clock",
            json!({ "zones": [{ "label": "Tokyo", "zone": "Asia/Tokyo" }], "seconds": true }),
            vec![],
        )]))
        .expect("clock");
        assert!(matches!(clock.content.body, WidgetBody::Clock(ref c) if c.seconds));
        let timers = parse(&widget(vec![element(
            "widget-timers",
            json!({}),
            vec![element(
                "widget-timer",
                json!({ "id": "tea", "label": "Tea", "endsAtMs": 1.9e12, "totalMs": 180_000 }),
                vec![],
            )],
        )]))
        .expect("timers");
        assert!(
            matches!(timers.content.body, WidgetBody::Timers(ref t) if t.timers[0].id == "tea")
        );
    }

    #[test]
    fn problems_name_their_place() {
        let cases = [
            (
                element("list", json!({}), vec![]),
                "list: a widget must render a <Widget> with one template, such as <Widget.Stat>",
            ),
            (
                widget(vec![]),
                "widget: must hold exactly one template, such as <Widget.Stat>, not 0",
            ),
            (
                widget(vec![element("table", json!({}), vec![])]),
                "widget > table[0]: is not a widget template; expected Stat, Tiles, Gauge, \
                 Chart, List, Image, Text, Clock, Timers or Empty",
            ),
            (
                widget(vec![element(
                    "widget-gauge",
                    json!({ "value": 1, "min": 5, "max": 5 }),
                    vec![],
                )]),
                "widget > widget-gauge[0].max: must be larger than min",
            ),
            (
                widget(vec![element(
                    "widget-chart",
                    json!({ "points": [1, "x"] }),
                    vec![],
                )]),
                "widget > widget-chart[0].points[1]: must be a finite number",
            ),
            (
                widget(vec![element(
                    "widget-stat",
                    json!({ "value": "1", "tone": "pink" }),
                    vec![],
                )]),
                "widget > widget-stat[0].tone: must be \"neutral\", \"accent\", \"success\", \
                 \"warning\" or \"danger\"",
            ),
            (
                widget(vec![element(
                    "widget-clock",
                    json!({ "zones": [{ "label": "X", "zone": "../etc" }] }),
                    vec![],
                )]),
                "widget > widget-clock[0].zones[0].zone: must be an IANA time zone, such as \
                 \"Europe/Berlin\"",
            ),
            (
                widget(vec![element(
                    "widget-list",
                    json!({}),
                    vec![
                        element(
                            "widget-list-item",
                            json!({ "id": "x", "title": "A" }),
                            vec![],
                        ),
                        element(
                            "widget-list-item",
                            json!({ "id": "x", "title": "B" }),
                            vec![],
                        ),
                    ],
                )]),
                "widget > widget-list[0] > widget-list-item[1].id: \"x\" is used by another row",
            ),
            (
                widget(vec![element(
                    "widget-timers",
                    json!({}),
                    vec![element(
                        "widget-timer",
                        json!({ "id": "t", "label": "T" }),
                        vec![],
                    )],
                )]),
                "widget > widget-timers[0] > widget-timer[0]: needs endsAt (a countdown), \
                 startedAt (a stopwatch) or pausedMs",
            ),
            (
                widget(vec![element(
                    "widget-image",
                    json!({ "source": "https://example.com/x.png", "alt": "X" }),
                    vec![],
                )]),
                "widget > widget-image[0].source: \"https://example.com/x.png\" must be a path \
                 inside the plugin folder",
            ),
        ];
        for (tree, expected) in cases {
            let problem = parse(&tree).expect_err(expected);
            assert_eq!(problem.to_string(), expected);
        }
    }
}
