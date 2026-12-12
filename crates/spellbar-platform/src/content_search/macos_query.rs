//! The query string of the macOS metadata index (`MDQueryCreate`), built from a
//! [`ContentQuery`].
//!
//! A word matches the start of a word of the text or anywhere in the display name; a phrase
//! matches the text word for word. Comparisons ignore case (`c`) and diacritics (`d`), and
//! `w` compares words. Terms are cleaned of quotes, wildcards and backslashes before they get
//! here, so no value can end its string early.

use super::ContentQuery;

/// The text attribute the importers fill.
pub(crate) const TEXT_CONTENT: &str = "kMDItemTextContent";
/// The name shown for a file.
pub(crate) const DISPLAY_NAME: &str = "kMDItemDisplayName";

/// The query string, or `None` when there is nothing to look for.
pub(crate) fn query_string(query: &ContentQuery) -> Option<String> {
    let mut parts: Vec<String> = query
        .terms()
        .map(|term| {
            if term.phrase {
                format!("{TEXT_CONTENT} == \"{}\"cdw", term.text)
            } else {
                format!(
                    "({TEXT_CONTENT} == \"{text}*\"cdw || {DISPLAY_NAME} == \"*{text}*\"cd)",
                    text = term.text
                )
            }
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    let extensions = query.clean_extensions();
    if !extensions.is_empty() {
        let names: Vec<String> = extensions
            .iter()
            .map(|ext| format!("kMDItemFSName == \"*.{ext}\"c"))
            .collect();
        parts.push(format!("({})", names.join(" || ")));
    }
    parts.push("kMDItemContentType != \"public.folder\"".to_owned());
    Some(parts.join(" && "))
}
