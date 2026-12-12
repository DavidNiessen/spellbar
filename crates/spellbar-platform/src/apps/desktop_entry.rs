//! A parser for the main group of freedesktop `.desktop` files.
//!
//! Implements the parts of the Desktop Entry Specification 1.5 that a launcher needs: the
//! `[Desktop Entry]` group, localized keys (`Name[de_DE]`) with the specification's locale
//! matching, string escapes and string lists. Other groups (such as `[Desktop Action ...]`) are
//! skipped. The parser is lenient like common implementations: unknown escapes are kept as
//! written and malformed lines are ignored.

use std::collections::HashMap;

const MAIN_GROUP: &str = "Desktop Entry";

/// The `[Desktop Entry]` group of a desktop file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DesktopEntry {
    /// Raw values by key, then by locale (`""` for the unlocalized value).
    values: HashMap<String, HashMap<String, String>>,
}

/// Why a desktop file was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ParseError {
    /// The file has no `[Desktop Entry]` group.
    MissingMainGroup,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingMainGroup => f.write_str("missing [Desktop Entry] group"),
        }
    }
}

impl DesktopEntry {
    /// Parses the contents of a desktop file.
    pub(crate) fn parse(text: &str) -> Result<Self, ParseError> {
        let mut values: HashMap<String, HashMap<String, String>> = HashMap::new();
        let mut in_main = false;
        let mut seen_main = false;
        for line in text.lines() {
            let line = line.trim_start();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[') {
                let group = rest.trim_end().strip_suffix(']').unwrap_or(rest);
                // Only the first main group counts; a repeated one is invalid and ignored.
                in_main = group == MAIN_GROUP && !seen_main;
                seen_main |= in_main;
                continue;
            }
            if !in_main {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim_end();
            let (key, locale) = match key.split_once('[') {
                Some((key, rest)) => (key, rest.strip_suffix(']').unwrap_or(rest)),
                None => (key, ""),
            };
            if key.is_empty() {
                continue;
            }
            // The first occurrence of a key wins, as in GLib.
            values
                .entry(key.to_owned())
                .or_default()
                .entry(locale.to_owned())
                .or_insert_with(|| value.trim_start().to_owned());
        }
        if seen_main {
            Ok(Self { values })
        } else {
            Err(ParseError::MissingMainGroup)
        }
    }

    /// The raw, unescaped, unlocalized value of `key`.
    pub(crate) fn raw(&self, key: &str) -> Option<&str> {
        self.values.get(key)?.get("").map(String::as_str)
    }

    /// The raw value of `key` best matching `locale`, falling back to the unlocalized value.
    pub(crate) fn raw_localized(&self, key: &str, locale: Option<&Locale>) -> Option<&str> {
        let variants = self.values.get(key)?;
        if let Some(locale) = locale {
            for candidate in locale.candidates() {
                if let Some(value) = variants.get(&candidate) {
                    return Some(value);
                }
            }
        }
        variants.get("").map(String::as_str)
    }

    /// An unescaped string value.
    pub(crate) fn string(&self, key: &str) -> Option<String> {
        self.raw(key).map(unescape)
    }

    /// An unescaped, localized string value.
    pub(crate) fn localized(&self, key: &str, locale: Option<&Locale>) -> Option<String> {
        self.raw_localized(key, locale).map(unescape)
    }

    /// A boolean value. Accepts `true`/`false` and the legacy `1`/`0`.
    pub(crate) fn bool(&self, key: &str) -> Option<bool> {
        match self.raw(key)?.trim() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }

    /// A `;`-separated list of strings.
    pub(crate) fn list(&self, key: &str) -> Vec<String> {
        self.raw(key).map(split_list).unwrap_or_default()
    }

    /// A localized `;`-separated list of strings.
    pub(crate) fn localized_list(&self, key: &str, locale: Option<&Locale>) -> Vec<String> {
        self.raw_localized(key, locale)
            .map(split_list)
            .unwrap_or_default()
    }
}

/// Resolves the string escapes `\s`, `\n`, `\t`, `\r` and `\\`. Unknown escapes are kept.
pub(crate) fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') | None => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}

/// Splits a list value at unescaped `;` and unescapes the items. Empty items are dropped.
pub(crate) fn split_list(raw: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut current = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(';') => current.push(';'),
                Some(other) => {
                    current.push('\\');
                    current.push(other);
                }
                None => current.push('\\'),
            },
            ';' => items.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    items.push(current);
    items
        .into_iter()
        .map(|item| unescape(&item))
        .filter(|item| !item.trim().is_empty())
        .collect()
}

