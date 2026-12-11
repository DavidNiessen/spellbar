//! Units of measurement: dimensions, the unit table, SI and binary prefixes, lookup, and
//! compound unit hints such as `km/h`.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::LazyLock;

/// Exponents of the base dimensions, in the order of [`Base`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) struct Dim(pub(crate) [i8; 7]);

/// Base dimensions.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Base {
    Length,
    Mass,
    Time,
    Temperature,
    Current,
    Data,
    Angle,
}

impl Dim {
    pub(crate) const NONE: Self = Self([0; 7]);

    const fn of(base: Base) -> Self {
        let mut d = [0; 7];
        d[base as usize] = 1;
        Self(d)
    }

    const fn new(l: i8, m: i8, t: i8, i: i8) -> Self {
        Self([l, m, t, 0, i, 0, 0])
    }

    pub(crate) fn is_none(self) -> bool {
        self == Self::NONE
    }

    pub(crate) fn mul(self, other: Self) -> Option<Self> {
        let mut out = [0i8; 7];
        for (o, (a, b)) in out.iter_mut().zip(self.0.iter().zip(other.0)) {
            *o = a.checked_add(b)?;
        }
        Some(Self(out))
    }

    pub(crate) fn pow(self, n: i8) -> Option<Self> {
        let mut out = [0i8; 7];
        for (o, a) in out.iter_mut().zip(self.0) {
            *o = a.checked_mul(n)?;
        }
        Some(Self(out))
    }
}

const LENGTH: Dim = Dim::of(Base::Length);
const MASS: Dim = Dim::of(Base::Mass);
pub(crate) const TIME: Dim = Dim::of(Base::Time);
pub(crate) const TEMPERATURE: Dim = Dim::of(Base::Temperature);
const DATA: Dim = Dim::of(Base::Data);
pub(crate) const ANGLE: Dim = Dim::of(Base::Angle);
const CURRENT: Dim = Dim::of(Base::Current);
const AREA: Dim = Dim::new(2, 0, 0, 0);
const VOLUME: Dim = Dim::new(3, 0, 0, 0);
const SPEED: Dim = Dim::new(1, 0, -1, 0);
const ACCEL: Dim = Dim::new(1, 0, -2, 0);
const FORCE: Dim = Dim::new(1, 1, -2, 0);
const ENERGY: Dim = Dim::new(2, 1, -2, 0);
const POWER: Dim = Dim::new(2, 1, -3, 0);
const PRESSURE: Dim = Dim::new(-1, 1, -2, 0);
const FREQUENCY: Dim = Dim::new(0, 0, -1, 0);
const CHARGE: Dim = Dim::new(0, 0, 1, 1);
const VOLTAGE: Dim = Dim::new(2, 1, -3, -1);
const RESISTANCE: Dim = Dim::new(2, 1, -3, -2);
const DATA_RATE: Dim = Dim([0, 0, -1, 0, 0, 1, 0]);

/// Which prefixes a unit accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prefixes {
    None,
    /// All decimal SI prefixes.
    Si,
    /// Only `k` and larger (and `m` for milli where it reads naturally, e.g. `mWh`).
    SiLarge,
    /// Only sub-unit prefixes (`ms`, `µs`, ...).
    SiSmall,
    /// Decimal `k`..`E` (also `K`) and binary `Ki`..`Ei`.
    Data,
}

