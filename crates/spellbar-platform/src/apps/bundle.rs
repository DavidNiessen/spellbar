//! Reading macOS application bundle metadata: `Info.plist`, `InfoPlist.strings` and
//! `InfoPlist.loctable`.
//!
//! Pure Rust so it is unit-tested on every platform; only the macOS backend uses it.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use plist::{Dictionary, Value};

/// The `Info.plist` keys Spellbar uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct BundleInfo {
    pub identifier: Option<String>,
    pub display_name: Option<String>,
    pub name: Option<String>,
    pub package_type: Option<String>,
    pub background_only: bool,
    /// `LSHasLocalizedDisplayName`: Finder shows the localized `CFBundleDisplayName`.
    pub has_localized_name: bool,
}

impl BundleInfo {
    /// Parses an XML or binary `Info.plist`.
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, String> {
        let value = Value::from_reader(Cursor::new(bytes)).map_err(|err| err.to_string())?;
        let dict = value
            .as_dictionary()
            .ok_or("Info.plist is not a dictionary")?;
        let string = |key: &str| {
            dict.get(key)
                .and_then(Value::as_string)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        // Booleans are sometimes stored as strings or integers.
        let flag = |key: &str| match dict.get(key) {
            Some(Value::Boolean(b)) => *b,
            Some(Value::String(s)) => matches!(s.trim(), "1" | "YES" | "yes" | "true"),
            Some(Value::Integer(i)) => i.as_signed().is_some_and(|i| i != 0),
            _ => false,
        };
        Ok(Self {
            identifier: string("CFBundleIdentifier"),
            display_name: string("CFBundleDisplayName"),
            name: string("CFBundleName"),
            package_type: string("CFBundlePackageType"),
            background_only: flag("LSBackgroundOnly"),
            has_localized_name: flag("LSHasLocalizedDisplayName"),
        })
    }

    /// Whether the bundle is an application a user would start: not background-only, and of
    /// package type `APPL` if a type is declared. Menu bar apps (`LSUIElement`) are included.
    pub(crate) fn is_launchable(&self) -> bool {
        !self.background_only && self.package_type.as_deref().is_none_or(|t| t == "APPL")
    }
}

/// Localized `Info.plist` values, keyed by `Info.plist` key.
pub(crate) type Strings = HashMap<String, String>;

/// Parses an `InfoPlist.strings` file: a binary or XML plist, or the classic text format
/// (`"key" = "value";`) in UTF-8 or UTF-16.
pub(crate) fn parse_strings(bytes: &[u8]) -> Option<Strings> {
    if bytes.starts_with(b"bplist") {
        return Value::from_reader(Cursor::new(bytes))
            .ok()
            .as_ref()
            .and_then(to_strings);
    }
    let text = decode_text(bytes)?;
    let trimmed = text.trim_start();
    let value = if trimmed.starts_with("<?xml") || trimmed.starts_with("<plist") {
        Value::from_reader_xml(trimmed.as_bytes()).ok()?
    } else if trimmed.starts_with('{') {
        Value::from_reader_ascii(trimmed.as_bytes()).ok()?
    } else {
        // A strings file is a dictionary without the braces.
        Value::from_reader_ascii(format!("{{{trimmed}\n}}").as_bytes()).ok()?
    };
    to_strings(&value)
}

/// Picks the best language from an `InfoPlist.loctable` (a plist of language → strings).
pub(crate) fn parse_loctable(bytes: &[u8], languages: &[String]) -> Option<Strings> {
    let value = Value::from_reader(Cursor::new(bytes)).ok()?;
    let table = value.as_dictionary()?;
    language_candidates(languages)
        .iter()
        .find_map(|lang| table.get(lang))
        .and_then(to_strings)
}

fn to_strings(value: &Value) -> Option<Strings> {
    let dict: &Dictionary = value.as_dictionary()?;
    Some(
        dict.iter()
            .filter_map(|(key, value)| Some((key.clone(), value.as_string()?.to_owned())))
            .collect(),
    )
}

fn decode_text(bytes: &[u8]) -> Option<String> {
    let utf16 = |bytes: &[u8], from: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| from([pair[0], pair[1]]))
            .collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        // UTF-16 without a byte order mark: ASCII text has zero high bytes.
        [first, 0, ..] if *first != 0 => utf16(bytes, u16::from_le_bytes),
        [0, second, ..] if *second != 0 => utf16(bytes, u16::from_be_bytes),
        _ => String::from_utf8(bytes.to_vec()).ok(),
    }
}

