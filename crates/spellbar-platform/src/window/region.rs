//! Regions of a display the user describes, for custom window commands and the slots of
//! multi-app layouts (WIN-3). Like [`geometry`](super::geometry) this is plain math, tested
//! on every platform.
//!
//! A [`Region`] gives the left and top edges and the size of a window inside a display's
//! work area, each as a share of the work area ([`Length::Fraction`]) or in the units the
//! platform places windows in ([`Length::Pixels`]). "Left 60 %" is `x = 0`, `y = 0`,
//! `width = 60 %`, `height = 100 %`.
//!
//! Displays are chosen by [number](display_numbers): 1 is the primary display, the others
//! follow from left to right and then from top to bottom, the order a user reads them in.

use super::geometry::{Display, Rect};

/// A distance along one side of the work area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    /// A share of the work area's width or height, from 0 to 1.
    Fraction(f64),
    /// An absolute distance in the platform's units: physical pixels on Windows and X11,
    /// points on macOS.
    Pixels(i32),
}

impl Length {
    /// The whole side.
    pub const FULL: Self = Self::Fraction(1.0);
    /// Nothing: the near edge.
    pub const ZERO: Self = Self::Fraction(0.0);

    /// The distance on a side `length` units long, rounded to whole units and kept within
    /// `0..=length`.
    pub fn resolve(self, length: i32) -> i32 {
        let length = length.max(0);
        match self {
            Self::Fraction(share) => scale(length, share),
            Self::Pixels(pixels) => pixels.clamp(0, length),
        }
    }

    /// Parses the notation of the window layouts file and the settings page: `60%`,
    /// `0.6` (a share), `640` or `640px` (units). Negative values and shares above 100 %
    /// are refused.
    ///
    /// # Errors
    ///
    /// A message that says what a valid length looks like.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let invalid = || format!("“{text}” is not a length: write 60%, 0.6 or 640px");
        if let Some(percent) = text.strip_suffix('%') {
            let value: f64 = percent.trim().parse().map_err(|_| invalid())?;
            return Self::fraction(value / 100.0).ok_or_else(invalid);
        }
        if let Some(pixels) = text.strip_suffix("px") {
            let value: i32 = pixels.trim().parse().map_err(|_| invalid())?;
            return (value >= 0)
                .then_some(Self::Pixels(value))
                .ok_or_else(invalid);
        }
        if let Ok(value) = text.parse::<i32>() {
            return (value >= 0)
                .then_some(Self::Pixels(value))
                .ok_or_else(invalid);
        }
        let value: f64 = text.parse().map_err(|_| invalid())?;
        Self::fraction(value).ok_or_else(invalid)
    }

    /// A share from 0 to 1; `None` outside that range or for NaN.
    pub fn fraction(share: f64) -> Option<Self> {
        (0.0..=1.0)
            .contains(&share)
            .then_some(Self::Fraction(share))
    }

    /// The notation [`Length::parse`] reads: `60%` (to a hundredth of a percent) or
    /// `640px`.
    pub fn to_notation(self) -> String {
        match self {
            Self::Fraction(share) => {
                let percent = (share * 10_000.0).round() / 100.0;
                format!("{percent}%")
            }
            Self::Pixels(pixels) => format!("{pixels}px"),
        }
    }
}

impl std::fmt::Display for Length {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_notation())
    }
}

/// `length × share`, rounded half up, kept within `0..=length`.
fn scale(length: i32, share: f64) -> i32 {
    let share = if share.is_finite() {
        share.clamp(0.0, 1.0)
    } else {
        0.0
    };
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a share of a length that fits in an i32"
    )]
    let scaled = (f64::from(length) * share).round() as i32;
    scaled.clamp(0, length)
}

/// Where in a display's work area a window goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    /// The window's left edge, from the left edge of the work area.
    pub x: Length,
    /// The window's top edge, from the top edge of the work area.
    pub y: Length,
    /// The window's width.
    pub width: Length,
    /// The window's height.
    pub height: Length,
}

impl Default for Region {
    /// The whole work area.
    fn default() -> Self {
        Self {
            x: Length::ZERO,
            y: Length::ZERO,
            width: Length::FULL,
            height: Length::FULL,
        }
    }
}

/// One axis of a region resolved on one side of the work area: the near and far edge,
/// relative to the work area's origin.
fn edges(start: Length, size: Length, length: i32) -> (i32, i32) {
    let length = length.max(1);
    // Two shares are summed before rounding, so that regions which meet as shares (0–60 %
    // and 60–100 %) also meet in units.
    let (near, far) = if let (Length::Fraction(a), Length::Fraction(b)) = (start, size) {
        (scale(length, a), scale(length, a + b))
    } else {
        let near = start.resolve(length);
        (near, near + size.resolve(length))
    };
    // At least one unit wide, inside the work area: a region that runs off the far side
    // moves back in rather than shrinking.
    let size = (far - near).clamp(1, length);
    let near = near.clamp(0, length - size);
    (near, near + size)
}