/// A metric or binary prefix.
#[derive(Debug)]
struct Prefix {
    sym: &'static str,
    name: &'static str,
    factor: f64,
    group: PrefixGroup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrefixGroup {
    Large,
    Small,
    /// Upper-case `K`, accepted only for data units.
    DataK,
    Binary,
}

/// Index 0 is the empty prefix.
#[rustfmt::skip]
static PREFIXES: &[Prefix] = &[
    prefix("", "", 1.0, PrefixGroup::Large),
    prefix("E", "exa", 1e18, PrefixGroup::Large),
    prefix("P", "peta", 1e15, PrefixGroup::Large),
    prefix("T", "tera", 1e12, PrefixGroup::Large),
    prefix("G", "giga", 1e9, PrefixGroup::Large),
    prefix("M", "mega", 1e6, PrefixGroup::Large),
    prefix("k", "kilo", 1e3, PrefixGroup::Large),
    prefix("h", "hecto", 1e2, PrefixGroup::Small),
    prefix("da", "deca", 1e1, PrefixGroup::Small),
    prefix("d", "deci", 1e-1, PrefixGroup::Small),
    prefix("c", "centi", 1e-2, PrefixGroup::Small),
    prefix("m", "milli", 1e-3, PrefixGroup::Small),
    prefix("µ", "micro", 1e-6, PrefixGroup::Small),
    prefix("μ", "micro", 1e-6, PrefixGroup::Small),
    prefix("u", "micro", 1e-6, PrefixGroup::Small),
    prefix("n", "nano", 1e-9, PrefixGroup::Small),
    prefix("p", "pico", 1e-12, PrefixGroup::Small),
    prefix("f", "femto", 1e-15, PrefixGroup::Small),
    prefix("K", "kilo", 1e3, PrefixGroup::DataK),
    prefix("Ki", "kibi", 1024.0, PrefixGroup::Binary),
    prefix("Mi", "mebi", 1_048_576.0, PrefixGroup::Binary),
    prefix("Gi", "gibi", 1_073_741_824.0, PrefixGroup::Binary),
    prefix("Ti", "tebi", 1_099_511_627_776.0, PrefixGroup::Binary),
    prefix("Pi", "pebi", 1_125_899_906_842_624.0, PrefixGroup::Binary),
    prefix("Ei", "exbi", 1_152_921_504_606_846_976.0, PrefixGroup::Binary),
];

const fn prefix(sym: &'static str, name: &'static str, factor: f64, group: PrefixGroup) -> Prefix {
    Prefix {
        sym,
        name,
        factor,
        group,
    }
}

impl Prefixes {
    fn allows(self, prefix: &Prefix) -> bool {
        match self {
            Self::None => false,
            Self::Si => matches!(prefix.group, PrefixGroup::Large | PrefixGroup::Small),
            Self::SiLarge => prefix.group == PrefixGroup::Large || prefix.sym == "m",
            Self::SiSmall => {
                prefix.group == PrefixGroup::Small && !matches!(prefix.sym, "h" | "da" | "d" | "c")
            }
            Self::Data => matches!(
                prefix.group,
                PrefixGroup::Large | PrefixGroup::DataK | PrefixGroup::Binary
            ),
        }
    }
}

/// Units whose factor depends on settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Special {
    None,
    /// CSS `rem`/`em`: root font size in CSS pixels.
    RootEm,
}

/// One unit of the table.
#[derive(Debug)]
pub(crate) struct UnitDef {
    /// Display symbol.
    sym: &'static str,
    /// Singular and plural names, used in explanations.
    singular: &'static str,
    plural: &'static str,
    /// Extra spellings matched exactly (case-sensitive), e.g. `Ω`.
    exact: &'static [&'static str],
    /// Extra spellings matched case-insensitively. Give them in lower case.
    words: &'static [&'static str],
    /// Value of one unit in SI base units (after adding `offset`).
    factor: f64,
    /// Added before scaling, for temperatures: `si = (x + offset) * factor`.
    offset: f64,
    pub(crate) dim: Dim,
    prefixes: Prefixes,
    special: Special,
}

#[allow(clippy::too_many_arguments)]
const fn unit(
    sym: &'static str,
    singular: &'static str,
    plural: &'static str,
    exact: &'static [&'static str],
    words: &'static [&'static str],
    factor: f64,
    dim: Dim,
    prefixes: Prefixes,
) -> UnitDef {
    UnitDef {
        sym,
        singular,
        plural,
        exact,
        words,
        factor,
        offset: 0.0,
        dim,
        prefixes,
        special: Special::None,
    }
}

const INCH: f64 = 0.0254;
const POUND: f64 = 0.453_592_37;
const GALLON: f64 = 3.785_411_784e-3;
const DAY: f64 = 86_400.0;
const YEAR: f64 = 365.2425 * DAY;

use Prefixes::{Data as PData, None as PNone, Si as PSi, SiLarge as PLarge, SiSmall as PSmall};

