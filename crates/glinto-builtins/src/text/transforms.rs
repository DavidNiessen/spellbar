//! The text transforms: pure functions from text to text, each named by a [`Transform`].
//!
//! Every transform either succeeds with the new text or explains, in a short sentence for
//! the user, why it does not apply ("Not valid Base64"). None of them panics on any input.

use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

/// A group of transforms, shown as a section of the Transform Text list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    /// Upper case, camel case and the other cases.
    Case,
    /// Trimming, sorting and deduplicating.
    Lines,
    /// URL, Base64, HTML and JSON.
    Encoding,
    /// Message digests.
    Hash,
    /// Unix time and ISO 8601.
    Time,
}

impl Group {
    /// Every group, in display order.
    pub const ALL: [Self; 5] = [
        Self::Case,
        Self::Lines,
        Self::Encoding,
        Self::Hash,
        Self::Time,
    ];

    /// Section heading.
    pub fn title(self) -> &'static str {
        match self {
            Self::Case => "Case",
            Self::Lines => "Whitespace & Lines",
            Self::Encoding => "Encode & Decode",
            Self::Hash => "Hashes",
            Self::Time => "Time",
        }
    }
}

/// One way to transform text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transform {
    /// `UPPER CASE`.
    Upper,
    /// `lower case`.
    Lower,
    /// `Title Case`: every word capitalised.
    Title,
    /// `Sentence case`: the first letter of every sentence capitalised.
    Sentence,
    /// `camelCase`, per line.
    Camel,
    /// `PascalCase`, per line.
    Pascal,
    /// `snake_case`, per line.
    Snake,
    /// `kebab-case`, per line.
    Kebab,
    /// `CONSTANT_CASE`, per line.
    Constant,
    /// `a-url-slug`: lower-case ASCII words joined by hyphens, accents removed, per line.
    Slug,
    /// Swaps upper and lower case.
    Swap,
    /// Whitespace removed from both ends of every line, and blank lines from both ends.
    Trim,
    /// Runs of spaces and tabs become one space; runs of blank lines one blank line.
    Collapse,
    /// Lines sorted A to Z, ignoring case, numbers by value.
    SortLines,
    /// Lines sorted Z to A.
    SortLinesDescending,
    /// Repeated lines removed, keeping the first.
    DedupeLines,
    /// Lines in reverse order.
    ReverseLines,
    /// Characters (grapheme clusters) in reverse order.
    ReverseText,
    /// Percent-encoding of everything but unreserved characters.
    UrlEncode,
    /// Percent-decoding.
    UrlDecode,
    /// Base64 (standard alphabet, padded).
    Base64Encode,
    /// Base64 in either alphabet, padded or not, whitespace ignored; must decode to text.
    Base64Decode,
    /// `&`, `<`, `>`, `"` and `'` as HTML entities.
    HtmlEncode,
    /// Named and numeric HTML entities decoded.
    HtmlDecode,
    /// JSON indented with two spaces.
    JsonFormat,
    /// JSON without whitespace.
    JsonMinify,
    /// MD5, hexadecimal.
    Md5,
    /// SHA-1, hexadecimal.
    Sha1,
    /// SHA-256, hexadecimal.
    Sha256,
    /// SHA-512, hexadecimal.
    Sha512,
    /// A Unix timestamp to ISO 8601, or a date and time to a Unix timestamp.
    UnixIso,
}

impl Transform {
    /// Every transform, in display order.
    pub const ALL: [Self; 31] = [
        Self::Upper,
        Self::Lower,
        Self::Title,
        Self::Sentence,
        Self::Camel,
        Self::Pascal,
        Self::Snake,
        Self::Kebab,
        Self::Constant,
        Self::Slug,
        Self::Swap,
        Self::Trim,
        Self::Collapse,
        Self::SortLines,
        Self::SortLinesDescending,
        Self::DedupeLines,
        Self::ReverseLines,
        Self::ReverseText,
        Self::UrlEncode,
        Self::UrlDecode,
        Self::Base64Encode,
        Self::Base64Decode,
        Self::HtmlEncode,
        Self::HtmlDecode,
        Self::JsonFormat,
        Self::JsonMinify,
        Self::Md5,
        Self::Sha1,
        Self::Sha256,
        Self::Sha512,
        Self::UnixIso,
    ];

