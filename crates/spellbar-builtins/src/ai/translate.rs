//! Translation (AI-9): the languages, the inline `translate <text> to <language>` query, and
//! the model's answer as JSON held to a schema, so that it names the language it read
//! besides the translation.

use serde_json::{Value, json};
use spellbar_ai::ipc::{Message, Role};

/// A language the translator offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    /// Its English name, which the model is told.
    pub name: &'static str,
    /// Its own name for itself.
    pub native: &'static str,
    /// Its ISO 639-1 code.
    pub code: &'static str,
}

const fn language(name: &'static str, native: &'static str, code: &'static str) -> Language {
    Language { name, native, code }
}

/// The languages offered, by English name.
pub const LANGUAGES: &[Language] = &[
    language("Arabic", "العربية", "ar"),
    language("Chinese", "中文", "zh"),
    language("Czech", "Čeština", "cs"),
    language("Danish", "Dansk", "da"),
    language("Dutch", "Nederlands", "nl"),
    language("English", "English", "en"),
    language("Finnish", "Suomi", "fi"),
    language("French", "Français", "fr"),
    language("German", "Deutsch", "de"),
    language("Greek", "Ελληνικά", "el"),
    language("Hebrew", "עברית", "he"),
    language("Hindi", "हिन्दी", "hi"),
    language("Hungarian", "Magyar", "hu"),
    language("Indonesian", "Bahasa Indonesia", "id"),
    language("Italian", "Italiano", "it"),
    language("Japanese", "日本語", "ja"),
    language("Korean", "한국어", "ko"),
    language("Norwegian", "Norsk", "no"),
    language("Polish", "Polski", "pl"),
    language("Portuguese", "Português", "pt"),
    language("Romanian", "Română", "ro"),
    language("Russian", "Русский", "ru"),
    language("Spanish", "Español", "es"),
    language("Swedish", "Svenska", "sv"),
    language("Thai", "ไทย", "th"),
    language("Turkish", "Türkçe", "tr"),
    language("Ukrainian", "Українська", "uk"),
    language("Vietnamese", "Tiếng Việt", "vi"),
];

/// The language named `text`: by English name, its own name or its code, case ignored.
pub fn find(text: &str) -> Option<&'static Language> {
    let text = text.trim();
    LANGUAGES.iter().find(|language| {
        language.name.eq_ignore_ascii_case(text)
            || language.native.to_lowercase() == text.to_lowercase()
            || language.code.eq_ignore_ascii_case(text)
    })
}

/// The system's language, from `LC_ALL`, `LC_MESSAGES` or `LANG` (`de_DE.UTF-8`).
pub fn system_language() -> Option<&'static Language> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty() && value != "C" && value != "POSIX")
        .and_then(|value| {
            let code = value
                .split(['_', '.', '-', '@'])
                .next()
                .unwrap_or_default()
                .to_owned();
            find(&code)
        })
}

/// The language Translate writes: the preference, else the system's, else English.
pub fn preferred(preference: &str) -> &'static Language {
    find(preference)
        .or_else(system_language)
        .or_else(|| find("English"))
        .unwrap_or(&LANGUAGES[0])
}

/// The language a text already in `target` is translated into instead.
pub fn alternate(target: &Language) -> &'static Language {
    let english = find("English").unwrap_or(&LANGUAGES[0]);
    if target.code == "en" {
        // Someone who writes English asks for something else: the system's other language
        // when there is one.
        system_language()
            .filter(|language| language.code != "en")
            .or_else(|| find("Spanish"))
            .unwrap_or(english)
    } else {
        english
    }
}

/// `translate <text> to <language>` (or `into`), with a language this translator knows.
pub fn parse_inline(query: &str) -> Option<(String, &'static Language)> {
    let query = query.trim();
    let rest = query
        .get(..10)
        .filter(|start| start.eq_ignore_ascii_case("translate "))
        .map(|_| &query[10..])?;
    let lower = rest.to_ascii_lowercase();
    for separator in [" into ", " to ", " in "] {
        if let Some(at) = lower.rfind(separator) {
            let language = find(&rest[at + separator.len()..])?;
            let text = rest[..at].trim().trim_matches(['"', '“', '”', '\'']).trim();
            if text.is_empty() {
                return None;
            }
            return Some((text.to_owned(), language));
        }
    }
    None
}

/// What the model must answer: the language it read, then the translation.
pub fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "detected": {
                "type": "string",
                "description": "The English name of the language of the text"
            },
            "translation": { "type": "string" }
        },
        "required": ["detected", "translation"]
    })
}

/// Instructions for translations.
pub const TRANSLATE_SYSTEM: &str = "You are a precise translator. Answer with JSON only: \
    \"detected\" is the English name of the language the text is written in, \"translation\" \
    is the text translated. Translate faithfully and naturally, keep names, numbers, code and \
    formatting (line breaks, lists, Markdown) as they are, and add nothing.";

/// The conversation that translates `text` into `target`, or into `alternate` when it is in
/// `target` already.
pub fn messages(text: &str, target: &Language, alternate: &Language) -> Vec<Message> {
    let instruction = if alternate.code == target.code {
        format!("Translate this text into {}.", target.name)
    } else {
        format!(
            "Translate this text into {}. If it is in {} already, translate it into {} instead.",
            target.name, target.name, alternate.name
        )
    };
    vec![
        Message::new(Role::System, TRANSLATE_SYSTEM),
        Message::new(
            Role::User,
            format!("{instruction}\n\nText:\n\"\"\"\n{text}\n\"\"\""),
        ),
    ]
}

