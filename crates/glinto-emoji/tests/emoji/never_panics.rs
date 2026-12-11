//! Arbitrary input never panics and keeps the result invariants.

use proptest::prelude::*;

use crate::index;

/// Fragments that exercise folding, glyph lookup and every match kind.
const FRAGMENTS: &[&str] = &[
    "a",
    "e",
    "heart",
    "thumbs",
    "up",
    "flag",
    "germ",
    "+1",
    "-1",
    "-",
    ":",
    "#",
    "*",
    "1",
    "😀",
    "👍",
    "🏽",
    "\u{FE0F}",
    "\u{200D}",
    "\u{20E3}",
    "🇩",
    "🇪",
    "\u{E0067}",
    "\u{E007F}",
    "é",
    "\u{0301}",
    "ñ",
    "ß",
    "İ",
    "ﬁ",
    "ｈ",
    "日本",
    "→",
    "€",
    "½",
    "²",
    "  ",
    "\t",
    "\n",
    "'",
    "’",
    "\"",
    "…",
    "\u{0}",
    "\u{FFFD}",
    "\u{10FFFF}",
    "🧑‍🤝‍🧑",
];

fn assert_invariants(query: &str, limit: usize) {
    let results = index().search(query, limit);
    assert!(results.len() <= limit);
    let kinds: Vec<_> = results.iter().map(|m| m.kind).collect();
    assert!(kinds.is_sorted(), "{query:?}");
    let mut glyphs: Vec<_> = results.iter().map(|m| m.emoji.glyph()).collect();
    glyphs.sort_unstable();
    glyphs.dedup();
    assert_eq!(glyphs.len(), results.len(), "no duplicates for {query:?}");
    let _ = index().get(query);
}

proptest! {
    #[test]
    fn arbitrary_strings(query in any::<String>(), limit in 0usize..40) {
        assert_invariants(&query, limit);
    }

    #[test]
    fn fragment_soup(parts in prop::collection::vec(prop::sample::select(FRAGMENTS), 0..12)) {
        assert_invariants(&parts.concat(), 20);
    }
}

#[test]
fn long_input_is_cheap() {
    let long = "heart ".repeat(10_000);
    assert!(index().search(&long, 10).is_empty());
    let many_words = "a b c d e f g h i j k l m n o p";
    assert_invariants(many_words, 10);
}
