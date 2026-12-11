//! Decoding of the embedded data file.
//!
//! `data/emoji.tsv` is written by `tools/generate.mjs`. Every line is a tab-separated record
//! whose first field is its tag:
//!
//! | Tag | Fields | Meaning |
//! | --- | --- | --- |
//! | `@` | text | A comment |
//! | `@emoji`, `@cldr` | version | Versions of the sources |
//! | `G` | name | Starts a group ([`Group::name`]) |
//! | `S` | name | Starts a subgroup |
//! | `E` | glyph, name, version, keywords, variants | An emoji or symbol |
//!
//! Keywords are separated by `|`. The version is empty for text symbols. The optional
//! variants field holds 5 or 25 space-separated skin tone sequences.
//!
//! Decoding borrows every string from the embedded text, so it costs only the boxes of
//! keywords and variants.

use std::ops::Range;

use crate::emoji::{Emoji, EmojiVersion, Group, SkinToneSupport};

/// The generated data file.
pub(crate) const DATA: &str = include_str!("../data/emoji.tsv");

/// The decoded data file.
#[derive(Debug)]
pub(crate) struct Data {
    /// Every record in file order: CLDR order for emoji, then the text symbols.
    pub emoji: Vec<Emoji>,
    /// Each group with the range of its records in `emoji`, in file order.
    pub groups: Vec<(Group, Range<usize>)>,
    /// Emoji version of the source data.
    pub emoji_version: &'static str,
    /// CLDR version of the source data.
    pub cldr_version: &'static str,
}

/// Decodes [`DATA`].
///
/// # Panics
///
/// When the embedded file is malformed. It is generated, checked in and covered by tests, so
/// this cannot happen in a build that passed them.
pub(crate) fn decode() -> Data {
    decode_from(DATA).unwrap_or_else(|err| panic!("data/emoji.tsv is malformed: {err}"))
}

/// Decodes a data file; the error names the offending line.
pub(crate) fn decode_from(text: &'static str) -> Result<Data, String> {
    let mut data = Data {
        emoji: Vec::with_capacity(2_500),
        groups: Vec::with_capacity(Group::ALL.len()),
        emoji_version: "",
        cldr_version: "",
    };
    let mut group: Option<Group> = None;
    let mut subgroup: Option<&'static str> = None;
    for (number, line) in text.lines().enumerate() {
        let at = |message: &str| format!("line {}: {message}", number + 1);
        let mut fields = line.split('\t');
        match fields.next() {
            Some("" | "@") | None => {}
            Some("@emoji") => data.emoji_version = fields.next().unwrap_or_default(),
            Some("@cldr") => data.cldr_version = fields.next().unwrap_or_default(),
            Some("G") => {
                let name = fields.next().unwrap_or_default();
                let next = Group::from_name(name).ok_or_else(|| at("unknown group"))?;
                if data.groups.iter().any(|(g, _)| *g == next) {
                    return Err(at("group repeated"));
                }
                let start = data.emoji.len();
                data.groups.push((next, start..start));
                group = Some(next);
                subgroup = None;
            }
            Some("S") => subgroup = Some(fields.next().unwrap_or_default()),
            Some("E") => {
                let (Some(group), Some(subgroup)) = (group, subgroup) else {
                    return Err(at("record outside a group or subgroup"));
                };
                let record = record(fields, group, subgroup).map_err(|err| at(&err))?;
                data.emoji.push(record);
                if let Some((_, range)) = data.groups.last_mut() {
                    range.end = data.emoji.len();
                }
            }
            Some(other) => return Err(at(&format!("unknown tag {other:?}"))),
        }
    }
    if data.emoji.is_empty() || data.emoji_version.is_empty() || data.cldr_version.is_empty() {
        return Err("missing records or versions".to_owned());
    }
    Ok(data)
}

fn record(
    mut fields: impl Iterator<Item = &'static str>,
    group: Group,
    subgroup: &'static str,
) -> Result<Emoji, String> {
    let mut next = |what: &str| fields.next().ok_or_else(|| format!("missing {what}"));
    let glyph = next("glyph")?;
    let name = next("name")?;
    let version = next("version")?;
    let keywords = next("keywords")?;
    let variants = next("variants").unwrap_or_default();
    if glyph.is_empty() || name.is_empty() {
        return Err("empty glyph or name".to_owned());
    }
    let version = if version.is_empty() {
        None
    } else {
        Some(EmojiVersion::parse(version).ok_or("bad version")?)
    };
    let variants: Box<[&'static str]> = variants.split(' ').filter(|v| !v.is_empty()).collect();
    let skin_tones = match variants.len() {
        0 => SkinToneSupport::None,
        5 => SkinToneSupport::Uniform,
        25 => SkinToneSupport::PerPerson,
        n => return Err(format!("{n} skin tone variants")),
    };
    Ok(Emoji {
        glyph,
        name,
        keywords: keywords.split('|').filter(|k| !k.is_empty()).collect(),
        group,
        subgroup,
        version,
        skin_tones,
        variants,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_data_decodes() {
        let data = decode();
        assert_eq!(data.emoji_version, "18.0");
        assert_eq!(data.cldr_version, "49.0.0");
        let groups: Vec<Group> = data.groups.iter().map(|(g, _)| *g).collect();
        assert_eq!(groups, Group::ALL);
        assert_eq!(
            data.groups.last().map(|(_, r)| r.end),
            Some(data.emoji.len())
        );
        for window in data.groups.windows(2) {
            assert_eq!(window[0].1.end, window[1].1.start);
        }
    }

    #[test]
    fn malformed_data_is_reported_with_its_line() {
        let error = |text| decode_from(text).err();
        assert_eq!(
            error("@emoji\t1.0\n@cldr\t1\nG\tNope\n").as_deref(),
            Some("line 3: unknown group")
        );
        assert_eq!(
            error("@emoji\t1.0\n@cldr\t1\nE\t😀\tx\t1.0\t\n").as_deref(),
            Some("line 3: record outside a group or subgroup")
        );
        assert_eq!(
            error("G\tFlags\nS\tflag\nE\t😀\tx\tz\t\n").as_deref(),
            Some("line 3: bad version")
        );
        assert_eq!(
            error("G\tFlags\nS\tflag\nE\t😀\tx\t1.0\tk\ta b\n").as_deref(),
            Some("line 3: 2 skin tone variants")
        );
        assert!(decode_from("").is_err());
    }
}
