//! Choosing Tesseract's languages: the user's languages that are installed, English when it is,
//! at most a few, since every language slows recognition down.

/// Most languages recognised at once.
const MAX_LANGUAGES: usize = 3;

/// Tesseract's name for an ISO 639-1 language code, for the common ones.
fn tesseract_code(iso: &str) -> Option<&'static str> {
    Some(match iso {
        "en" => "eng",
        "de" => "deu",
        "fr" => "fra",
        "es" => "spa",
        "it" => "ita",
        "pt" => "por",
        "nl" => "nld",
        "sv" => "swe",
        "da" => "dan",
        "nb" | "nn" | "no" => "nor",
        "fi" => "fin",
        "pl" => "pol",
        "cs" => "ces",
        "sk" => "slk",
        "hu" => "hun",
        "ro" => "ron",
        "ru" => "rus",
        "uk" => "ukr",
        "el" => "ell",
        "tr" => "tur",
        "ja" => "jpn",
        "ko" => "kor",
        "zh" => "chi_sim",
        "ar" => "ara",
        "he" => "heb",
        "hi" => "hin",
        _ => return None,
    })
}

/// The languages to pass to `tesseract -l`, joined with `+`, from the output of
/// `tesseract --list-langs` and the user's locale names (`de_DE.UTF-8`, `LANGUAGE` lists
/// such as `de:en`). `None` when no language is installed.
pub(crate) fn choose(list_output: &str, locales: &[&str]) -> Option<String> {
    let installed: Vec<&str> = list_output
        .lines()
        .skip_while(|line| line.starts_with("List of"))
        .map(str::trim)
        .filter(|lang| !lang.is_empty() && !lang.contains(' ') && !matches!(*lang, "osd" | "equ"))
        .collect();
    let mut chosen: Vec<&str> = Vec::new();
    let wanted = locales
        .iter()
        .flat_map(|value| value.split(':'))
        .filter_map(|locale| {
            let iso = locale
                .split(['_', '.', '@', '-'])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            tesseract_code(&iso)
        })
        .chain(["eng"]);
    for lang in wanted {
        if installed.contains(&lang) && !chosen.contains(&lang) && chosen.len() < MAX_LANGUAGES {
            chosen.push(lang);
        }
    }
    if chosen.is_empty() {
        chosen.extend(installed.first());
    }
    (!chosen.is_empty()).then(|| chosen.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str =
        "List of available languages in \"/usr/share/tessdata/\" (4):\neng\ndeu\nosd\nfra\n";

    #[test]
    fn prefers_the_users_languages_then_english() {
        assert_eq!(choose(LIST, &["de_DE.UTF-8"]).as_deref(), Some("deu+eng"));
        assert_eq!(
            choose(LIST, &["fr:de", "C"]).as_deref(),
            Some("fra+deu+eng")
        );
        assert_eq!(choose(LIST, &["C.UTF-8"]).as_deref(), Some("eng"));
        assert_eq!(choose(LIST, &[]).as_deref(), Some("eng"));
    }

    #[test]
    fn falls_back_to_any_installed_language() {
        let list = "List of available languages (2):\nosd\njpn\n";
        assert_eq!(choose(list, &["en_US"]).as_deref(), Some("jpn"));
        assert_eq!(
            choose("List of available languages (1):\nosd\n", &["en"]),
            None
        );
        assert_eq!(choose("", &["en"]), None);
    }
}
