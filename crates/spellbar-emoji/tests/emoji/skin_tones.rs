//! Skin tone variants.

use spellbar_emoji::{SkinTone, SkinToneSupport};

use crate::index;

fn emoji(glyph: &str) -> &'static spellbar_emoji::Emoji {
    index()
        .get(glyph)
        .unwrap_or_else(|| panic!("missing {glyph}"))
}

#[test]
fn single_person_emoji_have_five_tones() {
    let thumbs = emoji("👍");
    assert_eq!(thumbs.skin_tone_support(), SkinToneSupport::Uniform);
    let variants: Vec<_> = thumbs.skin_tone_variants().collect();
    assert_eq!(
        variants,
        [
            (SkinTone::Light, "👍🏻"),
            (SkinTone::MediumLight, "👍🏼"),
            (SkinTone::Medium, "👍🏽"),
            (SkinTone::MediumDark, "👍🏾"),
            (SkinTone::Dark, "👍🏿"),
        ]
    );
    assert_eq!(thumbs.with_skin_tone(SkinTone::Default), "👍");
    assert_eq!(thumbs.with_skin_tone(SkinTone::Dark), "👍🏿");
    // Two tones on a one-person emoji: the first applies.
    assert_eq!(
        thumbs.with_skin_tones(SkinTone::Light, SkinTone::Dark),
        "👍🏻"
    );
}

#[test]
fn tones_go_where_unicode_puts_them() {
    // The emoji presentation selector is replaced by the modifier.
    assert_eq!(emoji("☝️").with_skin_tone(SkinTone::Medium), "☝🏽");
    assert_eq!(emoji("🖐️").with_skin_tone(SkinTone::Light), "🖐🏻");
    // ZWJ sequences: the modifier follows the person.
    assert_eq!(emoji("👩‍💻").with_skin_tone(SkinTone::MediumDark), "👩🏾‍💻");
    assert_eq!(emoji("🕵️‍♀️").with_skin_tone(SkinTone::Dark), "🕵🏿‍♀️");
}

#[test]
fn two_person_emoji_have_a_tone_per_person() {
    let hands = emoji("🧑‍🤝‍🧑");
    assert_eq!(hands.skin_tone_support(), SkinToneSupport::PerPerson);
    assert_eq!(hands.with_skin_tone(SkinTone::Medium), "🧑🏽‍🤝‍🧑🏽");
    assert_eq!(hands.with_skin_tones(SkinTone::Light, SkinTone::Dark), "🧑🏻‍🤝‍🧑🏿");
    assert_eq!(hands.skin_tone_variants().count(), 5);
    assert_eq!(hands.sequences().count(), 26);

    let handshake = emoji("🤝");
    assert_eq!(handshake.skin_tone_support(), SkinToneSupport::PerPerson);
    assert_eq!(handshake.with_skin_tone(SkinTone::Light), "🤝🏻");
    assert_eq!(
        handshake.with_skin_tones(SkinTone::MediumLight, SkinTone::MediumDark),
        "🫱🏼‍🫲🏾"
    );

    let kiss = emoji("💏");
    assert_eq!(kiss.with_skin_tone(SkinTone::Dark), "💏🏿");
    assert_eq!(
        kiss.with_skin_tones(SkinTone::Light, SkinTone::Medium),
        "🧑🏻‍❤️‍💋‍🧑🏽"
    );
    let couple = emoji("👩‍❤️‍👨");
    assert_eq!(
        couple.with_skin_tones(SkinTone::Dark, SkinTone::Light),
        "👩🏿‍❤️‍👨🏻"
    );
}

#[test]
fn half_toned_requests_apply_the_tone_to_both() {
    let hands = emoji("🧑‍🤝‍🧑");
    assert_eq!(
        hands.with_skin_tones(SkinTone::Default, SkinTone::Dark),
        "🧑🏿‍🤝‍🧑🏿"
    );
    assert_eq!(
        hands.with_skin_tones(SkinTone::Light, SkinTone::Default),
        "🧑🏻‍🤝‍🧑🏻"
    );
    assert_eq!(
        hands.with_skin_tones(SkinTone::Default, SkinTone::Default),
        "🧑‍🤝‍🧑"
    );
}

#[test]
fn emoji_without_tones_fall_back_to_the_default() {
    for glyph in ["😀", "🇩🇪", "❤️", "€", "🧑‍🧑‍🧒"] {
        let e = emoji(glyph);
        assert_eq!(e.skin_tone_support(), SkinToneSupport::None);
        assert_eq!(e.skin_tone_variants().count(), 0);
        for tone in SkinTone::ALL {
            assert_eq!(e.with_skin_tone(tone), glyph);
            assert_eq!(e.with_skin_tones(tone, SkinTone::Dark), glyph);
        }
    }
}

#[test]
fn every_tone_variant_uses_its_modifier() {
    let mut uniform = 0;
    let mut per_person = 0;
    for e in index().all() {
        match e.skin_tone_support() {
            SkinToneSupport::None => continue,
            SkinToneSupport::Uniform => uniform += 1,
            SkinToneSupport::PerPerson => per_person += 1,
        }
        for first in SkinTone::MODIFIED {
            for second in SkinTone::MODIFIED {
                let variant = e.with_skin_tones(first, second);
                assert_ne!(variant, e.glyph());
                let modifiers: Vec<SkinTone> = variant
                    .chars()
                    .filter_map(SkinTone::from_modifier)
                    .collect();
                let expected: &[SkinTone] = match e.skin_tone_support() {
                    SkinToneSupport::PerPerson if first != second || modifiers.len() == 2 => {
                        &[first, second]
                    }
                    _ => &[first],
                };
                assert_eq!(modifiers, expected, "{} {first:?} {second:?}", e.name());
            }
        }
    }
    // 17 two-person sequences with a 5 x 5 grid, plus kiss and couple with heart, whose
    // mixed tones Unicode lists under "person, person".
    assert_eq!((uniform, per_person), (313, 19));
}

#[test]
fn tone_metadata() {
    assert_eq!(SkinTone::default(), SkinTone::Default);
    assert_eq!(SkinTone::Default.modifier(), None);
    for tone in SkinTone::MODIFIED {
        let modifier = tone.modifier().expect("modifier");
        assert_eq!(SkinTone::from_modifier(modifier), Some(tone));
        assert!(tone.name().ends_with("skin tone"));
    }
    assert_eq!(SkinTone::MediumDark.to_string(), "medium-dark skin tone");
    assert_eq!(SkinTone::from_modifier('a'), None);
}