    /// Stable identifier, used in item IDs and row IDs: `"upper"`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Upper => "upper",
            Self::Lower => "lower",
            Self::Title => "title",
            Self::Sentence => "sentence",
            Self::Camel => "camel",
            Self::Pascal => "pascal",
            Self::Snake => "snake",
            Self::Kebab => "kebab",
            Self::Constant => "constant",
            Self::Slug => "slug",
            Self::Swap => "swap-case",
            Self::Trim => "trim",
            Self::Collapse => "collapse-whitespace",
            Self::SortLines => "sort-lines",
            Self::SortLinesDescending => "sort-lines-descending",
            Self::DedupeLines => "dedupe-lines",
            Self::ReverseLines => "reverse-lines",
            Self::ReverseText => "reverse-text",
            Self::UrlEncode => "url-encode",
            Self::UrlDecode => "url-decode",
            Self::Base64Encode => "base64-encode",
            Self::Base64Decode => "base64-decode",
            Self::HtmlEncode => "html-encode",
            Self::HtmlDecode => "html-decode",
            Self::JsonFormat => "json-format",
            Self::JsonMinify => "json-minify",
            Self::Md5 => "md5",
            Self::Sha1 => "sha1",
            Self::Sha256 => "sha256",
            Self::Sha512 => "sha512",
            Self::UnixIso => "unix-iso",
        }
    }

    /// The transform with this [`id`](Self::id).
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    /// Name in the list: `"Upper Case"`.
    pub fn title(self) -> &'static str {
        match self {
            Self::Upper => "Upper Case",
            Self::Lower => "Lower Case",
            Self::Title => "Title Case",
            Self::Sentence => "Sentence Case",
            Self::Camel => "Camel Case",
            Self::Pascal => "Pascal Case",
            Self::Snake => "Snake Case",
            Self::Kebab => "Kebab Case",
            Self::Constant => "Constant Case",
            Self::Slug => "Slugify",
            Self::Swap => "Swap Case",
            Self::Trim => "Trim Whitespace",
            Self::Collapse => "Collapse Whitespace",
            Self::SortLines => "Sort Lines",
            Self::SortLinesDescending => "Sort Lines Descending",
            Self::DedupeLines => "Remove Duplicate Lines",
            Self::ReverseLines => "Reverse Lines",
            Self::ReverseText => "Reverse Text",
            Self::UrlEncode => "URL Encode",
            Self::UrlDecode => "URL Decode",
            Self::Base64Encode => "Base64 Encode",
            Self::Base64Decode => "Base64 Decode",
            Self::HtmlEncode => "HTML Encode",
            Self::HtmlDecode => "HTML Decode",
            Self::JsonFormat => "Format JSON",
            Self::JsonMinify => "Minify JSON",
            Self::Md5 => "MD5 Hash",
            Self::Sha1 => "SHA-1 Hash",
            Self::Sha256 => "SHA-256 Hash",
            Self::Sha512 => "SHA-512 Hash",
            Self::UnixIso => "Unix Time ⇄ ISO 8601",
        }
    }

    /// Other words the transform is found by.
    pub fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::Upper => &["uppercase", "capitals", "caps"],
            Self::Lower => &["lowercase", "small"],
            Self::Title => &["capitalize", "headline"],
            Self::Sentence => &["capitalize"],
            Self::Camel => &["camelcase", "identifier", "variable"],
            Self::Pascal => &["pascalcase", "upper camel", "identifier", "class"],
            Self::Snake => &["snake_case", "underscore", "identifier"],
            Self::Kebab => &["kebab-case", "dash", "hyphen"],
            Self::Constant => &["screaming snake", "macro", "environment variable"],
            Self::Slug => &["slug", "url", "permalink"],
            Self::Swap => &["invert", "toggle case"],
            Self::Trim => &["strip", "spaces"],
            Self::Collapse => &["squeeze", "spaces", "blank lines"],
            Self::SortLines => &["alphabetical", "order"],
            Self::SortLinesDescending => &["reverse alphabetical", "order"],
            Self::DedupeLines => &["dedupe", "unique", "uniq", "distinct"],
            Self::ReverseLines => &["flip", "tac"],
            Self::ReverseText => &["backwards", "mirror"],
            Self::UrlEncode => &["percent", "escape", "uri"],
            Self::UrlDecode => &["percent", "unescape", "uri"],
            Self::Base64Encode | Self::Base64Decode => &["b64"],
            Self::HtmlEncode => &["entities", "escape"],
            Self::HtmlDecode => &["entities", "unescape"],
            Self::JsonFormat => &["pretty print", "beautify", "indent", "validate"],
            Self::JsonMinify => &["compact", "compress", "validate"],
            Self::Md5 | Self::Sha1 | Self::Sha256 | Self::Sha512 => &["checksum", "digest"],
            Self::UnixIso => &["timestamp", "epoch", "date", "rfc 3339"],
        }
    }

    /// The group the transform is listed in.
    pub fn group(self) -> Group {
        match self {
            Self::Upper
            | Self::Lower
            | Self::Title
            | Self::Sentence
            | Self::Camel
            | Self::Pascal
            | Self::Snake
            | Self::Kebab
            | Self::Constant
            | Self::Slug
            | Self::Swap => Group::Case,
            Self::Trim
            | Self::Collapse
            | Self::SortLines
            | Self::SortLinesDescending
            | Self::DedupeLines
            | Self::ReverseLines
            | Self::ReverseText => Group::Lines,
            Self::UrlEncode
            | Self::UrlDecode
            | Self::Base64Encode
            | Self::Base64Decode
            | Self::HtmlEncode
            | Self::HtmlDecode
            | Self::JsonFormat
            | Self::JsonMinify => Group::Encoding,
            Self::Md5 | Self::Sha1 | Self::Sha256 | Self::Sha512 => Group::Hash,
            Self::UnixIso => Group::Time,
        }
    }

    /// Applies the transform.
    ///
    /// # Errors
    ///
    /// A message for the user when the text is not what the transform reads, such as
    /// invalid JSON.
    pub fn apply(self, text: &str) -> Result<String, String> {
        Ok(match self {
            Self::Upper => text.to_uppercase(),
            Self::Lower => text.to_lowercase(),
            Self::Title => title_case(text),
            Self::Sentence => sentence_case(text),
            Self::Camel => per_line(text, |line| join_camel(&words(line), false)),
            Self::Pascal => per_line(text, |line| join_camel(&words(line), true)),
            Self::Snake => per_line(text, |line| join_lower(&words(line), "_")),
            Self::Kebab => per_line(text, |line| join_lower(&words(line), "-")),
            Self::Constant => per_line(text, |line| words(line).join("_").to_uppercase()),
            Self::Slug => per_line(text, slugify),
            Self::Swap => swap_case(text),
            Self::Trim => trim(text),
            Self::Collapse => collapse(text),
            Self::SortLines => sort_lines(text, false),
            Self::SortLinesDescending => sort_lines(text, true),
            Self::DedupeLines => dedupe_lines(text),
            Self::ReverseLines => map_lines(text, |lines| lines.reverse()),
            Self::ReverseText => {
                use unicode_segmentation::UnicodeSegmentation as _;
                text.graphemes(true).rev().collect()
            }
            Self::UrlEncode => url_encode(text),
            Self::UrlDecode => url_decode(text)?,
            Self::Base64Encode => STANDARD.encode(text.as_bytes()),
            Self::Base64Decode => base64_decode(text)?,
            Self::HtmlEncode => html_encode(text),
            Self::HtmlDecode => html_decode(text),
            Self::JsonFormat => json(text, true)?,
            Self::JsonMinify => json(text, false)?,
            Self::Md5 => hex(&Md5::digest(text.as_bytes())),
            Self::Sha1 => hex(&Sha1::digest(text.as_bytes())),
            Self::Sha256 => hex(&Sha256::digest(text.as_bytes())),
            Self::Sha512 => hex(&Sha512::digest(text.as_bytes())),
            Self::UnixIso => unix_iso(text)?,
        })
    }
}

