//! Benchmarks for `Calculator::evaluate` on typical root-search input.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use spellbar_calc::jiff::civil::Date;
use spellbar_calc::jiff::tz::TimeZone;
use spellbar_calc::{Calculator, Clock, RateTable, Settings};

fn calculator() -> Calculator {
    let tz = TimeZone::get("Europe/Berlin").expect("bundled tzdb");
    let now = Date::constant(2026, 12, 11)
        .at(14, 30, 0, 0)
        .to_zoned_datetime(tz)
        .expect("valid instant");
    let rates = RateTable::new("USD")
        .expect("valid")
        .with_rate("EUR", 0.92)
        .with_rate("JPY", 150.0);
    Calculator::new(Settings {
        clock: Clock::Fixed(now),
        rates: Some(rates),
        ..Settings::default()
    })
}

const INPUTS: &[(&str, &str)] = &[
    ("math_simple", "2 + 3 * 4"),
    ("math_functions", "sqrt(16) + sin(pi/2) * 2^10"),
    ("math_words", "20% of 150"),
    ("unit", "5 km to mi"),
    ("unit_compound", "60 mph in km/h"),
    ("currency", "10k jpy in usd"),
    ("base", "255 in hex"),
    ("time_zone", "3pm london in new york"),
    ("date", "days until christmas"),
    ("duration", "2h 30m + 45m"),
    ("reject_word", "notes"),
    ("reject_app", "1password"),
];

fn evaluate(c: &mut Criterion) {
    let calc = calculator();
    let mut group = c.benchmark_group("evaluate");
    for (name, input) in INPUTS {
        group.bench_function(*name, |b| b.iter(|| calc.evaluate(black_box(input))));
    }
    group.finish();
}

criterion_group!(benches, evaluate);
criterion_main!(benches);