/// The unit table: symbol, singular, plural, exact spellings, case-insensitive spellings,
/// factor to SI, dimension, accepted prefixes.
#[rustfmt::skip]
static UNITS: &[UnitDef] = &[
    // Length
    unit("m", "metre", "metres", &[], &["meter", "meters", "metre", "metres"], 1.0, LENGTH, PSi),
    unit("in", "inch", "inches", &["\""], &["inch", "inches"], INCH, LENGTH, PNone),
    unit("ft", "foot", "feet", &["'"], &["foot", "feet"], 0.3048, LENGTH, PNone),
    unit("yd", "yard", "yards", &[], &["yard", "yards"], 0.9144, LENGTH, PNone),
    unit("mi", "mile", "miles", &[], &["mile", "miles"], 1609.344, LENGTH, PNone),
    unit("nmi", "nautical mile", "nautical miles", &["NM"], &["nautical mile", "nautical miles"], 1852.0, LENGTH, PNone),
    unit("ly", "light year", "light years", &[], &["light year", "light years", "lightyear", "lightyears"], 9.460_730_472_580_8e15, LENGTH, PNone),
    unit("au", "astronomical unit", "astronomical units", &["AU"], &["astronomical unit", "astronomical units"], 1.495_978_707e11, LENGTH, PNone),
    unit("Å", "ångström", "ångströms", &[], &["angstrom", "angstroms"], 1e-10, LENGTH, PNone),
    unit("px", "pixel", "pixels", &[], &["pixel", "pixels"], INCH / 96.0, LENGTH, PNone),
    unit("pt", "point", "points", &[], &["point", "points"], INCH / 72.0, LENGTH, PNone),
    unit("pc", "pica", "picas", &[], &["pica", "picas"], INCH / 6.0, LENGTH, PNone),
    UnitDef { special: Special::RootEm, ..unit("rem", "rem", "rem", &[], &[], INCH / 96.0, LENGTH, PNone) },
    UnitDef { special: Special::RootEm, ..unit("em", "em", "em", &[], &[], INCH / 96.0, LENGTH, PNone) },
    // Mass
    unit("g", "gram", "grams", &[], &["gram", "grams", "gramme", "grammes"], 1e-3, MASS, PSi),
    unit("t", "tonne", "tonnes", &[], &["tonne", "tonnes", "metric ton", "metric tons"], 1000.0, MASS, PNone),
    unit("lb", "pound", "pounds", &["lbs"], &["pound", "pounds", "lbs"], POUND, MASS, PNone),
    unit("oz", "ounce", "ounces", &[], &["ounce", "ounces"], POUND / 16.0, MASS, PNone),
    unit("st", "stone", "stone", &[], &["stone", "stones"], POUND * 14.0, MASS, PNone),
    unit("ct", "carat", "carats", &[], &["carat", "carats"], 2e-4, MASS, PNone),
    unit("ton", "short ton", "short tons", &[], &["ton", "tons", "short ton", "short tons"], POUND * 2000.0, MASS, PNone),
    unit("long ton", "long ton", "long tons", &[], &["long ton", "long tons"], POUND * 2240.0, MASS, PNone),
    // Time
    unit("s", "second", "seconds", &[], &["sec", "secs", "second", "seconds"], 1.0, TIME, PSmall),
    unit("min", "minute", "minutes", &[], &["mins", "minute", "minutes"], 60.0, TIME, PNone),
    unit("h", "hour", "hours", &[], &["hr", "hrs", "hour", "hours"], 3600.0, TIME, PNone),
    unit("d", "day", "days", &[], &["day", "days"], DAY, TIME, PNone),
    unit("wk", "week", "weeks", &[], &["week", "weeks", "wks"], 7.0 * DAY, TIME, PNone),
    unit("fortnight", "fortnight", "fortnights", &[], &["fortnight", "fortnights"], 14.0 * DAY, TIME, PNone),
    unit("mo", "month", "months", &[], &["month", "months", "mos"], YEAR / 12.0, TIME, PNone),
    unit("yr", "year", "years", &[], &["year", "years", "yrs"], YEAR, TIME, PNone),
    unit("decade", "decade", "decades", &[], &["decade", "decades"], 10.0 * YEAR, TIME, PNone),
    unit("century", "century", "centuries", &[], &["century", "centuries"], 100.0 * YEAR, TIME, PNone),
    // Temperature
    unit("K", "kelvin", "kelvin", &[], &["kelvin", "kelvins"], 1.0, TEMPERATURE, PNone),
    UnitDef { offset: 273.15, ..unit("°C", "degree Celsius", "degrees Celsius", &["C", "ºC", "℃"], &["c", "°c", "celsius", "centigrade", "degc", "deg c", "degree celsius", "degrees celsius"], 1.0, TEMPERATURE, PNone) },
    UnitDef { offset: 459.67, ..unit("°F", "degree Fahrenheit", "degrees Fahrenheit", &["F", "ºF", "℉"], &["f", "°f", "fahrenheit", "degf", "deg f", "degree fahrenheit", "degrees fahrenheit"], 5.0 / 9.0, TEMPERATURE, PNone) },
    unit("°R", "degree Rankine", "degrees Rankine", &[], &["rankine"], 5.0 / 9.0, TEMPERATURE, PNone),
    // Data
    unit("bit", "bit", "bits", &["b"], &["bit", "bits"], 1.0, DATA, PData),
    unit("B", "byte", "bytes", &[], &["byte", "bytes", "octet", "octets"], 8.0, DATA, PData),
    unit("bps", "bit per second", "bits per second", &[], &[], 1.0, DATA_RATE, PData),
    // Angle
    unit("rad", "radian", "radians", &[], &["radian", "radians"], 1.0, ANGLE, PSmall),
    unit("°", "degree", "degrees", &["º"], &["deg", "degs", "degree", "degrees"], PI / 180.0, ANGLE, PNone),
    unit("grad", "gradian", "gradians", &[], &["gon", "gradian", "gradians"], PI / 200.0, ANGLE, PNone),
    unit("arcmin", "arcminute", "arcminutes", &["′"], &["arcminute", "arcminutes"], PI / 10_800.0, ANGLE, PNone),
    unit("arcsec", "arcsecond", "arcseconds", &["″"], &["arcsecond", "arcseconds"], PI / 648_000.0, ANGLE, PNone),
    unit("turn", "turn", "turns", &[], &["turns", "rev", "revs", "revolution", "revolutions"], 2.0 * PI, ANGLE, PNone),
    // Area
    unit("ha", "hectare", "hectares", &[], &["hectare", "hectares"], 1e4, AREA, PNone),
    unit("ac", "acre", "acres", &[], &["acre", "acres"], 4_046.856_422_4, AREA, PNone),
    // Volume
    unit("L", "litre", "litres", &["l"], &["liter", "liters", "litre", "litres"], 1e-3, VOLUME, PSi),
    unit("gal", "gallon", "gallons", &[], &["gallon", "gallons", "us gallon", "us gallons"], GALLON, VOLUME, PNone),
    unit("imp gal", "imperial gallon", "imperial gallons", &[], &["imperial gallon", "imperial gallons", "imp gal", "uk gallon", "uk gallons"], 4.546_09e-3, VOLUME, PNone),
    unit("qt", "quart", "quarts", &[], &["quart", "quarts"], GALLON / 4.0, VOLUME, PNone),
    unit("pint", "pint", "pints", &[], &["pints"], GALLON / 8.0, VOLUME, PNone),
    unit("cup", "cup", "cups", &[], &["cups"], GALLON / 16.0, VOLUME, PNone),
    unit("fl oz", "fluid ounce", "fluid ounces", &[], &["floz", "fl oz", "fluid ounce", "fluid ounces"], GALLON / 128.0, VOLUME, PNone),
    unit("tbsp", "tablespoon", "tablespoons", &[], &["tbsp", "tablespoon", "tablespoons"], GALLON / 256.0, VOLUME, PNone),
    unit("tsp", "teaspoon", "teaspoons", &[], &["tsp", "teaspoon", "teaspoons"], GALLON / 768.0, VOLUME, PNone),
    unit("cc", "cubic centimetre", "cubic centimetres", &[], &[], 1e-6, VOLUME, PNone),
    unit("bbl", "barrel", "barrels", &[], &["barrel", "barrels"], GALLON * 42.0, VOLUME, PNone),
    // Speed
    unit("mph", "mile per hour", "miles per hour", &[], &["mph"], 0.447_04, SPEED, PNone),
    unit("km/h", "kilometre per hour", "kilometres per hour", &[], &["kph", "kmh", "kmph"], 1.0 / 3.6, SPEED, PNone),
    unit("kn", "knot", "knots", &["kt", "kts"], &["knot", "knots"], 1852.0 / 3600.0, SPEED, PNone),
    unit("mach", "mach", "mach", &[], &["mach"], 340.3, SPEED, PNone),
    // Acceleration
    unit("g₀", "standard gravity", "standard gravities", &[], &["gee", "gees"], 9.806_65, ACCEL, PNone),
    // Force
    unit("N", "newton", "newtons", &[], &["newton", "newtons"], 1.0, FORCE, PSi),
    unit("lbf", "pound-force", "pounds-force", &[], &["lbf"], 4.448_221_615_260_5, FORCE, PNone),
    // Energy
    unit("J", "joule", "joules", &[], &["joule", "joules"], 1.0, ENERGY, PSi),
    unit("cal", "calorie", "calories", &[], &["calorie", "calories"], 4.184, ENERGY, PLarge),
    unit("Wh", "watt-hour", "watt-hours", &[], &["watt hour", "watt hours"], 3600.0, ENERGY, PLarge),
    unit("eV", "electronvolt", "electronvolts", &[], &["electronvolt", "electronvolts"], 1.602_176_634e-19, ENERGY, PSi),
    unit("BTU", "British thermal unit", "British thermal units", &[], &["btu", "btus"], 1_055.055_852_62, ENERGY, PNone),
    // Power
    unit("W", "watt", "watts", &[], &["w", "watt", "watts"], 1.0, POWER, PSi),
    unit("hp", "horsepower", "horsepower", &[], &["horsepower"], 745.699_871_582_270_2, POWER, PNone),
    // Pressure
    unit("Pa", "pascal", "pascals", &[], &["pascal", "pascals"], 1.0, PRESSURE, PSi),
    unit("bar", "bar", "bar", &[], &["bars"], 1e5, PRESSURE, PLarge),
    unit("atm", "atmosphere", "atmospheres", &[], &["atmosphere", "atmospheres"], 101_325.0, PRESSURE, PNone),
    unit("psi", "pound per square inch", "pounds per square inch", &[], &["psi"], 6_894.757_293_168, PRESSURE, PNone),
    unit("mmHg", "millimetre of mercury", "millimetres of mercury", &[], &["mmhg"], 133.322_387_415, PRESSURE, PNone),
    unit("Torr", "torr", "torr", &[], &["torr"], 101_325.0 / 760.0, PRESSURE, PNone),
    // Frequency
    unit("Hz", "hertz", "hertz", &[], &["hz", "hertz"], 1.0, FREQUENCY, PSi),
    unit("rpm", "revolution per minute", "revolutions per minute", &[], &["rpm"], 1.0 / 60.0, FREQUENCY, PNone),
    // Electricity
    unit("A", "ampere", "amperes", &[], &["amp", "amps", "ampere", "amperes"], 1.0, CURRENT, PSi),
    unit("V", "volt", "volts", &[], &["v", "volt", "volts"], 1.0, VOLTAGE, PSi),
    unit("Ω", "ohm", "ohms", &["ohm"], &["ohm", "ohms"], 1.0, RESISTANCE, PSi),
    unit("coulomb", "coulomb", "coulombs", &[], &["coulomb", "coulombs"], 1.0, CHARGE, PNone),
    unit("Ah", "ampere-hour", "ampere-hours", &[], &["amp hour", "amp hours"], 3600.0, CHARGE, PLarge),
];

