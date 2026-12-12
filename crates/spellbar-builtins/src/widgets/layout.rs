//! `widgets.toml` in the config folder: which widgets the bar's widget row, the desktop and
//! the dock show, at which size, and where desktop widgets are on each arrangement of
//! displays. The app edits it in the bar's customize mode and when widgets are moved; edits
//! by hand take effect at once.
//!
//! ```toml
//! [[row]]
//! id = "w1"
//! widget = "builtin:clock"
//! size = "small"
//!
//! [[row]]
//! id = "w2"
//! widget = "builtin:world-clock"
//! size = "medium"
//! options = { zones = "Europe/Berlin, America/New_York" }
//!
//! [[desktop]]
//! id = "w3"
//! widget = "builtin:system"
//! size = "medium"
//! level = "desktop"
//! locked = true
//! positions = { "1920x1080+0+0" = { display = 0, x = 48, y = 48 } }
//!
//! [dock]
//! edge = "bottom"
//! auto-hide = true
//! [[dock.items]]
//! id = "w4"
//! widget = "builtin:timers"
//! ```

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use spellbar_config::ConfigDocument;
use spellbar_core::protocol::widget::{WidgetPlacement, WidgetSize};

/// The file's name in the config folder.
pub const WIDGETS_FILE: &str = "widgets.toml";
/// The most widgets of the bar's widget row.
pub const MAX_ROW: usize = 12;
/// The most widgets on the desktop.
pub const MAX_DESKTOP: usize = 24;
/// The most widgets in the dock.
pub const MAX_DOCK: usize = 12;

const HEADER: &str = "\
# Spellbar's widgets: the bar's widget row, desktop widgets and the dock.
# Change them in the bar's Customize mode or here; changes apply at once.
";

/// A widget in the bar's row or in the dock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Placed {
    /// Unique among every placed widget; given when left out.
    #[serde(default)]
    pub id: String,
    /// `builtin:<name>` or `plugin:<plugin ID>/<name>`.
    pub widget: String,
    /// Its size.
    #[serde(default = "small")]
    pub size: WidgetSize,
    /// Settings of this placement, such as a world clock's zones.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, String>,
}

fn small() -> WidgetSize {
    WidgetSize::Small
}

impl Placed {
    /// The placement as the protocol describes it.
    pub fn placement(&self) -> WidgetPlacement {
        WidgetPlacement {
            instance: self.id.clone(),
            widget: self.widget.clone(),
            size: self.size,
        }
    }
}

/// Where a desktop widget's window stays among the others.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum DesktopLevel {
    /// On the desktop, below every window (and below the desktop's icons where the system
    /// allows it).
    #[default]
    Desktop,
    /// A window like any other.
    Normal,
}

/// Where a desktop widget is on one arrangement of displays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DesktopPosition {
    /// The display, by its place in the arrangement's key.
    pub display: u32,
    /// Logical pixels from the display's left edge.
    pub x: i32,
    /// Logical pixels from the display's top edge.
    pub y: i32,
}

/// A widget on the desktop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DesktopWidget {
    /// The widget and its size.
    #[serde(flatten)]
    pub placed: Placed,
    /// Below other windows, or among them.
    #[serde(default)]
    pub level: DesktopLevel,
    /// Locked widgets cannot be moved and let clicks through to what is below them.
    #[serde(default)]
    pub locked: bool,
    /// Its position on each arrangement of displays it was shown on, by the arrangement's
    /// key (see [`layout_key`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub positions: BTreeMap<String, DesktopPosition>,
}

/// The screen edge the dock is attached to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum DockEdge {
    /// The top edge.
    Top,
    /// The bottom edge.
    #[default]
    Bottom,
    /// The left edge.
    Left,
    /// The right edge.
    Right,
}

/// The dock: a strip of small widgets on a screen edge.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Dock {
    /// Shown at all.
    #[serde(default)]
    pub enabled: bool,
    /// The edge it is attached to.
    #[serde(default)]
    pub edge: DockEdge,
    /// Slides away until the pointer reaches the edge.
    #[serde(default)]
    pub auto_hide: bool,
    /// The display, by its place in the current arrangement; the primary display when left
    /// out or gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<u32>,
    /// Its widgets, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Placed>,
}

