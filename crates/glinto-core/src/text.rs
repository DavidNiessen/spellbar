//! Text preparation for matching: Unicode normalisation, folding, word starts, the
//! mapping from matcher indices to highlight ranges, and the rules that keep matches
//! meaningful: titles must match coherently, secondary text by word prefixes.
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

/// Shortest query, in graphemes, that may match inside a word without touching a word
/// start: "set" finds "Reset", but "ss" does not find "Impress".
pub(crate) const MIN_INNER_MATCH: usize = 3;

/// Whether `c` belongs to a script written without spaces between words (Chinese, Japanese,
/// Thai, Lao, Khmer, Myanmar). Finding real word boundaries there needs a dictionary, so
/// every such character counts as a word start.
pub(crate) fn is_unspaced(c: char) -> bool {
    matches!(
        u32::from(c),
        0x0E00..=0x0EFF // Thai, Lao
            | 0x1000..=0x109F // Myanmar
            | 0x1780..=0x17FF // Khmer
            | 0x3040..=0x30FF // Hiragana, Katakana
            | 0x31F0..=0x31FF // Katakana phonetic extensions
            | 0x3400..=0x4DBF // CJK extension A
            | 0x4E00..=0x9FFF // CJK unified ideographs
            | 0xF900..=0xFAFF // CJK compatibility ideographs
            | 0xFF66..=0xFF9F // Half-width Katakana
            | 0x2_0000..=0x3_23AF // CJK extensions B to H
    )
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
    /// Grapheme index of every word start, sorted: the initials plus every character of an
    /// [unspaced](is_unspaced) script.
    pub word_starts: Box<[u32]>,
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
        let starts = boundaries(&g.firsts, &initial_positions);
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
            word_starts: starts.into_boxed_slice(),
            grapheme_starts: g.starts.map(Vec::into_boxed_slice),
            nfc: match normalized {
                Cow::Owned(s) => Some(s.into_boxed_str()),
                Cow::Borrowed(_) => None,
            },
        }
    }

    /// Whether every word of the query starts a word of the title, in order and each at a
    /// later word than the one before ("crates" in "Search Crates", "new doc" in "New Text
    /// Document").
    pub(crate) fn words_start_with(&self, query: &PreparedQuery) -> bool {
        // `fold` holds one char per grapheme, so word starts index its chars.
        let offsets: Vec<usize> = self.fold.char_indices().map(|(at, _)| at).collect();
        let mut next = 0usize;
        query.fold.split(' ').all(|word| {
            let found = self.word_starts[next..].iter().position(|&start| {
                offsets
                    .get(start as usize)
                    .is_some_and(|&at| self.fold[at..].starts_with(word))
            });
            found.is_some_and(|found| {
                next += found + 1;
                true
            })
        })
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

    /// Whether the matched graphemes `indices` (sorted, from one query word) read as that
    /// word typed by a person rather than letters picked from all over the title.
    ///
    /// The matched graphemes form runs of neighbours. Every run must start a word, or stay in
    /// the word the previous run ended in, which allows dropped letters ("chrm" in "Google
    /// Chrome", "fox" in "Firefox"). A single run inside a word also counts when it is at
    /// least [`MIN_INNER_MATCH`] graphemes long ("set" in "Reset"). So "res" does not find
    /// "sc*re*en*s*hot" and "ss" does not find "Vi*s*ual *S*tudio".
    pub(crate) fn is_coherent(&self, indices: &[u32]) -> bool {
        let mut runs = 0usize;
        let mut aligned = true;
        let mut previous: Option<u32> = None;
        for &i in indices {
            let continues_run = previous.is_some_and(|p| p.checked_add(1) == Some(i));
            if !continues_run {
                runs += 1;
                let starts_word = self.word_starts.binary_search(&i).is_ok();
                let same_word = previous.is_some_and(|p| self.word_of(p) == self.word_of(i));
                aligned &= starts_word || same_word;
            }
            previous = Some(i);
        }
        runs > 0 && (aligned || (runs == 1 && indices.len() >= MIN_INNER_MATCH))
    }

    /// Decides [coherence](Self::is_coherent) for one folded query word without match
    /// positions, when that is cheap: `Some(true)` when the word occurs at a word start, so
    /// some coherent match exists; `Some(false)` when no match can be coherent, because the
    /// word's first letter starts no word and the word is not a long enough substring.
    /// `None` when match positions are needed, and for titles whose folded form is not
    /// ASCII, where folded bytes and graphemes do not line up.
    pub(crate) fn quick_coherence(&self, word: &str) -> Option<bool> {
        if !self.fold.is_ascii() || self.grapheme_starts.is_some() {
            return None;
        }
        let first = *word.as_bytes().first()?;
        let fold = self.fold.as_bytes();
        let mut first_starts_word = false;
        for &start in &*self.word_starts {
            let start = start as usize;
            if fold[start..].starts_with(word.as_bytes()) {
                return Some(true);
            }
            first_starts_word |= fold[start] == first;
        }
        if first_starts_word || (word.len() >= MIN_INNER_MATCH && self.fold.contains(word)) {
            None
        } else {
            Some(false)
        }
    }

    /// The number of word starts at or before grapheme `i`: equal for graphemes of the same
    /// word.
    fn word_of(&self, i: u32) -> usize {
        self.word_starts.partition_point(|&start| start <= i)
    }
}

