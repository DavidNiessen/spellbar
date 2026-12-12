//! Table-driven tests for `Calculator::evaluate`.

mod bases;
mod currency;
mod datetime;
mod detection;
mod formatting;
mod math;
mod never_panics;
mod units;

use spellbar_calc::jiff::ZonedDateTime;
use spellbar_calc::jiff::civil::Date;
use spellbar_calc::jiff::tz::TimeZone;
use spellbar_calc::{AnswerKind, Calculator, Clock, RateTable, Settings};

/// Friday, 11 December 2026, 14:30 in Berlin (UTC+1).
pub(crate) fn now() -> ZonedDateTime {
    let tz = TimeZone::get("Europe/Berlin").expect("bundled tzdb");
    Date::constant(2026, 12, 11)
        .at(14, 30, 0, 0)
        .to_zoned_datetime(tz)
        .expect("valid instant")
}

pub(crate) fn rates() -> RateTable {
    RateTable::new("USD")
        .expect("valid")
        .with_rate("EUR", 0.92)
        .with_rate("GBP", 0.8)
        .with_rate("JPY", 150.0)
        .with_rate("CAD", 1.35)
        .with_rate("BTC", 0.000_02)
}

pub(crate) fn settings() -> Settings {
    Settings {
        clock: Clock::Fixed(now()),
        rates: Some(rates()),
        ..Settings::default()
    }
}

pub(crate) fn calc() -> Calculator {
    Calculator::new(settings())
}

/// Checks every `(input, display)` pair and reports all mismatches at once.
pub(crate) fn check_display(calc: &Calculator, cases: &[(&str, &str)]) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(input, want)| {
            let got = calc.evaluate(input).map(|a| a.display);
            (got.as_deref() != Some(*want))
                .then(|| format!("{input:?}: want {want:?}, got {got:?}"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Checks that none of the inputs produce an answer.
pub(crate) fn check_none(calc: &Calculator, inputs: &[&str]) {
    let failures: Vec<String> = inputs
        .iter()
        .filter_map(|input| {
            calc.evaluate(input)
                .map(|a| format!("{input:?}: got {a:?}"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Checks the kind of each answer.
pub(crate) fn check_kind(calc: &Calculator, cases: &[(&str, AnswerKind)]) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(input, want)| {
            let got = calc.evaluate(input).map(|a| a.kind);
            (got != Some(*want)).then(|| format!("{input:?}: want {want:?}, got {got:?}"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Checks `(input, raw)` pairs.
pub(crate) fn check_raw(calc: &Calculator, cases: &[(&str, &str)]) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(input, want)| {
            let got = calc.evaluate(input).map(|a| a.raw);
            (got.as_deref() != Some(*want))
                .then(|| format!("{input:?}: want {want:?}, got {got:?}"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Checks `(input, explanation)` pairs.
pub(crate) fn check_explanation(calc: &Calculator, cases: &[(&str, &str)]) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(input, want)| {
            let got = calc.evaluate(input).and_then(|a| a.explanation);
            (got.as_deref() != Some(*want))
                .then(|| format!("{input:?}: want {want:?}, got {got:?}"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
