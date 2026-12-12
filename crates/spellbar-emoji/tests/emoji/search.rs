//! Lookups of specific emoji and symbols.

use spellbar_emoji::MatchKind;

use crate::{glyphs, index, position, top};

#[test]
fn finds_emoji_by_name() {
    for (query, glyph) in [
        ("thumbs up", "👍"),
        ("grinning face", "😀"),
        ("red heart", "❤️"),
        ("flag germany", "🇩🇪"),
        ("flag: Germany", "🇩🇪"),
        ("woman technologist", "👩‍💻"),
        ("rainbow flag", "🏳️‍🌈"),
        ("face in clouds", "😶‍🌫️"),
        ("keycap: #", "#️⃣"),
        ("keycap 1", "1️⃣"),
        ("people holding hands", "🧑‍🤝‍🧑"),
        ("flag england", "🏴󠁧󠁢󠁥󠁮󠁧󠁿"),
        ("dog", "🐕"),
        ("cat", "🐈"),
        ("fire", "🔥"),
        ("star", "⭐"),
        ("pickle", "🫝"),
    ] {
        let first = top(query);
        assert_eq!(first.emoji.glyph(), glyph, "{query}");
        assert_eq!(first.kind, MatchKind::Name, "{query}");
    }
}

#[test]
fn queries_ignore_case_accents_punctuation_and_width() {
    for query in [
        "THUMBS UP",
        "Thumbs-Up",
        "  thumbs   up  ",
        "thumbs_up",
        "ｔｈｕｍｂｓ ｕｐ",
    ] {
        assert_eq!(top(query).emoji.glyph(), "👍", "{query:?}");
    }
    assert_eq!(top("pinata").emoji.glyph(), "🪅");
    assert_eq!(top("piñata").emoji.glyph(), "🪅");
    // Decomposed input (n + combining tilde) is normalised first.
    assert_eq!(top("pin\u{0303}ata").emoji.glyph(), "🪅");
    assert_eq!(top("flag curacao").emoji.glyph(), "🇨🇼");
    assert_eq!(top("flag côte d’ivoire").emoji.glyph(), "🇨🇮");
    assert_eq!(top("flag cote divoire").emoji.glyph(), "🇨🇮");
    assert_eq!(top("mans shoe").emoji.glyph(), "👞");
    assert_eq!(top("man's shoe").emoji.glyph(), "👞");
}

#[test]
fn finds_emoji_by_keyword() {
    let plus_one = top("+1");
    assert_eq!(plus_one.emoji.glyph(), "👍");
    assert_eq!(plus_one.kind, MatchKind::WholeWords);
    assert_eq!(plus_one.keyword, Some("+1"));
    assert_eq!(top("-1").emoji.glyph(), "👎");
    assert_eq!(top("coder").emoji.glyph(), "🧑‍💻");
    assert!(position("smile", "😀", 20).is_some());
    assert!(position("smile", "🙂", 10).is_some());
    assert!(position("laugh", "😂", 10).is_some());
    assert!(position("happy", "😀", 20).is_some());
}

#[test]
fn smile_finds_smiling_faces() {
    let results = index().search("smile", 20);
    assert_eq!(results.len(), 20);
    for m in &results[..5] {
        assert!(
            m.emoji.subgroup().starts_with("face-"),
            "{}",
            m.emoji.name()
        );
        assert_eq!(m.keyword, Some("smile"));
    }
}

#[test]
fn heart_finds_hearts() {
    let results = index().search("heart", 50);
    assert!(results.len() >= 30);
    assert_eq!(
        results[0].emoji.glyph(),
        "❤️",
        "the commonly used heart first"
    );
    assert!(results.iter().any(|m| m.emoji.glyph() == "❤️"));
    assert!(results.iter().any(|m| m.emoji.glyph() == "♥️"));
    assert!(
        results.iter().any(|m| m.emoji.glyph() == "♡"),
        "text symbols too"
    );
}

#[test]
fn finds_flags_by_country() {
    for (query, glyph) in [
        ("germany", "🇩🇪"),
        ("germany flag", "🇩🇪"),
        ("flag germ", "🇩🇪"),
        ("flag japan", "🇯🇵"),
        ("united states", "🇺🇸"),
        ("scotland", "🏴󠁧󠁢󠁳󠁣󠁴󠁿"),
    ] {
        assert_eq!(top(query).emoji.glyph(), glyph, "{query}");
    }
    // Names that start with the query ("Japanese castle") rank first, by design.
    assert!(position("japan", "🇯🇵", 30).is_some());
    let flags = index().search("flag", 300);
    assert!(flags.len() >= 270);
}

#[test]
fn finds_keycaps_and_zwj_sequences() {
    let keycaps = glyphs("keycap", 20);
    assert_eq!(&keycaps[..3], ["#️⃣", "*️⃣", "0️⃣"]);
    assert!(keycaps.contains(&"🔟"));
    assert_eq!(top("technologist").emoji.glyph(), "🧑‍💻");
    assert!(position("technologist", "👩‍💻", 3).is_some());
    assert!(position("woman tech", "👩‍💻", 1).is_some());
    assert_eq!(top("tech woman").emoji.glyph(), "👩‍💻");
    assert_eq!(top("woman detective").emoji.glyph(), "🕵️‍♀️");
    assert_eq!(top("kiss woman man").emoji.glyph(), "👩‍❤️‍💋‍👨");
    assert_eq!(top("family adult adult child").emoji.glyph(), "🧑‍🧑‍🧒");
}