/// The conversation of the translator window: `text` into `target`, from `source` when the
/// user picked it (else the model detects it). The user picked both, so there is no
/// alternate language.
pub fn window_messages(text: &str, source: Option<&Language>, target: &Language) -> Vec<Message> {
    let instruction = match source {
        Some(source) => format!(
            "Translate this text from {} into {}. Answer {} as \"detected\".",
            source.name, target.name, source.name
        ),
        None => format!("Translate this text into {}.", target.name),
    };
    vec![
        Message::new(Role::System, TRANSLATE_SYSTEM),
        Message::new(
            Role::User,
            format!("{instruction}\n\nText:\n\"\"\"\n{text}\n\"\"\""),
        ),
    ]
}

/// What the model answered so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Partial {
    /// The language it read, once its value is complete.
    pub detected: Option<String>,
    /// The translation so far.
    pub translation: String,
}

/// The value of string `key` in JSON that may still be coming, and whether it is complete.
fn string_value(json: &str, key: &str) -> Option<(String, bool)> {
    let at = json.find(&format!("\"{key}\""))?;
    let rest = json[at + key.len() + 2..].trim_start().strip_prefix(':')?;
    let rest = rest.trim_start().strip_prefix('"')?;
    let mut value = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some((value, true)),
            '\\' => match chars.next() {
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some('r') => value.push('\r'),
                Some('b') => value.push('\u{8}'),
                Some('f') => value.push('\u{c}'),
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let parsed = (hex.len() == 4)
                        .then(|| u32::from_str_radix(&hex, 16).ok())
                        .flatten();
                    let Some(code) = parsed else {
                        // Cut off in the middle of an escape.
                        return Some((value, false));
                    };
                    if (0xD800..0xDC00).contains(&code) {
                        // A surrogate pair: the low half follows as `\uXXXX`.
                        let low: String = chars.by_ref().skip(2).take(4).collect();
                        let pair = u32::from_str_radix(&low, 16).ok().and_then(|low| {
                            char::from_u32(0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00))
                        });
                        match pair {
                            Some(c) => value.push(c),
                            None => return Some((value, false)),
                        }
                    } else if let Some(c) = char::from_u32(code) {
                        value.push(c);
                    }
                }
                Some(other) => value.push(other),
                None => return Some((value, false)),
            },
            other => value.push(other),
        }
    }
    Some((value, false))
}

/// Reads the model's JSON answer, complete or not.
pub fn partial(json: &str) -> Partial {
    Partial {
        detected: string_value(json, "detected")
            .filter(|(_, complete)| *complete)
            .map(|(value, _)| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        translation: string_value(json, "translation")
            .map(|(value, _)| value)
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_found_by_any_name() {
        assert_eq!(find("german").map(|l| l.code), Some("de"));
        assert_eq!(find("Deutsch").map(|l| l.code), Some("de"));
        assert_eq!(find("FR").map(|l| l.name), Some("French"));
        assert_eq!(find("español").map(|l| l.name), Some("Spanish"));
        assert!(find("Klingon").is_none());
        assert_eq!(preferred("Japanese").name, "Japanese");
    }

    #[test]
    fn inline_queries_name_the_text_and_the_language() {
        let (text, language) = parse_inline("translate good morning to German").expect("parsed");
        assert_eq!((text.as_str(), language.name), ("good morning", "German"));
        let (text, language) =
            parse_inline("Translate \"go to the shop\" into français").expect("parsed");
        assert_eq!((text.as_str(), language.name), ("go to the shop", "French"));
        assert!(parse_inline("translate to German").is_none());
        assert!(parse_inline("translate this to Klingon").is_none());
        assert!(parse_inline("translator").is_none());
        assert!(parse_inline("translate").is_none());
    }

    #[test]
    fn answers_are_read_while_they_stream() {
        assert_eq!(partial(""), Partial::default());
        assert_eq!(
            partial(r#"{"detected": "Engl"#),
            Partial {
                detected: None,
                translation: String::new()
            }
        );
        let streaming = partial(r#"{"detected":"English","translation":"Guten \"Mor"#);
        assert_eq!(streaming.detected.as_deref(), Some("English"));
        assert_eq!(streaming.translation, "Guten \"Mor");
        let done = partial(r#"{"detected":"German","translation":"Line\nTwo é 😀"}"#);
        assert_eq!(done.translation, "Line\nTwo é 😀");
        assert_eq!(partial(r#"{"translation":"cut \u00"#).translation, "cut ");
    }

    #[test]
    fn the_prompt_asks_for_another_language_when_the_text_is_in_the_target() {
        let german = find("German").expect("German");
        let english = find("English").expect("English");
        let messages = messages("Hallo", german, english);
        assert!(messages[1].content.starts_with(
            "Translate this text into German. If it is in German already, translate it into English instead."
        ));
        assert_eq!(alternate(german).name, "English");
        assert_eq!(schema()["required"], json!(["detected", "translation"]));
    }

    #[test]
    fn the_window_translates_between_the_languages_picked() {
        let german = find("German").expect("German");
        let french = find("French").expect("French");
        let detect = window_messages("Hallo", None, french);
        assert!(
            detect[1]
                .content
                .starts_with("Translate this text into French.\n")
        );
        assert!(!detect[1].content.contains("instead"));
        let picked = window_messages("Hallo", Some(german), french);
        assert!(
            picked[1]
                .content
                .starts_with("Translate this text from German into French.")
        );
        assert!(picked[1].content.ends_with("\"\"\"\nHallo\n\"\"\""));
    }
}