/// Lower-case spellings that map to prefixed units, e.g. `mb` means megabyte.
const PREFIXED_WORDS: &[(&str, &str, &str)] = &[
    ("kb", "k", "B"),
    ("mb", "M", "B"),
    ("gb", "G", "B"),
    ("tb", "T", "B"),
    ("pb", "P", "B"),
    ("kib", "Ki", "B"),
    ("mib", "Mi", "B"),
    ("gib", "Gi", "B"),
    ("tib", "Ti", "B"),
    ("pib", "Pi", "B"),
    ("kbit", "k", "bit"),
    ("mbit", "M", "bit"),
    ("gbit", "G", "bit"),
    ("tbit", "T", "bit"),
    ("kbps", "k", "bps"),
    ("mbps", "M", "bps"),
    ("gbps", "G", "bps"),
    ("kwh", "k", "Wh"),
    ("mwh", "M", "Wh"),
    ("kcal", "k", "cal"),
    ("kw", "k", "W"),
    ("mw", "M", "W"),
    ("kj", "k", "J"),
    ("kpa", "k", "Pa"),
    ("hpa", "h", "Pa"),
    ("mah", "m", "Ah"),
    ("khz", "k", "Hz"),
    ("mhz", "M", "Hz"),
    ("ghz", "G", "Hz"),
];