/// Expands preferred languages (`de-DE`, `zh-Hans-CN`) into the folder and table keys to try,
/// most specific first: `de-DE`, `de_DE`, `de`, then legacy names such as `German`.
pub(crate) fn language_candidates(languages: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |value: String| {
        if !value.is_empty() && !out.contains(&value) {
            out.push(value);
        }
    };
    for language in languages {
        let parts: Vec<&str> = language
            .split(['-', '_'])
            .filter(|p| !p.is_empty())
            .collect();
        for end in (1..=parts.len()).rev() {
            push(parts[..end].join("-"));
            push(parts[..end].join("_"));
        }
        if let Some(legacy) = parts.first().and_then(|code| legacy_language_name(code)) {
            push(legacy.to_owned());
        }
    }
    out
}

fn legacy_language_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "en" => "English",
        "de" => "German",
        "fr" => "French",
        "es" => "Spanish",
        "it" => "Italian",
        "ja" => "Japanese",
        "nl" => "Dutch",
        _ => return None,
    })
}

/// Chooses the display name and alternate names of a bundle.
///
/// The name is the localized display name when the bundle has one for the user's language
/// (as Finder shows it), otherwise the bundle's file name without `.app`, which is what users
/// see and type. `CFBundleDisplayName` and `CFBundleName` become keywords.
pub(crate) fn names(
    bundle: &Path,
    info: &BundleInfo,
    localized: Option<&Strings>,
) -> (String, Vec<String>) {
    let stem = bundle
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_owned();
    let localized_name = localized.and_then(|strings| {
        ["CFBundleDisplayName", "CFBundleName"]
            .iter()
            .filter_map(|key| strings.get(*key))
            .map(|value| value.trim())
            .find(|value| !value.is_empty())
            .map(str::to_owned)
    });
    let name = localized_name
        .or_else(|| (!stem.is_empty()).then(|| stem.clone()))
        .or_else(|| info.display_name.clone())
        .or_else(|| info.name.clone())
        .unwrap_or_default();
    let keywords = [Some(stem), info.display_name.clone(), info.name.clone()]
        .into_iter()
        .flatten()
        .filter(|keyword| !keyword.is_empty() && *keyword != name)
        .collect();
    (name, keywords)
}

