use proptest::prelude::*;

use crate::calc;

/// Fragments that exercise every part of the grammar.
const FRAGMENTS: &[&str] = &[
    "1",
    "0",
    "42",
    "3.14",
    "1e9",
    "1e-9",
    "0xff",
    "0b101",
    "0o7",
    "1,000",
    ".5",
    "2027-03-01",
    "15:30",
    "3pm",
    "+",
    "-",
    "*",
    "/",
    "^",
    "**",
    "%",
    "!",
    "(",
    ")",
    ",",
    ";",
    "'",
    "\"",
    "²",
    "³",
    "√",
    "€",
    "$",
    "£",
    "R$",
    "->",
    "=",
    " ",
    "  ",
    "km",
    "mi",
    "m",
    "h",
    "s",
    "in",
    "to",
    "as",
    "of",
    "off",
    "per",
    "and",
    "plus",
    "x",
    "times",
    "divided",
    "by",
    "half",
    "sqrt",
    "sin",
    "log",
    "min",
    "max",
    "round",
    "gcd",
    "pi",
    "e",
    "k",
    "million",
    "usd",
    "eur",
    "dollars",
    "pounds",
    "°C",
    "f",
    "c",
    "GiB",
    "MB",
    "hex",
    "bin",
    "dec",
    "fraction",
    "sci",
    "unix",
    "now",
    "today",
    "tomorrow",
    "christmas",
    "monday",
    "next",
    "march",
    "time",
    "tokyo",
    "new york",
    "days",
    "until",
    "since",
    "ago",
    "week",
    "number",
    "squared",
    "°",
    "0",
    "-0",
    "1e308",
    "9999999999999999999999999999999999999999",
    "notes",
    "1password",
];

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    #[test]
    fn arbitrary_strings(s in "\\PC{0,64}") {
        let _ = calc().evaluate(&s);
    }

    #[test]
    fn ascii_soup(s in "[ -~]{0,48}") {
        let _ = calc().evaluate(&s);
    }

    #[test]
    fn grammar_fragments(parts in prop::collection::vec(prop::sample::select(FRAGMENTS), 0..12)) {
        let input = parts.concat();
        let _ = calc().evaluate(&input);
        let spaced = parts.join(" ");
        let _ = calc().evaluate(&spaced);
    }
}

#[test]
fn pathological_inputs() {
    let calc = calc();
    let long = "9".repeat(10_000);
    let inputs = [
        "(".repeat(200),
        ")".repeat(200),
        "-".repeat(200) + "1",
        "1+".repeat(100) + "1",
        "2^".repeat(100) + "2",
        "sqrt(".repeat(60) + "2",
        long.clone(),
        format!("{long} km to mi"),
        "9999999999999999999999999999999999999999999!".to_string(),
        "170!".to_string(),
        "1e308 * 1e308".to_string(),
        "2^99999999".to_string(),
        "0xffffffffffffffffffffffffffffffffff".to_string(),
        "unix 99999999999999999999".to_string(),
        "today + 99999999 years".to_string(),
        "today + 1e300 days".to_string(),
        "monday in 999999 weeks".to_string(),
        "days until 9999-12-31".to_string(),
        "10^-400".to_string(),
        "round(1, 1e300)".to_string(),
        "ncr(10000, 5000)".to_string(),
        "gcd(-170141183460469231731687303715884105728, 1)".to_string(),
        "-170141183460469231731687303715884105728 * -1".to_string(),
        "1 m^127 to km^127".to_string(),
        "time in ".to_string() + &"a".repeat(300),
        "\u{0}\u{1}\u{7f}".to_string(),
        "é".repeat(100),
        "3pm 3pm 3pm in in in".to_string(),
    ];
    for input in &inputs {
        let _ = calc.evaluate(input);
    }
}
