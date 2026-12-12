//! "Search Emoji & Symbols" (EMOJI-1): a grid of every emoji and text symbol, searched with
//! the emoji index's own ranking, browsable by category, with skin tone variants.
//!
//! Emoji newer than the system's emoji font would show as empty boxes. The bar measures what
//! its font draws with one [probe](version_probes) per emoji version and reports the newest
//! version it can show ([`set_supported_version`]); the picker leaves out anything newer.

use std::sync::atomic::{AtomicU16, Ordering};

use spellbar_core::protocol::{
    ActionSpec as Action, EmptyView, GridContent, GridItem, GridSection, GridView, Icon, SearchBar,
    SearchDropdown, View,
};
use spellbar_core::providers::Command;
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, DropdownOption, Outcome, ViewController,
};
use spellbar_emoji::{Emoji, EmojiIndex, EmojiVersion, Group, SkinTone, SkinToneSupport};

/// Most tiles shown for a query. More would only be noise: results are ranked.
const MAX_RESULTS: usize = 240;
/// Tiles per line.
const COLUMNS: u8 = 8;
/// Dropdown value for every category.
const ALL: &str = "all";

const PASTE: &str = "paste";
const COPY: &str = "copy";
const COPY_NAME: &str = "copy-name";
/// Prefix of the actions that paste a skin tone variant: `paste-tone-medium`.
const PASTE_TONE: &str = "paste-tone-";

/// The newest emoji version the system font draws, as `major << 8 | minor`; `u16::MAX`
/// until the bar reports it, so nothing is hidden on a guess.
static SUPPORTED: AtomicU16 = AtomicU16::new(u16::MAX);

/// Records the newest emoji version the bar's font can draw; `None` shows every emoji.
pub fn set_supported_version(version: Option<EmojiVersion>) {
    let packed = version.map_or(u16::MAX, |v| u16::from(v.major) << 8 | u16::from(v.minor));
    SUPPORTED.store(packed, Ordering::Relaxed);
    log::info!(
        "emoji picker shows emoji up to version {}",
        version.map_or_else(|| "any".to_owned(), |v| v.to_string())
    );
}

/// Whether the system font can draw `emoji`. Text symbols and the pre-standard sets always
/// can.
fn drawable(emoji: &Emoji) -> bool {
    let supported = SUPPORTED.load(Ordering::Relaxed);
    emoji
        .version()
        .is_none_or(|v| (u16::from(v.major) << 8 | u16::from(v.minor)) <= supported)
}

/// Every color emoji font in use draws the emoji up to this version (2017), so it is not
/// probed: its probe is a plain smiley that also tells whether measuring works at all.
const BASELINE: EmojiVersion = EmojiVersion::new(5, 0);

