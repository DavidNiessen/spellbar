//! Rectangles and displays in desktop coordinates, and the layout math of window commands
//! (WIN-1). Nothing here talks to the operating system, so every rule is tested on every
//! platform.
//!
//! Coordinates span all displays: `x` grows to the right and `y` grows downwards from the top
//! left corner of the primary display, so displays left of or above it have negative
//! coordinates. Units are what the platform positions windows in: physical pixels on Windows
//! and X11, points on macOS.

/// A rectangle in desktop coordinates. A rectangle without area (zero or negative width or
/// height) is [empty](Rect::is_empty).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: i32,
    /// Height.
    pub height: i32,
}

impl Rect {
    /// A rectangle with its top left corner at `x`, `y`.
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The rectangle between two corners: `left`, `top` inclusive, `right`, `bottom`
    /// exclusive.
    pub const fn from_edges(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self::new(left, top, right - left, bottom - top)
    }

    /// The right edge (exclusive).
    pub const fn right(&self) -> i32 {
        self.x + self.width
    }

    /// The bottom edge (exclusive).
    pub const fn bottom(&self) -> i32 {
        self.y + self.height
    }

    /// Whether the rectangle has no area.
    pub const fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    /// The area in square units; 0 for an empty rectangle.
    pub fn area(&self) -> i64 {
        if self.is_empty() {
            0
        } else {
            i64::from(self.width) * i64::from(self.height)
        }
    }

    /// The overlap of two rectangles, `None` when they do not overlap.
    pub fn intersection(&self, other: &Self) -> Option<Self> {
        let rect = Self::from_edges(
            self.x.max(other.x),
            self.y.max(other.y),
            self.right().min(other.right()),
            self.bottom().min(other.bottom()),
        );
        (!rect.is_empty()).then_some(rect)
    }

    /// The centre, rounded towards the top left.
    pub const fn center(&self) -> (i32, i32) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }

    /// The rectangle shrunk by the given distances from each edge.
    #[must_use]
    pub const fn inset(&self, left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self::new(
            self.x + left,
            self.y + top,
            self.width - left - right,
            self.height - top - bottom,
        )
    }

    /// Whether every edge is within `tolerance` of the other rectangle's.
    pub fn approx_eq(&self, other: &Self, tolerance: i32) -> bool {
        (self.x - other.x).abs() <= tolerance
            && (self.y - other.y).abs() <= tolerance
            && (self.right() - other.right()).abs() <= tolerance
            && (self.bottom() - other.bottom()).abs() <= tolerance
    }
}

/// A display (monitor) attached to the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Display {
    /// The whole display.
    pub frame: Rect,
    /// The part of the display windows should use: the frame without menu bars, docks,
    /// task bars and panels.
    pub work_area: Rect,
}

/// Where a window command puts a window on its display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Layout {
    /// The left half.
    LeftHalf,
    /// The right half.
    RightHalf,
    /// The top half.
    TopHalf,
    /// The bottom half.
    BottomHalf,
    /// The first third: the left third on a landscape display, the top third on a portrait
    /// one. The other thirds follow the same rule.
    FirstThird,
    /// The middle third.
    CenterThird,
    /// The last third: the right third, or the bottom third on a portrait display.
    LastThird,
    /// The first two thirds.
    FirstTwoThirds,
    /// The middle two thirds.
    CenterTwoThirds,
    /// The last two thirds.
    LastTwoThirds,
    /// The top left quarter.
    TopLeftQuarter,
    /// The top right quarter.
    TopRightQuarter,
    /// The bottom left quarter.
    BottomLeftQuarter,
    /// The bottom right quarter.
    BottomRightQuarter,
    /// A sixth: three columns and two rows on a landscape display, two columns and three
    /// rows on a portrait one, counted from the top left, row by row.
    Sixth(SixthPosition),
    /// The whole work area.
    Maximize,
    /// Almost the whole work area: [`ALMOST_MAXIMIZE`] of it, centred.
    AlmostMaximize,
    /// The whole height of the work area, keeping the width and the horizontal position.
    MaximizeHeight,
    /// The current size, centred in the work area.
    Center,
    /// A comfortable size for most windows, [`REASONABLE_SIZE`] of the work area, centred.
    ReasonableSize,
}

