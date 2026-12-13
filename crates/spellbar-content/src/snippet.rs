//! "Why this result": the part of a file's text where the searched words are closest
//! together, on one line, with every match marked.

use std::ops::Range;

use spellbar_platform::content_search::{ContentQuery, Snippet};

/// Longest snippet, in characters.
const SNIPPET_CHARS: usize = 160;
/// Characters shown before the first match.
const CONTEXT_CHARS: usize = 40;
/// How far apart matches may be, in bytes, to share a snippet.
const WINDOW_BYTES: usize = 120;
/// Most matches looked at in one text.
const MAX_MATCHES: usize = 2_000;

/// The searched words and phrases, folded as the index folds text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Terms {
    /// Each must start a word.
    pub words: Vec<String>,
    /// Each a run of whole words.
    pub phrases: Vec<Vec<String>>,
}

impl Terms {
    pub(crate) fn of(query: &ContentQuery) -> Self {
        let split = |text: &str| -> Vec<String> {
            words(text)
                .map(|(_, word)| fold(word))
                .filter(|word| !word.is_empty())
                .collect()
        };
        Self {
            words: query.words.iter().flat_map(|word| split(word)).collect(),
            phrases: query
                .phrases
                .iter()
                .map(|phrase| split(phrase))
                .filter(|phrase| !phrase.is_empty())
                .collect(),
        }
    }

    fn count(&self) -> usize {
        self.words.len() + self.phrases.len()
    }
}

pub(crate) fn fold(word: &str) -> String {
    spellbar_index::fold(word).into_owned()
}

/// The words of `text` with their byte ranges: runs of letters and digits.
pub(crate) fn words(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        while chars.peek().is_some_and(|(_, c)| !c.is_alphanumeric()) {
            chars.next();
        }
        let (start, _) = *chars.peek()?;
        let mut end = start;
        while let Some(&(at, c)) = chars.peek() {
            if !c.is_alphanumeric() {
                break;
            }
            end = at + c.len_utf8();
            chars.next();
        }
        Some((start..end, &text[start..end]))
    })
}

/// Where the terms occur in `text`: (term, byte range), in order.
fn matches(text: &str, terms: &Terms) -> Vec<(usize, Range<usize>)> {
    let longest = terms.phrases.iter().map(Vec::len).max().unwrap_or(0);
    let mut recent: std::collections::VecDeque<(Range<usize>, String)> =
        std::collections::VecDeque::with_capacity(longest + 1);
    let mut found = Vec::new();
    for (range, word) in words(text) {
        let folded = fold(word);
        for (index, term) in terms.words.iter().enumerate() {
            if folded.starts_with(term.as_str()) {
                found.push((index, range.clone()));
            }
        }
        if longest > 0 {
            recent.push_back((range.clone(), folded));
            if recent.len() > longest {
                recent.pop_front();
            }
            for (index, phrase) in terms.phrases.iter().enumerate() {
                let Some(start) = recent.len().checked_sub(phrase.len()) else {
                    continue;
                };
                if recent
                    .iter()
                    .skip(start)
                    .map(|(_, word)| word)
                    .eq(phrase.iter())
                {
                    found.push((terms.words.len() + index, recent[start].0.start..range.end));
                }
            }
        }
        if found.len() >= MAX_MATCHES {
            break;
        }
    }
    found
}

/// The best snippet of `text` for `terms`, or `None` when none of them occurs.
pub(crate) fn snippet(text: &str, terms: &Terms) -> Option<Snippet> {
    let found = matches(text, terms);
    let total = terms.count();
    // The window with the most different terms; the earliest of equals.
    let mut best: Option<(usize, usize)> = None;
    for (at, (_, range)) in found.iter().enumerate() {
        let mut seen = vec![false; total];
        for (term, other) in &found[at..] {
            if other.start > range.start + WINDOW_BYTES {
                break;
            }
            seen[*term] = true;
        }
        let distinct = seen.iter().filter(|seen| **seen).count();
        if best.is_none_or(|(_, most)| distinct > most) {
            best = Some((at, distinct));
            if distinct == total {
                break;
            }
        }
    }
    let (first, _) = best?;
    let anchor = found[first].1.start;
    let start = back_chars(text, anchor, CONTEXT_CHARS);
    let end = forward_chars(text, start, SNIPPET_CHARS);
    let mut highlights: Vec<Range<usize>> = found
        .iter()
        .map(|(_, range)| range.clone())
        .filter(|range| range.start >= start && range.end <= end)
        .collect();
    highlights.sort_by_key(|range| range.start);
    highlights.dedup_by(|later, earlier| {
        if later.start < earlier.end {
            earlier.end = earlier.end.max(later.end);
            true
        } else {
            false
        }
    });
    Some(single_line(text, start..end, &highlights))
}

