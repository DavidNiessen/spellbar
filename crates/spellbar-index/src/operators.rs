//! Search operators (FILE-7): what the user typed, split into words and filters.
//!
//! | Operator | Example | Finds |
//! | --- | --- | --- |
//! | `kind:` | `kind:pdf`, `kind:image\|folder` | a kind (folder, file, document, image, audio, video, archive, code) or, for anything else, an extension |
//! | `ext:` | `ext:md,txt`, `ext:.rs` | these extensions |
//! | `in:` | `in:projects`, `in:~/Documents` | below a folder with this name, or below this path |
//! | `modified:` | `modified:today`, `modified:<7d`, `modified:2026-01..2026-03` | changed in this time |
//! | `size:` | `size:>10mb`, `size:<100k`, `size:1mb..5mb` | of this size |
//! | `content:` | `content:budget`, `content:"annual report"` | with these words in the file (FILE-6) |
//! | `"…"` | `"annual report"` | the words together, in this order |
//! | `-` | `-draft`, `-kind:folder`, `-in:node_modules` | leaves these out |
//!
//! Operator names and values ignore case, and a space may follow the colon (`content: budget`).
//! Several values of one operator are alternatives (`kind:pdf|docx`, also written with
//! commas); several operators must all hold. A word that looks like an operator but is none
//! (`c:`, `re:x`) stays a word, and so does an operator whose value does not parse
//! (`size:big`), with the problem noted in [`Parsed::problems`].
//!
//! Parsing is pure: times stay relative ([`DateSpec`]) until
//! [`Query::with_filters`](crate::Query) resolves them against the current time.

use jiff::civil::Date;
use spellbar_platform::files::FileKind;

/// A query, split.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    /// Free words, as typed, in order.
    pub words: Vec<String>,
    /// Quoted phrases, without the quotes.
    pub phrases: Vec<String>,
    /// Words (and phrases) the name must not contain.
    pub excluded: Vec<String>,
    /// Kinds to find; empty for every kind.
    pub kinds: Vec<FileKind>,
    /// Kinds to leave out.
    pub excluded_kinds: Vec<FileKind>,
    /// Extensions to find, in lower case without the dot; empty for every extension.
    pub extensions: Vec<String>,
    /// Extensions to leave out.
    pub excluded_extensions: Vec<String>,
    /// Folders the file must be in: names or paths (`~` for the home folder).
    pub folders: Vec<String>,
    /// Folders the file must not be in.
    pub excluded_folders: Vec<String>,
    /// When it was last changed.
    pub modified: Option<DateSpec>,
    /// How big it is, in bytes.
    pub size: Option<Range>,
    /// Words or phrases inside the file, as typed: the index of names cannot answer them, the
    /// system's index of file contents can (FILE-6).
    pub contents: Vec<String>,
    /// Operators whose value did not parse, for the user.
    pub problems: Vec<String>,
}

impl Parsed {
    /// Whether any operator (or quoted phrase, or exclusion) was used: such a query is meant
    /// for file search alone.
    pub fn has_operators(&self) -> bool {
        !(self.phrases.is_empty()
            && self.excluded.is_empty()
            && self.kinds.is_empty()
            && self.excluded_kinds.is_empty()
            && self.extensions.is_empty()
            && self.excluded_extensions.is_empty()
            && self.folders.is_empty()
            && self.excluded_folders.is_empty()
            && self.modified.is_none()
            && self.size.is_none()
            && self.contents.is_empty())
    }

    /// The text names are matched and highlighted with: the words and phrases.
    pub fn text(&self) -> String {
        let mut parts: Vec<&str> = self.words.iter().map(String::as_str).collect();
        parts.extend(self.phrases.iter().map(String::as_str));
        parts.join(" ")
    }
}

/// An inclusive range of numbers; an open end is unbounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    /// The least value.
    pub min: Option<u64>,
    /// The greatest value.
    pub max: Option<u64>,
}

impl Range {
    /// Whether `value` is in the range.
    pub fn contains(self, value: u64) -> bool {
        self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
    }
}

/// A time span relative to now, as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateSpec {
    /// Since midnight.
    Today,
    /// The day before today.
    Yesterday,
    /// Since Monday.
    ThisWeek,
    /// The week before this one.
    LastWeek,
    /// Since the first of the month.
    ThisMonth,
    /// The month before this one.
    LastMonth,
    /// Since the first of January.
    ThisYear,
    /// The year before this one.
    LastYear,
    /// Within the last this many seconds (`<7d`).
    Within(u64),
    /// More than this many seconds ago (`>30d`).
    OlderThan(u64),
    /// From the first day to the last day, both included; open ends are unbounded.
    Days(Option<Date>, Option<Date>),
}