/// One of the six cells of [`Layout::Sixth`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SixthPosition {
    /// Top left.
    TopLeft,
    /// Top centre on a landscape display, top right on a portrait one.
    TopCenter,
    /// Top right on a landscape display, middle left on a portrait one.
    TopRight,
    /// Bottom left on a landscape display, middle right on a portrait one.
    BottomLeft,
    /// Bottom centre on a landscape display, bottom left on a portrait one.
    BottomCenter,
    /// Bottom right.
    BottomRight,
}

impl SixthPosition {
    /// The six cells in reading order.
    pub const ALL: [Self; 6] = [
        Self::TopLeft,
        Self::TopCenter,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomCenter,
        Self::BottomRight,
    ];

    fn index(self) -> i32 {
        match self {
            Self::TopLeft => 0,
            Self::TopCenter => 1,
            Self::TopRight => 2,
            Self::BottomLeft => 3,
            Self::BottomCenter => 4,
            Self::BottomRight => 5,
        }
    }
}

/// The share of the work area [`Layout::AlmostMaximize`] fills, in each direction.
pub const ALMOST_MAXIMIZE: f64 = 0.9;
/// The share of the work area's width and height [`Layout::ReasonableSize`] fills.
pub const REASONABLE_SIZE: (f64, f64) = (0.6, 0.75);

/// A span of cells along one axis: cells `start..end` of `count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    start: i32,
    end: i32,
    count: i32,
}

impl Span {
    const WHOLE: Self = Self::new(0, 1, 1);

    const fn new(start: i32, end: i32, count: i32) -> Self {
        Self { start, end, count }
    }

    /// The edges of the span within `origin..origin + length`, and whether each touches the
    /// edge of the area. Edges are rounded the same way for every span, so neighbouring
    /// cells share their edge exactly.
    fn edges(self, origin: i32, length: i32) -> (i32, i32) {
        let at = |cell: i32| {
            let offset = i64::from(length) * i64::from(cell) * 2 / i64::from(self.count);
            // Round half up: (2x + 1) / 2.
            origin + i32::try_from(offset.div_euclid(2) + offset.rem_euclid(2)).unwrap_or(0)
        };
        (at(self.start), at(self.end))
    }
}

/// A cell of a grid over the work area: columns and rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    columns: Span,
    rows: Span,
}

impl Layout {
    /// Every layout, in the order the commands are listed.
    pub const ALL: [Self; 25] = [
        Self::LeftHalf,
        Self::RightHalf,
        Self::TopHalf,
        Self::BottomHalf,
        Self::FirstThird,
        Self::CenterThird,
        Self::LastThird,
        Self::FirstTwoThirds,
        Self::CenterTwoThirds,
        Self::LastTwoThirds,
        Self::TopLeftQuarter,
        Self::TopRightQuarter,
        Self::BottomLeftQuarter,
        Self::BottomRightQuarter,
        Self::Sixth(SixthPosition::TopLeft),
        Self::Sixth(SixthPosition::TopCenter),
        Self::Sixth(SixthPosition::TopRight),
        Self::Sixth(SixthPosition::BottomLeft),
        Self::Sixth(SixthPosition::BottomCenter),
        Self::Sixth(SixthPosition::BottomRight),
        Self::Maximize,
        Self::AlmostMaximize,
        Self::MaximizeHeight,
        Self::Center,
        Self::ReasonableSize,
    ];

