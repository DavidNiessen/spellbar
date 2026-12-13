//! Text with `{{placeholders}}`: the values of earlier steps, the trigger and the arguments.
//!
//! ```text
//! Summary of {{trigger.path}}: {{steps.summary | trim}}
//! https://example.com/search?q={{arguments.query | url}}
//! echo {{output | shell}}
//! ```
//!
//! A placeholder is a variable name, optionally followed by filters separated by `|`. Names
//! are dotted paths ([`crate::engine`] lists them). Filters: `trim`, `upper`, `lower`,
//! `first-line`, `last-line`, `json` (a JSON string, quotes included), `url`
//! (percent-encoded), `shell` (quoted for a POSIX shell), `default:"text"` (when empty) and
//! `truncate:N` (characters). `\{{` writes two braces.

use std::fmt::Write as _;

/// A parsed template.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Template {
    parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Value { name: String, filters: Vec<Filter> },
}

/// A filter applied to a value.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Filter {
    Trim,
    Upper,
    Lower,
    FirstLine,
    LastLine,
    Json,
    Url,
    Shell,
    Default(String),
    Truncate(usize),
}

/// A mistake in a template.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TemplateError(pub String);

impl Template {
    /// Parses `text`.
    ///
    /// # Errors
    ///
    /// An unclosed placeholder, an empty one or an unknown filter.
    pub fn parse(text: &str) -> Result<Self, TemplateError> {
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut rest = text;
        while let Some(start) = rest.find("{{") {
            if rest[..start].ends_with('\\') {
                literal.push_str(&rest[..start - 1]);
                literal.push_str("{{");
                rest = &rest[start + 2..];
                continue;
            }
            literal.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let end = after
                .find("}}")
                .ok_or_else(|| TemplateError("A “{{” has no “}}” after it".into()))?;
            let inner = &after[..end];
            if !literal.is_empty() {
                parts.push(Part::Text(std::mem::take(&mut literal)));
            }
            parts.push(placeholder(inner)?);
            rest = &after[end + 2..];
        }
        literal.push_str(rest);
        if !literal.is_empty() {
            parts.push(Part::Text(literal));
        }
        Ok(Self { parts })
    }

    /// The variable names it uses, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().filter_map(|part| match part {
            Part::Value { name, .. } => Some(name.as_str()),
            Part::Text(_) => None,
        })
    }

    /// Whether it is empty.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Fills the placeholders in; unknown names are empty.
    pub fn render(&self, lookup: &dyn Fn(&str) -> Option<String>) -> String {
        let mut out = String::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => out.push_str(text),
                Part::Value { name, filters } => {
                    let mut value = lookup(name).unwrap_or_default();
                    for filter in filters {
                        value = filter.apply(value);
                    }
                    out.push_str(&value);
                }
            }
        }
        out
    }
}

fn placeholder(inner: &str) -> Result<Part, TemplateError> {
    let mut pieces = split_filters(inner).into_iter();
    let name = pieces.next().unwrap_or_default().trim().to_owned();
    if name.is_empty() {
        return Err(TemplateError("A placeholder “{{}}” has no name".into()));
    }
    if !name
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(TemplateError(format!("“{name}” is not a variable name")));
    }
    let filters = pieces
        .map(|piece| filter(piece.trim()))
        .collect::<Result<_, _>>()?;
    Ok(Part::Value { name, filters })
}

/// Splits at `|` outside quotes.
fn split_filters(text: &str) -> Vec<String> {
    let mut pieces = vec![String::new()];
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '|' if !quoted => pieces.push(String::new()),
            c => {
                if c == '"' {
                    quoted = !quoted;
                }
                if let Some(piece) = pieces.last_mut() {
                    piece.push(c);
                }
            }
        }
    }
    pieces
}