/// The whole file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct WidgetsFile {
    /// The bar's widget row, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub row: Vec<Placed>,
    /// Widgets on the desktop.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub desktop: Vec<DesktopWidget>,
    /// The dock.
    #[serde(default, skip_serializing_if = "is_default")]
    pub dock: Dock,
    /// Problems found while reading, for the log.
    #[serde(skip)]
    warnings: Vec<String>,
}

fn is_default(dock: &Dock) -> bool {
    *dock == Dock::default()
}

/// Where a placed widget is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum Surface {
    /// The bar's widget row.
    Row,
    /// A window of its own on the desktop.
    Desktop,
    /// The dock.
    Dock,
}

impl WidgetsFile {
    /// Every placed widget with its surface, row first.
    pub fn placed(&self) -> impl Iterator<Item = (Surface, &Placed)> {
        self.row
            .iter()
            .map(|placed| (Surface::Row, placed))
            .chain(
                self.desktop
                    .iter()
                    .map(|widget| (Surface::Desktop, &widget.placed)),
            )
            .chain(self.dock.items.iter().map(|placed| (Surface::Dock, placed)))
    }

    /// The placed widget `instance`, with its surface.
    pub fn find(&self, instance: &str) -> Option<(Surface, &Placed)> {
        self.placed().find(|(_, placed)| placed.id == instance)
    }

    /// The desktop widget `instance`.
    pub fn desktop_widget(&self, instance: &str) -> Option<&DesktopWidget> {
        self.desktop
            .iter()
            .find(|widget| widget.placed.id == instance)
    }

    /// The desktop widget `instance`, to change.
    pub fn desktop_widget_mut(&mut self, instance: &str) -> Option<&mut DesktopWidget> {
        self.desktop
            .iter_mut()
            .find(|widget| widget.placed.id == instance)
    }

    /// An ID no placed widget has yet.
    pub fn new_id(&self) -> String {
        self.new_id_except(&HashSet::new())
    }

    /// An ID no placed widget has yet and that is not in `reserved`.
    pub fn new_id_except(&self, reserved: &HashSet<&str>) -> String {
        let taken: HashSet<&str> = self
            .placed()
            .map(|(_, placed)| placed.id.as_str())
            .chain(reserved.iter().copied())
            .collect();
        // One more number than there are taken IDs is always enough.
        (1..=taken.len() + 1)
            .map(|number| format!("w{number}"))
            .find(|id| !taken.contains(id.as_str()))
            .unwrap_or_default()
    }

    /// Gives every placement without an ID one, drops placements whose ID is taken and
    /// placements beyond the limits, and records why.
    fn normalize(&mut self) {
        let mut seen = HashSet::new();
        let mut warnings = Vec::new();
        let mut keep = |placed: &mut Placed, at: &str| {
            if placed.widget.trim().is_empty() {
                warnings.push(format!("{at}: a widget needs a `widget`; left out"));
                return false;
            }
            if !placed.id.is_empty() && !seen.insert(placed.id.clone()) {
                warnings.push(format!(
                    "{at}: the ID {:?} is used twice; the second is left out",
                    placed.id
                ));
                return false;
            }
            true
        };
        let mut index = 0;
        self.row.retain_mut(|placed| {
            index += 1;
            keep(placed, &format!("row {index}"))
        });
        index = 0;
        self.desktop.retain_mut(|widget| {
            index += 1;
            keep(&mut widget.placed, &format!("desktop {index}"))
        });
        index = 0;
        self.dock.items.retain_mut(|placed| {
            index += 1;
            keep(placed, &format!("dock item {index}"))
        });
        for (surface, list, max) in [
            ("row", self.row.len(), MAX_ROW),
            ("desktop", self.desktop.len(), MAX_DESKTOP),
            ("dock", self.dock.items.len(), MAX_DOCK),
        ] {
            if list > max {
                warnings.push(format!(
                    "the {surface} holds at most {max} widgets; the rest are left out"
                ));
            }
        }
        self.row.truncate(MAX_ROW);
        self.desktop.truncate(MAX_DESKTOP);
        self.dock.items.truncate(MAX_DOCK);
        // Placements written without an ID get one, in file order.
        let mut next = 1;
        let mut assign = |placed: &mut Placed, seen: &mut HashSet<String>| {
            if placed.id.is_empty() {
                while seen.contains(&format!("w{next}")) {
                    next += 1;
                }
                placed.id = format!("w{next}");
                seen.insert(placed.id.clone());
            }
        };
        for placed in &mut self.row {
            assign(placed, &mut seen);
        }
        for widget in &mut self.desktop {
            assign(&mut widget.placed, &mut seen);
        }
        for placed in &mut self.dock.items {
            assign(placed, &mut seen);
        }
        self.warnings = warnings;
    }
}

