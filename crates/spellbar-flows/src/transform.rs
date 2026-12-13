//! The steps that only change text: text operations, regular expressions, JSON paths,
//! line filters and conditions. None of them reads or writes anything outside.

use base64::Engine as _;
use regex::{Regex, RegexBuilder};
use serde_json::Value;

/// A text operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextOp {
    /// Remove spaces and line breaks at both ends.
    Trim,
    /// UPPER CASE.
    Upper,
    /// lower case.
    Lower,
    /// Title Case.
    Title,
    /// a-slug-for-urls.
    Slug,
    /// Sort the lines.
    SortLines,
    /// Drop repeated lines, keeping the first.
    UniqueLines,
    /// Lines in reverse order.
    ReverseLines,
    /// Drop empty lines.
    RemoveEmptyLines,
    /// The number of lines, words and characters.
    Count,
    /// Percent-encode.
    UrlEncode,
    /// Decode percent-encoding.
    UrlDecode,
    /// Base64-encode.
    Base64Encode,
    /// Decode Base64.
    Base64Decode,
    /// Indent JSON.
    JsonPretty,
    /// JSON on one line.
    JsonMinify,
    /// The first line.
    FirstLine,
    /// The last line.
    LastLine,
}

impl TextOp {
    /// Every operation with its name in files.
    pub const ALL: [(Self, &'static str); 18] = [
        (Self::Trim, "trim"),
        (Self::Upper, "upper"),
        (Self::Lower, "lower"),
        (Self::Title, "title"),
        (Self::Slug, "slug"),
        (Self::SortLines, "sort-lines"),
        (Self::UniqueLines, "unique-lines"),
        (Self::ReverseLines, "reverse-lines"),
        (Self::RemoveEmptyLines, "remove-empty-lines"),
        (Self::Count, "count"),
        (Self::UrlEncode, "url-encode"),
        (Self::UrlDecode, "url-decode"),
        (Self::Base64Encode, "base64-encode"),
        (Self::Base64Decode, "base64-decode"),
        (Self::JsonPretty, "json-pretty"),
        (Self::JsonMinify, "json-minify"),
        (Self::FirstLine, "first-line"),
        (Self::LastLine, "last-line"),
    ];

    /// The operation called `name`.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, known)| known.eq_ignore_ascii_case(name.trim()))
            .map(|(op, _)| *op)
    }

    /// Applies it.
    ///
    /// # Errors
    ///
    /// When the text cannot be decoded (Base64, percent-encoding, JSON).
    pub fn apply(self, text: &str) -> Result<String, String> {
        let lines = || text.lines().map(ToOwned::to_owned).collect::<Vec<_>>();
        Ok(match self {
            Self::Trim => text.trim().to_owned(),
            Self::Upper => text.to_uppercase(),
            Self::Lower => text.to_lowercase(),
            Self::Title => title_case(text),
            Self::Slug => slug(text),
            Self::SortLines => {
                let mut lines = lines();
                lines.sort_by_key(|line| line.to_lowercase());
                lines.join("\n")
            }
            Self::UniqueLines => {
                let mut seen = std::collections::HashSet::new();
                lines()
                    .into_iter()
                    .filter(|line| seen.insert(line.clone()))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            Self::ReverseLines => {
                let mut lines = lines();
                lines.reverse();
                lines.join("\n")
            }
            Self::RemoveEmptyLines => text
                .lines()
                .filter(|line| !line.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Count => format!(
                "{} lines, {} words, {} characters",
                text.lines().count(),
                text.split_whitespace().count(),
                text.chars().count()
            ),
            Self::UrlEncode => crate::template::percent_encode(text),
            Self::UrlDecode => percent_decode(text)?,
            Self::Base64Encode => base64::engine::general_purpose::STANDARD.encode(text),
            Self::Base64Decode => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(text.trim())
                    .map_err(|error| format!("Not Base64: {error}"))?;
                String::from_utf8(bytes).map_err(|_| "The decoded bytes are not text".to_owned())?
            }
            Self::JsonPretty => {
                serde_json::to_string_pretty(&json(text)?).map_err(|error| error.to_string())?
            }
            Self::JsonMinify => json(text)?.to_string(),
            Self::FirstLine => text.lines().next().unwrap_or_default().to_owned(),
            Self::LastLine => text.lines().last().unwrap_or_default().to_owned(),
        })
    }
}

fn json(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|error| format!("Not JSON: {error}"))
}