#[test]
fn pasting_an_emoji_finds_it() {
    for glyph in [
        "😀",
        "👍",
        "❤️",
        "🇩🇪",
        "👩‍💻",
        "#️⃣",
        "🏳️‍🌈",
        "🏴󠁧󠁢󠁥󠁮󠁧󠁿",
        "→",
        "€",
        "⌘",
    ] {
        let first = top(glyph);
        assert_eq!(first.emoji.glyph(), glyph);
        assert_eq!(first.glyph, glyph);
        assert_eq!(first.kind, MatchKind::Glyph);
    }
    // Without the emoji presentation selector, and with surrounding space.
    assert_eq!(top("❤").emoji.glyph(), "❤️");
    assert_eq!(top(" ♥ ").emoji.glyph(), "♥️");
    assert_eq!(top("#\u{20E3}").emoji.glyph(), "#️⃣");
    // Skin tone variants find their base emoji and report the variant.
    let toned = top("👍🏽");
    assert_eq!((toned.emoji.glyph(), toned.glyph), ("👍", "👍🏽"));
    let mixed = top("🧑🏻‍🤝‍🧑🏿");
    assert_eq!((mixed.emoji.glyph(), mixed.glyph), ("🧑‍🤝‍🧑", "🧑🏻‍🤝‍🧑🏿"));
    let handshake = top("🫱🏼‍🫲🏾");
    assert_eq!(handshake.emoji.glyph(), "🤝");
    // Toned sequence without its selector: 🕵🏻‍♀ (U+FE0F missing after ♀).
    assert_eq!(top("🕵🏻‍♀").emoji.glyph(), "🕵️‍♀️");
    // Several emoji are not one glyph.
    assert!(
        index()
            .search("😀😀", 5)
            .iter()
            .all(|m| m.kind != MatchKind::Glyph)
    );
}

#[test]
fn get_finds_records_by_any_sequence() {
    let index = index();
    assert_eq!(
        index.get("👍🏿").map(spellbar_emoji::Emoji::glyph),
        Some("👍")
    );
    assert_eq!(index.get("❤").map(spellbar_emoji::Emoji::glyph), Some("❤️"));
    assert_eq!(
        index.get("☝🏻").map(spellbar_emoji::Emoji::glyph),
        Some("☝️")
    );
    assert_eq!(index.get("a"), None);
    assert_eq!(index.get(""), None);
    assert_eq!(
        index.get("🏻"),
        None,
        "a lone modifier is a component, not an emoji"
    );
}

#[test]
fn finds_symbols() {
    for (query, glyph) in [
        ("command", "⌘"),
        ("cmd", "⌘"),
        ("option", "⌥"),
        ("shift", "⇧"),
        ("control key", "⌃"),
        ("caps lock", "⇪"),
        ("euro", "€"),
        ("pound", "£"),
        ("bitcoin", "₿"),
        ("rupee", "₹"),
        ("not equal", "≠"),
        ("almost equal", "≈"),
        ("plus minus", "±"),
        ("infinity sign", "∞"),
        ("square root", "√"),
        ("em dash", "—"),
        ("en dash", "–"),
        ("ellipsis", "…"),
        ("pilcrow", "¶"),
        ("section", "§"),
        ("alpha", "α"),
        ("capital omega", "Ω"),
        ("check mark", "✔️"),
        ("ballot x", "✗"),
        ("one half", "½"),
        ("1/2", "½"),
        ("superscript two", "²"),
        ("subscript two", "₂"),
        ("degree", "°"),
    ] {
        assert_eq!(top(query).emoji.glyph(), glyph, "{query}");
    }
    assert!(position("check mark", "✓", 3).is_some());
    assert!(position("approximately", "≈", 3).is_some());
    let arrows = index().search("arrow", 100);
    assert!(arrows.iter().any(|m| m.emoji.glyph() == "→"));
    assert!(arrows.iter().any(|m| m.emoji.glyph() == "➡️"));
    assert!(arrows.iter().filter(|m| !m.emoji.is_emoji()).count() >= 10);
}

#[test]
fn fuzzy_matches_typos_and_abbreviations() {
    let thumbs = index().search("thmbs up", 5);
    assert_eq!(thumbs[0].emoji.glyph(), "👍");
    assert_eq!(thumbs[0].kind, MatchKind::Fuzzy);
    assert_eq!(top("germny").emoji.glyph(), "🇩🇪");
    assert_eq!(top("comand").emoji.glyph(), "⌘");
    assert_eq!(top("wmn tech").emoji.glyph(), "👩‍💻");
    // Scattered characters do not count.
    assert!(index().search("xqzv", 10).is_empty());
    assert!(index().search("qqqqqq", 10).is_empty());
}

#[test]
fn filters_results() {
    let index = index();
    let all = index.search("face", 500);
    let old = index.search_filtered("face", 500, |e| e.version().is_some_and(|v| v.major < 13));
    assert!(!old.is_empty() && old.len() < all.len());
    assert!(
        old.iter()
            .all(|m| m.emoji.version().is_some_and(|v| v.major < 13))
    );
    let symbols = index.search_filtered("arrow", 50, |e| !e.is_emoji());
    assert!(!symbols.is_empty() && symbols.iter().all(|m| !m.emoji.is_emoji()));
    assert!(
        index
            .search_filtered("👍", 5, |e| e.glyph() != "👍")
            .is_empty()
    );
}

#[test]
fn empty_and_degenerate_queries() {
    let index = index();
    assert!(index.search("", 10).is_empty());
    assert!(index.search("   ", 10).is_empty());
    assert!(index.search("\u{FE0F}", 10).is_empty());
    assert!(index.search("thumbs up", 0).is_empty());
    assert!(
        index
            .search(&"a".repeat(spellbar_emoji::MAX_QUERY_LEN + 1), 10)
            .is_empty()
    );
    assert!(index.search("zzzzzzzzzzzzzzzz", 10).is_empty());
    assert_eq!(index.search("a", 10).len(), 10);
}