/// A POSIX locale such as `de_DE.UTF-8@euro`, for picking localized values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Locale {
    lang: String,
    country: Option<String>,
    modifier: Option<String>,
}

impl Locale {
    /// Parses `lang_COUNTRY.ENCODING@MODIFIER`. Returns `None` for `C`, `POSIX` and empty values,
    /// which select the unlocalized strings.
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        let (rest, modifier) = match value.split_once('@') {
            Some((rest, modifier)) => (rest, Some(modifier.to_owned())),
            None => (value, None),
        };
        let rest = rest.split_once('.').map_or(rest, |(rest, _encoding)| rest);
        let (lang, country) = match rest.split_once('_') {
            Some((lang, country)) => (lang, Some(country.to_owned())),
            None => (rest, None),
        };
        if lang.is_empty() || lang == "C" || lang == "POSIX" {
            return None;
        }
        Some(Self {
            lang: lang.to_owned(),
            country,
            modifier,
        })
    }

    /// Reads the message locale from `LC_ALL`, `LC_MESSAGES` and `LANG`, in that order.
    pub(crate) fn from_env(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(&get)
            .find(|value| !value.is_empty())
            .and_then(|value| Self::parse(&value))
    }

    /// Keys to try, most specific first, per the specification's matching rules.
    fn candidates(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(4);
        let lang = &self.lang;
        if let (Some(country), Some(modifier)) = (&self.country, &self.modifier) {
            out.push(format!("{lang}_{country}@{modifier}"));
        }
        if let Some(country) = &self.country {
            out.push(format!("{lang}_{country}"));
        }
        if let Some(modifier) = &self.modifier {
            out.push(format!("{lang}@{modifier}"));
        }
        out.push(lang.clone());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIREFOX: &str = "\
# A comment
[Desktop Entry]
Version=1.0
Name=Firefox Web Browser
Name[de]=Firefox-Webbrowser
Name[pt_BR]=Navegador Firefox
Name[sr@latin]=Firefox veb pregledač
Name[sr_RS@latin]=Firefox (RS latin)
Comment=Browse the World Wide Web
Comment[de]=Im Internet surfen
GenericName=Web Browser
Keywords=Internet;WWW;Browser;Web;Explorer
Keywords[de]=Internet;WWW;Browser;
Exec=firefox %u
Terminal=false
Type=Application
Icon=firefox
Categories=GNOME;GTK;Network;WebBrowser;
NoDisplay = true
Actions=new-window;

[Desktop Action new-window]
Name=Open a New Window
Exec=firefox -new-window
";

    fn parse(text: &str) -> DesktopEntry {
        DesktopEntry::parse(text).expect("valid desktop file")
    }

    fn locale(value: &str) -> Locale {
        Locale::parse(value).expect("locale")
    }

    #[test]
    fn reads_main_group_only() {
        let entry = parse(FIREFOX);
        assert_eq!(entry.string("Exec").as_deref(), Some("firefox %u"));
        assert_eq!(entry.string("Type").as_deref(), Some("Application"));
        assert_eq!(entry.raw("Actions"), Some("new-window;"));
    }

    #[test]
    fn trims_whitespace_around_equals() {
        assert_eq!(parse(FIREFOX).bool("NoDisplay"), Some(true));
    }

    #[test]
    fn rejects_files_without_main_group() {
        assert_eq!(
            DesktopEntry::parse("[Other]\nName=x\n"),
            Err(ParseError::MissingMainGroup)
        );
        assert_eq!(DesktopEntry::parse(""), Err(ParseError::MissingMainGroup));
    }

    #[test]
    fn first_occurrence_of_a_key_wins() {
        let entry = parse("[Desktop Entry]\nName=One\nName=Two\n");
        assert_eq!(entry.string("Name").as_deref(), Some("One"));
    }

    #[test]
    fn ignores_malformed_lines_and_crlf() {
        let entry = parse("[Desktop Entry]\r\ngarbage\r\n=novalue\r\nName=Ok\r\n");
        assert_eq!(entry.string("Name").as_deref(), Some("Ok"));
        assert_eq!(entry.raw(""), None);
    }

    #[test]
    fn localized_lookup_follows_the_matching_rules() {
        let entry = parse(FIREFOX);
        let cases = [
            ("de_DE.UTF-8", "Firefox-Webbrowser"),
            ("de", "Firefox-Webbrowser"),
            ("pt_BR.UTF-8", "Navegador Firefox"),
            ("pt_PT", "Firefox Web Browser"),
            ("sr_RS@latin", "Firefox (RS latin)"),
            ("sr_ME@latin", "Firefox veb pregledač"),
            ("fr_FR", "Firefox Web Browser"),
        ];
        for (value, expected) in cases {
            let locale = locale(value);
            assert_eq!(
                entry.localized("Name", Some(&locale)).as_deref(),
                Some(expected),
                "{value}"
            );
        }
        assert_eq!(
            entry.localized("Name", None).as_deref(),
            Some("Firefox Web Browser")
        );
        assert_eq!(
            entry.localized("Icon", Some(&locale("de"))).as_deref(),
            Some("firefox")
        );
    }

    #[test]
    fn localized_lists() {
        let entry = parse(FIREFOX);
        assert_eq!(
            entry.localized_list("Keywords", Some(&locale("de_AT"))),
            ["Internet", "WWW", "Browser"]
        );
        assert_eq!(entry.list("Keywords").len(), 5);
    }

    #[test]
    fn parses_locales() {
        let cases = [
            ("de_DE.UTF-8@euro", Some(("de", Some("DE"), Some("euro")))),
            ("en_US.UTF-8", Some(("en", Some("US"), None))),
            ("sr@latin", Some(("sr", None, Some("latin")))),
            ("fr", Some(("fr", None, None))),
            ("C", None),
            ("C.UTF-8", None),
            ("POSIX", None),
            ("", None),
        ];
        for (value, expected) in cases {
            let parsed = Locale::parse(value);
            let parsed = parsed
                .as_ref()
                .map(|l| (l.lang.as_str(), l.country.as_deref(), l.modifier.as_deref()));
            assert_eq!(parsed, expected, "{value}");
        }
    }

    #[test]
    fn locale_from_env_uses_precedence() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        let from = |pairs| Locale::from_env(env(pairs));
        assert_eq!(from(&[("LANG", "de_DE.UTF-8")]), Some(locale("de_DE")));
        assert_eq!(
            from(&[("LANG", "de_DE"), ("LC_MESSAGES", "fr_FR")]),
            Some(locale("fr_FR"))
        );
        assert_eq!(
            from(&[("LANG", "de_DE"), ("LC_ALL", "")]),
            Some(locale("de_DE"))
        );
        assert_eq!(from(&[("LC_ALL", "C")]), None);
        assert_eq!(from(&[]), None);
    }

    #[test]
    fn unescapes_strings() {
        let cases = [
            (r"plain", "plain"),
            (r"a\sb", "a b"),
            (r"line\nbreak\ttab\rcr", "line\nbreak\ttab\rcr"),
            (r"back\\slash", r"back\slash"),
            (r"unknown\q", r"unknown\q"),
            (r"trailing\", r"trailing\"),
            (r"list\;semicolon", r"list\;semicolon"),
        ];
        for (raw, expected) in cases {
            assert_eq!(unescape(raw), expected, "{raw}");
        }
    }

    #[test]
    fn splits_lists() {
        let cases: [(&str, &[&str]); 6] = [
            ("a;b;c", &["a", "b", "c"]),
            ("a;b;", &["a", "b"]),
            (r"a\;b;c", &["a;b", "c"]),
            (r"a\sb;c\\;d", &["a b", r"c\", "d"]),
            (";;", &[]),
            ("", &[]),
        ];
        for (raw, expected) in cases {
            assert_eq!(split_list(raw), expected, "{raw}");
        }
    }

    #[test]
    fn booleans() {
        let entry = parse("[Desktop Entry]\nA=true\nB=false\nC=1\nD=0\nE=yes\n");
        assert_eq!(entry.bool("A"), Some(true));
        assert_eq!(entry.bool("B"), Some(false));
        assert_eq!(entry.bool("C"), Some(true));
        assert_eq!(entry.bool("D"), Some(false));
        assert_eq!(entry.bool("E"), None);
        assert_eq!(entry.bool("F"), None);
    }
}
