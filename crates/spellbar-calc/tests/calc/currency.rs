use spellbar_calc::{AnswerKind, Calculator, Settings};

use crate::{calc, check_display, check_explanation, check_kind, check_none, check_raw};

#[test]
fn conversions() {
    check_display(
        &calc(),
        &[
            ("100 usd to eur", "92.00 EUR"),
            ("100 USD in EUR", "92.00 EUR"),
            ("€50 in dollars", "54.35 USD"),
            ("50€ to usd", "54.35 USD"),
            ("10k jpy in usd", "66.67 USD"),
            ("¥10000 in usd", "66.67 USD"),
            ("£20 to eur", "23.00 EUR"),
            ("20 gbp to euros", "23.00 EUR"),
            ("50 pounds to usd", "62.50 USD"),
            ("100 usd to btc", "0.002 BTC"),
            ("1 btc in usd", "50,000.00 USD"),
            ("1 usd to jpy", "150 JPY"),
            ("1000 jpy to eur", "6.13 EUR"),
            ("C$100 to usd", "74.07 USD"),
            ("5 million usd to eur", "4,600,000.00 EUR"),
            ("100 bucks in euro", "92.00 EUR"),
        ],
    );
}

#[test]
fn arithmetic() {
    check_display(
        &calc(),
        &[
            ("$5 + $3", "8.00 USD"),
            ("$5 + 3 eur in usd", "8.26 USD"),
            ("20 usd * 3", "60.00 USD"),
            ("100 usd - 10%", "90.00 USD"),
            ("15% of $80", "12.00 USD"),
            ("$100 / 4", "25.00 USD"),
            ("$10 / $4", "2.5"),
        ],
    );
    check_kind(
        &calc(),
        &[
            ("100 usd to eur", AnswerKind::Currency),
            ("$5 + $3", AnswerKind::Currency),
        ],
    );
    check_raw(
        &calc(),
        &[("1 btc in usd", "50000.00"), ("100 usd to eur", "92.00")],
    );
    check_explanation(
        &calc(),
        &[(
            "100 usd to eur",
            "100.00 USD = 92.00 EUR · 1 USD = 0.92 EUR",
        )],
    );
}

#[test]
fn without_rates() {
    let calc = Calculator::new(Settings {
        rates: None,
        ..crate::settings()
    });
    check_none(&calc, &["100 usd to eur", "€50 in dollars", "$5 + 3 eur"]);
    // Same-currency arithmetic needs no rates.
    check_display(&calc, &[("$5 + $3", "8.00 USD")]);
}

#[test]
fn unknown_currencies() {
    check_none(
        &calc(),
        &[
            "100 usd to xyz",
            "100 xyz to usd",
            "5 dollars",
            "$5",
            "100 usd",
        ],
    );
}

#[test]
fn table_codes_beyond_iso() {
    let mut settings = crate::settings();
    if let Some(rates) = settings.rates.as_mut() {
        rates.insert("DOGE", 5.0);
        rates.insert("XYZ", 2.0);
    }
    let calc = Calculator::new(settings);
    check_display(
        &calc,
        &[
            ("1 usd to doge", "5.00 DOGE"),
            ("10 xyz to usd", "5.00 USD"),
        ],
    );
}