/// Where localized strings of a bundle live.
pub(crate) fn resources_dir(bundle: &Path) -> PathBuf {
    bundle.join("Contents/Resources")
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML_INFO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key>
    <string>com.example.TextEdit</string>
    <key>CFBundleName</key>
    <string>TextEdit</string>
    <key>CFBundleDisplayName</key>
    <string>Text Edit</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>LSUIElement</key>
    <true/>
</dict>
</plist>"#;

    fn fixture(name: &str) -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/macos")
            .join(name);
        std::fs::read(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
    }

    #[test]
    fn parses_xml_info_plist() {
        let info = BundleInfo::parse(XML_INFO.as_bytes()).expect("parse");
        assert_eq!(info.identifier.as_deref(), Some("com.example.TextEdit"));
        assert_eq!(info.display_name.as_deref(), Some("Text Edit"));
        assert_eq!(info.name.as_deref(), Some("TextEdit"));
        assert!(info.is_launchable(), "LSUIElement apps are listed");
    }

    #[test]
    fn parses_binary_info_plist_fixture() {
        let info = BundleInfo::parse(&fixture("Agent.Info.plist")).expect("parse");
        assert_eq!(info.identifier.as_deref(), Some("com.example.Agent"));
        assert!(info.background_only);
        assert!(!info.is_launchable());
    }

    #[test]
    fn parses_info_plist_fixture() {
        let info = BundleInfo::parse(&fixture("Notes.Info.plist")).expect("parse");
        assert_eq!(info.identifier.as_deref(), Some("com.example.Notes"));
        assert_eq!(info.name.as_deref(), Some("Notes"));
        assert_eq!(info.display_name, None);
        assert!(info.has_localized_name);
        assert!(info.is_launchable());
    }

    #[test]
    fn launchability_rules() {
        let cases = [
            (BundleInfo::default(), true),
            (
                BundleInfo {
                    package_type: Some("APPL".into()),
                    ..BundleInfo::default()
                },
                true,
            ),
            (
                BundleInfo {
                    package_type: Some("BNDL".into()),
                    ..BundleInfo::default()
                },
                false,
            ),
            (
                BundleInfo {
                    background_only: true,
                    ..BundleInfo::default()
                },
                false,
            ),
        ];
        for (info, expected) in cases {
            assert_eq!(info.is_launchable(), expected, "{info:?}");
        }
    }

    #[test]
    fn string_flags_are_understood() {
        let xml = XML_INFO.replace(
            "<key>LSUIElement</key>",
            "<key>LSBackgroundOnly</key><string>YES</string><key>X</key>",
        );
        assert!(
            BundleInfo::parse(xml.as_bytes())
                .expect("parse")
                .background_only
        );
    }

    #[test]
    fn rejects_invalid_plists() {
        assert!(BundleInfo::parse(b"not a plist").is_err());
        assert!(BundleInfo::parse(b"<plist><array/></plist>").is_err());
    }

    #[test]
    fn parses_strings_files_in_all_encodings() {
        let text = "/* Localized versions of Info.plist keys */\n\
                    CFBundleName = \"Notizen\";\n\
                    \"CFBundleDisplayName\" = \"Notizen \\\"Pro\\\"\"; // trailing\n";
        let expected = |strings: Strings| {
            assert_eq!(
                strings.get("CFBundleName").map(String::as_str),
                Some("Notizen")
            );
            assert_eq!(
                strings.get("CFBundleDisplayName").map(String::as_str),
                Some("Notizen \"Pro\"")
            );
        };
        expected(parse_strings(text.as_bytes()).expect("utf-8"));

        let mut le = vec![0xFF, 0xFE];
        le.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        expected(parse_strings(&le).expect("utf-16le"));

        let mut be = vec![0xFE, 0xFF];
        be.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        expected(parse_strings(&be).expect("utf-16be"));

        let no_bom: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        expected(parse_strings(&no_bom).expect("utf-16le without BOM"));

        expected(parse_strings(&fixture("de.InfoPlist.strings")).expect("binary fixture"));
    }

    #[test]
    fn parses_xml_strings() {
        let xml = r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleName</key><string>Rechner</string></dict></plist>"#;
        let strings = parse_strings(xml.as_bytes()).expect("xml");
        assert_eq!(
            strings.get("CFBundleName").map(String::as_str),
            Some("Rechner")
        );
        assert_eq!(parse_strings(b"\"unterminated"), None);
    }

    #[test]
    fn picks_loctable_language() {
        let table = fixture("InfoPlist.loctable");
        let langs = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let name = |l: &[&str]| {
            parse_loctable(&table, &langs(l)).and_then(|s| s.get("CFBundleDisplayName").cloned())
        };
        assert_eq!(
            name(&["de-DE", "en-US"]).as_deref(),
            Some("Systemeinstellungen")
        );
        assert_eq!(name(&["pt-BR"]).as_deref(), Some("Ajustes do Sistema"));
        assert_eq!(name(&["fr-FR", "en"]).as_deref(), Some("System Settings"));
        assert_eq!(name(&["xx"]), None);
    }

    #[test]
    fn language_candidates_go_from_specific_to_generic() {
        let langs = vec!["zh-Hans-CN".to_owned(), "de_DE".to_owned()];
        assert_eq!(
            language_candidates(&langs),
            [
                "zh-Hans-CN",
                "zh_Hans_CN",
                "zh-Hans",
                "zh_Hans",
                "zh",
                "de-DE",
                "de_DE",
                "de",
                "German"
            ]
        );
    }

    #[test]
    fn chooses_names() {
        let info = BundleInfo {
            display_name: Some("Code".into()),
            name: Some("Code".into()),
            ..BundleInfo::default()
        };
        let path = Path::new("/Applications/Visual Studio Code.app");
        assert_eq!(
            names(path, &info, None),
            (
                "Visual Studio Code".into(),
                vec!["Code".into(), "Code".into()]
            )
        );

        let localized: Strings = [(
            "CFBundleDisplayName".to_owned(),
            "Systemeinstellungen".to_owned(),
        )]
        .into();
        let info = BundleInfo {
            display_name: Some("System Settings".into()),
            ..BundleInfo::default()
        };
        let path = Path::new("/System/Applications/System Settings.app");
        assert_eq!(
            names(path, &info, Some(&localized)),
            (
                "Systemeinstellungen".into(),
                vec!["System Settings".into(), "System Settings".into()]
            )
        );
    }
}
