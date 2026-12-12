//! Currency codes, names and exchange rates.

use std::collections::HashMap;
use std::fmt;

/// A currency code such as `USD` or `BTC`: 2 to 8 ASCII letters, stored upper case.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CurrencyCode([u8; 8]);

impl CurrencyCode {
    /// Parses a code, ignoring case. Returns `None` unless it is 2 to 8 ASCII letters.
    pub fn new(code: &str) -> Option<Self> {
        let bytes = code.as_bytes();
        if !(2..=8).contains(&bytes.len()) || !bytes.iter().all(u8::is_ascii_alphabetic) {
            return None;
        }
        let mut out = [0u8; 8];
        for (slot, b) in out.iter_mut().zip(bytes) {
            *slot = b.to_ascii_uppercase();
        }
        Some(Self(out))
    }

    /// The code as an upper-case string.
    pub fn as_str(&self) -> &str {
        let len = self.0.iter().position(|&b| b == 0).unwrap_or(8);
        // Only ASCII letters are ever stored.
        std::str::from_utf8(&self.0[..len]).unwrap_or("")
    }

    /// Digits after the decimal point when amounts in this currency are shown.
    pub(crate) fn minor_digits(self) -> usize {
        match self.as_str() {
            "JPY" | "KRW" | "VND" | "IDR" | "CLP" | "ISK" | "HUF" | "PYG" | "UGX" | "XAF"
            | "XOF" | "KMF" | "RWF" | "GNF" | "VUV" => 0,
            "BHD" | "KWD" | "OMR" | "JOD" | "TND" | "LYD" | "IQD" => 3,
            _ => 2,
        }
    }
}

impl fmt::Debug for CurrencyCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CurrencyCode({})", self.as_str())
    }
}

impl fmt::Display for CurrencyCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Exchange rates relative to a base currency.
///
/// A rate says how many units of a currency one unit of the base buys. The table is plain
/// data: fetching and caching rates is the caller's job, so this crate never touches the
/// network.
///
/// ```
/// use spellbar_calc::RateTable;
///
/// let mut rates = RateTable::new("USD").expect("valid code");
/// rates.insert("EUR", 0.92);
/// rates.insert("JPY", 151.0);
/// assert_eq!(rates.convert(100.0, "USD", "EUR"), Some(92.0));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct RateTable {
    base: CurrencyCode,
    rates: HashMap<CurrencyCode, f64>,
}

impl RateTable {
    /// An empty table with the given base currency. Returns `None` for an invalid code.
    pub fn new(base: &str) -> Option<Self> {
        let base = CurrencyCode::new(base)?;
        let mut rates = HashMap::new();
        rates.insert(base, 1.0);
        Some(Self { base, rates })
    }

    /// The base currency.
    pub fn base(&self) -> CurrencyCode {
        self.base
    }

    /// Sets the rate for `code` (units of `code` per unit of the base). Invalid codes and
    /// rates that are not finite and positive are ignored. Returns whether the rate was stored.
    pub fn insert(&mut self, code: &str, rate: f64) -> bool {
        match CurrencyCode::new(code) {
            Some(code) if rate.is_finite() && rate > 0.0 => {
                self.rates.insert(code, rate);
                true
            }
            _ => false,
        }
    }

    /// Builder form of [`insert`](Self::insert).
    #[must_use]
    pub fn with_rate(mut self, code: &str, rate: f64) -> Self {
        self.insert(code, rate);
        self
    }

    /// Units of `code` per unit of the base, if known.
    pub fn rate(&self, code: CurrencyCode) -> Option<f64> {
        self.rates.get(&code).copied()
    }

    /// Whether the table has a rate for `code`.
    pub fn contains(&self, code: CurrencyCode) -> bool {
        self.rates.contains_key(&code)
    }

    /// Converts `amount` between two currencies given by code. `None` if either is unknown.
    pub fn convert(&self, amount: f64, from: &str, to: &str) -> Option<f64> {
        self.convert_codes(amount, CurrencyCode::new(from)?, CurrencyCode::new(to)?)
    }

    pub(crate) fn convert_codes(
        &self,
        amount: f64,
        from: CurrencyCode,
        to: CurrencyCode,
    ) -> Option<f64> {
        if from == to {
            return Some(amount);
        }
        let value = amount / self.rate(from)? * self.rate(to)?;
        value.is_finite().then_some(value)
    }
}