impl ConfigDocument for WidgetsFile {
    type Entry = Placed;

    fn parse(text: &str) -> Result<Self, String> {
        let mut file: Self = toml_edit::de::from_str(text).map_err(|error| error.to_string())?;
        file.normalize();
        Ok(file)
    }

    fn to_text(&self) -> String {
        let body = toml_edit::ser::to_string_pretty(self).unwrap_or_else(|error| {
            log::error!("cannot write the widgets: {error}");
            String::new()
        });
        format!("{HEADER}\n{body}")
    }

    fn entries(&self) -> &[Placed] {
        &self.row
    }

    fn warnings(&self) -> Vec<String> {
        self.warnings.clone()
    }
}

/// A display in an arrangement: its place and size in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayFrame {
    /// Left edge, in logical pixels of the desktop.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// The key of an arrangement of displays, such as `1920x1080+0+0,2560x1440+1920+0`: every
/// display's size and place, sorted, so the same displays give the same key in any order.
/// Desktop widgets remember their position per key: unplugging a display and plugging it in
/// again brings every widget back where it was.
pub fn layout_key(displays: &[DisplayFrame]) -> String {
    let mut parts: Vec<String> = sorted(displays)
        .iter()
        .map(|frame| format!("{}x{}{:+}{:+}", frame.width, frame.height, frame.x, frame.y))
        .collect();
    parts.dedup();
    parts.join(",")
}

/// The displays in the order of their key.
pub fn sorted(displays: &[DisplayFrame]) -> Vec<DisplayFrame> {
    let mut sorted = displays.to_vec();
    sorted.sort_by_key(|frame| (frame.x, frame.y, frame.width, frame.height));
    sorted
}

/// Snaps a coordinate to the desktop grid.
pub fn snap(value: i32, grid: u32) -> i32 {
    let grid = i32::try_from(grid.max(1)).unwrap_or(1);
    (value + grid / 2).div_euclid(grid) * grid
}