fn title_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut start = true;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if start {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
            start = false;
        } else {
            out.push(c);
            start = c.is_whitespace() || c == '-';
        }
    }
    out
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

fn percent_decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let hex = text
                    .get(index + 1..index + 3)
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                    .ok_or_else(|| format!("“%” at {index} is not followed by two hex digits"))?;
                out.push(hex);
                index += 3;
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "The decoded bytes are not text".to_owned())
}

/// Builds a regular expression with `flags` (`i`, `m`, `s`).
///
/// # Errors
///
/// When the pattern or a flag is wrong.
pub fn regex(pattern: &str, flags: &str) -> Result<Regex, String> {
    let mut builder = RegexBuilder::new(pattern);
    for flag in flags.chars() {
        match flag {
            'i' => builder.case_insensitive(true),
            'm' => builder.multi_line(true),
            's' => builder.dot_matches_new_line(true),
            'x' => builder.ignore_whitespace(true),
            other => return Err(format!("Unknown flag “{other}”; use i, m, s or x")),
        };
    }
    builder
        .size_limit(1 << 20)
        .build()
        .map_err(|error| format!("The pattern is not a regular expression: {error}"))
}

/// What a regex step does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegexMode {
    /// The first match: its first group when it has groups, else the whole match. Empty when
    /// nothing matches.
    Match,
    /// Every match (or first group), one per line.
    All,
    /// Replace every match.
    Replace,
    /// Split at every match, one piece per line.
    Split,
    /// `true` or `false`.
    Test,
}

impl RegexMode {
    /// The mode called `name`; `match` when empty.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name.trim() {
            "" | "match" => Self::Match,
            "all" => Self::All,
            "replace" => Self::Replace,
            "split" => Self::Split,
            "test" => Self::Test,
            _ => return None,
        })
    }

    /// Applies `regex` to `text`.
    pub fn apply(self, regex: &Regex, text: &str, replacement: &str) -> String {
        let pick = |captures: regex::Captures<'_>| {
            captures
                .get(1)
                .or_else(|| captures.get(0))
                .map_or_else(String::new, |m| m.as_str().to_owned())
        };
        match self {
            Self::Match => regex.captures(text).map(pick).unwrap_or_default(),
            Self::All => regex
                .captures_iter(text)
                .map(pick)
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Replace => regex.replace_all(text, replacement).into_owned(),
            Self::Split => regex.split(text).collect::<Vec<_>>().join("\n"),
            Self::Test => regex.is_match(text).to_string(),
        }
    }
}

/// Keeps (or with `keep` false, drops) the lines `regex` matches.
pub fn filter_lines(regex: &Regex, text: &str, keep: bool) -> String {
    text.lines()
        .filter(|line| regex.is_match(line) == keep)
        .collect::<Vec<_>>()
        .join("\n")
}

/// One step of a JSON path.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Key(String),
    Index(i64),
    All,
}

/// A JSON path: `$.a.b[0]`, `a.b[*].c`, `["key with spaces"]`, `[-1]` for the last element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonPath(Vec<Segment>);