/// Splits a query into words, phrases and operators.
pub fn parse(text: &str) -> Parsed {
    let mut parsed = Parsed::default();
    for token in tokens(text) {
        let (negated, body) = match token.text.strip_prefix('-') {
            Some(rest) if !rest.is_empty() && !token.quoted => (true, rest),
            _ => (false, token.text.as_str()),
        };
        if token.quoted || token.negated_quote {
            if token.negated_quote {
                parsed.excluded.push(token.text.clone());
            } else {
                parsed.phrases.push(token.text.clone());
            }
            continue;
        }
        if apply_operator(&mut parsed, body, negated) {
            continue;
        }
        if negated {
            parsed.excluded.push(body.to_owned());
        } else {
            parsed.words.push(token.text.clone());
        }
    }
    parsed
}

/// A piece of the query: a word, or a quoted phrase.
struct Token {
    text: String,
    quoted: bool,
    /// `-"…"`: a phrase to leave out.
    negated_quote: bool,
}

/// Splits on whitespace, keeping `"quoted phrases"` (and `kind:"…"` values) together. An
/// unclosed quote runs to the end.
fn tokens(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut word = String::new();
        let mut quoted = false;
        let mut negated_quote = false;
        if c == '"' || (c == '-' && text_starts_quote(&chars)) {
            if c == '-' {
                chars.next();
                negated_quote = true;
            } else {
                quoted = true;
            }
            chars.next();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                word.push(c);
            }
            let word = word.trim().to_owned();
            if !word.is_empty() {
                tokens.push(Token {
                    text: word,
                    quoted,
                    negated_quote,
                });
            }
            continue;
        }
        read_word(&mut chars, &mut word);
        // `content: budget`: an operator name followed by a space still takes the next word
        // (or quoted phrase) as its value.
        if word
            .strip_suffix(':')
            .is_some_and(|name| is_operator_name(name.strip_prefix('-').unwrap_or(name)))
        {
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            read_word(&mut chars, &mut word);
        }
        tokens.push(Token {
            text: word,
            quoted: false,
            negated_quote: false,
        });
    }
    tokens
}

/// Reads up to the next whitespace outside quotes into `word`, dropping the quotes.
fn read_word(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, word: &mut String) {
    let mut in_quote = false;
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() && !in_quote {
            break;
        }
        chars.next();
        if c == '"' {
            in_quote = !in_quote;
        } else {
            word.push(c);
        }
    }
}

/// Whether `name` (without its colon) names an operator.
fn is_operator_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "kind"
            | "type"
            | "is"
            | "ext"
            | "extension"
            | "in"
            | "folder"
            | "under"
            | "modified"
            | "changed"
            | "date"
            | "content"
            | "contents"
            | "size"
    )
}

fn text_starts_quote(chars: &std::iter::Peekable<std::str::Chars<'_>>) -> bool {
    let mut ahead = chars.clone();
    ahead.next();
    ahead.peek() == Some(&'"')
}

/// Applies `name:value` if it is an operator. Returns whether it was one.
fn apply_operator(parsed: &mut Parsed, token: &str, negated: bool) -> bool {
    let Some((name, value)) = token.split_once(':') else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    let value = value.trim();
    if value.is_empty() {
        return false;
    }
    let values = || {
        value
            .split(['|', ','])
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_lowercase)
    };
    match name.as_str() {
        "kind" | "type" | "is" => {
            for value in values() {
                match kind(&value) {
                    Some(kinds) if negated => parsed.excluded_kinds.extend_from_slice(kinds),
                    Some(kinds) => parsed.kinds.extend_from_slice(kinds),
                    None => {
                        let ext = extension(&value);
                        if negated {
                            parsed.excluded_extensions.push(ext);
                        } else {
                            parsed.extensions.push(ext);
                        }
                    }
                }
            }
            true
        }
        "ext" | "extension" => {
            let target = if negated {
                &mut parsed.excluded_extensions
            } else {
                &mut parsed.extensions
            };
            target.extend(values().map(|v| extension(&v)));
            true
        }
        "in" | "folder" | "under" => {
            let target = if negated {
                &mut parsed.excluded_folders
            } else {
                &mut parsed.folders
            };
            target.extend(
                value
                    .split('|')
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned),
            );
            true
        }
        "modified" | "changed" | "date" if !negated => {
            if let Some(spec) = date_spec(&value.to_lowercase()) {
                parsed.modified = Some(spec);
                true
            } else {
                parsed
                    .problems
                    .push(format!("“{value}” is not a time for modified:"));
                false
            }
        }
        "content" | "contents" if !negated => {
            parsed.contents.push(value.to_owned());
            true
        }
        "size" if !negated => {
            if let Some(range) = size_range(&value.to_lowercase()) {
                parsed.size = Some(range);
                true
            } else {
                parsed
                    .problems
                    .push(format!("“{value}” is not a size for size:"));
                false
            }
        }
        _ => false,
    }
}