/// A unit together with its prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct UnitRef {
    unit: u8,
    prefix: u8,
}

impl UnitRef {
    pub(crate) fn def(self) -> &'static UnitDef {
        &UNITS[usize::from(self.unit)]
    }

    fn prefix(self) -> &'static Prefix {
        &PREFIXES[usize::from(self.prefix)]
    }

    /// Multiplier from this unit to SI base units.
    pub(crate) fn factor(self, root_em_px: f64) -> f64 {
        let def = self.def();
        let base = match def.special {
            Special::None => def.factor,
            Special::RootEm => def.factor * root_em_px,
        };
        base * self.prefix().factor
    }

    pub(crate) fn offset(self) -> f64 {
        self.def().offset
    }

    pub(crate) fn symbol(self) -> String {
        let prefix = self.prefix();
        let prefix = if prefix.name == "micro" {
            "µ"
        } else {
            prefix.sym
        };
        format!("{prefix}{}", self.def().sym)
    }

    /// Name for `amount` of this unit, e.g. "kilometres".
    pub(crate) fn name(self, plural: bool) -> String {
        let def = self.def();
        let name = if plural { def.plural } else { def.singular };
        format!("{}{}", self.prefix().name, name)
    }

    /// Whether this is the given unit, by display symbol (prefix ignored).
    #[cfg(test)]
    pub(crate) fn is(self, sym: &str) -> bool {
        self.def().sym == sym
    }

    /// Whether this unit is a calendar unit (month, year, ...) for date arithmetic.
    pub(crate) fn calendar_months(self) -> Option<i64> {
        match self.def().sym {
            "mo" => Some(1),
            "yr" => Some(12),
            "decade" => Some(120),
            "century" => Some(1200),
            _ => None,
        }
    }
}

/// How to read identifiers that mean different things in different contexts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Interp {
    /// Read `m` as minutes (for `2h 30m`).
    pub(crate) m_is_minute: bool,
}

