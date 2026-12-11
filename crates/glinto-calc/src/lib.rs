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
mod lexer;
mod num;
mod parser;
mod rates;
mod settings;
mod units;
mod zones;

pub use jiff;

pub use rates::{CurrencyCode, RateTable};
pub use settings::{AngleUnit, Clock, ClockFormat, Settings};

/// Most tokens a single input may have.
pub(crate) const MAX_TOKENS: usize = 128;
/// Deepest nesting the parser accepts.
pub(crate) const MAX_DEPTH: usize = 48;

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