/// ISO 4217 codes recognised even when a rate table does not list them, so that
/// `100 usd to xyz` is understood as a currency query (and answers `None` without rates).
const ISO_CODES: &[&str] = &[
    "AED", "AFN", "ALL", "AMD", "ANG", "AOA", "ARS", "AUD", "AWG", "AZN", "BAM", "BBD", "BDT",
    "BGN", "BHD", "BIF", "BMD", "BND", "BOB", "BRL", "BSD", "BTN", "BWP", "BYN", "BZD", "CAD",
    "CDF", "CHF", "CLP", "CNY", "COP", "CRC", "CUP", "CVE", "CZK", "DJF", "DKK", "DOP", "DZD",
    "EGP", "ERN", "ETB", "EUR", "FJD", "FKP", "GBP", "GEL", "GHS", "GIP", "GMD", "GNF", "GTQ",
    "GYD", "HKD", "HNL", "HTG", "HUF", "IDR", "ILS", "INR", "IQD", "IRR", "ISK", "JMD", "JOD",
    "JPY", "KES", "KGS", "KHR", "KMF", "KPW", "KRW", "KWD", "KYD", "KZT", "LAK", "LBP", "LKR",
    "LRD", "LSL", "LYD", "MAD", "MDL", "MGA", "MKD", "MMK", "MNT", "MOP", "MRU", "MUR", "MVR",
    "MWK", "MXN", "MYR", "MZN", "NAD", "NGN", "NIO", "NOK", "NPR", "NZD", "OMR", "PAB", "PEN",
    "PGK", "PHP", "PKR", "PLN", "PYG", "QAR", "RON", "RSD", "RUB", "RWF", "SAR", "SBD", "SCR",
    "SDG", "SEK", "SGD", "SHP", "SLE", "SOS", "SRD", "SSP", "STN", "SYP", "SZL", "THB", "TJS",
    "TMT", "TND", "TOP", "TRY", "TTD", "TWD", "TZS", "UAH", "UGX", "USD", "UYU", "UZS", "VES",
    "VND", "VUV", "WST", "XAF", "XAG", "XAU", "XCD", "XOF", "XPF", "YER", "ZAR", "ZMW", "ZWL",
];

/// Common crypto currencies, recognised like ISO codes.
const CRYPTO_CODES: &[&str] = &[
    "BTC", "ETH", "SOL", "XRP", "ADA", "DOGE", "LTC", "USDT", "USDC",
];

/// Currency symbols written before or after an amount.
pub(crate) const SYMBOLS: &[(&str, &str)] = &[
    ("US$", "USD"),
    ("NZ$", "NZD"),
    ("HK$", "HKD"),
    ("R$", "BRL"),
    ("C$", "CAD"),
    ("A$", "AUD"),
    ("S$", "SGD"),
    ("$", "USD"),
    ("€", "EUR"),
    ("£", "GBP"),
    ("¥", "JPY"),
    ("₹", "INR"),
    ("₩", "KRW"),
    ("₽", "RUB"),
    ("₺", "TRY"),
    ("₪", "ILS"),
    ("฿", "THB"),
    ("₫", "VND"),
    ("₴", "UAH"),
    ("₱", "PHP"),
    ("₦", "NGN"),
    ("₿", "BTC"),
];

/// Currency names, matched case-insensitively. `pound` is deliberately missing: it is a unit
/// of mass first, and the evaluator retries it as a currency when mass makes no sense.
const NAMES: &[(&str, &str)] = &[
    ("dollar", "USD"),
    ("dollars", "USD"),
    ("buck", "USD"),
    ("bucks", "USD"),
    ("us dollar", "USD"),
    ("us dollars", "USD"),
    ("euro", "EUR"),
    ("euros", "EUR"),
    ("sterling", "GBP"),
    ("quid", "GBP"),
    ("british pound", "GBP"),
    ("british pounds", "GBP"),
    ("yen", "JPY"),
    ("yuan", "CNY"),
    ("renminbi", "CNY"),
    ("rmb", "CNY"),
    ("rupee", "INR"),
    ("rupees", "INR"),
    ("won", "KRW"),
    ("ruble", "RUB"),
    ("rubles", "RUB"),
    ("rouble", "RUB"),
    ("roubles", "RUB"),
    ("franc", "CHF"),
    ("francs", "CHF"),
    ("swiss franc", "CHF"),
    ("swiss francs", "CHF"),
    ("peso", "MXN"),
    ("pesos", "MXN"),
    ("real", "BRL"),
    ("reais", "BRL"),
    ("rand", "ZAR"),
    ("lira", "TRY"),
    ("zloty", "PLN"),
    ("złoty", "PLN"),
    ("zł", "PLN"),
    ("krona", "SEK"),
    ("kronor", "SEK"),
    ("krone", "NOK"),
    ("kroner", "NOK"),
    ("forint", "HUF"),
    ("koruna", "CZK"),
    ("shekel", "ILS"),
    ("shekels", "ILS"),
    ("baht", "THB"),
    ("dong", "VND"),
    ("hryvnia", "UAH"),
    ("ringgit", "MYR"),
    ("rupiah", "IDR"),
    ("dirham", "AED"),
    ("dirhams", "AED"),
    ("riyal", "SAR"),
    ("riyals", "SAR"),
    ("canadian dollar", "CAD"),
    ("canadian dollars", "CAD"),
    ("australian dollar", "AUD"),
    ("australian dollars", "AUD"),
    ("bitcoin", "BTC"),
    ("bitcoins", "BTC"),
    ("ether", "ETH"),
    ("ethereum", "ETH"),
];