impl Region {
    /// The frame a window gets in `work_area`, leaving `gap` units between it and the
    /// edges of the work area and half of `gap` at edges inside the work area, which another
    /// region may share: the same rule built-in layouts follow, so two regions that meet
    /// leave exactly `gap` between their windows. The frame is never smaller than one unit.
    pub fn place(&self, work_area: Rect, gap: i32) -> Rect {
        let gap = gap.max(0);
        let (left, right) = edges(self.x, self.width, work_area.width);
        let (top, bottom) = edges(self.y, self.height, work_area.height);
        let before = |edge: i32| if edge == 0 { gap } else { gap - gap / 2 };
        let after = |edge: i32, length: i32| if edge >= length { gap } else { gap / 2 };
        let outer = Rect::from_edges(
            work_area.x + left,
            work_area.y + top,
            work_area.x + right,
            work_area.y + bottom,
        );
        let inner = outer.inset(
            before(left),
            before(top),
            after(right, work_area.width),
            after(bottom, work_area.height),
        );
        Rect::new(
            inner.x.min(outer.right() - 1),
            inner.y.min(outer.bottom() - 1),
            inner.width.max(1),
            inner.height.max(1),
        )
    }

    /// The region, in shares of `work_area`, that [`Region::place`] turns back into
    /// about `frame` with the same `gap`: for saving an arrangement of windows. Edges within
    /// `gap` and a little more of the work area's edges snap to them, so a window placed by a
    /// layout is saved as touching the edge; shares are rounded to a tenth of a percent.
    pub fn from_frame(frame: Rect, work_area: Rect, gap: i32) -> Self {
        let gap = gap.max(0);
        let axis = |start: i32, end: i32, origin: i32, length: i32| {
            let length = length.max(1);
            let snap = gap + SNAP;
            let near = start - origin;
            let far = end - origin;
            let near = if near <= snap {
                0
            } else {
                (near - (gap - gap / 2)).min(length)
            };
            let far = if far >= length - snap {
                length
            } else {
                (far + gap / 2).max(0)
            };
            let share =
                |value: i32| (f64::from(value) / f64::from(length) * 1000.0).round() / 1000.0;
            let near_share = share(near.clamp(0, length));
            let far_share = share(far.clamp(0, length)).max(near_share);
            (
                Length::Fraction(near_share),
                Length::Fraction(((far_share - near_share) * 1000.0).round() / 1000.0),
            )
        };
        let (x, width) = axis(frame.x, frame.right(), work_area.x, work_area.width);
        let (y, height) = axis(frame.y, frame.bottom(), work_area.y, work_area.height);
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// How far beyond the gap an edge may be from the work area's edge and still snap to it in
/// [`Region::from_frame`]: window managers keep windows a few units off the edges.
const SNAP: i32 = 16;

/// The displays in the order users number them: the primary display (the first of the
/// platform's list) is 1, the others follow from left to right and then from top to bottom.
/// Holds indexes into `displays`.
pub fn display_numbers(displays: &[Display]) -> Vec<usize> {
    let mut others: Vec<usize> = (1..displays.len()).collect();
    others.sort_by_key(|&index| {
        let frame = displays[index].frame;
        (frame.x, frame.y, index)
    });
    (!displays.is_empty())
        .then_some(0)
        .into_iter()
        .chain(others)
        .collect()
}

/// The index into `displays` of display `number` as [`display_numbers`] counts them, from 1;
/// `None` when there is no such display.
pub fn display_by_number(displays: &[Display], number: u32) -> Option<usize> {
    let position = usize::try_from(number.checked_sub(1)?).ok()?;
    display_numbers(displays).get(position).copied()
}

/// The number [`display_numbers`] gives the display at `index`.
pub fn number_of_display(displays: &[Display], index: usize) -> Option<u32> {
    let position = display_numbers(displays)
        .iter()
        .position(|&other| other == index)?;
    u32::try_from(position + 1).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0, 25, 1920, 1055);

    fn region(x: Length, y: Length, width: Length, height: Length) -> Region {
        Region {
            x,
            y,
            width,
            height,
        }
    }

    fn pct(percent: f64) -> Length {
        Length::Fraction(percent / 100.0)
    }

    #[test]
    fn lengths_parse_shares_and_units() {
        assert_eq!(Length::parse("60%"), Ok(pct(60.0)));
        assert_eq!(Length::parse(" 12.5 % "), Ok(Length::Fraction(0.125)));
        assert_eq!(Length::parse("0.6"), Ok(Length::Fraction(0.6)));
        assert_eq!(Length::parse("1"), Ok(Length::Pixels(1)));
        assert_eq!(Length::parse("640"), Ok(Length::Pixels(640)));
        assert_eq!(Length::parse("640px"), Ok(Length::Pixels(640)));
        assert_eq!(Length::parse("1.0"), Ok(Length::Fraction(1.0)));
        for bad in ["", "abc", "-5", "-5px", "120%", "1.5", "NaN", "60 %%"] {
            assert!(Length::parse(bad).is_err(), "{bad} should not parse");
        }
    }

    #[test]
    fn lengths_write_what_they_read() {
        for text in ["60%", "33.33%", "0%", "100%", "640px", "0px"] {
            let length = Length::parse(text).expect("valid");
            assert_eq!(length.to_notation(), text);
            assert_eq!(Length::parse(&length.to_notation()), Ok(length));
        }
        assert_eq!(Length::Fraction(1.0 / 3.0).to_notation(), "33.33%");
    }

    #[test]
    fn left_sixty_percent_fills_the_left_of_the_work_area() {
        let left = region(Length::ZERO, Length::ZERO, pct(60.0), Length::FULL);
        assert_eq!(left.place(AREA, 0), Rect::new(0, 25, 1152, 1055));
    }

    #[test]
    fn regions_that_meet_as_shares_meet_in_units_with_one_gap_between() {
        let area = Rect::new(0, 0, 1001, 700);
        let left = region(Length::ZERO, Length::ZERO, pct(33.3), Length::FULL);
        let right = region(pct(33.3), Length::ZERO, pct(66.7), Length::FULL);
        let a = left.place(area, 0);
        let b = right.place(area, 0);
        assert_eq!(a.right(), b.x);
        assert_eq!(b.right(), area.right());

        let a = left.place(area, 9);
        let b = right.place(area, 9);
        assert_eq!(a.x, 9, "outer edges keep the whole gap");
        assert_eq!(b.right(), area.right() - 9);
        assert_eq!(b.x - a.right(), 9, "inner edges keep half each");
        assert_eq!((a.y, a.bottom()), (9, 691));
    }

    #[test]
    fn pixel_regions_are_kept_inside_the_work_area() {
        let fixed = region(
            Length::Pixels(1500),
            Length::Pixels(100),
            Length::Pixels(800),
            Length::Pixels(600),
        );
        // 1500 + 800 runs off the right side, so the window moves back in, keeping its size.
        assert_eq!(fixed.place(AREA, 0), Rect::new(1120, 125, 800, 600));
        let huge = region(
            Length::ZERO,
            Length::ZERO,
            Length::Pixels(5000),
            Length::Pixels(5000),
        );
        assert_eq!(huge.place(AREA, 0), AREA);
    }

    #[test]
    fn mixed_regions_offset_by_units_and_size_by_shares() {
        let centered = region(Length::Pixels(100), pct(10.0), pct(50.0), pct(80.0));
        assert_eq!(centered.place(AREA, 0), Rect::new(100, 25 + 106, 960, 844));
    }

    #[test]
    fn regions_never_collapse() {
        let empty = region(Length::FULL, Length::FULL, Length::ZERO, Length::ZERO);
        let frame = empty.place(AREA, 40);
        assert!(!frame.is_empty());
        assert!(frame.x >= AREA.x && frame.right() <= AREA.right());
    }

    #[test]
    fn whole_region_with_a_gap_matches_maximize() {
        let frame = Region::default().place(AREA, 12);
        assert_eq!(frame, AREA.inset(12, 12, 12, 12));
        assert_eq!(
            frame,
            super::super::geometry::place(
                super::super::geometry::Layout::Maximize,
                frame,
                AREA,
                12
            )
        );
    }

    #[test]
    fn frames_turn_back_into_the_regions_that_placed_them() {
        for gap in [0, 8, 13] {
            for wanted in [
                region(Length::ZERO, Length::ZERO, pct(60.0), Length::FULL),
                region(pct(60.0), Length::ZERO, pct(40.0), pct(50.0)),
                region(pct(25.0), pct(10.0), pct(50.0), pct(80.0)),
            ] {
                let frame = wanted.place(AREA, gap);
                let saved = Region::from_frame(frame, AREA, gap);
                let again = saved.place(AREA, gap);
                assert!(
                    again.approx_eq(&frame, 2),
                    "gap {gap}: {wanted:?} saved as {saved:?} places {again:?}, not {frame:?}"
                );
            }
        }
    }

    #[test]
    fn frames_near_the_edges_snap_to_them() {
        let frame = Rect::new(4, 25 + 30, 900, 1055 - 40);
        let saved = Region::from_frame(frame, AREA, 0);
        assert_eq!(saved.x, Length::ZERO);
        assert_eq!(saved.y, Length::Fraction(0.028));
        assert_eq!(saved.height, Length::Fraction(0.972));
    }

    fn display(x: i32, y: i32) -> Display {
        let frame = Rect::new(x, y, 1000, 800);
        Display {
            frame,
            work_area: frame,
        }
    }

    #[test]
    fn displays_are_numbered_primary_first_then_left_to_right() {
        let displays = [
            display(0, 0),
            display(1000, 0),
            display(-1000, 0),
            display(0, -800),
        ];
        assert_eq!(display_numbers(&displays), vec![0, 2, 3, 1]);
        assert_eq!(display_by_number(&displays, 1), Some(0));
        assert_eq!(display_by_number(&displays, 2), Some(2));
        assert_eq!(display_by_number(&displays, 4), Some(1));
        assert_eq!(display_by_number(&displays, 5), None);
        assert_eq!(display_by_number(&displays, 0), None);
        assert_eq!(number_of_display(&displays, 1), Some(4));
        assert!(display_numbers(&[]).is_empty());
    }
}
