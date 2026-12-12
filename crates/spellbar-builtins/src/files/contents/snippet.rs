//! Snippets for indexes that give none (the macOS metadata index, Windows Search): the first
//! line of a text file that holds a searched word, read by Spellbar itself. Other files, such as
//! PDFs and office documents, keep no snippet; their preview shows what they are.

use std::fs;
use std::io::Read as _;
use std::path::Path;

use spellbar_platform::content_search::{ContentQuery, Snippet};
use spellbar_platform::files::{FileKind, guess_mime_type};

/// How much of a file is read.
const READ_BYTES: u64 = 256 * 1024;
/// Longest snippet, in characters, before the match is centred.
const SNIPPET_CHARS: usize = 160;
/// Characters kept before the first match when the line is cut.
const CONTEXT_CHARS: usize = 40;

/// The snippet of `path` for `query`, if it is a text file with a matching line.
pub(crate) fn read(path: &Path, query: &ContentQuery) -> Option<Snippet> {
    let is_text = guess_mime_type(path).is_some_and(|mime| mime.starts_with("text/"))
        || FileKind::guess(path, false) == FileKind::Code;
    if !is_text {
        return None;
    }
    let mut buffer = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(READ_BYTES)
        .read_to_end(&mut buffer)
        .ok()?;
    if buffer.contains(&0) {
        return None;
    }
    find(&String::from_utf8_lossy(&buffer), &terms(query))
}

/// The words and phrases of `query`, in lower case.
fn terms(query: &ContentQuery) -> Vec<String> {
    query
        .phrases
        .iter()
        .chain(&query.words)
        .map(|term| term.trim().to_lowercase())
        .filter(|term| !term.is_empty())
        .collect()
}

/// The first line of `text` with one of `terms`, cut around the first match, with every
/// match highlighted.
pub(crate) fn find(text: &str, terms: &[String]) -> Option<Snippet> {
    if terms.is_empty() {
        return None;
    }
    let line = text.lines().find(|line| {
        let lower = line.to_lowercase();
        terms.iter().any(|term| lower.contains(term.as_str()))
    })?;
    let line = cut(line.trim(), terms);
    let mut snippet = Snippet {
        text: line.split_whitespace().collect::<Vec<_>>().join(" "),
        highlights: Vec::new(),
    };
    let lower = snippet.text.to_lowercase();
    // Byte positions carry over only when lower-casing kept every length.
    if lower.len() == snippet.text.len() {
        for term in terms {
            let mut from = 0;
            while let Some(at) = lower[from..].find(term.as_str()) {
                let start = from + at;
                snippet.highlights.push(start..start + term.len());
                from = start + term.len();
            }
        }
        snippet.highlights.sort_by_key(|range| range.start);
        snippet
            .highlights
            .dedup_by(|later, earlier| later.start < earlier.end);
    }
    Some(snippet)
}

/// `line`, or the part around its first match with "…" where it was cut.
fn cut(line: &str, terms: &[String]) -> String {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= SNIPPET_CHARS {
        return line.to_owned();
    }
    let lower = line.to_lowercase();
    let first = terms
        .iter()
        .filter_map(|term| lower.find(term.as_str()))
        .min()
        .unwrap_or(0);
    // A character position near the match; lower-casing may shift bytes a little.
    let at = line
        .char_indices()
        .take_while(|(byte, _)| *byte < first)
        .count();
    let start = at.saturating_sub(CONTEXT_CHARS);
    let end = (start + SNIPPET_CHARS).min(chars.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&chars[start..end]);
    if end < chars.len() {
        out.push('…');
    }
    out
}