/// Applies `f` to every line, keeping the line breaks.
fn per_line(text: &str, f: impl Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let (body, cr) = line
            .strip_suffix('\r')
            .map_or((line, false), |body| (body, true));
        out.push_str(&f(body));
        if cr {
            out.push('\r');
        }
    }
    out
}

/// The words of an identifier or phrase: split at anything that is not a letter or digit,
/// and at case changes (`parseHTTPRequest2` → `parse`, `HTTP`, `Request2`).
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            continue;
        }
        if let Some(&previous) = current.chars().last().as_ref() {
            let next = chars.get(i + 1).copied();
            let boundary = c.is_uppercase()
                && (previous.is_lowercase()
                    || previous.is_numeric()
                    || (previous.is_uppercase() && next.is_some_and(char::is_lowercase)));
            if boundary {
                words.push(std::mem::take(&mut current));
            }
        }
        current.push(c);
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first
            .to_uppercase()
            .chain(chars.flat_map(char::to_lowercase))
            .collect()
    })
}

fn join_camel(words: &[String], upper_first: bool) -> String {
    words
        .iter()
        .enumerate()
        .map(|(i, word)| {
            if i == 0 && !upper_first {
                word.to_lowercase()
            } else {
                capitalize(word)
            }
        })
        .collect()
}