struct Tables {
    exact: HashMap<&'static str, UnitRef>,
    words: HashMap<String, UnitRef>,
    /// Exact symbols of units that accept prefixes, with their index.
    prefixable: HashMap<&'static str, u8>,
    /// Lower-case names of units that accept prefixes ("metre", "bytes", ...).
    prefixable_names: HashMap<&'static str, u8>,
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let mut t = Tables {
        exact: HashMap::new(),
        words: HashMap::new(),
        prefixable: HashMap::new(),
        prefixable_names: HashMap::new(),
    };
    for (i, def) in UNITS.iter().enumerate() {
        let unit = u8::try_from(i).unwrap_or(u8::MAX);
        let r = UnitRef { unit, prefix: 0 };
        t.exact.entry(def.sym).or_insert(r);
        for alias in def.exact {
            t.exact.entry(alias).or_insert(r);
        }
        for word in def.words {
            t.words.entry((*word).to_string()).or_insert(r);
        }
        if def.prefixes != Prefixes::None {
            t.prefixable.insert(def.sym, unit);
            for alias in def.exact {
                t.prefixable.insert(alias, unit);
            }
            t.prefixable_names.insert(def.singular, unit);
            t.prefixable_names.insert(def.plural, unit);
            for word in def.words {
                t.prefixable_names.insert(word, unit);
            }
        }
    }
    for (word, prefix, sym) in PREFIXED_WORDS {
        if let (Some(&unit), Some(prefix)) = (
            t.prefixable.get(sym),
            PREFIXES.iter().position(|p| p.sym == *prefix),
        ) {
            let prefix = u8::try_from(prefix).unwrap_or(0);
            t.words
                .entry((*word).to_string())
                .or_insert(UnitRef { unit, prefix });
        }
    }
    t
});

/// Forces the lookup tables to be built.
pub(crate) fn warm_up() {
    LazyLock::force(&TABLES);
}

/// Looks up a unit by name, returning the unit and a power (`m2` is metres squared).
pub(crate) fn lookup(word: &str, interp: Interp) -> Option<(UnitRef, i8)> {
    if word.is_empty() || word.len() > 40 {
        return None;
    }
    if interp.m_is_minute && word == "m" {
        return lookup("min", interp);
    }
    if let Some(found) = lookup_single(word) {
        return Some((found, 1));
    }
    // `m2`, `km3`, `ft2`
    let split = word.char_indices().last().map_or(0, |(i, _)| i);
    let (stem, last) = word.split_at(split);
    let power = match last {
        "2" | "²" => 2,
        "3" | "³" => 3,
        _ => return None,
    };
    if stem.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    lookup_single(stem).map(|r| (r, power))
}

fn lookup_single(word: &str) -> Option<UnitRef> {
    let t = &*TABLES;
    if let Some(&r) = t.exact.get(word) {
        return Some(r);
    }
    // All lower case: casual spellings such as `kb` (kilobyte) win over strict prefixes.
    if !word.chars().any(char::is_uppercase)
        && let Some(&r) = t.words.get(word)
    {
        return Some(r);
    }
    // Prefixed symbol: `km`, `MiB`, `µs`.
    for (pi, prefix) in PREFIXES.iter().enumerate().skip(1) {
        if let Some(rest) = word.strip_prefix(prefix.sym)
            && let Some(&unit) = t.prefixable.get(rest)
            && UNITS[usize::from(unit)].prefixes.allows(prefix)
        {
            return Some(UnitRef {
                unit,
                prefix: u8::try_from(pi).unwrap_or(0),
            });
        }
    }
    let lower = word.to_lowercase();
    if let Some(&r) = t.words.get(&lower) {
        return Some(r);
    }
    // Prefixed name: `kilometres`, `megabytes`.
    for (pi, prefix) in PREFIXES.iter().enumerate().skip(1) {
        if let Some(rest) = lower.strip_prefix(prefix.name)
            && let Some(&unit) = t.prefixable_names.get(rest)
            && UNITS[usize::from(unit)].prefixes.allows(prefix)
        {
            return Some(UnitRef {
                unit,
                prefix: u8::try_from(pi).unwrap_or(0),
            });
        }
    }
    None
}

/// Display hint for a quantity: the units it was written in, with powers.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Hint {
    parts: [(Option<UnitRef>, i8); 4],
    len: u8,
}

impl Hint {
    pub(crate) fn single(unit: UnitRef, power: i8) -> Self {
        let mut h = Self::default();
        h.parts[0] = (Some(unit), power);
        h.len = 1;
        h
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn iter(&self) -> impl Iterator<Item = (UnitRef, i8)> + '_ {
        self.parts[..usize::from(self.len)]
            .iter()
            .filter_map(|&(u, p)| u.map(|u| (u, p)))
    }

    /// The only unit, if this hint is exactly one unit to the first power.
    pub(crate) fn as_single(&self) -> Option<UnitRef> {
        match (self.len, self.parts[0]) {
            (1, (Some(u), 1)) => Some(u),
            _ => None,
        }
    }

