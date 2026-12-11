//! Turns template text into segments: literal text and placeholders.

use std::collections::HashMap;
use std::ops::Range;

use crate::date::{self, DateKind, DateOffset, Field};
use crate::diagnostic::{Diagnostic, Severity};
use crate::modifier::Modifier;

/// Every placeholder name, sorted.
pub(crate) const NAMES: [&str; 12] = [
    "argument",
    "calculator",
    "clipboard",
    "cursor",
    "date",
    "datetime",
    "day",
    "random",
    "selection",
    "snippet",
    "time",
    "uuid",
];

/// Smallest and largest number `{random}` picks from without `min` and `max`.
const RANDOM_DEFAULT: (i64, i64) = (1, 100);

/// A run of literal text or one placeholder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Segment {
    Text(String),
    Placeholder(Placeholder),
}

/// A well-formed placeholder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placeholder {
    pub(crate) kind: Kind,
    pub(crate) modifiers: Vec<Modifier>,
    /// Where it was written, for diagnostics.
    pub(crate) range: Range<usize>,
}

/// What a placeholder inserts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Clipboard {
        offset: usize,
    },
    Selection,
    Date {
        fields: Vec<Field>,
        offset: DateOffset,
    },
    Uuid,
    Random(Random),
    Cursor,
    Argument(ArgumentDecl),
    Snippet {
        name: String,
    },
    Calculator {
        expression: Vec<Segment>,
    },
    /// A `{snippet}` whose text was already looked up and parsed.
    Inlined(Vec<Segment>),
}

/// What `{random}` picks from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Random {
    /// A whole number between both ends, inclusive.
    Range { min: i64, max: i64 },
    /// One of these texts.
    Choice(Vec<String>),
}

/// One `{argument}` as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ArgumentDecl {
    pub(crate) name: Option<String>,
    pub(crate) default: Option<String>,
    pub(crate) options: Vec<String>,
}

/// Parses `source`, collecting diagnostics instead of failing.
pub(crate) fn parse(source: &str) -> (Vec<Segment>, Vec<Diagnostic>) {
    let mut parser = Parser {
        source,
        diagnostics: Vec::new(),
        nested_in: None,
    };
    let segments = parser.segments();
    let mut diagnostics = parser.diagnostics;
    lint(&segments, &mut diagnostics);
    diagnostics.sort_by_key(|diagnostic| (diagnostic.range.start, diagnostic.range.end));
    (segments, diagnostics)
}

/// Calls `visit` for every placeholder in document order, including those inside
/// `expression` values and inlined snippets.
pub(crate) fn walk<'s, F: FnMut(&'s Placeholder)>(segments: &'s [Segment], visit: &mut F) {
    for segment in segments {
        if let Segment::Placeholder(placeholder) = segment {
            visit(placeholder);
            match &placeholder.kind {
                Kind::Calculator { expression } => walk(expression, visit),
                Kind::Inlined(body) => walk(body, visit),
                _ => {}
            }
        }
    }
}

/// Warns about placeholders that work but are probably not what the author meant.
fn lint(segments: &[Segment], diagnostics: &mut Vec<Diagnostic>) {
    let mut first_cursor = false;
    let mut named: HashMap<&str, &ArgumentDecl> = HashMap::new();
    walk(segments, &mut |placeholder| match &placeholder.kind {
        Kind::Cursor if first_cursor => diagnostics.push(Diagnostic::warning(
            placeholder.range.clone(),
            "only the first `{cursor}` places the caret; this one is ignored",
        )),
        Kind::Cursor => first_cursor = true,
        Kind::Argument(decl) => {
            let Some(name) = &decl.name else { return };
            let Some(first) = named.get(name.as_str()) else {
                named.insert(name, decl);
                return;
            };
            let default_differs = decl.default.is_some() && decl.default != first.default;
            let options_differ = !decl.options.is_empty() && decl.options != first.options;
            if default_differs || options_differ {
                diagnostics.push(Diagnostic::warning(
                    placeholder.range.clone(),
                    format!(
                        "the first `{{argument name=\"{name}\"}}` sets the default and options; \
                         the ones given here are ignored"
                    ),
                ));
            }
        }
        _ => {}
    });
}