fn join_lower(words: &[String], separator: &str) -> String {
    words
        .iter()
        .map(|word| word.to_lowercase())
        .collect::<Vec<_>>()
        .join(separator)
}

/// Every word capitalised, the rest of it in lower case; separators are kept.
fn title_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word_start = true;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if word_start {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
            word_start = false;
        } else {
            // An apostrophe inside a word ("don't") does not start a new one.
            word_start = !matches!(c, '\'' | '’');
            out.push(c);
        }
    }
    out
}

/// Lower case, with the first letter of the text and of every sentence capitalised.
fn sentence_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut capitalize_next = true;
    for c in text.chars() {
        if c.is_alphabetic() {
            if capitalize_next {
                out.extend(c.to_uppercase());
                capitalize_next = false;
            } else {
                out.extend(c.to_lowercase());
            }
        } else {
            if matches!(c, '.' | '!' | '?' | '\n') {
                capitalize_next = true;
            } else if c.is_numeric() {
                capitalize_next = false;
            }
            out.push(c);
        }
    }
    out
}

fn swap_case(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            let swapped: Vec<char> = if c.is_uppercase() {
                c.to_lowercase().collect()
            } else {
                c.to_uppercase().collect()
            };
            swapped
        })
        .collect()
}

/// `"Crème Brûlée!"` → `"creme-brulee"`.
pub(crate) fn slugify(text: &str) -> String {
    let mut slug = String::with_capacity(text.len());
    let mut dash = false;
    for c in text.chars().flat_map(fold_accent) {
        if c.is_ascii_alphanumeric() {
            if dash && !slug.is_empty() {
                slug.push('-');
            }
            dash = false;
            slug.push(c.to_ascii_lowercase());
        } else {
            dash = true;
        }
    }
    slug
}

