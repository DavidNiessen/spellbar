//! Calculator settings.

use jiff::ZonedDateTime;

use crate::rates::RateTable;

/// Unit used for trigonometric functions when an argument carries no angle unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AngleUnit {
    /// `sin(1)` means one radian.
    #[default]
    Radians,
    /// `sin(30)` means thirty degrees.
    Degrees,
}

/// How times of day are written in answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClockFormat {
    /// `15:30`
    #[default]
    Hour24,
    /// `3:30 PM`
    Hour12,
}

/// Source of the current time.
///
/// The calculator reads the clock only for date and time queries, never for plain math.
#[derive(Debug, Clone, Default)]
pub enum Clock {
    /// The system clock in the system time zone.
    #[default]
    System,
    /// A fixed instant and time zone. Used by tests and benchmarks for deterministic answers.
    Fixed(ZonedDateTime),
}

impl Clock {
    /// The current instant according to this clock.
    pub fn now(&self) -> ZonedDateTime {
        match self {
            Self::System => ZonedDateTime::now(),
            Self::Fixed(now) => now.clone(),
        }
    }
}

/// Settings for a [`Calculator`](crate::Calculator).
///
/// `Settings::default()` uses `.` as the decimal separator, `,` for digit grouping, radians,
/// a 24-hour clock, a 16 px CSS root font size, no currency rates and the system clock.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Decimal separator, `.` or `,`. With `,`, function arguments are separated by `;`
    /// (or by a comma followed by a space).
    pub decimal_separator: char,
    /// Character placed between groups of three digits in [`Answer::display`](crate::Answer),
    /// or `None` for no grouping. Never used in [`Answer::raw`](crate::Answer).
    pub group_separator: Option<char>,
    /// Unit for trigonometric functions applied to plain numbers.
    pub angle_unit: AngleUnit,
    /// How times of day are written.
    pub clock_format: ClockFormat,
    /// Root font size in CSS pixels, used by the `rem` and `em` units.
    pub css_root_font_size: f64,
    /// Exchange rates for currency conversion. `None` disables currency answers.
    pub rates: Option<RateTable>,
    /// Source of the current time for date and time queries.
    pub clock: Clock,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            decimal_separator: '.',
            group_separator: Some(','),
            angle_unit: AngleUnit::Radians,
            clock_format: ClockFormat::Hour24,
            css_root_font_size: 16.0,
            rates: None,
            clock: Clock::System,
        }
    }
}

impl Settings {
    /// Settings for locales that write `1.234,5`: decimal comma and `.` grouping.
    pub fn decimal_comma() -> Self {
        Self {
            decimal_separator: ',',
            group_separator: Some('.'),
            ..Self::default()
        }
    }

    pub(crate) fn comma_decimal(&self) -> bool {
        self.decimal_separator == ','
    }
}
