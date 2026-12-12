//! Dead keys on Windows: the accent a dead key leaves pending, combined with the next key.
//!
//! The keyboard hook translates keys with `ToUnicodeEx` in the mode that leaves the system's
//! keyboard state alone, so that the application still receives the dead key. That mode also
//! means the system does not remember the dead key for the hook, so the hook remembers the
//! accent itself and combines it with the next key the way Windows layouts do: into one
//! precomposed character where Unicode has one, otherwise the accent followed by the key.
//! Layouts with unusual combinations (US International turns `'` and `c` into `ç`) are
//! approximated by the Unicode composition.

use unicode_normalization::UnicodeNormalization;

/// The text a pending dead key and the following key's `text` produce together.
pub(super) fn combine(dead: char, text: &str) -> String {
    if text == " " {
        // A space after a dead key types the accent itself.
        return dead.to_string();
    }
    let mut chars = text.chars();
    if let (Some(base), Some(mark)) = (chars.next(), combining_mark(dead)) {
        let mut composed = [base, mark].into_iter().nfc();
        if let (Some(single), None) = (composed.next(), composed.next()) {
            let mut result = String::from(single);
            result.extend(chars);
            return result;
        }
    }
    let mut result = String::from(dead);
    result.push_str(text);
    result
}

/// The combining mark for the spacing accent that a dead key reports.
fn combining_mark(accent: char) -> Option<char> {
    let mark = match accent {
        '`' => '\u{300}',
        '´' | '\'' => '\u{301}',
        '^' | 'ˆ' => '\u{302}',
        '~' | '˜' => '\u{303}',
        '¯' => '\u{304}',
        '˘' => '\u{306}',
        '˙' => '\u{307}',
        '¨' | '"' => '\u{308}',
        '˚' | '°' => '\u{30A}',
        '˝' => '\u{30B}',
        'ˇ' => '\u{30C}',
        '¸' => '\u{327}',
        '˛' => '\u{328}',
        _ => return None,
    };
    Some(mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_compose_with_letters() {
        assert_eq!(combine('´', "e"), "é");
        assert_eq!(combine('`', "A"), "À");
        assert_eq!(combine('^', "o"), "ô");
        assert_eq!(combine('¨', "u"), "ü");
        assert_eq!(combine('~', "n"), "ñ");
        assert_eq!(combine('ˇ', "s"), "š");
        assert_eq!(combine('¸', "c"), "ç");
        assert_eq!(combine('\'', "e"), "é");
    }

    #[test]
    fn space_types_the_accent() {
        assert_eq!(combine('^', " "), "^");
    }

    #[test]
    fn impossible_combinations_type_both() {
        assert_eq!(combine('^', "x"), "^x");
        assert_eq!(combine('´', "1"), "´1");
        assert_eq!(combine('§', "a"), "§a");
        assert_eq!(combine('^', "^"), "^^");
    }
}