/// The options and modifiers between a placeholder's name and its closing brace.
#[derive(Debug, Default)]
struct Body<'a> {
    options: Vec<KeyValue<'a>>,
    modifiers: Vec<(&'a str, Range<usize>)>,
}

/// One `key=value`.
#[derive(Debug)]
struct KeyValue<'a> {
    key: &'a str,
    key_range: Range<usize>,
    value: String,
    value_range: Range<usize>,
}

struct Parser<'a> {
    source: &'a str,
    diagnostics: Vec<Diagnostic>,
    /// For an `expression` value: where the value sits in the outer source. Diagnostics then
    /// point there, because offsets inside an unescaped value don't map back one to one.
    nested_in: Option<Range<usize>>,
}

impl<'a> Parser<'a> {
    fn segments(&mut self) -> Vec<Segment> {
        let source = self.source;
        let mut segments = Vec::new();
        let mut text = String::new();
        // `source[..copied]` is already in `segments` or `text`.
        let mut copied = 0;
        let mut search = 0;
        while let Some(found) = source[search..].find('{') {
            let open = search + found;
            search = open + 1;
            let Some(name_end) = known_name_end(source, open) else {
                continue;
            };
            let backslashes = source[copied..open]
                .bytes()
                .rev()
                .take_while(|&byte| byte == b'\\')
                .count();
            text.push_str(&source[copied..open - backslashes]);
            text.extend(std::iter::repeat_n('\\', backslashes / 2));
            copied = open;
            if backslashes % 2 == 1 {
                // Escaped: the placeholder stays text, starting with its `{`.
                continue;
            }
            match self.placeholder(open, name_end) {
                Ok((placeholder, end)) => {
                    if !text.is_empty() {
                        segments.push(Segment::Text(std::mem::take(&mut text)));
                    }
                    segments.push(Segment::Placeholder(placeholder));
                    copied = end;
                    search = end;
                }
                // Malformed: stays text, and nothing inside it is parsed again.
                Err(end) => search = end,
            }
        }
        text.push_str(&source[copied..]);
        if !text.is_empty() {
            segments.push(Segment::Text(text));
        }
        segments
    }

    /// Parses the placeholder whose `{` is at `open` and whose name ends at `name_end`.
    /// Returns where it ends, also when it is malformed.
    fn placeholder(&mut self, open: usize, name_end: usize) -> Result<(Placeholder, usize), usize> {
        let name = &self.source[open + 1..name_end];
        let Some(close) = closing_brace(self.source, name_end) else {
            self.error(
                open..name_end,
                format!("`{{{name}` is missing its closing `}}`"),
            );
            return Err(name_end);
        };
        let end = close + 1;
        let body = self.body(name_end, close).ok_or(end)?;
        let range = self.map(open..end);
        let modifiers = self.modifiers(name, &body.modifiers).ok_or(end)?;
        let kind = self.kind(name, body.options, range.clone()).ok_or(end)?;
        Ok((
            Placeholder {
                kind,
                modifiers,
                range,
            },
            end,
        ))
    }