    /// The grid cell of the layout on a work area of this shape, `None` for layouts that
    /// are not cells of a grid.
    fn cell(self, portrait: bool) -> Option<Cell> {
        let halves = |columns: Span, rows: Span| Some(Cell { columns, rows });
        // Thirds run along the longer side.
        let thirds = |start, end| {
            let span = Span::new(start, end, 3);
            if portrait {
                halves(Span::WHOLE, span)
            } else {
                halves(span, Span::WHOLE)
            }
        };
        match self {
            Self::LeftHalf => halves(Span::new(0, 1, 2), Span::WHOLE),
            Self::RightHalf => halves(Span::new(1, 2, 2), Span::WHOLE),
            Self::TopHalf => halves(Span::WHOLE, Span::new(0, 1, 2)),
            Self::BottomHalf => halves(Span::WHOLE, Span::new(1, 2, 2)),
            Self::FirstThird => thirds(0, 1),
            Self::CenterThird => thirds(1, 2),
            Self::LastThird => thirds(2, 3),
            Self::FirstTwoThirds => thirds(0, 2),
            Self::CenterTwoThirds => {
                // The middle two thirds are not a span of a third grid: a sixth grid is.
                let span = Span::new(1, 5, 6);
                if portrait {
                    halves(Span::WHOLE, span)
                } else {
                    halves(span, Span::WHOLE)
                }
            }
            Self::LastTwoThirds => thirds(1, 3),
            Self::TopLeftQuarter => halves(Span::new(0, 1, 2), Span::new(0, 1, 2)),
            Self::TopRightQuarter => halves(Span::new(1, 2, 2), Span::new(0, 1, 2)),
            Self::BottomLeftQuarter => halves(Span::new(0, 1, 2), Span::new(1, 2, 2)),
            Self::BottomRightQuarter => halves(Span::new(1, 2, 2), Span::new(1, 2, 2)),
            Self::Sixth(position) => {
                let (columns, rows) = if portrait { (2, 3) } else { (3, 2) };
                let index = position.index();
                let (column, row) = (index % columns, index / columns);
                halves(
                    Span::new(column, column + 1, columns),
                    Span::new(row, row + 1, rows),
                )
            }
            Self::Maximize
            | Self::AlmostMaximize
            | Self::MaximizeHeight
            | Self::Center
            | Self::ReasonableSize => None,
        }
    }
}

/// Where `layout` puts a window whose frame is `window`, on a display with `work_area`,
/// leaving `gap` units between windows and around the edges of the work area. Neighbouring
/// cells (the left and right halves, three thirds) share their edges exactly, so the gap
/// between two windows equals the gap at the edges.
pub fn place(layout: Layout, window: Rect, work_area: Rect, gap: i32) -> Rect {
    let gap = gap.max(0);
    let usable = shrink(work_area, gap, gap, gap, gap);
    if let Some(cell) = layout.cell(work_area.height > work_area.width) {
        let (left, right) = cell.columns.edges(work_area.x, work_area.width);
        let (top, bottom) = cell.rows.edges(work_area.y, work_area.height);
        // Outer edges keep the whole gap, inner edges half of it from each side.
        let before = |edge: i32, outer: i32| if edge == outer { gap } else { gap - gap / 2 };
        let after = |edge: i32, outer: i32| if edge == outer { gap } else { gap / 2 };
        return shrink(
            Rect::from_edges(left, top, right, bottom),
            before(left, work_area.x),
            before(top, work_area.y),
            after(right, work_area.right()),
            after(bottom, work_area.bottom()),
        );
    }
    match layout {
        Layout::AlmostMaximize => centered_share(usable, ALMOST_MAXIMIZE, ALMOST_MAXIMIZE),
        Layout::ReasonableSize => centered_share(usable, REASONABLE_SIZE.0, REASONABLE_SIZE.1),
        Layout::MaximizeHeight => {
            let width = window.width.clamp(1, usable.width.max(1));
            let x = window
                .x
                .clamp(usable.x, (usable.right() - width).max(usable.x));
            Rect::new(x, usable.y, width, usable.height)
        }
        Layout::Center => {
            let width = window.width.clamp(1, usable.width.max(1));
            let height = window.height.clamp(1, usable.height.max(1));
            centered(usable, width, height)
        }
        // Maximize, and grid layouts that never get here.
        _ => usable,
    }
}

/// A rectangle shrunk from each edge, but never below one unit in either direction.
fn shrink(rect: Rect, left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    let inner = rect.inset(left, top, right, bottom);
    Rect::new(
        inner.x.min(rect.right() - 1),
        inner.y.min(rect.bottom() - 1),
        inner.width.max(1),
        inner.height.max(1),
    )
}

/// A rectangle of `width` × `height` centred in `area`.
fn centered(area: Rect, width: i32, height: i32) -> Rect {
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

/// The given share of `area` in each direction, centred in it.
fn centered_share(area: Rect, width: f64, height: f64) -> Rect {
    let scale = |length: i32, share: f64| {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a share of a length that fits in an i32"
        )]
        let scaled = (f64::from(length) * share).round() as i32;
        scaled.clamp(1, length.max(1))
    };
    centered(area, scale(area.width, width), scale(area.height, height))
}

