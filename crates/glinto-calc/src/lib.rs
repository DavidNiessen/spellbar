//! Calculator engine for Glinto's root search.

#![warn(missing_docs)]

mod rates;
mod settings;

pub use jiff;

pub use rates::{CurrencyCode, RateTable};
pub use settings::{AngleUnit, Clock, ClockFormat, Settings};