    /// The affine unit (Celsius, Fahrenheit) this hint consists of, if any.
    pub(crate) fn affine(&self) -> Option<UnitRef> {
        self.as_single().filter(|u| u.offset() != 0.0)
    }

    /// Product of two hints. Returns an empty hint if the result has too many parts.
    pub(crate) fn mul(&self, other: &Self, sign: i8) -> Self {
        let mut out = *self;
        for (unit, power) in other.iter() {
            let power = power * sign;
            if let Some(slot) = out.parts[..usize::from(out.len)]
                .iter_mut()
                .find(|(u, _)| u.is_some_and(|u| u.unit == unit.unit))
            {
                slot.1 += power;
            } else if usize::from(out.len) < out.parts.len() {
                out.parts[usize::from(out.len)] = (Some(unit), power);
                out.len += 1;
            } else {
                return Self::default();
            }
        }
        out.compact();
        out
    }

    pub(crate) fn pow(&self, n: i8) -> Self {
        let mut out = *self;
        for part in &mut out.parts[..usize::from(out.len)] {
            match part.1.checked_mul(n) {
                Some(p) => part.1 = p,
                None => return Self::default(),
            }
        }
        out.compact();
        out
    }

    fn compact(&mut self) {
        let mut parts = [(None, 0); 4];
        let mut len = 0;
        for (unit, power) in self.iter() {
            if power != 0 {
                parts[len] = (Some(unit), power);
                len += 1;
            }
        }
        self.parts = parts;
        self.len = u8::try_from(len).unwrap_or(0);
    }

    /// Multiplier from this compound unit to SI base units.
    pub(crate) fn factor(&self, root_em_px: f64) -> f64 {
        self.iter()
            .map(|(u, p)| u.factor(root_em_px).powi(i32::from(p)))
            .product()
    }

    /// Converts an SI value to a value in this unit.
    pub(crate) fn si_to_unit(self, si: f64, root_em_px: f64) -> f64 {
        match self.affine() {
            Some(u) => si / u.factor(root_em_px) - u.offset(),
            None => si / self.factor(root_em_px),
        }
    }

    /// Converts a value in this unit to SI.
    pub(crate) fn unit_to_si(self, value: f64, root_em_px: f64) -> f64 {
        match self.affine() {
            Some(u) => (value + u.offset()) * u.factor(root_em_px),
            None => value * self.factor(root_em_px),
        }
    }

    /// Symbol such as `km/h`, `m²` or `kg·m/s²`.
    pub(crate) fn symbol(&self) -> String {
        let mut num = Vec::new();
        let mut den = Vec::new();
        for (unit, power) in self.iter() {
            let sym = unit.symbol();
            if power > 0 {
                num.push(with_power(&sym, power));
            } else {
                den.push(with_power(&sym, -power));
            }
        }
        if num.is_empty() {
            // `m⁻¹`
            return self
                .iter()
                .map(|(unit, power)| with_power(&unit.symbol(), power))
                .collect::<Vec<_>>()
                .join("·");
        }
        let mut out = num.join("·");
        if !den.is_empty() {
            out.push('/');
            if den.len() > 1 {
                out.push('(');
                out.push_str(&den.join("·"));
                out.push(')');
            } else {
                out.push_str(&den[0]);
            }
        }
        out
    }

    /// Long name for explanations ("kilometres"), or the symbol for compound units.
    pub(crate) fn name(&self, plural: bool) -> String {
        self.as_single()
            .map_or_else(|| self.symbol(), |u| u.name(plural))
    }
}

fn with_power(sym: &str, power: i8) -> String {
    const SUPERSCRIPTS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    if power == 1 {
        return sym.to_string();
    }
    let mut out = sym.to_string();
    for c in power.to_string().chars() {
        out.push(match c.to_digit(10) {
            Some(d) => SUPERSCRIPTS[d as usize],
            None => '⁻',
        });
    }
    out
}

/// A unit to show a quantity in when it carries no hint, by dimension.
pub(crate) fn default_hint(dim: Dim) -> Hint {
    let sym = match dim {
        d if d == LENGTH => "m",
        d if d == MASS => "g",
        d if d == TIME => "s",
        d if d == TEMPERATURE => "K",
        d if d == DATA => "B",
        d if d == ANGLE => "rad",
        d if d == CURRENT => "A",
        d if d == AREA => {
            return lookup("m2", Interp::default())
                .map_or_else(Hint::default, |(u, p)| Hint::single(u, p));
        }
        d if d == VOLUME => "L",
        d if d == SPEED => return compose(&[("m", 1), ("s", -1)]),
        d if d == ACCEL => return compose(&[("m", 1), ("s", -2)]),
        d if d == FORCE => "N",
        d if d == ENERGY => "J",
        d if d == POWER => "W",
        d if d == PRESSURE => "Pa",
        d if d == FREQUENCY => "Hz",
        d if d == CHARGE => "coulomb",
        d if d == VOLTAGE => "V",
        d if d == RESISTANCE => "Ω",
        d if d == DATA_RATE => "bps",
        _ => return base_hint(dim),
    };
    let unit = lookup_single(sym);
    // Mass is stored in kilograms.
    let unit = if sym == "g" {
        lookup_single("kg")
    } else {
        unit
    };
    unit.map_or_else(Hint::default, |u| Hint::single(u, 1))
}