/// A Latin letter without its accent, or ligatures spelled out; other characters as they are.
fn fold_accent(c: char) -> Vec<char> {
    let plain = match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'À'..='Å' | 'Ā' | 'Ă' | 'Ą' => 'A',
        'ç' | 'ć' | 'č' => 'c',
        'Ç' | 'Ć' | 'Č' => 'C',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'È'..='Ë' | 'Ē' | 'Ė' | 'Ę' | 'Ě' => 'E',
        'ğ' => 'g',
        'ì'..='ï' | 'ī' | 'į' | 'ı' => 'i',
        'Ì'..='Ï' | 'Ī' | 'Į' | 'İ' => 'I',
        'ł' | 'ľ' => 'l',
        'Ł' | 'Ľ' => 'L',
        'ñ' | 'ń' | 'ň' => 'n',
        'Ñ' | 'Ń' | 'Ň' => 'N',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'Ò'..='Ö' | 'Ø' | 'Ō' | 'Ő' => 'O',
        'ř' => 'r',
        'ś' | 'š' | 'ş' => 's',
        'Ś' | 'Š' | 'Ş' => 'S',
        'ť' | 'ţ' => 't',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'Ù'..='Ü' | 'Ū' | 'Ů' | 'Ű' => 'U',
        'ý' | 'ÿ' => 'y',
        'Ý' => 'Y',
        'ź' | 'ż' | 'ž' => 'z',
        'Ź' | 'Ż' | 'Ž' => 'Z',
        'ß' => return vec!['s', 's'],
        'æ' => return vec!['a', 'e'],
        'Æ' => return vec!['A', 'E'],
        'œ' => return vec!['o', 'e'],
        'Œ' => return vec!['O', 'E'],
        other => other,
    };
    vec![plain]
}

/// Splits into lines (without their `\r`), lets `f` rearrange them and joins them again,
/// keeping a final line break.
fn map_lines(text: &str, f: impl FnOnce(&mut Vec<&str>)) -> String {
    let (body, trailing) = text
        .strip_suffix('\n')
        .map_or((text, false), |body| (body, true));
    let mut lines: Vec<&str> = body
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    f(&mut lines);
    let mut out = lines.join("\n");
    if trailing {
        out.push('\n');
    }
    out
}

fn trim(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let first = lines.iter().position(|line| !line.is_empty());
    let last = lines.iter().rposition(|line| !line.is_empty());
    match (first, last) {
        (Some(first), Some(last)) => lines[first..=last].join("\n"),
        _ => String::new(),
    }
}

fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank_run = 0;
    for line in text.lines() {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            blank_run += 1;
            if blank_run > 1 {
                continue;
            }
        } else {
            blank_run = 0;
        }
        if !out.is_empty() || !collapsed.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&collapsed);
        }
    }
    out.trim_end().to_owned()
}

/// Natural order: case is ignored, and digit runs compare by value (`item 2` < `item 10`).
fn natural_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    fn chunks(s: &str) -> Vec<Result<u128, String>> {
        let mut out = Vec::new();
        let mut chars = s.chars().peekable();
        while let Some(&c) = chars.peek() {
            let digit = c.is_ascii_digit();
            let mut run = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_ascii_digit() != digit {
                    break;
                }
                run.push(c);
                chars.next();
            }
            out.push(if digit {
                run.parse().map_err(|_| run)
            } else {
                Err(run.to_lowercase())
            });
        }
        out
    }
    let (lefts, rights) = (chunks(left), chunks(right));
    for pair in lefts.iter().zip(&rights) {
        let ordering = match pair {
            (Ok(mine), Ok(theirs)) => mine.cmp(theirs),
            (Ok(_), Err(_)) => std::cmp::Ordering::Less,
            (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
            (Err(mine), Err(theirs)) => mine.cmp(theirs),
        };
        if ordering.is_ne() {
            return ordering;
        }
    }
    lefts.len().cmp(&rights.len()).then_with(|| left.cmp(right))
}

fn sort_lines(text: &str, descending: bool) -> String {
    map_lines(text, |lines| {
        lines.sort_by(|a, b| natural_cmp(a, b));
        if descending {
            lines.reverse();
        }
    })
}

fn dedupe_lines(text: &str) -> String {
    map_lines(text, |lines| {
        let mut seen = std::collections::HashSet::new();
        lines.retain(|line| seen.insert(*line));
    })
}

