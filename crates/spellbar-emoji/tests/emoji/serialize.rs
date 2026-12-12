//! The JSON the UI receives (with the `serde` feature).

use serde_json::json;
use spellbar_emoji::SkinTone;

use crate::index;

#[test]
fn matches_serialize_to_camel_case_json() {
    let results = index().search("👍🏽", 1);
    let value = serde_json::to_value(results[0]).expect("serializable");
    assert_eq!(
        value,
        json!({
            "emoji": {
                "glyph": "👍",
                "name": "thumbs up",
                "keywords": ["+1", "good", "hand", "like", "thumb", "up", "yes"],
                "group": "peopleBody",
                "subgroup": "hand-fingers-closed",
                "version": { "major": 0, "minor": 6 },
                "skinTones": "uniform",
            },
            "glyph": "👍🏽",
            "kind": "glyph",
            "keyword": null,
        })
    );
    let symbol = serde_json::to_value(index().get("€").expect("euro")).expect("serializable");
    assert_eq!(symbol["group"], "textSymbols");
    assert_eq!(symbol["version"], serde_json::Value::Null);
    assert_eq!(symbol["skinTones"], "none");
}

#[test]
fn skin_tones_round_trip() {
    for tone in SkinTone::ALL {
        let text = serde_json::to_string(&tone).expect("serializable");
        assert_eq!(serde_json::from_str::<SkinTone>(&text).ok(), Some(tone));
    }
    assert_eq!(
        serde_json::to_string(&SkinTone::MediumDark).ok().as_deref(),
        Some("\"mediumDark\"")
    );
}