/// An extension without its dot.
fn extension(value: &str) -> String {
    value.trim_start_matches('.').to_owned()
}

/// The kinds a `kind:` value names; `None` for anything else (an extension).
fn kind(value: &str) -> Option<&'static [FileKind]> {
    const FILES: &[FileKind] = &[
        FileKind::Document,
        FileKind::Image,
        FileKind::Audio,
        FileKind::Video,
        FileKind::Archive,
        FileKind::Code,
        FileKind::Other,
    ];
    Some(match value {
        "folder" | "folders" | "dir" | "directory" | "directories" => &[FileKind::Folder],
        "file" | "files" => FILES,
        "document" | "documents" | "doc" | "docs" | "text" => &[FileKind::Document],
        "image" | "images" | "picture" | "pictures" | "photo" | "photos" => &[FileKind::Image],
        "audio" | "music" | "sound" | "sounds" => &[FileKind::Audio],
        "video" | "videos" | "movie" | "movies" => &[FileKind::Video],
        "media" => &[FileKind::Audio, FileKind::Video],
        "archive" | "archives" | "compressed" => &[FileKind::Archive],
        "code" | "source" => &[FileKind::Code],
        _ => return None,
    })
}

/// Seconds in a unit of `<7d`-style durations.
fn unit_seconds(unit: &str) -> Option<u64> {
    Some(match unit {
        "s" | "sec" | "secs" | "second" | "seconds" => 1,
        "m" | "min" | "mins" | "minute" | "minutes" => 60,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3_600,
        "d" | "day" | "days" => 86_400,
        "w" | "wk" | "week" | "weeks" => 7 * 86_400,
        "mo" | "month" | "months" => 30 * 86_400,
        "y" | "yr" | "year" | "years" => 365 * 86_400,
        _ => return None,
    })
}

/// `7d`, `2 weeks`, `12h` in seconds.
fn duration(text: &str) -> Option<u64> {
    let text = text.trim();
    let split = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: u64 = number.parse().ok()?;
    number.checked_mul(unit_seconds(unit.trim())?)
}

/// A `modified:` value.
fn date_spec(value: &str) -> Option<DateSpec> {
    Some(match value {
        "today" => DateSpec::Today,
        "yesterday" => DateSpec::Yesterday,
        "this-week" | "thisweek" | "week" => DateSpec::ThisWeek,
        "last-week" | "lastweek" => DateSpec::LastWeek,
        "this-month" | "thismonth" | "month" => DateSpec::ThisMonth,
        "last-month" | "lastmonth" => DateSpec::LastMonth,
        "this-year" | "thisyear" | "year" => DateSpec::ThisYear,
        "last-year" | "lastyear" => DateSpec::LastYear,
        _ => {
            if let Some(rest) = value.strip_prefix("<=").or_else(|| value.strip_prefix('<')) {
                return duration(rest)
                    .map(DateSpec::Within)
                    .or_else(|| Some(DateSpec::Days(None, Some(last_day(rest)?))));
            }
            if let Some(rest) = value.strip_prefix(">=").or_else(|| value.strip_prefix('>')) {
                return duration(rest)
                    .map(DateSpec::OlderThan)
                    .or_else(|| Some(DateSpec::Days(Some(first_day(rest)?), None)));
            }
            if let Some((from, to)) = value.split_once("..") {
                let from = if from.is_empty() {
                    None
                } else {
                    Some(first_day(from)?)
                };
                let to = if to.is_empty() {
                    None
                } else {
                    Some(last_day(to)?)
                };
                return (from.is_some() || to.is_some()).then_some(DateSpec::Days(from, to));
            }
            if let Some(seconds) = duration(value) {
                return Some(DateSpec::Within(seconds));
            }
            DateSpec::Days(Some(first_day(value)?), Some(last_day(value)?))
        }
    })
}