/// The byte position about `count` characters before `at`, at the start of a word.
fn back_chars(text: &str, at: usize, count: usize) -> usize {
    let mut start = text[..at]
        .char_indices()
        .rev()
        .nth(count.saturating_sub(1))
        .map_or(0, |(index, _)| index);
    if start > 0 {
        // Begin after the next space, so no word is cut.
        if let Some(space) = text[start..at].find(char::is_whitespace) {
            start += space + 1;
        }
    }
    start
}

/// The byte position about `count` characters after `from`, at the end of a word.
fn forward_chars(text: &str, from: usize, count: usize) -> usize {
    let Some((end, _)) = text[from..].char_indices().nth(count) else {
        return text.len();
    };
    let end = from + end;
    text[from..end]
        .rfind(char::is_whitespace)
        .map_or(end, |space| from + space)
        .max(from + 1)
        .min(text.len())
}

/// `range` of `text` on one line, white space collapsed, with "…" where it was cut, and the
/// highlights moved along.
fn single_line(text: &str, range: Range<usize>, highlights: &[Range<usize>]) -> Snippet {
    let mut out = String::new();
    let mut marks = Vec::new();
    if range.start > 0 {
        out.push('…');
    }
    let mut pending = highlights.iter().peekable();
    let mut open: Option<(usize, usize)> = None;
    let mut last_space = true;
    for (offset, c) in text[range.clone()].char_indices() {
        let at = range.start + offset;
        if let Some((_, end)) = open
            && at >= end
        {
            let (from, _) = open.take().unwrap_or_default();
            marks.push(from..out.len());
        }
        if open.is_none()
            && let Some(next) = pending.peek()
            && next.start == at
        {
            open = Some((out.len(), next.end));
            pending.next();
        }
        if c.is_whitespace() || c.is_control() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(c);
            last_space = false;
        }
    }
    if let Some((from, _)) = open {
        marks.push(from..out.len());
    }
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    if range.end < text.len() {
        out.push('…');
    }
    marks.retain(|mark| mark.start < mark.end && mark.end <= out.len());
    Snippet {
        text: out,
        highlights: marks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(words: &[&str], phrases: &[&str]) -> Terms {
        Terms::of(&ContentQuery {
            words: words.iter().map(|word| (*word).to_owned()).collect(),
            phrases: phrases.iter().map(|phrase| (*phrase).to_owned()).collect(),
            ..ContentQuery::default()
        })
    }

    fn marked(snippet: &Snippet) -> String {
        let mut out = String::new();
        let mut at = 0;
        for range in &snippet.highlights {
            out.push_str(&snippet.text[at..range.start]);
            out.push('[');
            out.push_str(&snippet.text[range.clone()]);
            out.push(']');
            at = range.end;
        }
        out.push_str(&snippet.text[at..]);
        out
    }

    #[test]
    fn marks_words_by_their_start_ignoring_case_and_accents() {
        let text = "Notes\n\nThe   Café sold marmalades and jam.";
        let found = snippet(text, &terms(&["cafe", "MARMALADE"], &[])).expect("snippet");
        assert_eq!(
            marked(&found),
            "Notes The [Café] sold [marmalades] and jam."
        );
        assert!(snippet(text, &terms(&["tea"], &[])).is_none());
        assert!(
            snippet(text, &terms(&["ade"], &[])).is_none(),
            "only word starts match"
        );
    }

    #[test]
    fn prefers_the_place_where_the_terms_meet() {
        let filler = "lorem ipsum dolor sit amet ".repeat(20);
        let text =
            format!("budget once. {filler} then the annual report on the budget for 2026 {filler}");
        let found = snippet(&text, &terms(&["budget"], &["annual report"])).expect("snippet");
        assert!(found.text.starts_with('…'), "{}", found.text);
        assert!(found.text.ends_with('…'));
        assert!(
            marked(&found).contains("[annual report] on the [budget] for 2026"),
            "{}",
            marked(&found)
        );
        assert!(found.text.chars().count() <= SNIPPET_CHARS + 2);
    }

    #[test]
    fn splits_words_on_anything_but_letters_and_digits() {
        let found: Vec<&str> = words("snake_case, x2 — über!")
            .map(|(_, word)| word)
            .collect();
        assert_eq!(found, ["snake", "case", "x2", "über"]);
    }
}
