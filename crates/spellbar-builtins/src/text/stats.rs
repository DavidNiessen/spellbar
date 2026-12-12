//! Counting text: characters, words, lines and the time it takes to read.

use unicode_segmentation::UnicodeSegmentation as _;

/// Words per minute of silent reading, the average for adults reading English.
const READING_WPM: usize = 238;
/// Words per minute of reading aloud.
const SPEAKING_WPM: usize = 150;

/// What [`count`] finds in a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stats {
    /// User-perceived characters (grapheme clusters).
    pub characters: usize,
    /// Characters that are not whitespace.
    pub characters_no_spaces: usize,
    /// Words, by the Unicode word boundary rules.
    pub words: usize,
    /// Lines; a final line break does not start another.
    pub lines: usize,
    /// Sentences.
    pub sentences: usize,
    /// Paragraphs: runs of lines separated by blank lines.
    pub paragraphs: usize,
    /// Bytes in UTF-8.
    pub bytes: usize,
    /// Seconds to read silently.
    pub reading_seconds: usize,
    /// Seconds to read aloud.
    pub speaking_seconds: usize,
}

/// Counts `text`.
pub fn count(text: &str) -> Stats {
    let words = text.unicode_words().count();
    let lines = if text.is_empty() {
        0
    } else {
        text.lines().count().max(1)
    };
    let paragraphs = text
        .split("\n\n")
        .flat_map(|chunk| chunk.split("\r\n\r\n"))
        .filter(|p| !p.trim().is_empty())
        .count();
    let sentences = text
        .unicode_sentences()
        .filter(|s| s.chars().any(char::is_alphanumeric))
        .count();
    Stats {
        characters: text.graphemes(true).count(),
        characters_no_spaces: text
            .graphemes(true)
            .filter(|g| !g.trim().is_empty())
            .count(),
        words,
        lines,
        sentences,
        paragraphs,
        bytes: text.len(),
        reading_seconds: (words * 60).div_ceil(READING_WPM),
        speaking_seconds: (words * 60).div_ceil(SPEAKING_WPM),
    }
}

/// `"less than a minute"`, `"4 min"`, `"1 h 5 min"`.
pub fn duration(seconds: usize) -> String {
    if seconds < 60 {
        return "less than a minute".into();
    }
    let minutes = seconds.div_ceil(60);
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{} h {} min", minutes / 60, minutes % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_everything() {
        let stats = count("Hello, wörld! How are you?\n\nI'm fine 👍🏽.\n");
        assert_eq!(stats.words, 7);
        assert_eq!(stats.lines, 3);
        assert_eq!(stats.paragraphs, 2);
        assert_eq!(stats.sentences, 3);
        assert_eq!(stats.characters, 40);
        assert_eq!(stats.characters_no_spaces, 31);
        assert_eq!(
            stats.bytes,
            "Hello, wörld! How are you?\n\nI'm fine 👍🏽.\n".len()
        );
        assert_eq!(stats.reading_seconds, 2);
    }

    #[test]
    fn empty_text_has_nothing() {
        assert_eq!(count(""), Stats::default());
        assert_eq!(count("one").lines, 1);
    }

    #[test]
    fn formats_durations() {
        assert_eq!(duration(0), "less than a minute");
        assert_eq!(duration(61), "2 min");
        assert_eq!(duration(3900), "1 h 5 min");
    }
}