/// Emoji to test the system font with, oldest version first: the [`BASELINE`] smiley, then
/// one emoji per newer version. Colorful single code points are preferred: a missing emoji
/// draws as a monochrome box, and a font that lacks a sequence may still draw its parts.
pub fn version_probes() -> Vec<(EmojiVersion, &'static str)> {
    // Lower is better: single code points, then faces, people, animals and food, which every
    // font draws in color.
    let rank = |emoji: &Emoji| {
        let simple = emoji.glyph().chars().filter(|c| *c != '\u{FE0F}').count() == 1;
        let colorful = matches!(
            emoji.group(),
            Group::SmileysEmotion | Group::PeopleBody | Group::AnimalsNature | Group::FoodDrink
        );
        (!simple, !colorful)
    };
    let mut probes: Vec<(EmojiVersion, &'static Emoji)> = Vec::new();
    for emoji in EmojiIndex::global().all() {
        let Some(version) = emoji.version().filter(|v| *v > BASELINE) else {
            continue;
        };
        match probes.iter_mut().find(|(v, _)| *v == version) {
            None => probes.push((version, emoji)),
            Some(probe) if rank(emoji) < rank(probe.1) => probe.1 = emoji,
            Some(_) => {}
        }
    }
    probes.sort_unstable_by_key(|(version, _)| *version);
    std::iter::once((BASELINE, "\u{1F600}"))
        .chain(
            probes
                .into_iter()
                .map(|(version, emoji)| (version, emoji.glyph())),
        )
        .collect()
}

/// The command that opens the picker.
pub fn command() -> Command {
    Command::new(
        "emoji",
        "Search Emoji & Symbols",
        |_: &str, _: &ActionContext| Ok(Outcome::Push(Box::new(EmojiPicker::default()))),
    )
    .with_subtitle("Find, paste and copy emoji and special characters")
    .with_icon(Icon::Glyph {
        name: "smile".into(),
    })
    .with_keywords(&[
        "emoji",
        "emoticons",
        "smiley",
        "symbols",
        "special characters",
        "character map",
        "unicode",
    ])
    .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
}

/// The picker's state: the chosen category.
#[derive(Debug, Default)]
pub struct EmojiPicker {
    category: Option<Group>,
}

impl EmojiPicker {
    fn accepts(&self, emoji: &Emoji) -> bool {
        self.category.is_none_or(|group| emoji.group() == group) && drawable(emoji)
    }
}

impl ViewController for EmojiPicker {
    fn title(&self) -> String {
        "Search Emoji & Symbols".into()
    }

    fn render(&mut self, query: &str) -> View {
        let index = EmojiIndex::global();
        let sections = if query.trim().is_empty() {
            index
                .by_group()
                .filter(|(group, _)| self.category.is_none_or(|chosen| chosen == *group))
                .map(|(group, emoji)| GridSection {
                    title: Some(group.name().into()),
                    items: emoji
                        .iter()
                        .filter(|e| drawable(e))
                        .map(|e| tile(e, e.glyph()))
                        .collect(),
                })
                .filter(|section| !section.items.is_empty())
                .collect()
        } else {
            let items: Vec<GridItem> = index
                .search_filtered(query, MAX_RESULTS, |emoji| self.accepts(emoji))
                .into_iter()
                .map(|found| tile(found.emoji, found.glyph))
                .collect();
            vec![GridSection { title: None, items }]
        };
        GridView {
            search: SearchBar {
                placeholder: Some("Search emoji and symbols…".into()),
                filtering: false,
                dropdown: Some(SearchDropdown {
                    tooltip: "Category".into(),
                    options: std::iter::once(DropdownOption {
                        value: ALL.into(),
                        title: "All Categories".into(),
                    })
                    .chain(Group::ALL.iter().map(|group| DropdownOption {
                        value: group.name().into(),
                        title: group.name().into(),
                    }))
                    .collect(),
                    value: self.category.map_or(ALL, Group::name).into(),
                }),
            },
            columns: COLUMNS,
            sections,
            empty: Some(EmptyView {
                title: "No Emoji Found".into(),
                description: Some("Try another word, or paste an emoji to find its name.".into()),
                icon: Icon::Glyph {
                    name: "smile".into(),
                },
            }),
            loading: false,
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let emoji = EmojiIndex::global()
            .get(item_id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let outcome = match action_id {
            PASTE => ActionOutcome::PasteText {
                text: item_id.to_owned(),
            },
            COPY => ActionOutcome::CopyText {
                text: item_id.to_owned(),
            },
            COPY_NAME => ActionOutcome::CopyText {
                text: emoji.name().to_owned(),
            },
            other => {
                let tone = other
                    .strip_prefix(PASTE_TONE)
                    .and_then(tone_from_id)
                    .ok_or_else(|| ActionError::Unsupported {
                        item: item_id.to_owned(),
                        action: action_id.to_owned(),
                    })?;
                ActionOutcome::PasteText {
                    text: emoji.with_skin_tone(tone).to_owned(),
                }
            }
        };
        Ok(outcome.into())
    }

    fn set_dropdown(&mut self, value: &str) {
        self.category = Group::from_name(value);
    }
}

/// A tile for `emoji`, showing `glyph` (a pasted skin tone variant, or the emoji itself).
fn tile(emoji: &Emoji, glyph: &str) -> GridItem {
    let mut actions = vec![
        Action::new(PASTE, "Paste Emoji").with_shortcut("Enter"),
        Action::new(COPY, "Copy Emoji").with_shortcut("mod+Enter"),
        Action::new(COPY_NAME, "Copy Name").with_shortcut("mod+shift+c"),
    ];
    if emoji.skin_tone_support() == SkinToneSupport::Uniform {
        actions.extend(SkinTone::MODIFIED.into_iter().map(|tone| {
            Action::new(
                format!("{PASTE_TONE}{}", tone_id(tone)),
                format!(
                    "Paste {} ({})",
                    emoji.with_skin_tone(tone),
                    tone_label(tone)
                ),
            )
        }));
    }
    GridItem {
        id: glyph.to_owned(),
        content: GridContent::Text {
            text: glyph.to_owned(),
        },
        title: sentence_case(emoji.name()),
        subtitle: Some(emoji.group().name().to_owned()),
        keywords: Vec::new(),
        actions,
    }
}

fn tone_id(tone: SkinTone) -> &'static str {
    match tone {
        SkinTone::Light => "light",
        SkinTone::MediumLight => "medium-light",
        SkinTone::Medium => "medium",
        SkinTone::MediumDark => "medium-dark",
        SkinTone::Dark => "dark",
        SkinTone::Default => "default",
    }
}

fn tone_from_id(id: &str) -> Option<SkinTone> {
    SkinTone::MODIFIED
        .into_iter()
        .find(|&tone| tone_id(tone) == id)
}

fn tone_label(tone: SkinTone) -> &'static str {
    match tone {
        SkinTone::Light => "Light Skin Tone",
        SkinTone::MediumLight => "Medium-Light Skin Tone",
        SkinTone::Medium => "Medium Skin Tone",
        SkinTone::MediumDark => "Medium-Dark Skin Tone",
        SkinTone::Dark => "Dark Skin Tone",
        SkinTone::Default => "Default Skin Tone",
    }
}

/// "grinning face" → "Grinning face". CLDR names are lower case except for proper names.
fn sentence_case(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(view: View) -> GridView {
        match view {
            View::Grid(grid) => *grid,
            other => panic!("expected a grid, got {other:?}"),
        }
    }

    fn glyphs(view: &GridView) -> Vec<&str> {
        view.sections
            .iter()
            .flat_map(|s| s.items.iter().map(|i| i.id.as_str()))
            .collect()
    }

    #[test]
    fn browses_every_group_without_a_query() {
        let mut picker = EmojiPicker::default();
        let view = grid(picker.render(""));
        let titles: Vec<_> = view
            .sections
            .iter()
            .filter_map(|s| s.title.clone())
            .collect();
        assert_eq!(titles.len(), Group::ALL.len());
        assert_eq!(titles[0], "Smileys & Emotion");
        assert_eq!(view.sections[0].items[0].title, "Grinning face");
        assert!(!view.search.filtering, "the picker ranks results itself");
    }

    #[test]
    fn searches_with_the_emoji_ranking() {
        let mut picker = EmojiPicker::default();
        let view = grid(picker.render("thumbs up"));
        assert_eq!(view.sections.len(), 1);
        assert_eq!(glyphs(&view)[0], "👍");
        assert!(glyphs(&view).len() <= MAX_RESULTS);
    }

    #[test]
    fn the_category_dropdown_narrows_both_browsing_and_search() {
        let mut picker = EmojiPicker::default();
        picker.set_dropdown("Food & Drink");
        let view = grid(picker.render(""));
        assert_eq!(view.sections.len(), 1);
        assert_eq!(
            view.search.dropdown.as_ref().map(|d| d.value.as_str()),
            Some("Food & Drink")
        );
        let view = grid(picker.render("heart"));
        assert!(
            glyphs(&view).iter().all(|g| {
                EmojiIndex::global().get(g).map(Emoji::group) == Some(Group::FoodDrink)
            })
        );
        picker.set_dropdown(ALL);
        assert_eq!(grid(picker.render("")).sections.len(), Group::ALL.len());
    }

    #[test]
    fn pastes_copies_and_applies_skin_tones() {
        let mut picker = EmojiPicker::default();
        let context = ActionContext::default();
        let run = |picker: &mut EmojiPicker, action: &str| {
            picker
                .perform("👍", action, &context)
                .expect("perform")
                .into_action()
                .expect("an outcome")
        };
        assert_eq!(
            run(&mut picker, PASTE),
            ActionOutcome::PasteText {
                text: "👍".into()
            }
        );
        assert_eq!(
            run(&mut picker, COPY),
            ActionOutcome::CopyText {
                text: "👍".into()
            }
        );
        assert_eq!(
            run(&mut picker, COPY_NAME),
            ActionOutcome::CopyText {
                text: "thumbs up".into()
            }
        );
        assert_eq!(
            run(&mut picker, "paste-tone-medium"),
            ActionOutcome::PasteText {
                text: "👍🏽".into()
            }
        );
        assert!(picker.perform("👍", "paste-tone-blue", &context).is_err());
        assert!(picker.perform("not an emoji", PASTE, &context).is_err());
    }

    #[test]
    fn probes_cover_every_version_once_preferring_single_code_points() {
        let probes = version_probes();
        assert!(probes.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(probes[0], (BASELINE, "😀"));
        // Emoji 13.0 added single code points such as 🥲 as well as sequences.
        let v13 = probes
            .iter()
            .find(|(v, _)| *v == EmojiVersion::new(13, 0))
            .expect("13.0");
        assert_eq!(
            v13.1.chars().filter(|c| *c != '\u{FE0F}').count(),
            1,
            "{}",
            v13.1
        );
    }

    #[test]
    fn hides_emoji_newer_than_the_font() {
        let mut picker = EmojiPicker::default();
        let newest = version_probes().last().expect("probes").0;
        let count = |picker: &mut EmojiPicker| glyphs(&grid(picker.render(""))).len();
        let all = count(&mut picker);
        set_supported_version(Some(EmojiVersion::new(newest.major - 1, 0)));
        let fewer = count(&mut picker);
        let searched = glyphs(&grid(picker.render("face"))).len();
        set_supported_version(None);
        assert!(fewer < all, "{fewer} < {all}");
        assert!(searched > 0);
        assert_eq!(count(&mut picker), all);
    }

    #[test]
    fn only_emoji_with_skin_tones_offer_them() {
        let mut picker = EmojiPicker::default();
        let view = grid(picker.render("thumbs up"));
        let thumbs = &view.sections[0].items[0];
        assert_eq!(thumbs.actions.len(), 3 + SkinTone::MODIFIED.len());
        let view = grid(picker.render("pizza"));
        assert_eq!(view.sections[0].items[0].actions.len(), 3);
    }
}
