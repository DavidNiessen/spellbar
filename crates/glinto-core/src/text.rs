//! Text preparation for matching: Unicode normalisation, folding, word starts, and the
//! mapping from matcher indices to highlight ranges.
//!
//! Everything here runs once per item when a provider's snapshot is indexed, or once per
//! query, never per (item, query) pair.

use std::borrow::Cow;
use std::ops::Range;

use nucleo_matcher::Utf32String;
use nucleo_matcher::chars;
use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfc_quick};
use unicode_segmentation::UnicodeSegmentation;

/// Returns `text` in Unicode normalisation form C, borrowing when it already is.
pub(crate) fn nfc(text: &str) -> Cow<'_, str> {
    if text.is_ascii() || is_nfc_quick(text.chars()) == IsNormalized::Yes {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.nfc().collect())
    }
}

/// Folds one character for case- and accent-insensitive comparison, the same way the
/// matcher does with case ignored and normalisation on.
fn fold_char(c: char) -> char {
    chars::normalize(chars::to_lower_case(c))
}

/// The first character of every grapheme, which is what the matcher sees (it cannot match a
/// grapheme as a unit), together with the char offset where each grapheme starts.
struct Graphemes {
    firsts: Vec<char>,
    /// Char offset of each grapheme, plus the total char count at the end. `None` when every
    /// grapheme is one char, so indices are char offsets already.
    starts: Option<Vec<u32>>,
}

fn graphemes(text: &str) -> Graphemes {
    if text.is_ascii() {
        return Graphemes {
            firsts: text.chars().collect(),
            starts: None,
        };
    }
    let mut firsts = Vec::with_capacity(text.len());
    let mut starts = Vec::with_capacity(text.len() + 1);
    let mut offset = 0u32;
    let mut multi = false;
    for grapheme in text.graphemes(true) {
        let mut it = grapheme.chars();
        let Some(first) = it.next() else { continue };
        firsts.push(first);
        starts.push(offset);
        let rest = u32::try_from(it.count()).unwrap_or(u32::MAX);
        multi |= rest > 0;
        offset = offset.saturating_add(1).saturating_add(rest);
    }
    starts.push(offset);
    Graphemes {
        firsts,
        starts: multi.then_some(starts),
    }
}

/// An item's title, prepared for matching and highlighting.
#[derive(Debug)]
pub(crate) struct PreparedTitle {
    /// What the matcher matches against.
    pub text: Utf32String,
    /// Folded, for exact and prefix comparison with [`PreparedQuery::fold`].
    pub fold: Box<str>,
    /// Number of graphemes.
    pub len: u32,
    /// Folded first letters of the words, for acronym matching ("vsc").
    pub initials: Box<str>,
    /// Grapheme index of each initial.
    pub initial_positions: Box<[u32]>,
    /// [`char_mask`] of `fold`.
    pub mask: u64,
    /// Grapheme start offsets in chars, when graphemes and chars differ.
    pub grapheme_starts: Option<Box<[u32]>>,
    /// The NFC form of the title, when it differs from the provider's title. Highlight
    /// ranges refer to this form, so results carry it as their title.
    pub nfc: Option<Box<str>>,
}

impl PreparedTitle {
    pub(crate) fn new(title: &str) -> Self {
        let normalized = nfc(title);
        let g = graphemes(&normalized);
        let fold: String = g.firsts.iter().map(|&c| fold_char(c)).collect();
        let (initials, initial_positions) = word_starts(&g.firsts);
        let text = if normalized.is_ascii() {
            Utf32String::from(&*normalized)
        } else {
            Utf32String::Unicode(g.firsts.clone().into_boxed_slice())
        };
        Self {
            text,
            mask: char_mask(&fold),
            fold: fold.into_boxed_str(),
            len: u32::try_from(g.firsts.len()).unwrap_or(u32::MAX),
            initials: initials.into_boxed_str(),
            initial_positions: initial_positions.into_boxed_slice(),
            grapheme_starts: g.starts.map(Vec::into_boxed_slice),
            nfc: match normalized {
                Cow::Owned(s) => Some(s.into_boxed_str()),
                Cow::Borrowed(_) => None,
            },
        }
    }

    /// Converts sorted, deduplicated grapheme indices into merged char ranges.
    pub(crate) fn ranges(&self, indices: &[u32]) -> Vec<Range<u32>> {
        let mut ranges: Vec<Range<u32>> = Vec::with_capacity(indices.len());
        for &i in indices {
            let (start, end) = match &self.grapheme_starts {
                Some(starts) => match (starts.get(i as usize), starts.get(i as usize + 1)) {
                    (Some(&s), Some(&e)) => (s, e),
                    _ => continue,
                },
                None => (i, i + 1),
            };
            match ranges.last_mut() {
                Some(last) if last.end == start => last.end = end,
                _ => ranges.push(start..end),
            }
        }
        ranges
    }
}

