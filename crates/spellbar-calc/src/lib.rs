//! Calculator engine for Spellbar's root search.
//!
//! [`Calculator::evaluate`] turns what the user typed into an inline [`Answer`], or `None` when
//! the input is not a calculation (plain words, app names, a bare number), so search results
//! stay free of noise. It understands:
//!
//! - **Math**: `+ - * / ^ % !`, parentheses, implicit multiplication (`2pi`, `3(4+5)`),
//!   functions (`sqrt`, `log`, `sin`, `gcd`, `round(x, 2)`, ...), constants and words
//!   (`5 plus 3`, `half of 80`, `20% of 150`, `15% off 80`).
//! - **Bases**: `0xff`, `255 in hex`, `0b1010 to dec`.
//! - **Units**: `5 km to mi`, `100 f to c`, `1.5 GiB in MB`, `3 ft 4 in to cm`, `2rem to px`.
//! - **Currencies** from a caller-provided [`RateTable`]: `100 usd to eur`, `€50 in dollars`.
//! - **Dates and times**: `time in tokyo`, `3pm london in new york`, `days until christmas`,
//!   `today + 3 weeks`, `unix 1700000000`, `2h 30m + 45m`.
//!
//! The engine never panics, never touches the network, and answers typical input in a few
//! microseconds.
//!
//! ```
//! use spellbar_calc::{AnswerKind, Calculator, Settings};
//!
//! let calc = Calculator::new(Settings::default());
//! let answer = calc.evaluate("5 km to mi").expect("a conversion");
//! assert_eq!(answer.display, "3.10686 mi");
//! assert_eq!(answer.kind, AnswerKind::Unit);
//!
//! assert_eq!(calc.evaluate("0.1 + 0.2").map(|a| a.display), Some("0.3".into()));
//! assert!(calc.evaluate("notes").is_none());
//! assert!(calc.evaluate("42").is_none());
//! ```

#![warn(missing_docs)]
// Numeric code converts between integers and floats on purpose, always after range checks.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::float_cmp
)]

mod answer;
mod datetime;
mod eval;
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

use crate::datetime::DateDir;
use crate::eval::{Ctx, Value};
use crate::format::NumberFormat;
use crate::lexer::{Lexer, Tok};
use crate::units::Interp;

/// Longer inputs are not calculations worth answering inline.
const MAX_INPUT_LEN: usize = 256;
/// Most tokens a single input may have.
pub(crate) const MAX_TOKENS: usize = 128;
/// Deepest nesting the parser accepts.
pub(crate) const MAX_DEPTH: usize = 48;

/// What kind of answer an [`Answer`] is, for icons and actions in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AnswerKind {
    /// Plain arithmetic and functions.
    Math,
    /// A unit conversion or a quantity with units.
    Unit,
    /// A currency conversion or an amount of money.
    Currency,
    /// A time of day, an instant, or a Unix timestamp.
    Time,
    /// A calendar date or week number.
    Date,
    /// A length of time.
    Duration,
    /// A conversion between number bases.
    Base,
    /// A calculation involving percentages.
    Percentage,
}

/// An inline answer for root search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// Formatted for display, with digit grouping: `1,234.5`, `3.10686 mi`.
    pub display: String,
    /// Plain value for copying, without grouping or units: `1234.5`, `3.10685596119`.
    pub raw: String,
    /// What kind of answer this is.
    pub kind: AnswerKind,
    /// A longer description, such as `5 kilometres = 3.10686 miles`.
    pub explanation: Option<String>,
}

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

/// The calculator. Cheap to keep around; [`evaluate`](Self::evaluate) takes `&self`.
#[derive(Debug, Clone)]
pub struct Calculator {
    settings: Settings,
}

impl Default for Calculator {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}

impl Calculator {
    /// Creates a calculator with the given settings.
    pub fn new(settings: Settings) -> Self {
        units::warm_up();
        Self { settings }
    }

    /// The current settings.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Replaces the settings.
    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    /// Replaces the currency rates, for example after a refresh.
    pub fn set_rates(&mut self, rates: Option<RateTable>) {
        self.settings.rates = rates;
    }

    /// Evaluates `input`. Returns `None` when the input isn't a calculation (plain words, app
    /// names, a bare number like `42`) or can't be computed, so root search shows no noise.
    pub fn evaluate(&self, input: &str) -> Option<Answer> {
        let input = input.trim();
        if input.is_empty() || input.len() > MAX_INPUT_LEN {
            return None;
        }
        let lower = normalize(input);
        if let Some(answer) = datetime::answer(self, &lower) {
            return Some(answer);
        }
        self.expression(input)
    }

    fn format(&self) -> NumberFormat {
        NumberFormat {
            decimal: self.settings.decimal_separator,
            group: self.settings.group_separator,
        }
    }

    fn expression(&self, input: &str) -> Option<Answer> {
        let tokens = Lexer::tokenize(input, self.settings.comma_decimal()).ok()?;
        let query = parser::parse(&tokens, &eval::is_name).ok()?;
        let fmt = self.format();
        for (interp, currency_words) in interpretations(&tokens) {
            let mut ctx = Ctx::new(&self.settings, interp, currency_words);
            match answer::build(&mut ctx, &query, fmt) {
                Err(Error::Dimension) => {}
                result => return result.ok().flatten(),
            }
        }
        None
    }

    /// Evaluates a sub-expression for date phrases ("days until <expr>").
    pub(crate) fn eval_value(&self, text: &str, dir: DateDir) -> Result<Value, Error> {
        let tokens = Lexer::tokenize(text, self.settings.comma_decimal())?;
        let query = parser::parse(&tokens, &eval::is_name)?;
        if query.target.is_some() {
            return Err(Error::Syntax);
        }
        let mut last = Err(Error::Syntax);
        for (interp, currency_words) in interpretations(&tokens) {
            let mut ctx = Ctx::new(&self.settings, interp, currency_words);
            ctx.dir = dir;
            last = ctx.eval(&query.expr).map(|t| t.val);
            if !matches!(last, Err(Error::Dimension)) {
                break;
            }
        }
        last
    }
}

/// Readings to try in order: as written, then with `m` as minutes, then with `pounds` as a
/// currency. Later readings are only tried when the input has the ambiguous word and an
/// earlier reading mixed incompatible dimensions.
fn interpretations(tokens: &[Tok<'_>]) -> impl Iterator<Item = (Interp, bool)> {
    let has = |words: &[&str]| {
        tokens
            .iter()
            .any(|t| matches!(t, Tok::Ident(w) if words.iter().any(|x| x.eq_ignore_ascii_case(w))))
    };
    let minutes = has(&["m"]);
    let pounds = has(&["pound", "pounds"]);
    [
        Some((Interp::default(), false)),
        minutes.then_some((Interp { m_is_minute: true }, false)),
        pounds.then_some((Interp::default(), true)),
    ]
    .into_iter()
    .flatten()
}

/// Lower case with single spaces, for phrase matching.
fn normalize(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for word in input.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().flat_map(char::to_lowercase));
    }
    out
}