/// Names that mean GBP when the evaluator retries an ambiguous query as a currency.
const AMBIGUOUS_NAMES: &[(&str, &str)] = &[("pound", "GBP"), ("pounds", "GBP")];

/// Looks up a currency symbol.
pub(crate) fn symbol(s: &str) -> Option<CurrencyCode> {
    SYMBOLS
        .iter()
        .find(|(sym, _)| *sym == s)
        .and_then(|(_, code)| CurrencyCode::new(code))
}

/// Looks up a currency by code or name (case-insensitive). `rates` adds codes such as crypto
/// assets the table knows about; `ambiguous` also accepts words like `pounds`.
pub(crate) fn lookup(
    word: &str,
    rates: Option<&RateTable>,
    ambiguous: bool,
) -> Option<CurrencyCode> {
    if let Some(code) = symbol(word) {
        return Some(code);
    }
    let lower = word.to_lowercase();
    let by_name = NAMES
        .iter()
        .chain(if ambiguous { AMBIGUOUS_NAMES } else { &[] })
        .find(|(name, _)| *name == lower)
        .and_then(|(_, code)| CurrencyCode::new(code));
    if by_name.is_some() {
        return by_name;
    }
    let code = CurrencyCode::new(word)?;
    let known = ISO_CODES.contains(&code.as_str())
        || CRYPTO_CODES.contains(&code.as_str())
        || rates.is_some_and(|r| r.contains(code));
    known.then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_normalised() {
        let code = CurrencyCode::new("usd").expect("valid");
        assert_eq!(code.as_str(), "USD");
        assert_eq!(code.to_string(), "USD");
        assert!(CurrencyCode::new("U").is_none());
        assert!(CurrencyCode::new("US1").is_none());
        assert!(CurrencyCode::new("ABCDEFGHI").is_none());
    }

    #[test]
    fn converts_through_the_base() {
        let rates = RateTable::new("EUR")
            .expect("valid")
            .with_rate("USD", 1.25)
            .with_rate("GBP", 0.5);
        assert_eq!(rates.convert(10.0, "EUR", "USD"), Some(12.5));
        assert_eq!(rates.convert(12.5, "USD", "EUR"), Some(10.0));
        assert_eq!(rates.convert(1.0, "GBP", "USD"), Some(2.5));
        assert_eq!(rates.convert(1.0, "GBP", "XYZ"), None);
        assert_eq!(rates.convert(7.0, "XYZ", "XYZ"), Some(7.0));
    }

    #[test]
    fn rejects_bad_rates() {
        let mut rates = RateTable::new("USD").expect("valid");
        assert!(!rates.insert("EUR", 0.0));
        assert!(!rates.insert("EUR", f64::NAN));
        assert!(!rates.insert("E", 1.0));
        assert!(rates.insert("EUR", 0.9));
    }

    #[test]
    fn looks_up_names_codes_and_symbols() {
        let usd = CurrencyCode::new("USD");
        assert_eq!(lookup("dollars", None, false), usd);
        assert_eq!(lookup("usd", None, false), usd);
        assert_eq!(lookup("$", None, false), usd);
        assert_eq!(lookup("pounds", None, false), None);
        assert_eq!(lookup("pounds", None, true), CurrencyCode::new("GBP"));
        assert_eq!(lookup("notes", None, false), None);
        assert_eq!(lookup("XYZ", None, false), None);
        let rates = RateTable::new("USD").expect("valid").with_rate("XYZ", 3.0);
        assert_eq!(lookup("xyz", Some(&rates), false), CurrencyCode::new("XYZ"));
    }
}
