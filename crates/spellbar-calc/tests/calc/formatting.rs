use spellbar_calc::{Calculator, Settings};

use crate::{check_display, check_raw};

fn comma() -> Calculator {
    Calculator::new(
        Settings {
            ..Settings::decimal_comma()
        }
        .with_test_clock(),
    )
}

trait TestClock {
    fn with_test_clock(self) -> Self;
}

impl TestClock for Settings {
    fn with_test_clock(self) -> Self {
        Settings {
            clock: crate::settings().clock,
            rates: Some(crate::rates()),
            ..self
        }
    }
}

#[test]
fn decimal_comma() {
    check_display(
        &comma(),
        &[
            ("1,5 + 1", "2,5"),
            ("1234,5 * 2", "2.469"),
            ("1.234,5 * 2", "2.469"),
            ("max(1,5; 2)", "2"),
            ("max(1, 5)", "5"),
            ("1.000 * 2", "2.000"),
            ("1/3", "0,333333333333"),
            ("2,5 km to m", "2.500 m"),
            ("100 usd to eur", "92,00 EUR"),
            ("2^100", "1,26765060023e30"),
        ],
    );
    check_raw(&comma(), &[("1.000 * 2", "2000"), ("1,5 + 1", "2,5")]);
}

#[test]
fn grouping() {
    let none = Calculator::new(
        Settings {
            group_separator: None,
            ..Settings::default()
        }
        .with_test_clock(),
    );
    check_display(
        &none,
        &[("1000 * 1000", "1000000"), ("1234.5 * 1", "1234.5")],
    );
    let space = Calculator::new(
        Settings {
            group_separator: Some(' '),
            ..Settings::default()
        }
        .with_test_clock(),
    );
    check_display(&space, &[("1000 * 1000", "1 000 000")]);
    let calc = crate::calc();
    check_display(
        &calc,
        &[("1000 * 1000", "1,000,000"), ("-1234567 * 1", "-1,234,567")],
    );
    check_raw(
        &calc,
        &[("1000 * 1000", "1000000"), ("1/3", "0.333333333333")],
    );
}

#[test]
fn large_and_small_numbers() {
    check_display(
        &crate::calc(),
        &[
            ("1e14 * 1", "100,000,000,000,000"),
            ("1e15 * 1", "1e15"),
            ("1e15 + 0.5", "1e15"),
            ("1e21 * 10", "1e22"),
            ("1 / 1e7", "1e-7"),
            ("1 / 1e6", "0.000001"),
            ("2 / 3", "0.666666666667"),
            ("10^20", "100,000,000,000,000,000,000"),
            ("10^21", "1e21"),
        ],
    );
}