impl JsonPath {
    /// Parses `path`.
    ///
    /// # Errors
    ///
    /// A message when the path is malformed.
    pub fn parse(path: &str) -> Result<Self, String> {
        let path = path.trim();
        let mut rest = path.strip_prefix('$').unwrap_or(path);
        let mut segments = Vec::new();
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix('.') {
                rest = after;
                continue;
            }
            if let Some(after) = rest.strip_prefix('[') {
                let end = after
                    .find(']')
                    .ok_or_else(|| format!("“[” without “]” in “{path}”"))?;
                let inside = after[..end].trim();
                segments.push(if inside == "*" {
                    Segment::All
                } else if let Some(key) = inside
                    .strip_prefix('"')
                    .and_then(|k| k.strip_suffix('"'))
                    .or_else(|| inside.strip_prefix('\'').and_then(|k| k.strip_suffix('\'')))
                {
                    Segment::Key(key.to_owned())
                } else {
                    Segment::Index(
                        inside
                            .parse()
                            .map_err(|_| format!("“[{inside}]” is not an index in “{path}”"))?,
                    )
                });
                rest = &after[end + 1..];
                continue;
            }
            let end = rest.find(['.', '[']).unwrap_or(rest.len());
            let key = &rest[..end];
            segments.push(if key == "*" {
                Segment::All
            } else {
                Segment::Key(key.to_owned())
            });
            rest = &rest[end..];
        }
        Ok(Self(segments))
    }

    /// The values at the path in `value`.
    pub fn select<'a>(&self, value: &'a Value) -> Vec<&'a Value> {
        let mut current = vec![value];
        for segment in &self.0 {
            let mut next = Vec::new();
            for value in current {
                match (segment, value) {
                    (Segment::Key(key), Value::Object(map)) => next.extend(map.get(key)),
                    (Segment::Index(index), Value::Array(items)) => {
                        let index = if *index < 0 {
                            i64::try_from(items.len()).unwrap_or(i64::MAX) + index
                        } else {
                            *index
                        };
                        if let Ok(index) = usize::try_from(index) {
                            next.extend(items.get(index));
                        }
                    }
                    (Segment::All, Value::Array(items)) => next.extend(items.iter()),
                    (Segment::All, Value::Object(map)) => next.extend(map.values()),
                    _ => {}
                }
            }
            current = next;
        }
        current
    }

    /// The values at the path in the JSON `text`, as text: strings as they are, other values
    /// as JSON, several values one per line.
    ///
    /// # Errors
    ///
    /// When `text` is not JSON.
    pub fn apply(&self, text: &str) -> Result<String, String> {
        let value = json(text)?;
        Ok(self
            .select(&value)
            .into_iter()
            .map(|value| match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

/// How a condition compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareOp {
    /// Has text other than spaces.
    NotEmpty,
    /// Has no text other than spaces.
    Empty,
    /// Equal, ignoring spaces at both ends.
    Equals,
    /// Contains the operand.
    Contains,
    /// Starts with the operand.
    StartsWith,
    /// Ends with the operand.
    EndsWith,
    /// Matches the operand as a regular expression.
    Matches,
    /// A number greater than the operand.
    Greater,
    /// A number less than the operand.
    Less,
}

impl CompareOp {
    /// The operator called `name`; `not-empty` when empty.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name.trim() {
            "" | "not-empty" => Self::NotEmpty,
            "empty" => Self::Empty,
            "equals" | "==" => Self::Equals,
            "contains" => Self::Contains,
            "starts-with" => Self::StartsWith,
            "ends-with" => Self::EndsWith,
            "matches" => Self::Matches,
            "greater" | ">" => Self::Greater,
            "less" | "<" => Self::Less,
            _ => return None,
        })
    }

    /// Whether `value` passes against `operand`.
    ///
    /// # Errors
    ///
    /// A regular expression that does not compile, or numbers that are not numbers.
    pub fn test(self, value: &str, operand: &str) -> Result<bool, String> {
        let number = |text: &str| {
            text.trim()
                .parse::<f64>()
                .map_err(|_| format!("“{}” is not a number", text.trim()))
        };
        Ok(match self {
            Self::NotEmpty => !value.trim().is_empty(),
            Self::Empty => value.trim().is_empty(),
            Self::Equals => value.trim() == operand.trim(),
            Self::Contains => value.contains(operand),
            Self::StartsWith => value.starts_with(operand),
            Self::EndsWith => value.trim_end().ends_with(operand),
            Self::Matches => regex(operand, "")?.is_match(value),
            Self::Greater => number(value)? > number(operand)?,
            Self::Less => number(value)? < number(operand)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_operations() {
        let apply = |name: &str, text: &str| TextOp::parse(name).expect(name).apply(text);
        assert_eq!(apply("upper", "ab").as_deref(), Ok("AB"));
        assert_eq!(
            apply("title", "hello wide-world").as_deref(),
            Ok("Hello Wide-World")
        );
        assert_eq!(
            apply("slug", " Hello, World! ").as_deref(),
            Ok("hello-world")
        );
        assert_eq!(apply("sort-lines", "b\nA\nc").as_deref(), Ok("A\nb\nc"));
        assert_eq!(apply("unique-lines", "a\nb\na").as_deref(), Ok("a\nb"));
        assert_eq!(apply("reverse-lines", "a\nb").as_deref(), Ok("b\na"));
        assert_eq!(
            apply("remove-empty-lines", "a\n\n \nb").as_deref(),
            Ok("a\nb")
        );
        assert_eq!(
            apply("count", "a b\nc").as_deref(),
            Ok("2 lines, 3 words, 5 characters")
        );
        assert_eq!(apply("url-decode", "a%20b+c").as_deref(), Ok("a b c"));
        assert_eq!(apply("base64-encode", "hi").as_deref(), Ok("aGk="));
        assert_eq!(apply("base64-decode", "aGk=").as_deref(), Ok("hi"));
        assert_eq!(
            apply("json-minify", "{ \"a\" : 1 }").as_deref(),
            Ok("{\"a\":1}")
        );
        assert!(apply("json-pretty", "nope").is_err());
        assert!(apply("url-decode", "%zz").is_err());
        assert!(TextOp::parse("shout").is_none());
    }

    #[test]
    fn regular_expressions() {
        let re = regex(r"(\d+)-(\w+)", "").expect("valid");
        let text = "12-ab and 34-cd";
        assert_eq!(RegexMode::Match.apply(&re, text, ""), "12");
        assert_eq!(RegexMode::All.apply(&re, text, ""), "12\n34");
        assert_eq!(RegexMode::Replace.apply(&re, text, "$2"), "ab and cd");
        assert_eq!(RegexMode::Test.apply(&re, "none", ""), "false");
        let comma = regex(r",\s*", "").expect("valid");
        assert_eq!(RegexMode::Split.apply(&comma, "a, b,c", ""), "a\nb\nc");
        assert!(regex("HELLO", "i").expect("valid").is_match("hello"));
        assert!(regex("(", "").is_err());
        assert!(regex("a", "q").is_err());
        let todo = regex("^TODO", "").expect("valid");
        assert_eq!(
            filter_lines(&todo, "TODO a\nb\nTODO c", true),
            "TODO a\nTODO c"
        );
        assert_eq!(filter_lines(&todo, "TODO a\nb", false), "b");
    }

    #[test]
    fn json_paths() {
        let text =
            r#"{"items": [{"title": "A", "n": 1}, {"title": "B", "n": 2}], "a b": {"c": true}}"#;
        let apply = |path: &str| JsonPath::parse(path).expect(path).apply(text);
        assert_eq!(apply("$.items[0].title").as_deref(), Ok("A"));
        assert_eq!(apply("items[*].title").as_deref(), Ok("A\nB"));
        assert_eq!(apply("items[-1].n").as_deref(), Ok("2"));
        assert_eq!(apply("[\"a b\"].c").as_deref(), Ok("true"));
        assert_eq!(apply("$.missing").as_deref(), Ok(""));
        assert_eq!(apply("items[0]").as_deref(), Ok(r#"{"n":1,"title":"A"}"#));
        assert!(JsonPath::parse("items[x]").is_err());
        assert!(JsonPath::parse("items[0").is_err());
        assert!(JsonPath::parse("a").expect("valid").apply("nope").is_err());
    }

    #[test]
    fn conditions() {
        let test = |op: &str, value: &str, operand: &str| {
            CompareOp::parse(op).expect(op).test(value, operand)
        };
        assert_eq!(test("", " x ", ""), Ok(true));
        assert_eq!(test("empty", "  ", ""), Ok(true));
        assert_eq!(test("equals", " a\n", "a"), Ok(true));
        assert_eq!(test("contains", "https://x", "://"), Ok(true));
        assert_eq!(test("starts-with", "abc", "ab"), Ok(true));
        assert_eq!(test("ends-with", "abc\n", "bc"), Ok(true));
        assert_eq!(test("matches", "2024-01-02", r"^\d{4}-"), Ok(true));
        assert_eq!(test("greater", "10", "9.5"), Ok(true));
        assert_eq!(test("less", "10", "9.5"), Ok(false));
        assert!(test("greater", "ten", "9").is_err());
        assert!(CompareOp::parse("about").is_none());
    }
}
