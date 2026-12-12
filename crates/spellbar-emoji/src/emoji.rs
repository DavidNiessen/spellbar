//! The emoji and symbol records and the types that describe them.

use std::fmt;

/// A top-level category, as used for browsing.
///
/// The first nine are the emoji groups of Unicode's `emoji-test.txt`, in its order. The last
/// one holds the curated text symbols, which are not emoji.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "camelCase")
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[non_exhaustive]
pub enum Group {
    /// Faces, hearts and other emotions.
    SmileysEmotion,
    /// People, hands, body parts, roles, families.
    PeopleBody,
    /// Animals and plants.
    AnimalsNature,
    /// Food and drink.
    FoodDrink,
    /// Places, buildings, transport, weather, time.
    TravelPlaces,
    /// Events, sports, games, arts.
    Activities,
    /// Clothing, music, devices, tools and other objects.
    Objects,
    /// Emoji symbols: signs, arrows, zodiac, keycaps, geometric shapes.
    Symbols,
    /// Country, regional and other flags.
    Flags,
    /// Text symbols that are not emoji: arrows, math, currency, punctuation, Greek letters,
    /// keyboard keys, fractions, superscripts and more.
    TextSymbols,
}

impl Group {
    /// Every group in display order.
    pub const ALL: [Self; 10] = [
        Self::SmileysEmotion,
        Self::PeopleBody,
        Self::AnimalsNature,
        Self::FoodDrink,
        Self::TravelPlaces,
        Self::Activities,
        Self::Objects,
        Self::Symbols,
        Self::Flags,
        Self::TextSymbols,
    ];

    /// The English display name, as in `emoji-test.txt` ("Smileys & Emotion").
    pub const fn name(self) -> &'static str {
        match self {
            Self::SmileysEmotion => "Smileys & Emotion",
            Self::PeopleBody => "People & Body",
            Self::AnimalsNature => "Animals & Nature",
            Self::FoodDrink => "Food & Drink",
            Self::TravelPlaces => "Travel & Places",
            Self::Activities => "Activities",
            Self::Objects => "Objects",
            Self::Symbols => "Symbols",
            Self::Flags => "Flags",
            Self::TextSymbols => "Text Symbols",
        }
    }

    /// The group with this display name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|group| group.name() == name)
    }

    /// True for the emoji groups, false for [`Group::TextSymbols`].
    pub const fn is_emoji(self) -> bool {
        !matches!(self, Self::TextSymbols)
    }
}

impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A skin tone, applied with the Fitzpatrick modifiers U+1F3FB to U+1F3FF.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum SkinTone {
    /// No modifier: the yellow default.
    #[default]
    Default,
    /// Fitzpatrick type 1–2, U+1F3FB.
    Light,
    /// Fitzpatrick type 3, U+1F3FC.
    MediumLight,
    /// Fitzpatrick type 4, U+1F3FD.
    Medium,
    /// Fitzpatrick type 5, U+1F3FE.
    MediumDark,
    /// Fitzpatrick type 6, U+1F3FF.
    Dark,
}

impl SkinTone {
    /// Every tone, the default first, then lightest to darkest.
    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::Light,
        Self::MediumLight,
        Self::Medium,
        Self::MediumDark,
        Self::Dark,
    ];

    /// The five tones that have a modifier, lightest first.
    pub const MODIFIED: [Self; 5] = [
        Self::Light,
        Self::MediumLight,
        Self::Medium,
        Self::MediumDark,
        Self::Dark,
    ];

    /// The modifier character, `None` for [`SkinTone::Default`].
    pub const fn modifier(self) -> Option<char> {
        match self {
            Self::Default => None,
            Self::Light => Some('\u{1F3FB}'),
            Self::MediumLight => Some('\u{1F3FC}'),
            Self::Medium => Some('\u{1F3FD}'),
            Self::MediumDark => Some('\u{1F3FE}'),
            Self::Dark => Some('\u{1F3FF}'),
        }
    }

    /// The tone of a modifier character.
    pub const fn from_modifier(c: char) -> Option<Self> {
        match c {
            '\u{1F3FB}' => Some(Self::Light),
            '\u{1F3FC}' => Some(Self::MediumLight),
            '\u{1F3FD}' => Some(Self::Medium),
            '\u{1F3FE}' => Some(Self::MediumDark),
            '\u{1F3FF}' => Some(Self::Dark),
            _ => None,
        }
    }

    /// The CLDR name ("medium-dark skin tone"), or "default skin tone".
    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "default skin tone",
            Self::Light => "light skin tone",
            Self::MediumLight => "medium-light skin tone",
            Self::Medium => "medium skin tone",
            Self::MediumDark => "medium-dark skin tone",
            Self::Dark => "dark skin tone",
        }
    }

    /// 0 to 4 for the modified tones, lightest first.
    pub(crate) const fn index(self) -> Option<usize> {
        match self {
            Self::Default => None,
            Self::Light => Some(0),
            Self::MediumLight => Some(1),
            Self::Medium => Some(2),
            Self::MediumDark => Some(3),
            Self::Dark => Some(4),
        }
    }
}