/// The display a window is on: the one it overlaps most, or the one whose centre is nearest
/// to the window's centre when it overlaps none. `None` without displays.
pub fn display_of(window: Rect, displays: &[Display]) -> Option<usize> {
    let overlap = |display: &Display| {
        display
            .frame
            .intersection(&window)
            .map_or(0, |rect| rect.area())
    };
    let best = (0..displays.len()).max_by(|&a, &b| {
        // Prefer the earlier display on ties.
        overlap(&displays[a])
            .cmp(&overlap(&displays[b]))
            .then(b.cmp(&a))
    })?;
    if overlap(&displays[best]) > 0 {
        return Some(best);
    }
    let (cx, cy) = window.center();
    (0..displays.len()).min_by_key(|&index| {
        let (dx, dy) = displays[index].frame.center();
        let (dx, dy) = (i64::from(dx - cx), i64::from(dy - cy));
        dx * dx + dy * dy
    })
}

/// Which way [`neighbor_display`] goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// The next display: to the right, or below at the same horizontal position.
    Next,
    /// The previous display.
    Previous,
}

/// The display after or before `current`, ordered from left to right and then from top to
/// bottom, wrapping around at the ends. `None` with fewer than two displays.
pub fn neighbor_display(
    current: usize,
    displays: &[Display],
    direction: Direction,
) -> Option<usize> {
    if displays.len() < 2 || current >= displays.len() {
        return None;
    }
    let mut order: Vec<usize> = (0..displays.len()).collect();
    order.sort_by_key(|&index| {
        let frame = displays[index].frame;
        (frame.x, frame.y, index)
    });
    let position = order.iter().position(|&index| index == current)?;
    let count = order.len();
    let next = match direction {
        Direction::Next => (position + 1) % count,
        Direction::Previous => (position + count - 1) % count,
    };
    Some(order[next])
}

/// Where a window lands when moved from one display to another: at the same relative
/// position, scaled by the ratio of the two work areas, and kept inside the target's work
/// area with `gap` around it.
pub fn move_to_display(window: Rect, from: &Display, to: &Display, gap: i32) -> Rect {
    let gap = gap.max(0);
    let source = from.work_area;
    let target = shrink(to.work_area, gap, gap, gap, gap);
    let scale = |value: i32, from_length: i32, to_length: i32| {
        if from_length <= 0 {
            return value;
        }
        let scaled = i64::from(value) * i64::from(to_length) / i64::from(from_length);
        i32::try_from(scaled).unwrap_or(i32::MAX)
    };
    let width = scale(window.width, source.width, to.work_area.width).clamp(1, target.width.max(1));
    let height =
        scale(window.height, source.height, to.work_area.height).clamp(1, target.height.max(1));
    let x = to.work_area.x + scale(window.x - source.x, source.width, to.work_area.width);
    let y = to.work_area.y + scale(window.y - source.y, source.height, to.work_area.height);
    Rect::new(
        x.clamp(target.x, (target.right() - width).max(target.x)),
        y.clamp(target.y, (target.bottom() - height).max(target.y)),
        width,
        height,
    )
}

/// Space a panel or dock reserves at the edges of the X11 screen
/// (`_NET_WM_STRUT_PARTIAL`): how far it reaches in from each edge of the root window, and
/// along which stretch of that edge (`start` and `end` inclusive).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct Strut {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
    pub left_start_y: i32,
    pub left_end_y: i32,
    pub right_start_y: i32,
    pub right_end_y: i32,
    pub top_start_x: i32,
    pub top_end_x: i32,
    pub bottom_start_x: i32,
    pub bottom_end_x: i32,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl Strut {
    /// A strut from the twelve values of `_NET_WM_STRUT_PARTIAL`, or the four of
    /// `_NET_WM_STRUT`, which reserve the whole length of each edge of a `root_width` ×
    /// `root_height` screen.
    pub(crate) fn from_values(values: &[u32], root_width: i32, root_height: i32) -> Option<Self> {
        let value = |index: usize| i32::try_from(*values.get(index)?).ok();
        match values.len() {
            12.. => Some(Self {
                left: value(0)?,
                right: value(1)?,
                top: value(2)?,
                bottom: value(3)?,
                left_start_y: value(4)?,
                left_end_y: value(5)?,
                right_start_y: value(6)?,
                right_end_y: value(7)?,
                top_start_x: value(8)?,
                top_end_x: value(9)?,
                bottom_start_x: value(10)?,
                bottom_end_x: value(11)?,
            }),
            4..12 => Some(Self {
                left: value(0)?,
                right: value(1)?,
                top: value(2)?,
                bottom: value(3)?,
                left_start_y: 0,
                left_end_y: root_height - 1,
                right_start_y: 0,
                right_end_y: root_height - 1,
                top_start_x: 0,
                top_end_x: root_width - 1,
                bottom_start_x: 0,
                bottom_end_x: root_width - 1,
            }),
            _ => None,
        }
    }
}

