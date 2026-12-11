//! Modifiers: text transformations chained after a placeholder with `|`.

use std::fmt::Write as _;

/// A transformation applied to a placeholder's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Modifier {
    /// `uppercase`: every letter in upper case.
    Uppercase,
    /// `lowercase`: every letter in lower case.
    Lowercase,
    /// `capitalize`: the first letter of each word in upper case, the rest unchanged.
    Capitalize,
    /// `trim`: whitespace removed from both ends.
    Trim,
    /// `percent-encode`: everything but RFC 3986 unreserved characters percent-encoded.
    PercentEncode,
    /// `json-stringify`: escaped for use inside a JSON string literal, without the quotes.
    JsonStringify,
    /// `raw`: no change; in URL mode it turns off the automatic percent-encoding.
    Raw,
}

impl Modifier {
    /// Every modifier, in the order the documentation lists them.
    pub(crate) const ALL: [Self; 7] = [
        Self::Uppercase,
        Self::Lowercase,
        Self::Capitalize,
        Self::Trim,
        Self::PercentEncode,
        Self::JsonStringify,
        Self::Raw,
    ];

    /// The name written after `|`.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Uppercase => "uppercase",
            Self::Lowercase => "lowercase",
            Self::Capitalize => "capitalize",
            Self::Trim => "trim",
            Self::PercentEncode => "percent-encode",
            Self::JsonStringify => "json-stringify",
            Self::Raw => "raw",
        }
    }

    /// The modifier called `name`, if there is one.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|modifier| modifier.name() == name)
    }

    /// Whether URL mode should leave the value alone because this modifier already took care
    /// of encoding, or asked for none.
    pub(crate) const fn handles_url_encoding(self) -> bool {
        matches!(self, Self::PercentEncode | Self::Raw)
    }

    /// Applies the modifier.
    pub(crate) fn apply(self, value: String) -> String {
        match self {
            Self::Uppercase => value.to_uppercase(),
            Self::Lowercase => value.to_lowercase(),
            Self::Capitalize => capitalize(&value),
            Self::Trim => value.trim().to_owned(),
            Self::PercentEncode => percent_encode(&value),
            Self::JsonStringify => json_escape(&value),
            Self::Raw => value,
        }
    }
}

/// Upper-cases the first letter of every whitespace-separated word.
fn capitalize(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut at_word_start = true;
    for c in value.chars() {
        if at_word_start {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        at_word_start = c.is_whitespace();
    }
    out
}

/// Percent-encodes every byte except the RFC 3986 unreserved characters
/// (`A-Z a-z 0-9 - . _ ~`), so the result is safe in any part of a URL.
pub(crate) fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            write!(out, "%{byte:02X}").expect("writing to a String cannot fail");
        }
    }
    out
}

/// Escapes text the way a JSON serializer writes the inside of a string literal.
fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < ' ' => {
                write!(out, "\\u{:04x}", u32::from(c)).expect("writing to a String cannot fail");
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for modifier in Modifier::ALL {
            assert_eq!(Modifier::from_name(modifier.name()), Some(modifier));
        }
        assert_eq!(Modifier::from_name("Uppercase"), None);
        assert_eq!(Modifier::from_name("upper"), None);
    }

    #[test]
    fn case_modifiers_handle_unicode() {
        assert_eq!(Modifier::Uppercase.apply("straße ǆ".into()), "STRASSE Ǆ");
        assert_eq!(Modifier::Lowercase.apply("ÄÖÜ İ".into()), "äöü i̇");
    }

    #[test]
    fn capitalize_touches_only_word_starts() {
        assert_eq!(
            capitalize("hello wORLD  über\tällen"),
            "Hello WORLD  Über\tÄllen"
        );
        assert_eq!(capitalize(""), "");
        assert_eq!(capitalize(" ßa"), " SSa");
    }

    #[test]
    fn trim_removes_unicode_whitespace() {
        assert_eq!(
            Modifier::Trim.apply("\u{a0} \n hi there \t\u{3000}".into()),
            "hi there"
        );
    }

    #[test]
    fn percent_encoding_keeps_only_unreserved() {
        assert_eq!(percent_encode("AZaz09-._~"), "AZaz09-._~");
        assert_eq!(
            percent_encode("a b&c=d/e?f#g+h%"),
            "a%20b%26c%3Dd%2Fe%3Ff%23g%2Bh%25"
        );
        assert_eq!(percent_encode("é😀"), "%C3%A9%F0%9F%98%80");
    }

    #[test]
    fn json_escape_matches_json_string_rules() {
        assert_eq!(json_escape(r#"say "hi" \ bye"#), r#"say \"hi\" \\ bye"#);
        assert_eq!(json_escape("a\nb\rc\td\u{8}e\u{c}f"), r"a\nb\rc\td\be\ff");
        assert_eq!(json_escape("\u{0}\u{1f}\u{7f}é/"), "\\u0000\\u001f\u{7f}é/");
    }

    #[test]
    fn raw_changes_nothing() {
        assert_eq!(Modifier::Raw.apply(" a b ".into()), " a b ");
        assert!(Modifier::Raw.handles_url_encoding());
        assert!(Modifier::PercentEncode.handles_url_encoding());
        assert!(!Modifier::Trim.handles_url_encoding());
    }
}
