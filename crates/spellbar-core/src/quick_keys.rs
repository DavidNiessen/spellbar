//! Quick Keys (BAR-16): short aliases Spellbar suggests for items the user picks often by
//! typing more than a few letters.
//!
//! An item gets a suggestion when it was picked at least [`MIN_PICKS`] times, has no alias,
//! the user did not dismiss its suggestion, and the user usually typed at least
//! [`MIN_TYPED_CHARS`] characters to find it. The typical query is the longest learned
//! prefix that at least half of the picks went through. The suggested key is the first of
//! these that is shorter than the typical query and conflicts with nothing: the title's
//! word initials ("vsc" for "Visual Studio Code"), then its first two letters, then its
//! first three. A key conflicts with another item's alias when either one starts the other,
//! since typing the shorter one would then match both, and with a scope keyword it equals.

use serde::Serialize;

use crate::item::Item;
use crate::text::fold;

/// Picks before an item can get a suggestion.
pub const MIN_PICKS: u32 = 5;

/// Characters the user must usually type to find the item before a key is worth it.
pub const MIN_TYPED_CHARS: usize = 3;

/// Longest suggested key, in characters.
const MAX_KEY_CHARS: usize = 4;

/// A suggested quick key.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct QuickKeySuggestion {
    /// The item, as root search shows it.
    pub item: Item,
    /// The suggested alias, lowercase.
    pub alias: String,
    /// What the user usually types to find the item.
    pub typed: String,
    /// How many times the user picked it.
    pub picks: u32,
}

/// The keys worth suggesting for a title, best first, folded (lowercase, no accents):
/// the word initials when the title has two or more words, then its first two and three
/// letters. Words are runs of letters and digits; an initial is the first of each word.
pub(crate) fn candidates(title: &str) -> Vec<String> {
    let folded = fold(title);
    let words: Vec<&str> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let mut keys: Vec<String> = Vec::new();
    let mut push = |key: String| {
        let chars = key.chars().count();
        if (2..=MAX_KEY_CHARS).contains(&chars) && !keys.contains(&key) {
            keys.push(key);
        }
    };
    if words.len() >= 2 {
        push(
            words
                .iter()
                .filter_map(|word| word.chars().next())
                .take(MAX_KEY_CHARS)
                .collect(),
        );
    }
    let letters: String = words.concat();
    push(letters.chars().take(2).collect());
    push(letters.chars().take(3).collect());
    keys
}

/// What the user usually types to find an item: the longest learned prefix that at least
/// half of its `picks` went through. `learned` holds `(prefix, picks through it)`.
pub(crate) fn typical_query(learned: &[(String, u32)], picks: u32) -> Option<String> {
    let needed = picks.div_ceil(2).max(1);
    learned
        .iter()
        .filter(|(prefix, count)| !prefix.is_empty() && *count >= needed)
        .max_by_key(|(prefix, count)| (prefix.chars().count(), *count))
        .map(|(prefix, _)| prefix.clone())
}

/// Whether `key` would collide with `taken` (folded): equal, or one starts the other.
pub(crate) fn conflicts(key: &str, taken: &str) -> bool {
    !taken.is_empty() && (key.starts_with(taken) || taken.starts_with(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_prefer_initials_then_first_letters() {
        assert_eq!(candidates("Visual Studio Code"), ["vsc", "vi", "vis"]);
        assert_eq!(candidates("Terminal"), ["te", "ter"]);
        assert_eq!(candidates("Créer un Événement"), ["cue", "cr", "cre"]);
        assert_eq!(
            candidates("Open the New Pull Request Page Now"),
            ["otnp", "op", "ope"],
            "initials stop at four letters"
        );
        assert_eq!(candidates("Go"), ["go"]);
        assert_eq!(candidates("?"), Vec::<String>::new());
        assert_eq!(candidates("My-App"), ["ma", "my", "mya"]);
    }

    #[test]
    fn the_typical_query_is_the_longest_prefix_most_picks_used() {
        let learned = |rows: &[(&str, u32)]| -> Vec<(String, u32)> {
            rows.iter().map(|(p, c)| ((*p).to_owned(), *c)).collect()
        };
        let rows = learned(&[
            ("", 10),
            ("t", 10),
            ("te", 10),
            ("ter", 9),
            ("term", 6),
            ("termi", 2),
        ]);
        assert_eq!(typical_query(&rows, 10).as_deref(), Some("term"));
        assert_eq!(typical_query(&learned(&[("", 6)]), 6), None);
        assert_eq!(
            typical_query(&learned(&[("", 6), ("x", 2)]), 6),
            None,
            "a third of the picks is no habit"
        );
    }

    #[test]
    fn keys_conflict_when_one_starts_the_other() {
        assert!(conflicts("te", "te"));
        assert!(conflicts("te", "term"));
        assert!(conflicts("ter", "te"));
        assert!(!conflicts("te", "vs"));
        assert!(!conflicts("te", ""));
    }
}
