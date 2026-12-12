//! Tests for the emoji and symbol index.

mod data;
mod never_panics;
mod performance;
mod ranking;
mod search;
#[cfg(feature = "serde")]
mod serialize;
mod skin_tones;

use spellbar_emoji::{EmojiIndex, Match};

pub(crate) fn index() -> &'static EmojiIndex {
    EmojiIndex::global()
}

/// The glyphs of the first `limit` results.
pub(crate) fn glyphs(query: &str, limit: usize) -> Vec<&'static str> {
    index()
        .search(query, limit)
        .iter()
        .map(|m| m.emoji.glyph())
        .collect()
}

/// The first result.
pub(crate) fn top(query: &str) -> Match<'static> {
    *index()
        .search(query, 1)
        .first()
        .unwrap_or_else(|| panic!("no result for {query:?}"))
}

/// The position of `glyph` in the first `limit` results.
pub(crate) fn position(query: &str, glyph: &str, limit: usize) -> Option<usize> {
    glyphs(query, limit).iter().position(|g| *g == glyph)
}
