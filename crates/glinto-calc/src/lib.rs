//! Calculator engine for Glinto's root search.

#![warn(missing_docs)]
// Numeric code converts between integers and floats on purpose, always after range checks.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::float_cmp
)]

mod format;
mod num;
mod rates;
mod settings;
mod units;

pub use jiff;

pub use rates::{CurrencyCode, RateTable};
pub use settings::{AngleUnit, Clock, ClockFormat, Settings};

/// Why an input produced no answer. Internal: callers only see `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Error {
    /// Not well-formed.
    Syntax,
    /// A word that is not a unit, constant, function, currency or date.
    Unknown,
    /// Incompatible dimensions, such as metres plus seconds.
    Dimension,
    /// Outside a function's domain, overflow, or not finite.
    Domain,
    /// A currency conversion without rates.
    NoRate,
    /// Too long or too deeply nested.
    TooComplex,
}