impl fmt::Display for SkinTone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Which skin tone variants an emoji has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "camelCase")
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum SkinToneSupport {
    /// No variants (most emoji, every text symbol).
    #[default]
    None,
    /// One tone for the whole emoji: a person, a hand, a role ("👍🏽", "👩🏽‍💻").
    Uniform,
    /// Two people or hands that can each have their own tone ("🧑🏻‍🤝‍🧑🏿", "🫱🏼‍🫲🏾"), or
    /// both the same one.
    PerPerson,
}

/// The emoji version that introduced an emoji ("E15.1" in `emoji-test.txt`). Emoji 0.6 and
/// 0.7 are the sets from before the first emoji version (Unicode 6.0 and 7.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct EmojiVersion {
    /// Major version, 0 for the pre-standard sets.
    pub major: u8,
    /// Minor version.
    pub minor: u8,
}

impl EmojiVersion {
    /// Creates a version.
    pub const fn new(major: u8, minor: u8) -> Self {
        Self { major, minor }
    }

    /// Parses "15.1".
    pub fn parse(text: &str) -> Option<Self> {
        let (major, minor) = text.split_once('.')?;
        Some(Self::new(major.parse().ok()?, minor.parse().ok()?))
    }
}

impl fmt::Display for EmojiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// One emoji or text symbol.
///
/// Emoji are fully-qualified sequences in their default (no skin tone) form; their tone
/// variants are reached with [`Emoji::with_skin_tone`] and [`Emoji::with_skin_tones`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "camelCase")
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Emoji {
    pub(crate) glyph: &'static str,
    pub(crate) name: &'static str,
    pub(crate) keywords: Box<[&'static str]>,
    pub(crate) group: Group,
    pub(crate) subgroup: &'static str,
    pub(crate) version: Option<EmojiVersion>,
    pub(crate) skin_tones: SkinToneSupport,
    /// Empty, 5 uniform variants, or a 5 x 5 grid (first person's tone by second person's
    /// tone, the diagonal being the uniform ones).
    #[cfg_attr(feature = "serde", serde(skip))]
    #[cfg_attr(feature = "specta", specta(skip))]
    pub(crate) variants: Box<[&'static str]>,
}

impl Emoji {
    /// The text to insert, with emoji presentation selectors where Unicode requires them
    /// ("❤️" is U+2764 U+FE0F).
    pub fn glyph(&self) -> &'static str {
        self.glyph
    }

    /// The CLDR short name in English ("thumbs up", "flag: Germany"); for text symbols
    /// without one, a curated name or the lower-cased Unicode character name.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The CLDR keywords in English, without the name itself.
    pub fn keywords(&self) -> &[&'static str] {
        &self.keywords
    }

    /// The group.
    pub fn group(&self) -> Group {
        self.group
    }

    /// The subgroup: the `emoji-test.txt` subgroup for emoji ("face-smiling", "hand-fingers-
    /// closed"), or a curated one for text symbols ("arrow", "math", "currency").
    pub fn subgroup(&self) -> &'static str {
        self.subgroup
    }

    /// The emoji version that introduced it; `None` for text symbols.
    pub fn version(&self) -> Option<EmojiVersion> {
        self.version
    }

    /// True for emoji, false for text symbols.
    pub fn is_emoji(&self) -> bool {
        self.group.is_emoji()
    }

    /// Which skin tone variants exist.
    pub fn skin_tone_support(&self) -> SkinToneSupport {
        self.skin_tones
    }

    /// The variant with one tone for the whole emoji (for two people, both get the tone).
    /// Returns the default glyph for [`SkinTone::Default`] or when the emoji has no tones.
    pub fn with_skin_tone(&self, tone: SkinTone) -> &'static str {
        self.with_skin_tones(tone, tone)
    }

    /// The variant with a tone for each of two people or hands, for
    /// [`SkinToneSupport::PerPerson`] emoji. For emoji with one person, the first tone
    /// applies. When only one of the tones is [`SkinTone::Default`], the other applies to
    /// both people, since Unicode defines no half-toned sequences. Falls back to the default
    /// glyph when the emoji has no tones.
    pub fn with_skin_tones(&self, first: SkinTone, second: SkinTone) -> &'static str {
        let (first, second) = match (first.index(), second.index()) {
            (None, None) => return self.glyph,
            (Some(a), None) | (None, Some(a)) => (a, a),
            (Some(a), Some(b)) => (a, b),
        };
        let found = match self.skin_tones {
            SkinToneSupport::None => None,
            SkinToneSupport::Uniform => self.variants.get(first),
            SkinToneSupport::PerPerson => self.variants.get(first * 5 + second),
        };
        found.copied().unwrap_or(self.glyph)
    }

    /// The five uniform skin tone variants, lightest first; empty when there are none.
    pub fn skin_tone_variants(&self) -> impl ExactSizeIterator<Item = (SkinTone, &'static str)> {
        let count = if self.skin_tones == SkinToneSupport::None {
            0
        } else {
            SkinTone::MODIFIED.len()
        };
        SkinTone::MODIFIED[..count]
            .iter()
            .map(|&tone| (tone, self.with_skin_tone(tone)))
    }

    /// Every sequence of this emoji: the default glyph, then the tone variants (for
    /// [`SkinToneSupport::PerPerson`], the 5 x 5 grid in first-person-major order).
    pub fn sequences(&self) -> impl Iterator<Item = &'static str> {
        std::iter::once(self.glyph).chain(self.variants.iter().copied())
    }
}