fn compose(parts: &[(&str, i8)]) -> Hint {
    parts.iter().fold(Hint::default(), |acc, (sym, p)| {
        lookup_single(sym).map_or(acc, |u| acc.mul(&Hint::single(u, *p), 1))
    })
}

fn base_hint(dim: Dim) -> Hint {
    const BASES: [&str; 7] = ["m", "kg", "s", "K", "A", "bit", "rad"];
    let mut hint = Hint::default();
    for (sym, &p) in BASES.iter().zip(dim.0.iter()) {
        if p != 0 {
            match lookup_single(sym) {
                Some(u) => hint = hint.mul(&Hint::single(u, p), 1),
                None => return Hint::default(),
            }
        }
    }
    hint
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sym(word: &str) -> String {
        let (u, p) = lookup(word, Interp::default()).unwrap_or_else(|| panic!("{word}"));
        Hint::single(u, p).symbol()
    }

    #[test]
    fn lookups() {
        let cases = [
            ("km", "km"),
            ("kilometres", "km"),
            ("kilometers", "km"),
            ("Kilometer", "km"),
            ("miles", "mi"),
            ("mi", "mi"),
            ("feet", "ft"),
            ("in", "in"),
            ("°C", "°C"),
            ("c", "°C"),
            ("F", "°F"),
            ("fahrenheit", "°F"),
            ("KB", "KB"),
            ("kB", "kB"),
            ("kb", "kB"),
            ("MB", "MB"),
            ("mb", "MB"),
            ("MiB", "MiB"),
            ("GiB", "GiB"),
            ("gibibytes", "GiB"),
            ("megabytes", "MB"),
            ("Mbit", "Mbit"),
            ("Mb", "Mbit"),
            ("Mbps", "Mbps"),
            ("mbps", "Mbps"),
            ("ms", "ms"),
            ("µs", "µs"),
            ("us", "µs"),
            ("min", "min"),
            ("mL", "mL"),
            ("ml", "mL"),
            ("kWh", "kWh"),
            ("kwh", "kWh"),
            ("mAh", "mAh"),
            ("m2", "m²"),
            ("km2", "km²"),
            ("ft3", "ft³"),
            ("rem", "rem"),
            ("px", "px"),
            ("deg", "°"),
            ("hours", "h"),
            ("lbs", "lb"),
        ];
        for (word, want) in cases {
            assert_eq!(sym(word), want, "{word}");
        }
    }

    #[test]
    fn rejects_non_units() {
        for word in [
            "notes", "chrome", "x", "a", "k", "mp3", "Mm2x", "", "m22", "da", "Pi", "Ki",
        ] {
            assert!(lookup(word, Interp::default()).is_none(), "{word}");
        }
    }

    #[test]
    fn m_can_mean_minutes() {
        let interp = Interp { m_is_minute: true };
        let (u, _) = lookup("m", interp).expect("unit");
        assert!(u.is("min"));
    }

    #[test]
    fn hints_compose() {
        let km = lookup_single("km").expect("km");
        let h = lookup_single("h").expect("h");
        let speed = Hint::single(km, 1).mul(&Hint::single(h, 1), -1);
        assert_eq!(speed.symbol(), "km/h");
        assert!((speed.factor(16.0) - 1.0 / 3.6).abs() < 1e-12);
        assert_eq!(Hint::single(km, 1).pow(2).symbol(), "km²");
        assert!(Hint::single(km, 1).mul(&Hint::single(km, 1), -1).is_empty());
        assert_eq!(default_hint(Dim::new(1, 1, -2, 0)).symbol(), "N");
        assert_eq!(default_hint(Dim::new(1, 0, -1, 0)).symbol(), "m/s");
        assert_eq!(default_hint(Dim::new(-1, 1, -3, 0)).symbol(), "kg/(m·s³)");
    }

    #[test]
    fn temperatures_are_affine() {
        let c = Hint::single(lookup_single("°C").expect("C"), 1);
        let f = Hint::single(lookup_single("°F").expect("F"), 1);
        let k = c.unit_to_si(100.0, 16.0);
        assert!((k - 373.15).abs() < 1e-9);
        assert!((f.si_to_unit(k, 16.0) - 212.0).abs() < 1e-9);
    }
}