/// Percent-encodes everything except the unreserved characters of RFC 3986.
fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn url_decode(text: &str) -> Result<String, String> {
    let bytes = text.trim().as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let pair = bytes
                .get(i + 1..i + 3)
                .and_then(|pair| std::str::from_utf8(pair).ok())
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or("Not valid percent-encoding")?;
            out.push(pair);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "The decoded bytes are not text".to_owned())
}

fn base64_decode(text: &str) -> Result<String, String> {
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return Ok(String::new());
    }
    let bytes = [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .iter()
        .find_map(|engine| engine.decode(&compact).ok())
        .ok_or("Not valid Base64")?;
    String::from_utf8(bytes).map_err(|_| "The decoded bytes are not text".to_owned())
}

fn html_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Named entities decoded besides the numeric ones: the five of XML and the common ones of
/// typography.
const ENTITIES: &[(&str, &str)] = &[
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", "\u{a0}"),
    ("copy", "©"),
    ("reg", "®"),
    ("trade", "™"),
    ("hellip", "…"),
    ("mdash", "—"),
    ("ndash", "–"),
    ("lsquo", "‘"),
    ("rsquo", "’"),
    ("ldquo", "“"),
    ("rdquo", "”"),
    ("laquo", "«"),
    ("raquo", "»"),
    ("euro", "€"),
    ("pound", "£"),
    ("yen", "¥"),
    ("cent", "¢"),
    ("sect", "§"),
    ("para", "¶"),
    ("deg", "°"),
    ("plusmn", "±"),
    ("times", "×"),
    ("divide", "÷"),
    ("middot", "·"),
    ("bull", "•"),
    ("shy", "\u{ad}"),
];

fn html_decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let decoded = after.find(';').filter(|&end| end <= 10).and_then(|end| {
            let name = &after[..end];
            let value = if let Some(number) = name.strip_prefix('#') {
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => number.parse().ok(),
                };
                code.and_then(char::from_u32).map(String::from)
            } else {
                ENTITIES
                    .iter()
                    .find(|(entity, _)| *entity == name)
                    .map(|(_, value)| (*value).to_owned())
            };
            value.map(|value| (value, end))
        });
        if let Some((value, end)) = decoded {
            out.push_str(&value);
            rest = &after[end + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn json(text: &str, pretty: bool) -> Result<String, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| {
        format!(
            "Not valid JSON: {} (line {}, column {})",
            json_reason(&error),
            error.line(),
            error.column()
        )
    })?;
    let formatted = if pretty {
        serde_json::to_string_pretty(&value)
    } else {
        serde_json::to_string(&value)
    };
    formatted.map_err(|error| error.to_string())
}

/// What serde says, without its own " at line … column …".
fn json_reason(error: &serde_json::Error) -> String {
    let message = error.to_string();
    message
        .rsplit_once(" at line ")
        .map_or(message.clone(), |(reason, _)| reason.to_owned())
}

