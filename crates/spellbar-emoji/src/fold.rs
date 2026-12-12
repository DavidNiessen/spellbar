//! Text folding for matching, applied the same way to the data (once, when the index is
//! built) and to every query.

use nucleo_matcher::chars;
use unicode_normalization::UnicodeNormalization;

/// Text presentation (U+FE0E) and emoji presentation (U+FE0F) selectors. They choose how a
/// character is drawn, not which character it is, so comparisons ignore them.
fn is_presentation_selector(c: char) -> bool {
    matches!(c, '\u{FE0E}' | '\u{FE0F}')
}

/// Characters dropped from text: apostrophes ("man’s" matches "mans"), the zero-width
/// joiner and presentation selectors.
fn is_ignored(c: char) -> bool {
    matches!(c, '\'' | '’' | '‘' | 'ʼ' | '`' | '´' | '\u{200D}') || is_presentation_selector(c)
}

/// Punctuation that separates words, like a space: "flag: Germany" folds to "flag germany",
/// "T-Rex" to "t rex".
fn is_separator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            ':' | ','
                | '.'
                | ';'
                | '!'
                | '?'
                | '-'
                | '_'
                | '/'
                | '\\'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '"'
                | '“'
                | '”'
                | '„'
                | '«'
                | '»'
                | '‐'
                | '‑'
                | '–'
                | '—'
                | '…'
        )
}

/// Folds text for comparison: Unicode compatibility normalisation (NFKC, so full-width
/// letters match too), lower case, accents removed ("Curaçao" → "curacao"), apostrophes
/// dropped, and runs of separators turned into single spaces, without leading or trailing
/// ones. A hyphen that starts a number is kept as a minus sign.
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    let mut chars = text.nfkc().peekable();
    while let Some(c) = chars.next() {
        if is_ignored(c) {
            continue;
        }
        // A minus sign before a number stays: "-1" is not "1".
        let minus =
            c == '-' && (out.is_empty() || space) && chars.peek().is_some_and(char::is_ascii_digit);
        if is_separator(c) && !minus {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(chars::normalize(chars::to_lower_case(c)));
    }
    out
}

/// The key under which a glyph is looked up: canonical normalisation (NFC) without
/// presentation selectors, so "❤" finds "❤️" and a pasted sequence matches whether or not
/// the source kept its selectors.
pub(crate) fn glyph_key(text: &str) -> String {
    text.nfc()
        .filter(|&c| !is_presentation_selector(c))
        .collect()
}

/// A 64-bit set of the characters in folded text: one bit per ASCII letter and digit, and
/// the remaining bits shared by all other characters through a hash. Text can only match a
/// query whose mask is a subset of its own.
pub(crate) fn char_mask(folded: &str) -> u64 {
    folded.chars().fold(0, |mask, c| {
        let bit = match c {
            ' ' => return mask,
            'a'..='z' => u32::from(c) - u32::from('a'),
            '0'..='9' => 26 + u32::from(c) - u32::from('0'),
            _ => 36 + u32::from(c) % 28,
        };
        mask | 1 << bit
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_case_accents_punctuation_and_width() {
        assert_eq!(fold("flag: Germany"), "flag germany");
        assert_eq!(fold("  T-Rex  "), "t rex");
        assert_eq!(fold("Curaçao"), "curacao");
        assert_eq!(fold("Cura\u{0063}\u{0327}ao"), "curacao");
        assert_eq!(fold("man’s shoe"), "mans shoe");
        assert_eq!(fold("ＨＥＡＲＴ"), "heart");
        assert_eq!(fold("keycap: #"), "keycap #");
        assert_eq!(fold("+1"), "+1");
        assert_eq!(fold("-1"), "-1");
        assert_eq!(fold("a -1"), "a -1");
        assert_eq!(fold("up-1"), "up 1");
        assert_eq!(fold("- x"), "x");
        assert_eq!(fold("…"), "");
        assert_eq!(fold("❤\u{FE0F}"), "❤");
    }

    #[test]
    fn glyph_keys_ignore_presentation_selectors() {
        assert_eq!(glyph_key("❤\u{FE0F}"), "❤");
        assert_eq!(glyph_key("#\u{FE0F}\u{20E3}"), "#\u{20E3}");
        assert_eq!(glyph_key("e\u{0301}"), "é");
    }

    #[test]
    fn masks_are_subsets() {
        let text = char_mask("thumbs up +1");
        assert_eq!(char_mask("tup") & !text, 0);
        assert_eq!(char_mask("+1") & !text, 0);
        assert_ne!(char_mask("x") & !text, 0);
        assert_eq!(char_mask(" "), 0);
    }
}
