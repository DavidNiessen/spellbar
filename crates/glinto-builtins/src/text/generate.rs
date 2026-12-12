//! Generators: identifiers, passwords, placeholder text and random numbers.
//!
//! Every generator takes its randomness from a [`Random`] source, the operating system's in
//! the app ([`OsRandom`]) and a seeded one in tests, and the clock as milliseconds since the
//! Unix epoch, so results can be checked exactly.

use std::fmt::Write as _;

/// A source of random bytes.
pub trait Random {
    /// Fills `bytes` with random bytes.
    fn fill(&mut self, bytes: &mut [u8]);

    /// A random number below `bound` (which must not be 0), without modulo bias.
    fn below(&mut self, bound: u64) -> u64 {
        debug_assert!(bound > 0, "bound must be positive");
        let zone = u64::MAX - (u64::MAX % bound);
        loop {
            let mut bytes = [0; 8];
            self.fill(&mut bytes);
            let value = u64::from_le_bytes(bytes);
            if value < zone {
                return value % bound;
            }
        }
    }
}

/// The operating system's cryptographically secure random source.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsRandom;

impl Random for OsRandom {
    fn fill(&mut self, bytes: &mut [u8]) {
        if let Err(error) = getrandom::fill(bytes) {
            // Failing is next to impossible on supported systems; never hand out zeros as a
            // password silently.
            panic!("the operating system's random source failed: {error}");
        }
    }
}

/// Formats 16 bytes as a UUID with the given version and the RFC 9562 variant.
fn uuid(mut bytes: [u8; 16], version: u8) -> String {
    bytes[6] = (bytes[6] & 0x0f) | (version << 4);
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let mut out = String::with_capacity(36);
    for (i, byte) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// A random UUID (version 4).
pub fn uuid_v4(random: &mut impl Random) -> String {
    let mut bytes = [0; 16];
    random.fill(&mut bytes);
    uuid(bytes, 4)
}

/// A time-ordered UUID (version 7): 48 bits of Unix milliseconds, then random bits.
pub fn uuid_v7(now_ms: u64, random: &mut impl Random) -> String {
    let mut bytes = [0; 16];
    random.fill(&mut bytes[6..]);
    bytes[..6].copy_from_slice(&now_ms.to_be_bytes()[2..]);
    uuid(bytes, 7)
}

/// Crockford's Base32 alphabet, which ULIDs use.
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A ULID: 48 bits of Unix milliseconds and 80 random bits in 26 characters of Crockford's
/// Base32, sortable by time.
pub fn ulid(now_ms: u64, random: &mut impl Random) -> String {
    let mut bytes = [0u8; 16];
    bytes[..6].copy_from_slice(&now_ms.to_be_bytes()[2..]);
    random.fill(&mut bytes[6..]);
    let value = u128::from_be_bytes(bytes);
    (0..26)
        .rev()
        .map(|i| {
            #[allow(clippy::cast_possible_truncation, reason = "masked to five bits")]
            let digit = ((value >> (i * 5)) & 0x1f) as usize;
            char::from(CROCKFORD[digit])
        })
        .collect()
}

/// What a generated password is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent choices, as the form shows them"
)]
pub struct PasswordOptions {
    /// Characters, from 4 to 256.
    pub length: usize,
    /// Upper-case letters.
    pub uppercase: bool,
    /// Digits.
    pub digits: bool,
    /// Punctuation.
    pub symbols: bool,
    /// Leave out characters that look alike (`0O`, `1lI`).
    pub avoid_ambiguous: bool,
}

impl Default for PasswordOptions {
    fn default() -> Self {
        Self {
            length: 20,
            uppercase: true,
            digits: true,
            symbols: true,
            avoid_ambiguous: false,
        }
    }
}

impl PasswordOptions {
    /// Shortest password generated.
    pub const MIN_LENGTH: usize = 4;
    /// Longest password generated.
    pub const MAX_LENGTH: usize = 256;
}

const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
const SYMBOLS: &str = "!#$%&*+-=?@^_~.:,;";
const AMBIGUOUS: &str = "0O1lI|";

