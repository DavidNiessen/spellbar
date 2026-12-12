//! The embedded data: counts, groups, versions and invariants.

use std::collections::HashSet;

use spellbar_emoji::{EmojiVersion, Group, SkinToneSupport};

use crate::index;

#[test]
fn has_the_full_emoji_set_and_the_symbols() {
    let index = index();
    assert_eq!(index.emoji_version(), "18.0");
    assert_eq!(index.cldr_version(), "49.0.0");
    let emoji = index.all().iter().filter(|e| e.is_emoji()).count();
    let symbols = index.all().len() - emoji;
    // Emoji 18.0 has 3,963 fully-qualified sequences; 1,923 without skin tone variants.
    assert_eq!(emoji, 1_923);
    let sequences: usize = index
        .all()
        .iter()
        .filter(|e| e.is_emoji())
        .map(|e| e.sequences().count())
        .sum();
    assert_eq!(sequences, 3_963);
    assert!((300..=500).contains(&symbols), "{symbols} symbols");
    assert_eq!(index.len(), index.all().len());
    assert!(!index.is_empty());
}

#[test]
fn groups_are_in_display_order_and_cover_everything() {
    let index = index();
    let groups: Vec<Group> = index.by_group().map(|(group, _)| group).collect();
    assert_eq!(groups, Group::ALL);
    let total: usize = index.by_group().map(|(_, emoji)| emoji.len()).sum();
    assert_eq!(total, index.len());
    for (group, emoji) in index.by_group() {
        assert!(!emoji.is_empty(), "{group} is empty");
        assert!(emoji.iter().all(|e| e.group() == group));
        assert_eq!(index.group(group), emoji);
        assert_eq!(group.is_emoji(), group != Group::TextSymbols);
    }
    let smileys = index.group(Group::SmileysEmotion);
    assert_eq!(smileys[0].glyph(), "😀");
    assert_eq!(smileys[0].subgroup(), "face-smiling");
    let flags = index.group(Group::Flags);
    assert_eq!(flags[0].glyph(), "🏁");
    assert_eq!(
        index.group(Group::TextSymbols)[0].subgroup(),
        "arrow",
        "symbols keep the curated order"
    );
}

#[test]
fn group_names_round_trip() {
    for group in Group::ALL {
        assert_eq!(Group::from_name(group.name()), Some(group));
        assert_eq!(group.to_string(), group.name());
    }
    assert_eq!(Group::PeopleBody.name(), "People & Body");
    assert_eq!(Group::from_name("Component"), None);
}

#[test]
fn every_record_is_well_formed() {
    let mut glyphs = HashSet::new();
    for emoji in index().all() {
        assert!(glyphs.insert(emoji.glyph()), "duplicate {}", emoji.glyph());
        assert!(!emoji.name().is_empty());
        assert!(!emoji.subgroup().is_empty());
        assert_eq!(emoji.name().trim(), emoji.name());
        for keyword in emoji.keywords() {
            assert!(
                !keyword.is_empty() && keyword.trim() == *keyword,
                "{keyword:?}"
            );
            assert_ne!(
                *keyword,
                emoji.name(),
                "the name is not repeated as a keyword"
            );
        }
        assert_eq!(
            emoji.is_emoji(),
            emoji.version().is_some(),
            "{}",
            emoji.name()
        );
        if !emoji.is_emoji() {
            assert_eq!(emoji.skin_tone_support(), SkinToneSupport::None);
            assert!(!emoji.glyph().contains('\u{FE0F}'));
        }
        // Every sequence, tone variants included, finds its record.
        for sequence in emoji.sequences() {
            assert_eq!(index().get(sequence), Some(emoji), "{sequence}");
        }
    }
}

#[test]
fn versions_and_subgroups() {
    let index = index();
    let grinning = index.get("😀").expect("grinning face");
    assert_eq!(grinning.version(), Some(EmojiVersion::new(1, 0)));
    let technologist = index.get("👩‍💻").expect("woman technologist");
    assert_eq!(technologist.version(), Some(EmojiVersion::new(4, 0)));
    assert_eq!(technologist.subgroup(), "person-role");
    assert_eq!(technologist.group(), Group::PeopleBody);
    let pickle = index.get("🫝").expect("Emoji 18.0");
    assert_eq!(pickle.name(), "pickle");
    assert_eq!(pickle.version(), Some(EmojiVersion::new(18, 0)));
    assert_eq!(
        pickle.version().map(|v| v.to_string()).as_deref(),
        Some("18.0")
    );
    assert_eq!(
        index.get("❤️").and_then(spellbar_emoji::Emoji::version),
        Some(EmojiVersion::new(0, 6))
    );
    assert!(EmojiVersion::new(0, 7) < EmojiVersion::new(1, 0));
    assert!(EmojiVersion::new(15, 1) < EmojiVersion::new(16, 0));
    assert_eq!(EmojiVersion::parse("15.1"), Some(EmojiVersion::new(15, 1)));
    assert_eq!(EmojiVersion::parse("15"), None);
    assert_eq!(
        index.get("€").and_then(spellbar_emoji::Emoji::version),
        None
    );
}

#[test]
fn names_and_keywords_come_from_cldr() {
    let index = index();
    let thumbs = index.get("👍").expect("thumbs up");
    assert_eq!(thumbs.name(), "thumbs up");
    assert!(thumbs.keywords().contains(&"+1"));
    let germany = index.get("🇩🇪").expect("flag");
    assert_eq!(germany.name(), "flag: Germany");
    assert_eq!(germany.subgroup(), "country-flag");
    let england = index.get("🏴󠁧󠁢󠁥󠁮󠁧󠁿").expect("subdivision flag");
    assert_eq!(england.name(), "flag: England");
    let keycap = index.get("#️⃣").expect("keycap");
    assert_eq!(keycap.name(), "keycap: #");
    // Text symbols: CLDR name, curated name, or the Unicode character name.
    assert_eq!(
        index.get("€").map(spellbar_emoji::Emoji::name),
        Some("euro")
    );
    assert_eq!(
        index.get("⌘").map(spellbar_emoji::Emoji::name),
        Some("command key")
    );
    let command = index.get("⌘").expect("command");
    assert!(command.keywords().contains(&"place of interest sign"));
    assert_eq!(
        index.get("≠").map(spellbar_emoji::Emoji::name),
        Some("not equal")
    );
}

#[test]
fn symbols_are_not_emoji() {
    let index = index();
    for glyph in [
        "→", "⇧", "⌘", "⌥", "⌃", "≠", "≈", "±", "×", "÷", "√", "∞", "∑", "€", "£", "¥", "₹", "₿",
        "—", "–", "…", "«", "»", "¶", "§", "α", "Ω", "✓", "✗", "½", "²", "₂",
    ] {
        let symbol = index
            .get(glyph)
            .unwrap_or_else(|| panic!("missing {glyph}"));
        assert_eq!(symbol.group(), Group::TextSymbols, "{glyph}");
        assert!(!symbol.is_emoji());
    }
    // Characters that are emoji stay in the emoji groups, once.
    for glyph in ["➡️", "✔️", "©️", "™️", "↔️", "♥️"] {
        let emoji = index
            .get(glyph)
            .unwrap_or_else(|| panic!("missing {glyph}"));
        assert!(emoji.is_emoji(), "{glyph}");
    }
}
