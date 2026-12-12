//! Ranking order and determinism.

use spellbar_emoji::MatchKind;

use crate::{glyphs, index, position};

fn kinds(query: &str, limit: usize) -> Vec<MatchKind> {
    index()
        .search(query, limit)
        .iter()
        .map(|m| m.kind)
        .collect()
}

#[test]
fn results_are_ordered_by_kind() {
    for query in [
        "heart", "cat", "dog", "sun", "moon", "smile", "arrow", "e", "fl", "thmb", "x",
    ] {
        let kinds = kinds(query, 200);
        assert!(kinds.is_sorted(), "{query}: {kinds:?}");
    }
}

#[test]
fn exact_name_beats_whole_words_beats_prefixes() {
    let cat = index().search("cat", 10);
    assert_eq!(cat[0].emoji.glyph(), "🐈");
    assert_eq!(cat[0].kind, MatchKind::Name);
    assert!(cat[1..].iter().all(|m| m.kind == MatchKind::WholeWords));
    assert!(cat.iter().any(|m| m.emoji.glyph() == "🐱"));
    assert!(cat.iter().any(|m| m.emoji.glyph() == "😺"));

    let euro = index().search("euro", 5);
    assert_eq!(
        euro.iter()
            .map(|m| (m.emoji.glyph(), m.kind))
            .collect::<Vec<_>>()[..3],
        [
            ("€", MatchKind::Name),
            ("💶", MatchKind::WholeWords),
            ("🪙", MatchKind::WholeWords)
        ],
        "the banknote has euro in its name, the coin only in its keywords"
    );

    // A whole word beats a name that merely starts with the query.
    let sun = index().search("sun", 10);
    let sun_with_face = position("sun", "🌞", 10).expect("sun with face");
    let sunset = position("sun", "🌇", 10).unwrap_or(usize::MAX);
    assert!(sun_with_face < sunset, "{sun:?}");
}

#[test]
fn commonly_used_emoji_come_first_among_equal_matches() {
    assert_eq!(index().search("heart", 1)[0].emoji.glyph(), "❤️");
    assert_eq!(index().search("car", 1)[0].emoji.glyph(), "🚗");
    assert_eq!(index().search("thumbs", 1)[0].emoji.glyph(), "👍");
    assert_eq!(index().search("laugh", 1)[0].emoji.glyph(), "😂");
    assert_eq!(index().search("party", 1)[0].emoji.glyph(), "🎉");
    assert_eq!(index().search("check", 1)[0].emoji.glyph(), "✅");
}

#[test]
fn matches_in_the_name_beat_matches_only_in_keywords() {
    // Both are whole-word matches; only the flag has "japan" in a two-word name.
    let japan = index().search("japan", 3);
    assert_eq!(japan[0].emoji.glyph(), "🇯🇵");
    assert_eq!(japan[1].emoji.glyph(), "🗾");
    assert!(
        japan[2].kind > MatchKind::WholeWords,
        "Japanese … only start with the query"
    );
}

#[test]
fn whole_word_matches_beat_word_and_prefix_matches() {
    // "thumb" is a keyword of 👍 and 👎 and starts words of other names.
    let results = index().search("thumb", 30);
    let first_prefix = results
        .iter()
        .position(|m| m.kind > MatchKind::WholeWords)
        .unwrap_or(results.len());
    assert!(
        results[..first_prefix]
            .iter()
            .any(|m| m.emoji.glyph() == "👍")
    );
    // Name words, then keyword prefixes.
    let germ = index().search("germ", 10);
    assert_eq!(germ[0].emoji.glyph(), "🇩🇪");
    assert_eq!(germ[0].kind, MatchKind::NameWords);
    let thum = index().search("thum", 10);
    assert!(thum.iter().any(|m| m.kind == MatchKind::NameWords));
}

#[test]
fn whole_word_prefixes_come_before_partial_ones() {
    let sun = glyphs("sun", 12);
    assert_eq!(sun[0], "☀️");
    let with_face = sun.iter().position(|g| *g == "🌞").expect("sun with face");
    let sunset = sun.iter().position(|g| *g == "🌇").expect("sunset");
    assert!(with_face < sunset);
}

#[test]
fn ties_follow_cldr_order() {
    // Not commonly used, same number of name words and the same name length: CLDR order.
    assert_eq!(glyphs("flag chad", 1), ["🇹🇩"]);
    let tram = glyphs("car", 8);
    let police = tram.iter().position(|g| *g == "🚓").expect("police car");
    let racing = tram.iter().position(|g| *g == "🏎️").expect("racing car");
    assert!(police < racing, "same words, shorter name first: {tram:?}");
}

#[test]
fn glyph_matches_come_first() {
    let results = index().search("👍", 5);
    assert_eq!(results[0].kind, MatchKind::Glyph);
    assert_eq!(results.len(), 1);
}

#[test]
fn results_are_deterministic() {
    let index = index();
    for query in [
        "a", "heart", "face", "flag", "thmbs", "arrow", "x", "1", "e",
    ] {
        let first = index.search(query, 50);
        for _ in 0..3 {
            assert_eq!(index.search(query, 50), first, "{query}");
        }
        // A fresh index ranks the same way.
        let fresh = spellbar_emoji::EmojiIndex::new();
        let again: Vec<_> = fresh.search(query, 50).iter().map(|m| m.glyph).collect();
        let first: Vec<_> = first.iter().map(|m| m.glyph).collect();
        assert_eq!(again, first, "{query}");
    }
}

#[test]
fn limit_is_respected_and_a_prefix_of_larger_limits() {
    let index = index();
    for query in ["a", "face", "heart", "thmbs"] {
        let large = index.search(query, 100);
        for limit in [1, 3, 10, 50] {
            let small = index.search(query, limit);
            assert!(small.len() <= limit);
            assert_eq!(small[..], large[..small.len()], "{query} {limit}");
        }
    }
}
