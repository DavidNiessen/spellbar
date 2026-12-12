# spellbar-calc

The calculator engine behind Spellbar's root search (features CALC-1, CALC-2, CALC-3 and BAR-4).
It turns what the user types into an inline answer, or into nothing when the input is not a
calculation, so ordinary searches stay free of noise.

- Hand-written lexer and Pratt parser, no parser generators.
- Never panics, never touches the network, no global state besides lazily built lookup tables.
- Typical input evaluates in 1 to 4 µs (see [Performance](#performance)).
- One dependency: [`jiff`](https://docs.rs/jiff) with a bundled time zone database, so time
  zones work the same on Windows, macOS and Linux.

```rust
use spellbar_calc::{AnswerKind, Calculator, RateTable, Settings};

let rates = RateTable::new("USD").unwrap().with_rate("EUR", 0.92);
let calc = Calculator::new(Settings { rates: Some(rates), ..Settings::default() });

let answer = calc.evaluate("5 km to mi").unwrap();
assert_eq!(answer.display, "3.10686 mi");          // formatted, grouped
assert_eq!(answer.raw, "3.10685596119");            // plain value to copy
assert_eq!(answer.kind, AnswerKind::Unit);
assert_eq!(answer.explanation.as_deref(), Some("5 kilometres = 3.10686 miles"));

assert!(calc.evaluate("notes").is_none());          // words and app names
assert!(calc.evaluate("42").is_none());             // bare values
```

## Answers

`Calculator::evaluate(&str) -> Option<Answer>`. An `Answer` has:

| Field | Meaning |
| --- | --- |
| `display` | Formatted for the result row, with digit grouping: `1,234.5`, `3.10686 mi`, `0b1111 1111` |
| `raw` | Plain value for copying, no grouping or unit: `1234.5`, `3.10685596119`, `0b11111111` |
| `kind` | `Math`, `Unit`, `Currency`, `Time`, `Date`, `Duration`, `Base` or `Percentage` |
| `explanation` | Optional longer text: `5 kilometres = 3.10686 miles`, `Tokyo · UTC+9 · 8 hours ahead` |

`None` means "show nothing": the input is plain words, an app name, a bare value (`42`,
`5 km`, `pi`, `christmas`), malformed, or cannot be computed (`1/0`, a currency without
rates).

## Settings

| Setting | Default | Notes |
| --- | --- | --- |
| `decimal_separator` | `.` | With `,` the input `1,5` means 1.5 and function arguments are separated by `;` (or `, `). `Settings::decimal_comma()` sets `,` and `.` grouping. |
| `group_separator` | `Some(',')` | Used in `display` only. `None` disables grouping. |
| `angle_unit` | `Radians` | For trigonometry on plain numbers. `sin(30°)` always means degrees. |
| `clock_format` | `Hour24` | `15:30` or `3:30 PM`. |
| `css_root_font_size` | `16.0` | Pixels per `rem`/`em`. |
| `rates` | `None` | A `RateTable` with rates relative to a base currency. The caller fetches and caches rates; this crate never does. |
| `clock` | `System` | `Clock::Fixed(ZonedDateTime)` for deterministic tests. |

## Supported syntax

### Math

| Input | Answer |
| --- | --- |
| `2 + 3 * 4`, `(2 + 3) * 4` | `14`, `20` |
| `2^10`, `2**10`, `5²`, `3 squared`, `2 to the power of 10` | powers (right associative: `2^3^2 = 512`) |
| `-2^2` | `-4` |
| `10 % 3`, `-7 mod 3`, `mod(10, 3)` | modulo (sign of the divisor) |
| `5!`, `fact(5)` | factorial |
| `2pi`, `3(4+5)`, `(1+2)(3+4)`, `2 sqrt(16)` | implicit multiplication |
| `1/2pi` | `1/(2π)`; but `1/2 km` and `3/4 cup` are fractions of a unit |
| `pi`, `π`, `e`, `tau`, `τ`, `phi` | constants |
| `1e9`, `2.5e-3` | scientific notation |
| `1,000,000 + 1` | grouping separators in input (outside parentheses) |
| `2^64` | `18,446,744,073,709,551,616`: integers stay exact up to 128 bits |
| `0.1 + 0.2` | `0.3`: floats are shown with 12 significant digits |
| `10k`, `5 million`, `2 dozen` | scale words |
| `5 plus 3`, `10 minus 4`, `10 times 4`, `3 x 4`, `20 divided by 4`, `20 over 4` | words for operators |
| `half of 80`, `third of 90`, `quarter of 100`, `double 21`, `twice 4` | fractions and multiples |
| `20% of 150`, `150 + 10%`, `150 - 10%`, `15% off 80`, `200 * 5%` | percentages |
| `0.75 to fraction`, `123456 to sci` | output formats |

Functions (with parentheses, and without for one-argument functions: `sqrt 2`, `sin 30°`):

`sqrt cbrt abs sign round floor ceil trunc` (the last four take optional digits:
`round(2.567, 2)`), `ln log log2 log10 exp` (`log(8, 2)` for other bases),
`sin cos tan sec csc cot`, `asin acos atan atan2` (also `arcsin` ...),
`sinh cosh tanh asinh acosh atanh`, `hypot`, `min max sum avg mean median`, `gcd lcm`,
`ncr choose npr`, `fact`, `unix`.

Trigonometric results within rounding error of 0, ±½ and ±1 snap to them, so `sin(pi)` is `0`.

### Number bases

| Input | Answer |
| --- | --- |
| `0xff`, `0b1010`, `0o17` | `255`, `10`, `15` |
| `255 in hex`, `255 to binary`, `8 in octal` | `0xFF`, `0b1111 1111`, `0o10` |
| `0xff to dec`, `0xff + 1 in hex` | `255`, `0x100` |

### Units

Syntax: `<value> <unit> (to|in|as|into|->) <unit>`, for example `5 km to mi`, `5km in miles`,
`100 f to c`, `1.5 GiB in MB`, `3 ft 4 in to cm`, `5'10" to cm`, `60 mph in km/h`,
`180 cm to ft in`, `2h 30m to minutes`.

- Units take SI prefixes where they make sense (`km`, `mg`, `µs`, `kWh`, `MHz`, `hPa`) and
  are recognised by symbol, singular, plural and common spellings (`kilometres`,
  `kilometers`, `km`).
- Quantities written next to each other add up: `3 ft 4 in`, `2h 30m`, `1 h 30 min 20 s`.
- Arithmetic keeps units: `5 km + 300 m`, `10 km / 2 h`, `10 m * 5 m`, `60 km/h * 2 h`.
- Compound targets split the result: `180 cm to ft in` gives `5 ft 10.8661 in`.
- Temperatures convert with offsets: `100 °F to °C`, `0 c in k`.
- Durations without a target are shown compactly: `2h 30m + 45m` gives `3h 15m`.

| Dimension | Units |
| --- | --- |
| Length | `m` (with prefixes), `in`, `ft`, `yd`, `mi`, `nmi`, `ly`, `au`, `Å`, CSS `px`, `pt`, `pc`, `rem`, `em` |
| Mass | `g` (with prefixes), `t`, `lb`, `oz`, `st`, `ct`, `ton` (short), `long ton` |
| Time | `s` (`ms`, `µs`, `ns`), `min`, `h`, `d`, `wk`, `fortnight`, `mo`, `yr`, `decade`, `century` |
| Temperature | `K`, `°C`, `°F`, `°R` (also `c`, `f`, `celsius`, `fahrenheit`) |
| Data | `bit`/`b`, `B`; SI prefixes are powers of 1000 (`kB`, `KB`, `MB`), IEC prefixes powers of 1024 (`KiB`, `MiB`); rates `bps`, `Mbps` |
| Area | `m2`/`m²`/`sq m`/`square metres`, `ha`, `ac` |
| Volume | `L` (with prefixes), `m3`, `gal`, `imp gal`, `qt`, `pint`, `cup`, `fl oz`, `tbsp`, `tsp`, `cc`, `bbl` |
| Speed | `km/h`, `kph`, `mph`, `m/s`, `kn`, `mach` |
| Energy | `J`, `cal`/`kcal`, `Wh`/`kWh`, `eV`, `BTU` |
| Power | `W` (with prefixes), `hp` |
| Pressure | `Pa`, `hPa`, `kPa`, `bar`, `mbar`, `atm`, `psi`, `mmHg`, `Torr` |
| Force | `N`, `lbf` |
| Angle | `rad`, `deg`/`°`, `grad`, `arcmin`, `arcsec`, `turn` |
| Frequency | `Hz` (with prefixes), `rpm` |
| Electricity | `A`, `V`, `Ω`, `Ah`/`mAh`, `coulomb` |

Ambiguous words are resolved by retrying: `m` is metres, but `2h 30m` reads it as minutes;
`pounds` is a mass, but `50 pounds to usd` reads it as GBP; `in` is inches in `3 ft 4 in`
and `10 in cm`, and a conversion keyword in `5 km in miles`.

### Currencies

`100 usd to eur`, `€50 in dollars`, `10k jpy in usd`, `USD 100 to EUR`, `$5 + 3 eur in usd`.
Codes are ISO 4217 (case-insensitive) plus any code the rate table contains (for example
`BTC`), common symbols (`$ € £ ¥ ₹ ₩ ₽ ₺ ₪ ₿`, `R$`, `C$`, `A$`, ...) and names (`dollars`,
`euros`, `yen`, `francs`, ...). Without a rate table, or for an unknown code, cross-currency
queries answer `None`; arithmetic within one currency still works.

### Dates and times

| Input | Answer |
| --- | --- |
| `time in tokyo`, `tokyo time`, `now in utc`, `time in america/chicago`, `time in utc+5:30` | the current time there |
| `3pm london in new york`, `15:00 utc to pst`, `9am in tokyo` | a time converted between zones |
| `days until christmas`, `days until 2027-03-01`, `weeks since 2020-01-01`, `time until new year` | durations to and from dates |
| `days between 2026-01-01 and 2026-12-25` | duration between two dates |
| `today + 3 weeks`, `2027-01-31 + 1 month`, `christmas - today`, `now + 2h` | date arithmetic (months and years move by the calendar) |
| `monday in 2 weeks`, `friday after next`, `next monday`, `last friday` | weekdays |
| `in 3 days`, `2 hours ago`, `90 days from now`, `3 days after christmas` | relative dates |
| `week number`, `week number of 2027-01-01` | ISO week |
| `unix 1700000000`, `1700000000 to date`, `now to unix`, `2027-03-01 to unix` | Unix timestamps (13 digits are read as milliseconds) |

Places come from a table of about 470 cities, regions and countries; zone abbreviations
(`UTC`, `GMT`, `PST`, `CET`, `IST`, `JST`, `AEST`, ...) map to fixed offsets, and full IANA
names work too. Dates: ISO `2027-03-01`, `march 1`, `1 march 2027`, `mar 1, 2027`, `today`,
`tomorrow`, `yesterday`, weekday names, and holidays (`christmas`, `christmas eve`,
`new year`, `new year's eve`, `halloween`, `valentine's day`, `easter`, `thanksgiving`, ...).
Dates without a year mean the next occurrence (the last one after `since`).

## Detection

The calculator answers only when the input is clearly a calculation: it must contain an
operator, a function, a conversion, a percentage, a sum of quantities or a date phrase.
Unknown words make the whole input fail. So `notes`, `1password`, `2048 game`, `c++`, `x`,
`v2.0`, `e`, `42`, `5 km` and `christmas` give `None`, while `2pi`, `0xff`, `1e9`,
`3 ft 4 in` and `5 km to m` answer. The tests list more than 100 inputs that must not
answer.

## Performance

`cargo bench -p spellbar-calc` runs a criterion benchmark over typical input. On a shared
4-core Linux container:

| Input | Time |
| --- | --- |
| `2 + 3 * 4` | 0.7 µs |
| `sqrt(16) + sin(pi/2) * 2^10` | 1.4 µs |
| `20% of 150` | 1.0 µs |
| `5 km to mi` | 2.4 µs |
| `60 mph in km/h` | 3.2 µs |
| `10k jpy in usd` | 4.2 µs |
| `255 in hex` | 0.7 µs |
| `3pm london in new york` | 1.2 µs |
| `days until christmas` | 1.2 µs |
| `2h 30m + 45m` | 1.7 µs |
| `notes` (rejected) | 0.8 µs |

Input longer than 256 bytes or 128 tokens, or nested deeper than 48 levels, is rejected
without evaluation.

## Limitations

- Numbers are `i128` or `f64`; there is no arbitrary precision. Floats show 12 significant
  digits (6 for unit conversions in `display`).
- Temperature arithmetic works in the unit of the left operand (`10 °C + 5 °C = 15 °C`);
  there are no separate temperature-difference units.
- Months and years in unit conversions use average lengths (30.44 and 365.2425 days); in date
  arithmetic they move by the calendar.
- Abbreviations such as `CST` or `IST` have one meaning each (US Central, India).
- No history, variables or multi-line input; those belong to the calculator UI.