/// A random password with at least one character of every kind asked for.
pub fn password(options: PasswordOptions, random: &mut impl Random) -> String {
    let length = options
        .length
        .clamp(PasswordOptions::MIN_LENGTH, PasswordOptions::MAX_LENGTH);
    let keep = |set: &str| -> Vec<char> {
        set.chars()
            .filter(|c| !(options.avoid_ambiguous && AMBIGUOUS.contains(*c)))
            .collect()
    };
    let mut sets = vec![keep(LOWER)];
    if options.uppercase {
        sets.push(keep(UPPER));
    }
    if options.digits {
        sets.push(keep(DIGITS));
    }
    if options.symbols {
        sets.push(keep(SYMBOLS));
    }
    let all: Vec<char> = sets.iter().flatten().copied().collect();
    let pick = |set: &[char], random: &mut dyn FnMut(u64) -> u64| {
        #[allow(clippy::cast_possible_truncation, reason = "below the set's length")]
        set[random(set.len() as u64) as usize]
    };
    let mut below = |bound| random.below(bound);
    let mut chars: Vec<char> = sets.iter().map(|set| pick(set, &mut below)).collect();
    while chars.len() < length {
        chars.push(pick(&all, &mut below));
    }
    // Shuffle (Fisher–Yates), so the guaranteed characters are not always first.
    for i in (1..chars.len()).rev() {
        #[allow(clippy::cast_possible_truncation, reason = "below the length")]
        let j = below(i as u64 + 1) as usize;
        chars.swap(i, j);
    }
    chars.into_iter().collect()
}

/// The amount of placeholder text to generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoremUnit {
    /// Words.
    Words,
    /// Sentences.
    Sentences,
    /// Paragraphs of five sentences, separated by blank lines.
    Paragraphs,
}

const LOREM: &[&str] = &[
    "lorem",
    "ipsum",
    "dolor",
    "sit",
    "amet",
    "consectetur",
    "adipiscing",
    "elit",
    "sed",
    "do",
    "eiusmod",
    "tempor",
    "incididunt",
    "ut",
    "labore",
    "et",
    "dolore",
    "magna",
    "aliqua",
    "enim",
    "ad",
    "minim",
    "veniam",
    "quis",
    "nostrud",
    "exercitation",
    "ullamco",
    "laboris",
    "nisi",
    "aliquip",
    "ex",
    "ea",
    "commodo",
    "consequat",
    "duis",
    "aute",
    "irure",
    "in",
    "reprehenderit",
    "voluptate",
    "velit",
    "esse",
    "cillum",
    "eu",
    "fugiat",
    "nulla",
    "pariatur",
    "excepteur",
    "sint",
    "occaecat",
    "cupidatat",
    "non",
    "proident",
    "sunt",
    "culpa",
    "qui",
    "officia",
    "deserunt",
    "mollit",
    "anim",
    "id",
    "est",
    "laborum",
];

/// The classic opening sentence every placeholder text starts with.
const LOREM_OPENING: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.";