fn filter(text: &str) -> Result<Filter, TemplateError> {
    let (name, argument) = match text.split_once(':') {
        Some((name, argument)) => (name.trim(), Some(argument.trim())),
        None => (text, None),
    };
    let unquote = |argument: &str| {
        argument
            .strip_prefix('"')
            .and_then(|a| a.strip_suffix('"'))
            .unwrap_or(argument)
            .to_owned()
    };
    Ok(match (name, argument) {
        ("trim", None) => Filter::Trim,
        ("upper", None) => Filter::Upper,
        ("lower", None) => Filter::Lower,
        ("first-line", None) => Filter::FirstLine,
        ("last-line", None) => Filter::LastLine,
        ("json", None) => Filter::Json,
        ("url", None) => Filter::Url,
        ("shell", None) => Filter::Shell,
        ("default", Some(argument)) => Filter::Default(unquote(argument)),
        ("truncate", Some(argument)) => Filter::Truncate(
            unquote(argument)
                .parse()
                .map_err(|_| TemplateError(format!("truncate takes a number, not “{argument}”")))?,
        ),
        _ => return Err(TemplateError(format!("Unknown filter “{text}”"))),
    })
}

impl Filter {
    fn apply(&self, value: String) -> String {
        match self {
            Self::Trim => value.trim().to_owned(),
            Self::Upper => value.to_uppercase(),
            Self::Lower => value.to_lowercase(),
            Self::FirstLine => value.lines().next().unwrap_or_default().to_owned(),
            Self::LastLine => value.lines().last().unwrap_or_default().to_owned(),
            Self::Json => serde_json::Value::String(value).to_string(),
            Self::Url => percent_encode(&value),
            Self::Shell => shell_quote(&value),
            Self::Default(fallback) => {
                if value.trim().is_empty() {
                    fallback.clone()
                } else {
                    value
                }
            }
            Self::Truncate(count) => {
                if value.chars().count() > *count {
                    let mut short: String = value.chars().take(*count).collect();
                    short.push('…');
                    short
                } else {
                    value
                }
            }
        }
    }
}

/// Encodes everything but unreserved URL characters.
pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Quotes `text` as one word for a POSIX shell.
pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(template: &str, pairs: &[(&str, &str)]) -> String {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        Template::parse(template).expect("parsed").render(&|name| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        })
    }

    #[test]
    fn fills_values_and_applies_filters() {
        assert_eq!(render("Hi {{name}}!", &[("name", "Ada")]), "Hi Ada!");
        assert_eq!(
            render("{{ text | trim | upper }}", &[("text", "  hi  ")]),
            "HI"
        );
        assert_eq!(render("{{missing | default:\"none\"}}", &[]), "none");
        assert_eq!(render("q={{q | url}}", &[("q", "a b&c")]), "q=a%20b%26c");
        assert_eq!(
            render("echo {{v | shell}}", &[("v", "it's")]),
            "echo 'it'\\''s'"
        );
        assert_eq!(render("{{v | json}}", &[("v", "a\"b\n")]), "\"a\\\"b\\n\"");
        assert_eq!(render("{{v | truncate:3}}", &[("v", "abcdef")]), "abc…");
        assert_eq!(render("{{v | first-line}}", &[("v", "a\nb")]), "a");
        assert_eq!(render("\\{{literal}}", &[]), "{{literal}}");
        assert_eq!(render("{{steps.a-b}}", &[("steps.a-b", "x")]), "x");
    }

    #[test]
    fn reports_mistakes() {
        assert!(Template::parse("{{open").is_err());
        assert!(Template::parse("{{}}").is_err());
        assert!(Template::parse("{{a | shout}}").is_err());
        assert!(Template::parse("{{a b}}").is_err());
        assert!(Template::parse("{{a | truncate:x}}").is_err());
        let names: Vec<_> = Template::parse("{{a}} {{b | trim}}")
            .expect("parsed")
            .names()
            .map(ToOwned::to_owned)
            .collect();
        assert_eq!(names, ["a", "b"]);
    }
}