    /// Splits `source[start..end]` into options and modifiers.
    fn body(&mut self, start: usize, end: usize) -> Option<Body<'a>> {
        let source = self.source;
        let bytes = source.as_bytes();
        let mut body = Body::default();
        let mut i = start;
        loop {
            i = skip_blanks(bytes, i, end);
            if i == end {
                return Some(body);
            }
            if bytes[i] == b'|' {
                let name_start = skip_blanks(bytes, i + 1, end);
                let name_end = identifier_end(bytes, name_start, end);
                if name_end == name_start {
                    return self.fail(i..i + 1, "expected a modifier name after `|`");
                }
                body.modifiers
                    .push((&source[name_start..name_end], name_start..name_end));
                i = name_end;
            } else if !body.modifiers.is_empty() {
                return self.fail(i..end, "options must come before the first `|`");
            } else if bytes[i].is_ascii_alphabetic() {
                let key_end = identifier_end(bytes, i, end);
                let key = &source[i..key_end];
                if bytes.get(key_end) != Some(&b'=') || key_end == end {
                    return self.fail(i..key_end, format!("expected `=` after `{key}`"));
                }
                let value_start = key_end + 1;
                let (value, value_end) = if bytes.get(value_start) == Some(&b'"') {
                    let Some((value, quote)) = unquote(source, value_start + 1) else {
                        return self.fail(value_start..end, "unterminated quoted value");
                    };
                    let value_end = quote + 1;
                    if value_end < end && !matches!(bytes[value_end], b' ' | b'\t' | b'|') {
                        return self.fail(
                            value_start..value_end,
                            format!("put a space after the value of `{key}`"),
                        );
                    }
                    (value, value_end)
                } else {
                    let value_end = bytes[value_start..end]
                        .iter()
                        .position(|byte| matches!(byte, b' ' | b'\t' | b'|' | b'"'))
                        .map_or(end, |position| value_start + position);
                    if value_end == value_start {
                        return self.fail(i..value_start, format!("`{key}` has no value"));
                    }
                    if bytes.get(value_end) == Some(&b'"') {
                        return self.fail(
                            value_start..value_end + 1,
                            format!("quote the whole value of `{key}`, or none of it"),
                        );
                    }
                    (source[value_start..value_end].to_owned(), value_end)
                };
                body.options.push(KeyValue {
                    key,
                    key_range: i..key_end,
                    value,
                    value_range: value_start..value_end,
                });
                i = value_end;
            } else {
                let unexpected = source[i..].chars().next().map_or(1, char::len_utf8);
                return self.fail(
                    i..i + unexpected,
                    format!("unexpected `{}`", &source[i..i + unexpected]),
                );
            }
        }
    }

    fn modifiers(&mut self, name: &str, written: &[(&str, Range<usize>)]) -> Option<Vec<Modifier>> {
        let mut modifiers = Vec::with_capacity(written.len());
        for (modifier, range) in written {
            if name == "cursor" {
                return self.fail(range.clone(), "`{cursor}` takes no modifiers");
            }
            let Some(modifier) = Modifier::from_name(modifier) else {
                let known: Vec<&str> = Modifier::ALL.iter().map(|known| known.name()).collect();
                return self.fail(
                    range.clone(),
                    format!(
                        "unknown modifier `{modifier}`; use one of {}",
                        known.join(", ")
                    ),
                );
            };
            modifiers.push(modifier);
        }
        Some(modifiers)
    }

    /// Checks the options of placeholder `name` and builds what it inserts.
    fn kind(
        &mut self,
        name: &str,
        options: Vec<KeyValue<'a>>,
        range: Range<usize>,
    ) -> Option<Kind> {
        let allowed: &[&str] = match name {
            "clipboard" => &["offset"],
            "date" | "time" | "datetime" | "day" => &["format", "offset"],
            "random" => &["min", "max", "from"],
            "argument" => &["name", "default", "options"],
            "snippet" => &["name"],
            "calculator" => &["expression"],
            _ => &[],
        };
        for (index, option) in options.iter().enumerate() {
            if !allowed.contains(&option.key) {
                let message = if allowed.is_empty() {
                    format!("`{{{name}}}` takes no options")
                } else {
                    format!(
                        "`{{{name}}}` has no `{}` option; use {}",
                        option.key,
                        allowed
                            .iter()
                            .map(|key| format!("`{key}`"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                return self.fail(option.key_range.clone(), message);
            }
            if options[..index]
                .iter()
                .any(|earlier| earlier.key == option.key)
            {
                return self.fail(
                    option.key_range.clone(),
                    format!("`{}` is given twice", option.key),
                );
            }
        }
        let mut options: HashMap<&str, KeyValue<'a>> = options
            .into_iter()
            .map(|option| (option.key, option))
            .collect();
        let kind = match name {
            "clipboard" => {
                let offset = match options.remove("offset") {
                    Some(option) => match option.value.parse() {
                        Ok(offset) => offset,
                        Err(_) => {
                            return self.fail(
                                option.value_range,
                                "`offset` must be a whole number, 0 for the current clipboard",
                            );
                        }
                    },
                    None => 0,
                };
                Kind::Clipboard { offset }
            }
            "selection" => Kind::Selection,
            "uuid" => Kind::Uuid,
            "cursor" => Kind::Cursor,
            "date" => self.date(DateKind::Date, &mut options)?,
            "time" => self.date(DateKind::Time, &mut options)?,
            "datetime" => self.date(DateKind::DateTime, &mut options)?,
            "day" => self.date(DateKind::Day, &mut options)?,
            "random" => Kind::Random(self.random(&mut options, range)?),
            "argument" => Kind::Argument(self.argument(&mut options)?),
            "snippet" => {
                let Some(option) = options.remove("name") else {
                    return self.fail(
                        range,
                        "`{snippet}` needs a `name`, as in {snippet name=sig}",
                    );
                };
                if option.value.is_empty() {
                    return self.fail(option.value_range, "`name` must not be empty");
                }
                Kind::Snippet { name: option.value }
            }
            _ => {
                let Some(option) = options.remove("expression") else {
                    return self.fail(
                        range,
                        "`{calculator}` needs an `expression`, as in {calculator expression=\"2*21\"}",
                    );
                };
                Kind::Calculator {
                    expression: self.expression(option)?,
                }
            }
        };
        Some(kind)
    }

    fn date(&mut self, kind: DateKind, options: &mut HashMap<&str, KeyValue<'a>>) -> Option<Kind> {
        let fields = match options.remove("format") {
            Some(option) => {
                let pattern = kind.style_pattern(&option.value).unwrap_or(&option.value);
                match date::compile(pattern) {
                    Ok(fields) => fields,
                    Err(message) => return self.fail(option.value_range, message),
                }
            }
            None => date::compile(kind.default_pattern()).expect("default patterns compile"),
        };
        let offset = match options.remove("offset") {
            Some(option) => match DateOffset::parse(&option.value) {
                Ok(offset) => offset,
                Err(message) => return self.fail(option.value_range, message),
            },
            None => DateOffset::default(),
        };
        Some(Kind::Date { fields, offset })
    }

    fn random(
        &mut self,
        options: &mut HashMap<&str, KeyValue<'a>>,
        range: Range<usize>,
    ) -> Option<Random> {
        if let Some(from) = options.remove("from") {
            if options.contains_key("min") || options.contains_key("max") {
                return self.fail(range, "use either `from` or `min` and `max`, not both");
            }
            let choices = self.list(&from)?;
            return Some(Random::Choice(choices));
        }
        let mut bound = |key: &str, default: i64| match options.remove(key) {
            None => Ok(default),
            Some(option) => option.value.parse().map_err(|_| {
                (
                    option.value_range,
                    format!("`{key}` must be a whole number"),
                )
            }),
        };
        let bounds = bound("min", RANDOM_DEFAULT.0).and_then(|min| {
            let max = bound("max", RANDOM_DEFAULT.1)?;
            Ok((min, max))
        });
        match bounds {
            Ok((min, max)) if min <= max => Some(Random::Range { min, max }),
            Ok((min, max)) => self.fail(
                range,
                format!(
                    "`min` ({min}) is larger than `max` ({max}); without them, {{random}} picks \
                     from {} to {}",
                    RANDOM_DEFAULT.0, RANDOM_DEFAULT.1
                ),
            ),
            Err((range, message)) => self.fail(range, message),
        }
    }

    fn argument(&mut self, options: &mut HashMap<&str, KeyValue<'a>>) -> Option<ArgumentDecl> {
        let name = match options.remove("name") {
            Some(option) if option.value.is_empty() => {
                return self.fail(option.value_range, "`name` must not be empty");
            }
            Some(option) => Some(option.value),
            None => None,
        };
        let options_list = match options.remove("options") {
            Some(option) => self.list(&option)?,
            None => Vec::new(),
        };
        let default = match options.remove("default") {
            Some(option) if !options_list.is_empty() && !options_list.contains(&option.value) => {
                return self.fail(option.value_range, "`default` must be one of the `options`");
            }
            Some(option) => Some(option.value),
            None => None,
        };
        Some(ArgumentDecl {
            name,
            default,
            options: options_list,
        })
    }

    /// Splits a comma-separated value, trimming each entry.
    fn list(&mut self, option: &KeyValue<'a>) -> Option<Vec<String>> {
        let entries: Vec<String> = option
            .value
            .split(',')
            .map(|entry| entry.trim().to_owned())
            .collect();
        if entries.iter().any(String::is_empty) {
            return self.fail(
                option.value_range.clone(),
                format!(
                    "`{}` has an empty entry; separate entries with commas",
                    option.key
                ),
            );
        }
        Some(entries)
    }

    /// Parses an `expression` value as a template of its own.
    fn expression(&mut self, option: KeyValue<'a>) -> Option<Vec<Segment>> {
        let mut inner = Parser {
            source: &option.value,
            diagnostics: Vec::new(),
            nested_in: Some(self.map(option.value_range.clone())),
        };
        let segments = inner.segments();
        let failed = inner
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error);
        self.diagnostics.append(&mut inner.diagnostics);
        let has_cursor = segments.iter().any(|segment| {
            matches!(
                segment,
                Segment::Placeholder(Placeholder {
                    kind: Kind::Cursor,
                    ..
                })
            )
        });
        if has_cursor {
            return self.fail(
                option.value_range,
                "`{cursor}` cannot be part of an `expression`",
            );
        }
        if failed { None } else { Some(segments) }
    }

    fn map(&self, range: Range<usize>) -> Range<usize> {
        self.nested_in.clone().unwrap_or(range)
    }

    fn error(&mut self, range: Range<usize>, message: impl Into<String>) {
        let range = self.map(range);
        self.diagnostics.push(Diagnostic::error(range, message));
    }

    fn fail<T>(&mut self, range: Range<usize>, message: impl Into<String>) -> Option<T> {
        self.error(range, message);
        None
    }
}

/// Escapes `text` so that it parses as plain text and renders unchanged: a backslash goes
/// before every `{` that starts a known placeholder, and backslashes already in front of such
/// a brace are doubled.
pub(crate) fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    let mut copied = 0;
    let mut search = 0;
    while let Some(found) = text[search..].find('{') {
        let open = search + found;
        search = open + 1;
        if known_name_end(text, open).is_none() {
            continue;
        }
        let backslashes = text[copied..open]
            .bytes()
            .rev()
            .take_while(|&byte| byte == b'\\')
            .count();
        escaped.push_str(&text[copied..open]);
        escaped.extend(std::iter::repeat_n('\\', backslashes + 1));
        copied = open;
    }
    escaped.push_str(&text[copied..]);
    escaped
}

/// If a known placeholder starts at the `{` at `open`, where its name ends. The name must
/// follow the brace directly and be followed by `}`, a space, a tab or `|`, so that code such
/// as `{ date }` or `{date: 1}` is never touched.
fn known_name_end(source: &str, open: usize) -> Option<usize> {
    let rest = &source[open + 1..];
    let length = rest.bytes().take_while(u8::is_ascii_lowercase).count();
    NAMES.binary_search(&&rest[..length]).ok()?;
    match rest.as_bytes().get(length) {
        Some(b'}' | b' ' | b'\t' | b'|') => Some(open + 1 + length),
        _ => None,
    }
}

/// The `}` closing a placeholder, skipping quoted values. A line break or another `{` outside
/// quotes comes first in an unclosed placeholder.
fn closing_brace(source: &str, from: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut quoted = false;
    let mut i = from;
    while let Some(&byte) = bytes.get(i) {
        match byte {
            b'\n' | b'\r' => return None,
            b'{' if !quoted => return None,
            b'\\' if quoted => {
                if matches!(bytes.get(i + 1), Some(b'\n' | b'\r')) {
                    return None;
                }
                i += 1;
            }
            b'"' => quoted = !quoted,
            b'}' if !quoted => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Reads a quoted value starting after its opening quote: `\"` is a quote, `\\` a backslash,
/// any other backslash is kept. Returns the value and the index of the closing quote.
fn unquote(source: &str, from: usize) -> Option<(String, usize)> {
    let mut value = String::new();
    let mut chars = source[from..].char_indices();
    while let Some((index, c)) = chars.next() {
        match c {
            '"' => return Some((value, from + index)),
            '\\' => match chars.next() {
                Some((_, escaped @ ('"' | '\\'))) => value.push(escaped),
                Some((_, other)) => {
                    value.push('\\');
                    value.push(other);
                }
                None => return None,
            },
            c => value.push(c),
        }
    }
    None
}

fn skip_blanks(bytes: &[u8], mut i: usize, end: usize) -> usize {
    while i < end && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    i
}

/// End of a key or modifier name: ASCII letters, digits, `-` and `_`.
fn identifier_end(bytes: &[u8], mut i: usize, end: usize) -> usize {
    while i < end && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
        i += 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errors(source: &str) -> Vec<(Range<usize>, String)> {
        parse(source)
            .1
            .into_iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| (d.range, d.message))
            .collect()
    }

    fn single(source: &str) -> Placeholder {
        let (segments, diagnostics) = parse(source);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        match segments.as_slice() {
            [Segment::Placeholder(placeholder)] => placeholder.clone(),
            other => panic!("expected one placeholder, got {other:?}"),
        }
    }

    #[test]
    fn names_are_sorted_for_binary_search() {
        let mut sorted = NAMES;
        sorted.sort_unstable();
        assert_eq!(sorted, NAMES);
    }

    #[test]
    fn plain_placeholder() {
        let placeholder = single("{clipboard}");
        assert_eq!(placeholder.kind, Kind::Clipboard { offset: 0 });
        assert_eq!(placeholder.range, 0..11);
        assert!(placeholder.modifiers.is_empty());
    }

    #[test]
    fn options_quoted_and_bare() {
        let placeholder = single(r#"{argument name=who default="Ada \"the\" Countess \\ \n"}"#);
        assert_eq!(
            placeholder.kind,
            Kind::Argument(ArgumentDecl {
                name: Some("who".into()),
                default: Some(r#"Ada "the" Countess \ \n"#.into()),
                options: Vec::new(),
            })
        );
    }

    #[test]
    fn quoted_values_may_hold_braces_and_pipes() {
        let placeholder = single(r#"{argument default="} | {" | trim}"#);
        let Kind::Argument(decl) = placeholder.kind else {
            panic!("an argument")
        };
        assert_eq!(decl.default.as_deref(), Some("} | {"));
        assert_eq!(placeholder.modifiers, [Modifier::Trim]);
    }

    #[test]
    fn modifiers_with_and_without_spaces() {
        let placeholder = single("{clipboard|trim|uppercase}");
        assert_eq!(placeholder.modifiers, [Modifier::Trim, Modifier::Uppercase]);
        let placeholder = single("{selection  |\tjson-stringify | percent-encode }");
        assert_eq!(
            placeholder.modifiers,
            [Modifier::JsonStringify, Modifier::PercentEncode]
        );
    }

    #[test]
    fn code_and_json_stay_text() {
        for source in [
            "function() { return 1; }",
            r#"{"date": "2024", "uuid": 1}"#,
            "const { date } = props;",
            "{date: 1}",
            "{Date}",
            "{dates}",
            "{uuid4}",
            "{}",
            "{{}}",
            "{\ndate}",
            "{date\n}",
            "}{",
            "{",
            "{unknown name=x}",
        ] {
            let (segments, diagnostics) = parse(source);
            assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
            assert_eq!(segments, [Segment::Text(source.into())], "{source}");
        }
    }

    #[test]
    fn malformed_known_placeholders_are_reported() {
        let cases: [(&str, Range<usize>, &str); 27] = [
            ("{date color=red}", 6..11, "has no `color` option"),
            ("{uuid v=4}", 6..7, "takes no options"),
            ("{date format=x format=y}", 15..21, "given twice"),
            ("{date format=QQ}", 13..15, "`QQ` is not a supported"),
            ("{date offset=+3q}", 13..16, "unknown `offset` unit"),
            ("{clipboard offset=-1}", 18..20, "whole number"),
            ("{clipboard | shout}", 13..18, "unknown modifier `shout`"),
            ("{clipboard |}", 11..12, "expected a modifier name"),
            (
                "{clipboard | trim offset=1}",
                18..26,
                "before the first `|`",
            ),
            ("{cursor | trim}", 10..14, "takes no modifiers"),
            ("{date format}", 6..12, "expected `=`"),
            ("{date format=}", 6..13, "has no value"),
            ("{date format=a\"b\"}", 13..15, "quote the whole value"),
            ("{date format=\"y\"x}", 13..16, "put a space"),
            ("{date !}", 6..7, "unexpected `!`"),
            ("{snippet}", 0..9, "needs a `name`"),
            ("{random min=5 max=1}", 0..20, "larger than `max`"),
            ("{random from=\"a,,b\"}", 13..19, "empty entry"),
            ("{date format=\"y", 0..5, "missing its closing"),
            ("{time\t{date}", 0..5, "missing its closing"),
            ("{argument name=\"\"}", 15..17, "must not be empty"),
            (
                "{argument options=\"a,b\" default=c}",
                32..33,
                "one of the `options`",
            ),
            ("{random from=a min=1}", 0..21, "either `from` or `min`"),
            (
                "{random min=1 max=x}",
                18..19,
                "`max` must be a whole number",
            ),
            ("{calculator}", 0..12, "needs an `expression`"),
            ("{snippet name=\"\"}", 14..16, "must not be empty"),
            ("{selection | Trim}", 13..17, "unknown modifier `Trim`"),
        ];
        for (source, range, message) in cases {
            let found = errors(source);
            assert_eq!(found.len(), 1, "{source}: {found:?}");
            assert_eq!(found[0].0, range, "{source}: {found:?}");
            assert!(found[0].1.contains(message), "{source}: {found:?}");
        }
    }

    #[test]
    fn malformed_placeholders_stay_verbatim_and_are_skipped() {
        let source = "a {date nope=\"{time}\"} b {time}";
        let (segments, diagnostics) = parse(source);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(segments.len(), 2);
        assert_eq!(
            segments[0],
            Segment::Text("a {date nope=\"{time}\"} b ".into())
        );
    }

    #[test]
    fn unterminated_placeholder_keeps_scanning() {
        let (segments, diagnostics) = parse("{date {time}");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].range, 0..5);
        assert_eq!(segments[0], Segment::Text("{date ".into()));
        assert!(matches!(segments[1], Segment::Placeholder(_)));
    }

    #[test]
    fn escapes() {
        let (segments, _) = parse(r"\{date}");
        assert_eq!(segments, [Segment::Text("{date}".into())]);
        let (segments, _) = parse(r"\\{uuid}");
        assert_eq!(segments[0], Segment::Text("\\".into()));
        assert!(matches!(segments[1], Segment::Placeholder(_)));
        let (segments, _) = parse(r"\\\{uuid}");
        assert_eq!(segments, [Segment::Text(r"\{uuid}".into())]);
        // Backslashes elsewhere are untouched.
        let (segments, _) = parse(r"C:\path\{x} \\ \{ \n");
        assert_eq!(segments, [Segment::Text(r"C:\path\{x} \\ \{ \n".into())]);
    }

    #[test]
    fn expression_is_a_template() {
        let placeholder = single(r#"{calculator expression="{argument name=n} * 2"}"#);
        let Kind::Calculator { expression } = placeholder.kind else {
            panic!("a calculator")
        };
        assert_eq!(expression.len(), 2);
        assert_eq!(expression[1], Segment::Text(" * 2".into()));
    }

    #[test]
    fn errors_inside_expression_point_at_the_value() {
        let source = r#"{calculator expression="{date nope=1}"}"#;
        assert_eq!(
            errors(source),
            [(
                23..38,
                "`{date}` has no `nope` option; use `format`, `offset`".into()
            )]
        );
        let source = r#"{calculator expression="1 + {cursor}"}"#;
        assert_eq!(errors(source)[0].0, 23..37);
        let (segments, _) = parse(source);
        assert_eq!(segments, [Segment::Text(source.into())]);
    }

    #[test]
    fn warnings_for_ignored_cursor_and_argument_settings() {
        let (_, diagnostics) = parse("{cursor}{cursor}");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].severity, Severity::Warning);
        assert_eq!(diagnostics[0].range, 8..16);
        let source = "{argument name=a default=x} {argument name=a} {argument name=a default=x}";
        let (_, diagnostics) = parse(source);
        assert!(
            diagnostics.is_empty(),
            "repeating the same settings is fine: {diagnostics:?}"
        );
        for source in [
            "{argument name=a} {argument name=a default=x}",
            "{argument name=a default=x} {argument name=a default=y}",
            "{argument name=a options=x,y} {argument name=a options=y,x}",
        ] {
            let (_, diagnostics) = parse(source);
            assert_eq!(diagnostics.len(), 1, "{source}");
            assert_eq!(diagnostics[0].severity, Severity::Warning);
            assert_eq!(
                diagnostics[0].range.start,
                source.rfind('{').expect("two arguments")
            );
        }
    }
}