/// Placeholder text: `count` (1 to 100) words, sentences or paragraphs, starting with the
/// classic opening.
pub fn lorem(count: usize, unit: LoremUnit, random: &mut impl Random) -> String {
    let count = count.clamp(1, 100);
    match unit {
        LoremUnit::Words => {
            let mut words: Vec<&str> = LOREM.iter().copied().take(count).collect();
            while words.len() < count {
                #[allow(clippy::cast_possible_truncation, reason = "below the list's length")]
                words.push(LOREM[random.below(LOREM.len() as u64) as usize]);
            }
            let mut text = words.join(" ");
            if let Some(first) = text.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            text
        }
        LoremUnit::Sentences => sentences(count, random).join(" "),
        LoremUnit::Paragraphs => (0..count)
            .map(|i| {
                let mut paragraph = sentences(5, random);
                if i > 0 {
                    paragraph[0] = sentence(random);
                }
                paragraph.join(" ")
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}

fn sentences(count: usize, random: &mut impl Random) -> Vec<String> {
    std::iter::once(LOREM_OPENING.to_owned())
        .chain(std::iter::repeat_with(|| sentence(random)))
        .take(count)
        .collect()
}

fn sentence(random: &mut impl Random) -> String {
    #[allow(clippy::cast_possible_truncation, reason = "small numbers")]
    let length = 6 + random.below(10) as usize;
    let mut words: Vec<String> = (0..length)
        .map(|_| {
            #[allow(clippy::cast_possible_truncation, reason = "below the list's length")]
            LOREM[random.below(LOREM.len() as u64) as usize].to_owned()
        })
        .collect();
    if length > 9
        && let Some(word) = words.get_mut(length / 2)
    {
        word.push(',');
    }
    let mut text = words.join(" ");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text.push('.');
    text
}

/// A random whole number from `min` to `max`, both included (in either order).
pub fn number(min: i64, max: i64, random: &mut impl Random) -> i64 {
    let (low, high) = if min <= max { (min, max) } else { (max, min) };
    let span = high.abs_diff(low);
    if span == u64::MAX {
        let mut bytes = [0; 8];
        random.fill(&mut bytes);
        return i64::from_le_bytes(bytes);
    }
    let offset = random.below(span + 1);
    low.wrapping_add_unsigned(offset)
}

/// Reads a range for [`number`]: `"1-100"`, `"1..6"`, `"-5 to 5"`, `"10"` (1 to 10); empty is
/// 1 to 100.
pub fn parse_range(text: &str) -> Option<(i64, i64)> {
    let text = text.trim();
    if text.is_empty() {
        return Some((1, 100));
    }
    if let Ok(max) = text.parse::<i64>() {
        return Some((1.min(max), max.max(1)));
    }
    for separator in ["..=", "..", " to ", "–", " - ", ",", " "] {
        if let Some((a, b)) = text.split_once(separator) {
            return Some((a.trim().parse().ok()?, b.trim().parse().ok()?));
        }
    }
    // "1-100" or "-5-5": the dash after the first number.
    let start = usize::from(text.starts_with('-'));
    let dash = text[start..].find('-')? + start;
    Some((
        text[..dash].trim().parse().ok()?,
        text[dash + 1..].trim().parse().ok()?,
    ))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A seeded generator for tests (xorshift64*).
    pub(crate) struct Seeded(pub u64);

    impl Random for Seeded {
        fn fill(&mut self, bytes: &mut [u8]) {
            for byte in bytes {
                self.0 ^= self.0 >> 12;
                self.0 ^= self.0 << 25;
                self.0 ^= self.0 >> 27;
                #[allow(clippy::cast_possible_truncation, reason = "one byte")]
                let value = (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 56) as u8;
                *byte = value;
            }
        }
    }

    #[test]
    fn uuids_carry_their_version_and_variant() {
        let mut random = Seeded(7);
        let v4 = uuid_v4(&mut random);
        assert_eq!(v4.len(), 36);
        assert_eq!(&v4[14..15], "4");
        assert!(matches!(&v4[19..20], "8" | "9" | "a" | "b"), "{v4}");
        let v7 = uuid_v7(0x0190_1234_5678, &mut random);
        assert!(v7.starts_with("01901234-5678-7"), "{v7}");
        assert_ne!(uuid_v4(&mut random), v4);
    }

    #[test]
    fn ulids_encode_the_time_first() {
        let mut random = Seeded(3);
        let id = ulid(1_469_918_176_385, &mut random);
        assert_eq!(id.len(), 26);
        // The specification's example time.
        assert!(id.starts_with("01ARYZ6S41"), "{id}");
        assert!(id.chars().all(|c| CROCKFORD.contains(&(c as u8))));
        assert!(ulid(1_469_918_176_386, &mut random) > id);
    }

    #[test]
    fn passwords_hold_every_kind_asked_for() {
        let mut random = Seeded(11);
        for _ in 0..50 {
            let generated = password(PasswordOptions::default(), &mut random);
            assert_eq!(generated.chars().count(), 20);
            assert!(generated.chars().any(|c| c.is_ascii_lowercase()));
            assert!(generated.chars().any(|c| c.is_ascii_uppercase()));
            assert!(generated.chars().any(|c| c.is_ascii_digit()));
            assert!(generated.chars().any(|c| SYMBOLS.contains(c)));
        }
        let plain = password(
            PasswordOptions {
                length: 2,
                uppercase: false,
                digits: false,
                symbols: false,
                avoid_ambiguous: true,
            },
            &mut random,
        );
        assert_eq!(plain.len(), PasswordOptions::MIN_LENGTH);
        assert!(plain.chars().all(|c| c.is_ascii_lowercase() && c != 'l'));
    }

    #[test]
    fn lorem_ipsum_starts_classically() {
        let mut random = Seeded(5);
        assert_eq!(lorem(3, LoremUnit::Words, &mut random), "Lorem ipsum dolor");
        assert_eq!(
            lorem(200, LoremUnit::Words, &mut random).split(' ').count(),
            100
        );
        let two = lorem(2, LoremUnit::Sentences, &mut random);
        assert!(two.starts_with(LOREM_OPENING), "{two}");
        assert_eq!(two.matches('.').count(), 2);
        let paragraphs = lorem(3, LoremUnit::Paragraphs, &mut random);
        assert_eq!(paragraphs.split("\n\n").count(), 3);
    }

    #[test]
    fn numbers_stay_in_range() {
        let mut random = Seeded(9);
        for _ in 0..200 {
            let n = number(-3, 3, &mut random);
            assert!((-3..=3).contains(&n));
        }
        assert_eq!(number(5, 5, &mut random), 5);
        let _ = number(i64::MIN, i64::MAX, &mut random);
    }

    #[test]
    fn reads_ranges() {
        assert_eq!(parse_range(""), Some((1, 100)));
        assert_eq!(parse_range("6"), Some((1, 6)));
        assert_eq!(parse_range("1-100"), Some((1, 100)));
        assert_eq!(parse_range("-5-5"), Some((-5, 5)));
        assert_eq!(parse_range("-5 to 5"), Some((-5, 5)));
        assert_eq!(parse_range("1..6"), Some((1, 6)));
        assert_eq!(parse_range("10, 20"), Some((10, 20)));
        assert_eq!(parse_range("dice"), None);
    }
}