/// Whether `text` is JSON, and if not, why.
///
/// # Errors
///
/// The reason it is not, with the line and column.
pub fn validate_json(text: &str) -> Result<(), String> {
    json(text, false).map(|_| ())
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// `1700000000` → `2023-11-14T22:13:20Z` (milliseconds for 13 digits), and back for any
/// ISO 8601 / RFC 3339 instant or civil date-time read in UTC.
fn unix_iso(text: &str) -> Result<String, String> {
    let text = text.trim();
    if let Ok(number) = text.parse::<i64>() {
        let milliseconds = text.trim_start_matches('-').len() >= 12;
        let timestamp = if milliseconds {
            jiff::Timestamp::from_millisecond(number)
        } else {
            jiff::Timestamp::from_second(number)
        }
        .map_err(|_| "The timestamp is out of range".to_owned())?;
        return Ok(if milliseconds {
            format!("{timestamp:.3}")
        } else {
            timestamp.to_string()
        });
    }
    if let Ok(timestamp) = text.parse::<jiff::Timestamp>() {
        return Ok(timestamp.as_second().to_string());
    }
    if let Ok(zoned) = text.parse::<jiff::ZonedDateTime>() {
        return Ok(zoned.timestamp().as_second().to_string());
    }
    if let Ok(civil) = text.parse::<jiff::civil::DateTime>() {
        return civil
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .map(|z| z.timestamp().as_second().to_string())
            .map_err(|error| error.to_string());
    }
    if let Ok(date) = text.parse::<jiff::civil::Date>() {
        return date
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .map(|z| z.timestamp().as_second().to_string())
            .map_err(|error| error.to_string());
    }
    Err("Not a Unix timestamp or an ISO 8601 date".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(transform: Transform, text: &str) -> String {
        transform.apply(text).expect("applies")
    }

    #[test]
    fn ids_are_unique_and_round_trip() {
        let mut ids = std::collections::HashSet::new();
        for transform in Transform::ALL {
            assert!(ids.insert(transform.id()), "{}", transform.id());
            assert_eq!(Transform::from_id(transform.id()), Some(transform));
        }
        assert_eq!(Transform::from_id("nope"), None);
    }

    #[test]
    fn splits_identifiers_into_words() {
        assert_eq!(
            words("parseHTTPRequest2 now_ok-fine"),
            ["parse", "HTTP", "Request2", "now", "ok", "fine"]
        );
        assert_eq!(words("  "), Vec::<String>::new());
        assert_eq!(words("XMLHttpRequest"), ["XML", "Http", "Request"]);
    }

    #[test]
    fn converts_cases() {
        let text = "hello wonderful World";
        assert_eq!(apply(Transform::Upper, text), "HELLO WONDERFUL WORLD");
        assert_eq!(apply(Transform::Lower, text), "hello wonderful world");
        assert_eq!(
            apply(Transform::Title, "it's a TEST of title-case"),
            "It's A Test Of Title-Case"
        );
        assert_eq!(
            apply(Transform::Sentence, "HELLO THERE. how are you? fine!\nyes"),
            "Hello there. How are you? Fine!\nYes"
        );
        assert_eq!(apply(Transform::Camel, text), "helloWonderfulWorld");
        assert_eq!(apply(Transform::Pascal, text), "HelloWonderfulWorld");
        assert_eq!(apply(Transform::Snake, "userIDValue"), "user_id_value");
        assert_eq!(apply(Transform::Kebab, "User Name"), "user-name");
        assert_eq!(
            apply(Transform::Constant, "maxRetryCount"),
            "MAX_RETRY_COUNT"
        );
        assert_eq!(apply(Transform::Swap, "Hello ß"), "hELLO SS");
        assert_eq!(
            apply(Transform::Snake, "first line\r\nSecondLine"),
            "first_line\r\nsecond_line"
        );
    }

    #[test]
    fn slugifies_with_accents_folded() {
        assert_eq!(
            apply(Transform::Slug, "  Crème Brûlée & Straße! "),
            "creme-brulee-strasse"
        );
        assert_eq!(apply(Transform::Slug, "日本"), "");
    }

    #[test]
    fn trims_collapses_and_rearranges_lines() {
        assert_eq!(apply(Transform::Trim, "\n\n  a  \n\n b\t\n  \n"), "a\n\nb");
        assert_eq!(
            apply(Transform::Collapse, "a   b\t\tc\n\n\n\nd  \n"),
            "a b c\n\nd"
        );
        assert_eq!(
            apply(Transform::SortLines, "item 10\nItem 2\napple\n"),
            "apple\nItem 2\nitem 10\n"
        );
        assert_eq!(apply(Transform::SortLinesDescending, "a\nc\nb"), "c\nb\na");
        assert_eq!(apply(Transform::DedupeLines, "a\r\nb\na\nc\nb"), "a\nb\nc");
        assert_eq!(apply(Transform::ReverseLines, "1\n2\n3\n"), "3\n2\n1\n");
        assert_eq!(apply(Transform::ReverseText, "ab👍🏽c"), "c👍🏽ba");
    }

    #[test]
    fn encodes_and_decodes_urls() {
        assert_eq!(
            apply(Transform::UrlEncode, "a b&c=ü/~"),
            "a%20b%26c%3D%C3%BC%2F~"
        );
        assert_eq!(
            apply(Transform::UrlDecode, "a%20b%26c%3D%C3%BC+"),
            "a b&c=ü+"
        );
        assert!(Transform::UrlDecode.apply("%zz").is_err());
        assert!(Transform::UrlDecode.apply("%ff").is_err());
    }

    #[test]
    fn encodes_and_decodes_base64() {
        assert_eq!(apply(Transform::Base64Encode, "hello?"), "aGVsbG8/");
        assert_eq!(apply(Transform::Base64Decode, "aGVsbG8/"), "hello?");
        assert_eq!(apply(Transform::Base64Decode, "aGVsbG8_"), "hello?");
        assert_eq!(apply(Transform::Base64Decode, "aGk\n"), "hi");
        assert_eq!(
            Transform::Base64Decode.apply("not base64!"),
            Err("Not valid Base64".into())
        );
        assert_eq!(
            Transform::Base64Decode.apply("/w=="),
            Err("The decoded bytes are not text".into())
        );
    }

    #[test]
    fn encodes_and_decodes_html() {
        assert_eq!(
            apply(Transform::HtmlEncode, r#"<a href="x">Tom's & Jerry</a>"#),
            "&lt;a href=&quot;x&quot;&gt;Tom&#39;s &amp; Jerry&lt;/a&gt;"
        );
        assert_eq!(
            apply(
                Transform::HtmlDecode,
                "&lt;p&gt; &copy; &#169; &#x1F600; &bogus; & a"
            ),
            "<p> © © 😀 &bogus; & a"
        );
    }

    #[test]
    fn formats_minifies_and_validates_json() {
        assert_eq!(
            apply(Transform::JsonFormat, r#"{"a":[1,2],"b":null}"#),
            "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": null\n}"
        );
        assert_eq!(
            apply(Transform::JsonMinify, "{ \"a\" : 1 }\n"),
            r#"{"a":1}"#
        );
        let error = Transform::JsonFormat
            .apply("{\"a\": }")
            .expect_err("invalid");
        assert!(error.starts_with("Not valid JSON: "), "{error}");
        assert!(error.ends_with("(line 1, column 7)"), "{error}");
        assert!(validate_json("[1]").is_ok());
    }

    #[test]
    fn hashes_known_vectors() {
        assert_eq!(
            apply(Transform::Md5, "abc"),
            "900150983cd24fb0d6963f7d28e17f72"
        );
        assert_eq!(
            apply(Transform::Sha1, "abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            apply(Transform::Sha256, "abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(apply(Transform::Sha512, "abc").starts_with("ddaf35a193617aba"));
        assert_eq!(apply(Transform::Sha512, "abc").len(), 128);
    }

    #[test]
    fn converts_between_unix_time_and_iso() {
        assert_eq!(
            apply(Transform::UnixIso, "1700000000"),
            "2023-11-14T22:13:20Z"
        );
        assert_eq!(
            apply(Transform::UnixIso, "1700000000123"),
            "2023-11-14T22:13:20.123Z"
        );
        assert_eq!(
            apply(Transform::UnixIso, "2023-11-14T22:13:20Z"),
            "1700000000"
        );
        assert_eq!(
            apply(Transform::UnixIso, "2023-11-14T23:13:20+01:00"),
            "1700000000"
        );
        assert_eq!(
            apply(Transform::UnixIso, "2023-11-14 22:13:20"),
            "1700000000"
        );
        assert_eq!(apply(Transform::UnixIso, "1970-01-02"), "86400");
        assert!(Transform::UnixIso.apply("yesterday").is_err());
    }

    #[test]
    fn every_transform_survives_odd_input() {
        for text in [
            "",
            "\n",
            "\u{0}",
            "&#xFFFFFFFF;",
            "%",
            "€",
            "\r\n\r\n",
            "a\u{301}",
        ] {
            for transform in Transform::ALL {
                let _ = transform.apply(text);
            }
        }
    }
}