/// The work area of a monitor on an X11 screen of `root_width` × `root_height`: the monitor
/// without the space panels reserve on it. A strut is measured from the edge of the whole
/// screen, so it only takes from monitors it reaches into.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn work_area_with_struts(
    monitor: Rect,
    root_width: i32,
    root_height: i32,
    struts: &[Strut],
) -> Rect {
    let (mut left, mut top, mut right, mut bottom) =
        (monitor.x, monitor.y, monitor.right(), monitor.bottom());
    for strut in struts {
        let reserved = [
            (
                strut.left,
                Rect::from_edges(0, strut.left_start_y, strut.left, strut.left_end_y + 1),
            ),
            (
                strut.right,
                Rect::from_edges(
                    root_width - strut.right,
                    strut.right_start_y,
                    root_width,
                    strut.right_end_y + 1,
                ),
            ),
            (
                strut.top,
                Rect::from_edges(strut.top_start_x, 0, strut.top_end_x + 1, strut.top),
            ),
            (
                strut.bottom,
                Rect::from_edges(
                    strut.bottom_start_x,
                    root_height - strut.bottom,
                    strut.bottom_end_x + 1,
                    root_height,
                ),
            ),
        ];
        for (edge, (size, rect)) in reserved.into_iter().enumerate() {
            if size <= 0 || rect.intersection(&monitor).is_none() {
                continue;
            }
            match edge {
                0 => left = left.max(rect.right()),
                1 => right = right.min(rect.x),
                2 => top = top.max(rect.bottom()),
                _ => bottom = bottom.min(rect.y),
            }
        }
    }
    let area = Rect::from_edges(left, top, right, bottom);
    // A strut that covers the whole monitor is a mistake of the panel: ignore them all.
    if area.is_empty() { monitor } else { area }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0, 0, 1920, 1080);
    const WINDOW: Rect = Rect::new(100, 100, 800, 600);

    fn at(layout: Layout) -> Rect {
        place(layout, WINDOW, AREA, 0)
    }

    fn display(x: i32, y: i32, width: i32, height: i32) -> Display {
        let frame = Rect::new(x, y, width, height);
        Display {
            frame,
            work_area: frame,
        }
    }

    #[test]
    fn rect_basics() {
        let a = Rect::new(0, 0, 100, 50);
        assert_eq!(a.right(), 100);
        assert_eq!(a.bottom(), 50);
        assert_eq!(a.area(), 5000);
        assert_eq!(a.center(), (50, 25));
        assert_eq!(Rect::from_edges(10, 20, 30, 60), Rect::new(10, 20, 20, 40));
        assert!(Rect::new(0, 0, 0, 10).is_empty());
        assert_eq!(Rect::new(0, 0, -5, 10).area(), 0);
        assert_eq!(
            a.intersection(&Rect::new(50, 25, 100, 100)),
            Some(Rect::new(50, 25, 50, 25))
        );
        assert_eq!(a.intersection(&Rect::new(100, 0, 10, 10)), None);
        assert!(a.approx_eq(&Rect::new(2, -2, 99, 51), 3));
        assert!(!a.approx_eq(&Rect::new(5, 0, 100, 50), 3));
    }

    #[test]
    fn halves_split_the_work_area() {
        assert_eq!(at(Layout::LeftHalf), Rect::new(0, 0, 960, 1080));
        assert_eq!(at(Layout::RightHalf), Rect::new(960, 0, 960, 1080));
        assert_eq!(at(Layout::TopHalf), Rect::new(0, 0, 1920, 540));
        assert_eq!(at(Layout::BottomHalf), Rect::new(0, 540, 1920, 540));
    }

    #[test]
    fn thirds_follow_the_longer_side() {
        assert_eq!(at(Layout::FirstThird), Rect::new(0, 0, 640, 1080));
        assert_eq!(at(Layout::CenterThird), Rect::new(640, 0, 640, 1080));
        assert_eq!(at(Layout::LastThird), Rect::new(1280, 0, 640, 1080));
        assert_eq!(at(Layout::FirstTwoThirds), Rect::new(0, 0, 1280, 1080));
        assert_eq!(at(Layout::CenterTwoThirds), Rect::new(320, 0, 1280, 1080));
        assert_eq!(at(Layout::LastTwoThirds), Rect::new(640, 0, 1280, 1080));
        let portrait = Rect::new(0, 0, 1080, 1920);
        assert_eq!(
            place(Layout::FirstThird, WINDOW, portrait, 0),
            Rect::new(0, 0, 1080, 640)
        );
        assert_eq!(
            place(Layout::LastTwoThirds, WINDOW, portrait, 0),
            Rect::new(0, 640, 1080, 1280)
        );
    }

    #[test]
    fn quarters_and_sixths_tile_the_work_area() {
        assert_eq!(at(Layout::TopLeftQuarter), Rect::new(0, 0, 960, 540));
        assert_eq!(at(Layout::TopRightQuarter), Rect::new(960, 0, 960, 540));
        assert_eq!(at(Layout::BottomLeftQuarter), Rect::new(0, 540, 960, 540));
        assert_eq!(
            at(Layout::BottomRightQuarter),
            Rect::new(960, 540, 960, 540)
        );
        let sixths: Vec<Rect> = SixthPosition::ALL
            .into_iter()
            .map(|position| at(Layout::Sixth(position)))
            .collect();
        assert_eq!(
            sixths,
            vec![
                Rect::new(0, 0, 640, 540),
                Rect::new(640, 0, 640, 540),
                Rect::new(1280, 0, 640, 540),
                Rect::new(0, 540, 640, 540),
                Rect::new(640, 540, 640, 540),
                Rect::new(1280, 540, 640, 540),
            ]
        );
        let portrait = Rect::new(0, 0, 1080, 1920);
        assert_eq!(
            place(Layout::Sixth(SixthPosition::TopRight), WINDOW, portrait, 0),
            Rect::new(0, 640, 540, 640),
            "the third cell of a portrait display starts the second row"
        );
    }

    /// Cells of every grid layout cover the work area without overlapping, also when the
    /// work area does not divide evenly and does not start at the origin.
    #[test]
    fn cells_share_edges_on_odd_sizes() {
        let area = Rect::new(-1366, 27, 1367, 741);
        let groups: [&[Layout]; 4] = [
            &[Layout::LeftHalf, Layout::RightHalf],
            &[Layout::FirstThird, Layout::CenterThird, Layout::LastThird],
            &[
                Layout::TopLeftQuarter,
                Layout::TopRightQuarter,
                Layout::BottomLeftQuarter,
                Layout::BottomRightQuarter,
            ],
            &[
                Layout::Sixth(SixthPosition::TopLeft),
                Layout::Sixth(SixthPosition::TopCenter),
                Layout::Sixth(SixthPosition::TopRight),
                Layout::Sixth(SixthPosition::BottomLeft),
                Layout::Sixth(SixthPosition::BottomCenter),
                Layout::Sixth(SixthPosition::BottomRight),
            ],
        ];
        for group in groups {
            let cells: Vec<Rect> = group
                .iter()
                .map(|&layout| place(layout, WINDOW, area, 0))
                .collect();
            let total: i64 = cells.iter().map(Rect::area).sum();
            assert_eq!(total, area.area(), "{group:?} cover {cells:?}");
            for (i, a) in cells.iter().enumerate() {
                assert_eq!(a.intersection(&area), Some(*a), "{a:?} inside");
                for b in &cells[i + 1..] {
                    assert_eq!(a.intersection(b), None, "{a:?} and {b:?} overlap");
                }
            }
        }
        assert_eq!(
            place(Layout::FirstTwoThirds, WINDOW, area, 0).right(),
            place(Layout::LastThird, WINDOW, area, 0).x
        );
    }

    #[test]
    fn gaps_are_even_between_windows_and_at_the_edges() {
        let gap = 10;
        let left = place(Layout::LeftHalf, WINDOW, AREA, gap);
        let right = place(Layout::RightHalf, WINDOW, AREA, gap);
        assert_eq!(left, Rect::new(10, 10, 945, 1060));
        assert_eq!(right, Rect::new(965, 10, 945, 1060));
        assert_eq!(right.x - left.right(), gap);
        // An odd gap still adds up between neighbours.
        let gap = 7;
        let thirds: Vec<Rect> = [Layout::FirstThird, Layout::CenterThird, Layout::LastThird]
            .into_iter()
            .map(|layout| place(layout, WINDOW, AREA, gap))
            .collect();
        assert_eq!(thirds[0].x, 7);
        assert_eq!(thirds[1].x - thirds[0].right(), gap);
        assert_eq!(thirds[2].x - thirds[1].right(), gap);
        assert_eq!(AREA.right() - thirds[2].right(), gap);
        let quarter = place(Layout::BottomRightQuarter, WINDOW, AREA, gap);
        assert_eq!(AREA.bottom() - quarter.bottom(), gap);
        assert_eq!(
            quarter.y - place(Layout::TopRightQuarter, WINDOW, AREA, gap).bottom(),
            gap
        );
        assert_eq!(
            place(Layout::Maximize, WINDOW, AREA, 12),
            Rect::new(12, 12, 1896, 1056)
        );
    }

    #[test]
    fn huge_gaps_never_produce_empty_frames() {
        for layout in Layout::ALL {
            let frame = place(layout, WINDOW, Rect::new(0, 0, 300, 200), 500);
            assert!(!frame.is_empty(), "{layout:?}: {frame:?}");
        }
        let frame = place(Layout::Maximize, WINDOW, AREA, -20);
        assert_eq!(frame, AREA, "negative gaps count as none");
    }

    #[test]
    fn maximize_variants() {
        assert_eq!(at(Layout::Maximize), AREA);
        assert_eq!(at(Layout::AlmostMaximize), Rect::new(96, 54, 1728, 972));
        assert_eq!(at(Layout::MaximizeHeight), Rect::new(100, 0, 800, 1080));
        let wide = Rect::new(1500, 10, 3000, 400);
        assert_eq!(
            place(Layout::MaximizeHeight, wide, AREA, 0),
            Rect::new(0, 0, 1920, 1080),
            "a window wider than the area is narrowed"
        );
        assert_eq!(
            place(
                Layout::MaximizeHeight,
                Rect::new(1500, 10, 800, 400),
                AREA,
                0
            ),
            Rect::new(1120, 0, 800, 1080),
            "kept inside the area"
        );
    }

    #[test]
    fn center_and_reasonable_size() {
        assert_eq!(at(Layout::Center), Rect::new(560, 240, 800, 600));
        let offset = Rect::new(1920, -200, 2560, 1400);
        assert_eq!(
            place(Layout::Center, WINDOW, offset, 0),
            Rect::new(1920 + 880, -200 + 400, 800, 600)
        );
        let large = Rect::new(0, 0, 4000, 3000);
        assert_eq!(
            place(Layout::Center, large, AREA, 20),
            Rect::new(20, 20, 1880, 1040),
            "too large windows shrink to the area"
        );
        assert_eq!(at(Layout::ReasonableSize), Rect::new(384, 135, 1152, 810));
    }

    #[test]
    fn the_display_of_a_window_is_the_one_it_overlaps_most() {
        let displays = [display(0, 0, 1920, 1080), display(1920, 0, 2560, 1440)];
        assert_eq!(display_of(WINDOW, &displays), Some(0));
        assert_eq!(
            display_of(Rect::new(1800, 100, 400, 300), &displays),
            Some(1),
            "more of it is on the second display"
        );
        assert_eq!(
            display_of(Rect::new(5000, 100, 400, 300), &displays),
            Some(1),
            "off every display: the nearest"
        );
        assert_eq!(display_of(WINDOW, &[]), None);
        let same = [display(0, 0, 1920, 1080), display(0, 0, 1920, 1080)];
        assert_eq!(display_of(WINDOW, &same), Some(0), "ties go to the first");
    }

    #[test]
    fn neighbors_go_left_to_right_and_wrap() {
        // Listed out of order, as systems do.
        let displays = [
            display(1920, 0, 1920, 1080),
            display(-1280, 200, 1280, 1024),
            display(0, 0, 1920, 1080),
        ];
        assert_eq!(neighbor_display(1, &displays, Direction::Next), Some(2));
        assert_eq!(neighbor_display(2, &displays, Direction::Next), Some(0));
        assert_eq!(neighbor_display(0, &displays, Direction::Next), Some(1));
        assert_eq!(neighbor_display(1, &displays, Direction::Previous), Some(0));
        assert_eq!(neighbor_display(2, &displays, Direction::Previous), Some(1));
        assert_eq!(neighbor_display(0, &displays[..1], Direction::Next), None);
        assert_eq!(neighbor_display(7, &displays, Direction::Next), None);
        let stacked = [display(0, 1080, 1920, 1080), display(0, 0, 1920, 1080)];
        assert_eq!(neighbor_display(1, &stacked, Direction::Next), Some(0));
    }

    #[test]
    fn moving_between_displays_keeps_the_relative_place() {
        let from = display(0, 0, 1920, 1080);
        let to = display(1920, 0, 3840, 2160);
        assert_eq!(
            move_to_display(Rect::new(960, 540, 480, 270), &from, &to, 0),
            Rect::new(1920 + 1920, 1080, 960, 540)
        );
        assert_eq!(
            move_to_display(Rect::new(1920 + 1920, 1080, 960, 540), &to, &from, 0),
            Rect::new(960, 540, 480, 270),
            "and back"
        );
        let small = display(-1280, 0, 1280, 720);
        let maximized = move_to_display(AREA, &from, &small, 8);
        assert_eq!(
            maximized,
            Rect::new(-1272, 8, 1264, 704),
            "kept inside the gap"
        );
        let with_dock = Display {
            frame: Rect::new(0, 0, 1920, 1080),
            work_area: Rect::new(0, 25, 1920, 1000),
        };
        let moved = move_to_display(Rect::new(0, 25, 960, 1000), &with_dock, &to, 0);
        assert_eq!(moved, Rect::new(1920, 0, 1920, 2160));
    }

    #[test]
    fn struts_take_space_only_from_the_monitors_they_reach() {
        let (root_width, root_height) = (3840, 1080);
        let left_monitor = Rect::new(0, 0, 1920, 1080);
        let right_monitor = Rect::new(1920, 0, 1920, 1080);
        // A top panel on the left monitor only, and a bottom dock across both.
        let panel = Strut::from_values(&[0, 0, 32, 0, 0, 0, 0, 0, 0, 1919, 0, 0], 0, 0)
            .expect("partial strut");
        assert_eq!(
            (panel.top, panel.top_start_x, panel.top_end_x),
            (32, 0, 1919)
        );
        let dock = Strut::from_values(&[0, 0, 0, 48], root_width, root_height).expect("strut");
        assert_eq!(dock.bottom_end_x, 3839);
        let struts = [panel, dock];
        assert_eq!(
            work_area_with_struts(left_monitor, root_width, root_height, &struts),
            Rect::new(0, 32, 1920, 1000)
        );
        assert_eq!(
            work_area_with_struts(right_monitor, root_width, root_height, &struts),
            Rect::new(1920, 0, 1920, 1032)
        );
        let side = Strut {
            right: 64,
            right_start_y: 0,
            right_end_y: 1079,
            ..Strut::default()
        };
        assert_eq!(
            work_area_with_struts(right_monitor, root_width, root_height, &[side]),
            Rect::new(1920, 0, 1856, 1080)
        );
        assert_eq!(
            work_area_with_struts(left_monitor, root_width, root_height, &[side]),
            left_monitor
        );
        let everything = Strut {
            left: 4000,
            left_end_y: 1079,
            ..Strut::default()
        };
        assert_eq!(
            work_area_with_struts(left_monitor, root_width, root_height, &[everything]),
            left_monitor,
            "a strut covering the monitor is ignored"
        );
        assert_eq!(Strut::from_values(&[1, 2], 10, 10), None);
    }
}