/// The first day of `2026`, `2026-03` or `2026-03-14`.
fn first_day(text: &str) -> Option<Date> {
    let (year, month, day) = date_parts(text)?;
    Date::new(year, month.unwrap_or(1), day.unwrap_or(1)).ok()
}

/// The last day of `2026`, `2026-03` or `2026-03-14`.
fn last_day(text: &str) -> Option<Date> {
    let (year, month, day) = date_parts(text)?;
    match (month, day) {
        (_, Some(day)) => Date::new(year, month?, day).ok(),
        (Some(month), None) => Some(Date::new(year, month, 1).ok()?.last_of_month()),
        (None, None) => Date::new(year, 12, 31).ok(),
    }
}

fn date_parts(text: &str) -> Option<(i16, Option<i8>, Option<i8>)> {
    let mut parts = text.trim().split('-');
    let year = parts.next()?;
    if year.len() != 4 {
        return None;
    }
    let year: i16 = year.parse().ok()?;
    let month: Option<i8> = parts.next().map(str::parse).transpose().ok()?;
    let day: Option<i8> = parts.next().map(str::parse).transpose().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((year, month, day))
}

/// A `size:` value: `>10mb`, `<100k`, `1mb..5mb`, `10mb` (at least).
fn size_range(value: &str) -> Option<Range> {
    if let Some(rest) = value.strip_prefix(">=").or_else(|| value.strip_prefix('>')) {
        return Some(Range {
            min: Some(bytes(rest)?),
            max: None,
        });
    }
    if let Some(rest) = value.strip_prefix("<=").or_else(|| value.strip_prefix('<')) {
        return Some(Range {
            min: None,
            max: Some(bytes(rest)?),
        });
    }
    if let Some((from, to)) = value.split_once("..") {
        let min = if from.is_empty() {
            None
        } else {
            Some(bytes(from)?)
        };
        let max = if to.is_empty() {
            None
        } else {
            Some(bytes(to)?)
        };
        return (min.is_some() || max.is_some()).then_some(Range { min, max });
    }
    Some(Range {
        min: Some(bytes(value)?),
        max: None,
    })
}