/// Finds word starts: the first character, letters or digits after a non-alphanumeric
/// character, and upper-case letters after lower-case ones ("camelCase").
fn word_starts(chars: &[char]) -> (String, Vec<u32>) {
    let mut initials = String::new();
    let mut positions = Vec::new();
    let mut prev: Option<char> = None;
    for (i, &c) in chars.iter().enumerate() {
        let start = c.is_alphanumeric()
            && match prev {
                None => true,
                Some(p) => !p.is_alphanumeric() || (p.is_lowercase() && c.is_uppercase()),
            };
        if start {
            initials.push(fold_char(c));
            positions.push(u32::try_from(i).unwrap_or(u32::MAX));
        }
        prev = Some(c);
    }
    (initials, positions)
}

/// Folds a whole string (graphemes' first chars), for keywords and aliases.
pub(crate) fn fold(text: &str) -> String {
    let normalized = nfc(text);
    if normalized.is_ascii() {
        return normalized.to_ascii_lowercase();
    }
    normalized
        .graphemes(true)
        .filter_map(|g| g.chars().next())
        .map(fold_char)
        .collect()
}

/// A set of the ASCII letters and digits in folded text: a cheap necessary condition for a
/// fuzzy match, since every query character must appear in the text. Other characters are
/// not tracked, so they never rule a match out.
pub(crate) fn char_mask(folded: &str) -> u64 {
    folded.bytes().fold(0, |mask, b| match b {
        b'a'..=b'z' => mask | 1 << (b - b'a'),
        b'0'..=b'9' => mask | 1 << (26 + b - b'0'),
        _ => mask,
    })
}

/// The query, prepared once per search.
#[derive(Debug)]
pub(crate) struct PreparedQuery {
    /// NFC, trimmed, inner whitespace collapsed to single spaces.
    pub text: String,
    /// `text` folded, for exact and prefix comparisons.
    pub fold: String,
    /// `fold` without spaces, for acronyms.
    pub compact: String,
    /// Number of graphemes in `fold`.
    pub len: u32,
    /// [`char_mask`] of `fold`.
    pub mask: u64,
}

impl PreparedQuery {
    pub(crate) fn new(query: &str) -> Self {
        let normalized = nfc(query);
        let mut text = String::with_capacity(normalized.len());
        for word in normalized.split_whitespace() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(word);
        }
        let fold = fold(&text);
        let compact: String = fold.chars().filter(|c| *c != ' ').collect();
        let len = u32::try_from(fold.chars().count()).unwrap_or(u32::MAX);
        Self {
            mask: char_mask(&fold),
            text,
            fold,
            compact,
            len,
        }
    }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    #[test]
    fn word_starts_cover_spaces_punctuation_and_camel_case() {
        let cases = [
            ("Visual Studio Code", "vsc"),
            ("text-editor", "te"),
            ("PhotoEditor Pro", "pep"),
            ("my_app.v2", "mav"),
            ("  Leading", "l"),
            ("ÉCOLE Normale", "en"),
            ("日本語 入力", "日入"),
        ];
        for (title, initials) in cases {
            let chars: Vec<char> = title.chars().collect();
            assert_eq!(word_starts(&chars).0, initials, "{title}");
        }
    }

    #[test]
    fn nfc_borrows_normalized_text() {
        assert!(matches!(nfc("Café"), Cow::Borrowed(_)));
        let decomposed = "Cafe\u{301}";
        assert_eq!(nfc(decomposed), "Café");
    }

    #[test]
    fn titles_are_normalized_and_folded() {
        let title = PreparedTitle::new("Cafe\u{301} Crème");
        assert_eq!(title.nfc.as_deref(), Some("Café Crème"));
        assert_eq!(&*title.fold, "cafe creme");
        assert_eq!(title.len, 10);
        assert!(title.grapheme_starts.is_none());
    }

    #[test]
    fn ranges_merge_and_map_graphemes_to_chars() {
        let ascii = PreparedTitle::new("Terminal");
        assert_eq!(ascii.ranges(&[0, 1, 2, 5]), [0..3, 5..6]);

        // "👍🏽" is one grapheme of two chars; "x" follows at char 2.
        let emoji = PreparedTitle::new("👍🏽x");
        assert_eq!(emoji.len, 2);
        assert_eq!(emoji.ranges(&[1]), [2..3]);
        assert_eq!(emoji.ranges(&[0, 1]), [0..3]);
    }

    #[test]
    fn queries_are_trimmed_and_collapsed() {
        let q = PreparedQuery::new("  Visual   CODE ");
        assert_eq!(q.text, "Visual CODE");
        assert_eq!(q.fold, "visual code");
        assert_eq!(q.compact, "visualcode");
        assert_eq!(q.len, 11);
        assert_eq!(fold("ÉCOLE"), "ecole");
        assert_eq!(q.mask, char_mask("visualcode"));
    }

    #[test]
    fn char_masks() {
        assert_eq!(char_mask("ab9"), 0b1 | 0b10 | 1 << 35);
        assert_eq!(char_mask("日本 -"), 0);
        let title = char_mask("terminal");
        assert_eq!(char_mask("trm") & !title, 0);
        assert_ne!(char_mask("tx") & !title, 0);
    }
}