/// Where a desktop widget of `size` (logical pixels) goes on an arrangement of displays: its
/// remembered position on this arrangement, kept on screen; else the remembered position of
/// another arrangement whose display still exists; else the next free place in a column from
/// the top left of the first display. Positions snap to `grid`. Returns the display's index
/// in [`sorted`] order and the position relative to it.
pub fn place(
    widget: &DesktopWidget,
    displays: &[DisplayFrame],
    size: (u32, u32),
    grid: u32,
    index: usize,
) -> Option<DesktopPosition> {
    let displays = sorted(displays);
    if displays.is_empty() {
        return None;
    }
    let key = layout_key(&displays);
    let remembered = widget.positions.get(&key).copied().or_else(|| {
        widget
            .positions
            .values()
            .find(|position| (position.display as usize) < displays.len())
            .copied()
    });
    let position = remembered.unwrap_or_else(|| {
        let step = i32::try_from(size.1 + grid).unwrap_or(200);
        let margin = i32::try_from(grid * 2).unwrap_or(32);
        DesktopPosition {
            display: 0,
            x: margin,
            y: margin + step * i32::try_from(index).unwrap_or(0),
        }
    });
    let display = position
        .display
        .min(u32::try_from(displays.len() - 1).unwrap_or(0));
    let frame = displays[display as usize];
    let max_x = i32::try_from(frame.width.saturating_sub(size.0)).unwrap_or(0);
    let max_y = i32::try_from(frame.height.saturating_sub(size.1)).unwrap_or(0);
    Some(DesktopPosition {
        display,
        x: snap(position.x, grid).clamp(0, max_x),
        y: snap(position.y, grid).clamp(0, max_y),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_every_surface() {
        let text = r#"
[[row]]
id = "a"
widget = "builtin:clock"

[[row]]
widget = "builtin:world-clock"
size = "medium"
options = { zones = "Europe/Berlin" }

[[desktop]]
id = "d"
widget = "builtin:system"
size = "large"
locked = true
positions = { "1920x1080+0+0" = { display = 0, x = 16, y = 32 } }

[dock]
enabled = true
edge = "left"
auto-hide = true
[[dock.items]]
widget = "builtin:timers"
"#;
        let file = WidgetsFile::parse(text).expect("valid");
        assert_eq!(file.row.len(), 2);
        assert_eq!(file.row[0].size, WidgetSize::Small);
        assert_eq!(file.row[1].id, "w1", "an ID is given");
        assert_eq!(file.dock.items[0].id, "w2");
        assert_eq!(file.desktop[0].level, DesktopLevel::Desktop);
        assert!(file.desktop[0].locked);
        assert_eq!(file.dock.edge, DockEdge::Left);
        assert_eq!(
            file.find("d").map(|(surface, _)| surface),
            Some(Surface::Desktop)
        );
        // Written and read again, nothing changes.
        let again = WidgetsFile::parse(&file.to_text()).expect("valid");
        assert_eq!(again, file);
        assert!(file.to_text().starts_with("# Spellbar's widgets"));
    }

    #[test]
    fn problems_drop_single_placements() {
        let text = r#"
[[row]]
id = "a"
widget = "builtin:clock"
[[row]]
id = "a"
widget = "builtin:timers"
[[row]]
widget = ""
"#;
        let file = WidgetsFile::parse(text).expect("valid");
        assert_eq!(file.row.len(), 1);
        assert_eq!(file.warnings().len(), 2);
        assert!(WidgetsFile::parse("[[row]]\nwidget = 3").is_err());
        assert!(WidgetsFile::parse("[[row]]\nwidget = \"x\"\nsize = \"huge\"").is_err());
    }

    #[test]
    fn new_ids_are_free() {
        let file =
            WidgetsFile::parse("[[row]]\nid = \"w1\"\nwidget = \"builtin:clock\"").expect("valid");
        assert_eq!(file.new_id(), "w2");
    }

    const LEFT: DisplayFrame = DisplayFrame {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    const RIGHT: DisplayFrame = DisplayFrame {
        x: 1920,
        y: 0,
        width: 2560,
        height: 1440,
    };

    #[test]
    fn layout_keys_ignore_order() {
        assert_eq!(layout_key(&[RIGHT, LEFT]), layout_key(&[LEFT, RIGHT]));
        assert_eq!(layout_key(&[LEFT]), "1920x1080+0+0");
        assert_ne!(layout_key(&[LEFT]), layout_key(&[LEFT, RIGHT]));
    }

    fn widget() -> DesktopWidget {
        DesktopWidget {
            placed: Placed {
                id: "d".into(),
                widget: "builtin:clock".into(),
                size: WidgetSize::Small,
                options: BTreeMap::new(),
            },
            level: DesktopLevel::Desktop,
            locked: false,
            positions: BTreeMap::new(),
        }
    }

    #[test]
    fn positions_are_remembered_per_arrangement() {
        let mut widget = widget();
        // Never placed: the next free place from the top left.
        let first = place(&widget, &[LEFT], (160, 160), 16, 1).expect("placed");
        assert_eq!((first.display, first.x, first.y), (0, 32, 32 + 176));
        // Remembered on two displays: back on the right one with both, snapped and kept on it.
        widget.positions.insert(
            layout_key(&[LEFT, RIGHT]),
            DesktopPosition {
                display: 1,
                x: 2551,
                y: 101,
            },
        );
        let both = place(&widget, &[RIGHT, LEFT], (160, 160), 16, 0).expect("placed");
        assert_eq!((both.display, both.x, both.y), (1, 2400, 96));
        // With only the left display, the position of an arrangement that fits is used.
        widget.positions.insert(
            layout_key(&[LEFT]),
            DesktopPosition {
                display: 0,
                x: 64,
                y: 64,
            },
        );
        let alone = place(&widget, &[LEFT], (160, 160), 16, 0).expect("placed");
        assert_eq!((alone.display, alone.x, alone.y), (0, 64, 64));
        assert!(place(&widget, &[], (160, 160), 16, 0).is_none());
    }

    #[test]
    fn snapping_rounds_to_the_grid() {
        assert_eq!(snap(23, 16), 16);
        assert_eq!(snap(24, 16), 32);
        assert_eq!(snap(-9, 16), -16);
        assert_eq!(snap(5, 0), 5);
    }
}