/// Every word start: the `initials` positions merged with every character of an
/// [unspaced](is_unspaced) script, sorted.
fn boundaries(chars: &[char], initials: &[u32]) -> Vec<u32> {
    if !chars.iter().copied().any(is_unspaced) {
        return initials.to_vec();
    }
    let mut starts: Vec<u32> = chars
        .iter()
        .enumerate()
        .filter(|(_, c)| is_unspaced(**c))
        .map(|(i, _)| u32::try_from(i).unwrap_or(u32::MAX))
        .chain(initials.iter().copied())
        .collect();
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// A keyword or subtitle, prepared for word-prefix matching.
///
/// Secondary text is matched more strictly than titles: every query word must start a word
/// of the text, in order. Fuzzy matching here would find letters scattered over a whole
/// sentence ("restart" in "C*re*ate and edit pre*s*en*ta*tions fo*r* slideshows...").
#[derive(Debug, PartialEq)]
pub(crate) struct PreparedWords {
    /// Folded text, one char per grapheme.
    pub fold: Box<str>,
    /// Byte offset in `fold` and length in chars of each word, by offset.
    words: Box<[(u32, u32)]>,
    /// [`char_mask`] of `fold`.
    pub mask: u64,
}

impl PreparedWords {
    pub(crate) fn new(text: &str) -> Self {
        if text.is_ascii() {
            Self::ascii(text)
        } else {
            Self::unicode(text)
        }
    }

    fn unicode(text: &str) -> Self {
        let normalized = nfc(text);
        let g = graphemes(&normalized);
        let (_, initials) = word_starts(&g.firsts);
        let starts = boundaries(&g.firsts, &initials);
        let mut fold = String::with_capacity(normalized.len());
        let mut offsets = Vec::with_capacity(g.firsts.len());
        for &c in &g.firsts {
            offsets.push(u32::try_from(fold.len()).unwrap_or(u32::MAX));
            fold.push(fold_char(c));
        }
        let words = starts
            .iter()
            .enumerate()
            .map(|(n, &start)| {
                // A word ends at the next word start or the first character that is not a
                // letter or digit.
                let limit = starts
                    .get(n + 1)
                    .map_or(g.firsts.len(), |&next| next as usize);
                let end = g.firsts[start as usize..limit]
                    .iter()
                    .position(|c| !c.is_alphanumeric())
                    .map_or(limit, |len| start as usize + len);
                let len = u32::try_from(end - start as usize).unwrap_or(u32::MAX);
                (offsets[start as usize], len.max(1))
            })
            .collect();
        Self {
            mask: char_mask(&fold),
            fold: fold.into_boxed_str(),
            words,
        }
    }

    /// [`new`](Self::new) for ASCII text in one pass, since most keywords and subtitles are
    /// ASCII and indexing runs for every item.
    fn ascii(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut words = Vec::new();
        let mut word: Option<usize> = None;
        for (i, &b) in bytes.iter().enumerate() {
            let alnum = b.is_ascii_alphanumeric();
            let camel = b.is_ascii_uppercase() && i > 0 && bytes[i - 1].is_ascii_lowercase();
            if alnum && (word.is_none() || camel) {
                if let Some(start) = word {
                    words.push((start, i - start));
                }
                word = Some(i);
            } else if !alnum && let Some(start) = word.take() {
                words.push((start, i - start));
            }
        }
        if let Some(start) = word {
            words.push((start, bytes.len() - start));
        }
        let fold = text.to_ascii_lowercase();
        Self {
            mask: char_mask(&fold),
            fold: fold.into_boxed_str(),
            words: words
                .into_iter()
                .map(|(start, len)| {
                    (
                        u32::try_from(start).unwrap_or(u32::MAX),
                        u32::try_from(len).unwrap_or(u32::MAX),
                    )
                })
                .collect(),
        }
    }

    /// Matches the query's words, in order, each against the start of a word of this text.
    /// Returns the coverage: the share of the matched words' characters that the query typed,
    /// from just above 0 to 1. "comm" covers half of "command"; "command line" covers all of
    /// "Use the command line".
    pub(crate) fn match_words(&self, query: &PreparedQuery) -> Option<f64> {
        let mut next = 0usize;
        let mut typed = 0u32;
        let mut matched = 0u32;
        for word in query.fold.split(' ') {
            let found = self.words[next..]
                .iter()
                .position(|&(start, _)| self.fold[start as usize..].starts_with(word))?;
            let (start, len) = self.words[next + found];
            let word_len = u32::try_from(word.chars().count()).unwrap_or(u32::MAX);
            typed = typed.saturating_add(word_len);
            matched = matched.saturating_add(len.max(word_len));
            // The next query word starts after what this one consumed, which may be several
            // words of an unspaced script.
            let end = start as usize + word.len();
            next = self.words.partition_point(|&(s, _)| (s as usize) < end);
        }
        (matched > 0).then(|| f64::from(typed) / f64::from(matched))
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
    /// The query is already folded (lower case, no accents), so the matcher's smart case
    /// and smart normalisation compare it like folded text.
    pub plain: bool,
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
            plain: text == fold,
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

    /// The indices nucleo picks for a query word, which is what `is_coherent` judges.
    fn coherent(query: &str, title: &str) -> bool {
        use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
        use nucleo_matcher::{Config, Matcher};
        let prepared = PreparedTitle::new(title);
        let pattern = Pattern::new(
            query,
            CaseMatching::Smart,
            Normalization::Smart,
            AtomKind::Fuzzy,
        );
        let mut matcher = Matcher::new(Config::DEFAULT);
        pattern.atoms.iter().all(|atom| {
            let mut indices = Vec::new();
            atom.indices(prepared.text.slice(..), &mut matcher, &mut indices)
                .is_some()
                && {
                    indices.sort_unstable();
                    prepared.is_coherent(&indices)
                }
        })
    }

    #[test]
    fn query_words_start_title_words() {
        let starts = |title: &str, query: &str| {
            PreparedTitle::new(title).words_start_with(&PreparedQuery::new(query))
        };
        assert!(starts("Search Crates", "crates"));
        assert!(starts("New Text Document", "new doc"));
        assert!(starts("openSUSE Settings", "suse"));
        assert!(!starts("Create Snippet", "crates"), "not a word start");
        assert!(!starts("New Text Document", "doc new"), "words in order");
        assert!(!starts("Search Crates", "crates crates"), "each word once");
    }

    #[test]
    fn coherent_title_matches() {
        let good = [
            ("term", "Terminal"),
            ("chrm", "Google Chrome"),
            ("syset", "System Settings"),
            ("visual code", "Visual Studio Code"),
            ("ffx", "Firefox"),
            ("fox", "Firefox"),
            ("lowr", "LibreOffice Writer"),
            ("pshop", "Photoshop"),
            ("wapp", "WhatsApp"),
            ("dsk", "Disks"),
            ("set", "Reset Network"),
            ("入力", "日本語入力"),
            ("本", "日本語入力"),
        ];
        for (query, title) in good {
            assert!(coherent(query, title), "{query:?} should find {title:?}");
        }
        let bad = [
            ("res", "Screenshot"),
            ("ss", "Visual Studio Code"),
            ("ss", "LibreOffice Impress"),
            ("lo", "Calculator"),
            ("lo", "Google Chrome"),
            ("tem", "System Monitor"),
            ("fil", "LibreOffice Calc"),
            ("e", "Settings"),
            ("reboot", "Read, capture, broadcast your multimedia streams"),
        ];
        for (query, title) in bad {
            assert!(
                !coherent(query, title),
                "{query:?} should not find {title:?}"
            );
        }
    }

    #[test]
    fn quick_coherence_agrees_with_match_positions() {
        let titles = [
            "Terminal",
            "Google Chrome",
            "System Settings",
            "Visual Studio Code",
            "Firefox",
            "LibreOffice Writer",
            "Screenshot",
            "Reset Network",
            "Calculator",
            "Printer Utility",
            "Café Finder",
        ];
        let queries = [
            "te", "t", "set", "ss", "res", "chrm", "lo", "ffx", "fox", "net", "ter",
        ];
        let mut decided = 0;
        for title in titles {
            let prepared = PreparedTitle::new(title);
            for query in queries {
                if let Some(quick) = prepared.quick_coherence(query) {
                    decided += 1;
                    if !quick {
                        assert!(!coherent(query, title), "{query:?} in {title:?}");
                    }
                }
            }
        }
        assert!(
            decided > titles.len() * queries.len() / 2,
            "decided {decided}"
        );
        // Folded "cafe" is ASCII, so bytes and graphemes still line up.
        assert_eq!(PreparedTitle::new("Café").quick_coherence("ca"), Some(true));
        assert_eq!(PreparedTitle::new("日本語").quick_coherence("ca"), None);
        assert_eq!(
            PreparedTitle::new("Printer").quick_coherence("te"),
            Some(false)
        );
        assert_eq!(
            PreparedTitle::new("Text Editor").quick_coherence("ed"),
            Some(true)
        );
        assert_eq!(PreparedTitle::new("Firefox").quick_coherence("fox"), None);
    }

    #[test]
    fn unspaced_scripts_start_a_word_at_every_character() {
        let title = PreparedTitle::new("Go 日本語");
        assert_eq!(&*title.initials, "g日");
        assert_eq!(&*title.word_starts, [0, 3, 4, 5]);
        assert!(is_unspaced('ア') && is_unspaced('ไ') && !is_unspaced('a') && !is_unspaced('한'));
    }

    #[test]
    fn words_match_by_prefix_in_order() {
        let subtitle = PreparedWords::new("Use the command line");
        let q = |text: &str| subtitle.match_words(&PreparedQuery::new(text));
        assert_eq!(q("command line"), Some(1.0));
        assert_eq!(q("comm"), Some(4.0 / 7.0));
        assert_eq!(q("USE"), Some(1.0));
        assert_eq!(q("line command"), None, "words match in order");
        assert_eq!(q("mand"), None, "only word starts match");
        assert_eq!(q("restart"), None);

        let impress = PreparedWords::new(
            "Create and edit presentations for slideshows, meetings and Web pages.",
        );
        assert_eq!(impress.match_words(&PreparedQuery::new("restart")), None);
        assert!(impress.match_words(&PreparedQuery::new("web")).is_some());

        let camel = PreparedWords::new("OpenDocument Presentation");
        assert_eq!(
            camel.match_words(&PreparedQuery::new("doc")),
            Some(3.0 / 8.0)
        );

        let cafe = PreparedWords::new("Cafe\u{301} Crème");
        assert_eq!(cafe.match_words(&PreparedQuery::new("creme")), Some(1.0));
        assert_eq!(&*cafe.fold, "cafe creme");
    }

    #[test]
    fn ascii_words_are_prepared_like_any_other_text() {
        for text in [
            "Use the command line",
            "  OpenDocument Presentation, v2.0 ",
            "my_app.v2 HTTPServer x",
            "",
            "--",
        ] {
            assert_eq!(
                PreparedWords::ascii(text),
                PreparedWords::unicode(text),
                "{text:?}"
            );
        }
    }

    #[test]
    fn unspaced_words_match_anywhere_and_consume_what_they_typed() {
        let text = PreparedWords::new("日本語入力 ツール");
        assert!(text.match_words(&PreparedQuery::new("入力")).is_some());
        assert!(text.match_words(&PreparedQuery::new("日本 入力")).is_some());
        assert_eq!(text.match_words(&PreparedQuery::new("日本 本")), None);
        assert!(text.match_words(&PreparedQuery::new("ツー")).is_some());
    }
}