/// `10mb`, `1.5 GB`, `100k`, `512` (bytes) in bytes; units are powers of 1024.
fn bytes(text: &str) -> Option<u64> {
    let text = text.trim();
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f64 = number.parse().ok()?;
    let factor: f64 = match unit.trim() {
        "" | "b" | "byte" | "bytes" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let value = (number * factor).round();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked to be a finite, non-negative value below u64::MAX"
    )]
    (value.is_finite() && (0.0..1.8e19).contains(&value)).then_some(value as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i16, m: i8, d: i8) -> Date {
        Date::new(y, m, d).expect("date")
    }

    #[test]
    fn plain_words_are_words() {
        let parsed = parse("  annual  report 2026 ");
        assert_eq!(parsed.words, ["annual", "report", "2026"]);
        assert!(!parsed.has_operators());
        assert_eq!(parsed.text(), "annual report 2026");
    }

    #[test]
    fn kinds_and_extensions() {
        let parsed = parse("invoice kind:pdf|image KIND:Folder ext:.md,TXT");
        assert_eq!(parsed.words, ["invoice"]);
        assert_eq!(parsed.kinds, [FileKind::Image, FileKind::Folder]);
        assert_eq!(parsed.extensions, ["pdf", "md", "txt"]);
        assert!(parsed.has_operators());
        assert_eq!(parse("kind:files").kinds.len(), 7, "every kind but folders");
        assert_eq!(parse("type:music").kinds, [FileKind::Audio]);
    }

    #[test]
    fn folders_phrases_and_exclusions() {
        let parsed = parse(
            r#"in:~/Documents "annual report" -draft -"old copy" -kind:folder -in:node_modules -ext:tmp"#,
        );
        assert_eq!(parsed.folders, ["~/Documents"]);
        assert_eq!(parsed.phrases, ["annual report"]);
        assert_eq!(parsed.excluded, ["draft", "old copy"]);
        assert_eq!(parsed.excluded_kinds, [FileKind::Folder]);
        assert_eq!(parsed.excluded_folders, ["node_modules"]);
        assert_eq!(parsed.excluded_extensions, ["tmp"]);
        assert!(parsed.words.is_empty());
        assert_eq!(parsed.text(), "annual report");
        // Quoted folder names keep their spaces.
        assert_eq!(parse(r#"in:"My Projects" x"#).folders, ["My Projects"]);
        // An unclosed quote runs to the end.
        assert_eq!(parse(r#""half open"#).phrases, ["half open"]);
    }

    #[test]
    fn contents_are_kept_apart() {
        let parsed = parse(r#"invoice content:budget contents:"annual report" -content:x"#);
        assert_eq!(parsed.words, ["invoice"]);
        assert_eq!(parsed.contents, ["budget", "annual report"]);
        assert_eq!(parsed.excluded, ["content:x"]);
        assert!(parsed.has_operators());
        assert_eq!(parsed.text(), "invoice");
        assert!(parse("content:x").has_operators());
        assert_eq!(parse("content:").words, ["content:"]);
    }

    #[test]
    fn a_space_after_the_colon_is_allowed() {
        let parsed = parse(r#"content: budget kind: image in: "My Projects" -ext: md x"#);
        assert_eq!(parsed.contents, ["budget"]);
        assert_eq!(parsed.kinds, [FileKind::Image]);
        assert_eq!(parsed.folders, ["My Projects"]);
        assert_eq!(parsed.excluded_extensions, ["md"]);
        assert_eq!(parsed.words, ["x"]);
        // Not an operator: the colon stays with its word.
        assert_eq!(parse("c: x").words, ["c:", "x"]);
        // Nothing after it: still a word.
        assert_eq!(parse("content: ").words, ["content:"]);
    }

    #[test]
    fn non_operators_stay_words() {
        let parsed = parse("c: re:x - -- size:big modified:soon kind:");
        assert_eq!(
            parsed.words,
            ["c:", "re:x", "-", "size:big", "modified:soon", "kind:"]
        );
        assert_eq!(parsed.excluded, ["-"]);
        assert_eq!(parsed.problems.len(), 2);
        assert!(parsed.has_operators(), "an exclusion is an operator");
        assert!(!parse("c: re:x size:big").has_operators());
    }

    #[test]
    fn modified_times() {
        let spec = |text: &str| parse(&format!("modified:{text}")).modified;
        assert_eq!(spec("today"), Some(DateSpec::Today));
        assert_eq!(spec("Yesterday"), Some(DateSpec::Yesterday));
        assert_eq!(spec("last-week"), Some(DateSpec::LastWeek));
        assert_eq!(spec("<7d"), Some(DateSpec::Within(7 * 86_400)));
        assert_eq!(spec("12h"), Some(DateSpec::Within(12 * 3_600)));
        assert_eq!(spec(">2w"), Some(DateSpec::OlderThan(14 * 86_400)));
        assert_eq!(
            spec("2026-01"),
            Some(DateSpec::Days(
                Some(date(2026, 1, 1)),
                Some(date(2026, 1, 31))
            ))
        );
        assert_eq!(
            spec("2026-01..2026-03"),
            Some(DateSpec::Days(
                Some(date(2026, 1, 1)),
                Some(date(2026, 3, 31))
            ))
        );
        assert_eq!(
            spec("2025.."),
            Some(DateSpec::Days(Some(date(2025, 1, 1)), None))
        );
        assert_eq!(
            spec("<2024-02"),
            Some(DateSpec::Days(None, Some(date(2024, 2, 29))))
        );
        assert_eq!(
            spec(">=2026-03-14"),
            Some(DateSpec::Days(Some(date(2026, 3, 14)), None))
        );
        assert_eq!(spec("2026-13"), None);
        assert_eq!(spec(".."), None);
    }

    #[test]
    fn sizes() {
        let size = |text: &str| parse(&format!("size:{text}")).size;
        let mb = 1024 * 1024;
        assert_eq!(
            size(">10mb"),
            Some(Range {
                min: Some(10 * mb),
                max: None
            })
        );
        assert_eq!(
            size("<100K"),
            Some(Range {
                min: None,
                max: Some(102_400)
            })
        );
        assert_eq!(size("1.5gb").and_then(|r| r.min), Some(1_610_612_736));
        assert_eq!(
            size("1mb..5mb"),
            Some(Range {
                min: Some(mb),
                max: Some(5 * mb)
            })
        );
        assert_eq!(
            size("..5"),
            Some(Range {
                min: None,
                max: Some(5)
            })
        );
        assert_eq!(size("huge"), None);
        assert!(
            Range {
                min: Some(2),
                max: Some(4)
            }
            .contains(3)
        );
        assert!(
            !Range {
                min: Some(2),
                max: None
            }
            .contains(1)
        );
    }
}
