//! Presets (AI-11): named assistants with their own instructions, model or provider,
//! temperature and tools, used in chat and as commands in the bar.
//!
//! They live in `ai-presets.json`; a preset is shared as a small JSON document that names
//! what it needs by ID, so another computer uses its own copies of the model, provider and
//! tools, or its defaults where it has none.

use serde::{Deserialize, Serialize};

/// The `kind` of a shared preset document.
pub const SHARED_KIND: &str = "spellbar-ai-preset";

/// The highest temperature a preset may set.
pub const MAX_TEMPERATURE: f32 = 2.0;

/// A named assistant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Preset {
    /// Its ID, unique among the presets.
    pub id: String,
    /// Its name, as the bar and the chat window show it.
    pub name: String,
    /// Instructions for the model (its system prompt); empty for the default ones.
    #[serde(default)]
    pub instructions: String,
    /// The on-device model that answers, by manifest ID; the default one when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The external provider that answers, by ID; it wins over `model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Sampling temperature, 0 to 2; the provider's default when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    /// Keys of the tools the model may call in chat; every tool when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
}

impl Preset {
    /// Why it cannot be saved, or `None`.
    pub fn problem(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("Give the preset a name.".into());
        }
        if let Some(temperature) = self.temperature
            && !(0.0..=MAX_TEMPERATURE).contains(&temperature)
        {
            return Some(format!(
                "The temperature is between 0 and {MAX_TEMPERATURE}."
            ));
        }
        None
    }

    /// The document that shares it: everything but its ID.
    pub fn share(&self) -> String {
        let mut value = serde_json::to_value(self).unwrap_or_default();
        if let Some(object) = value.as_object_mut() {
            object.remove("id");
            object.insert("kind".into(), SHARED_KIND.into());
            if let Some(temperature) = self.temperature {
                object.insert("temperature".into(), decimal(temperature).into());
            }
        }
        serde_json::to_string_pretty(&value).unwrap_or_default()
    }
}

/// `value` as the decimal it was written as: 0.4, not the 0.4000000059604645 a plain
/// widening gives.
pub(crate) fn decimal(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

/// A JSON user file: empty is the default document, else it must parse.
pub(crate) fn parse_json<T: Default + serde::de::DeserializeOwned>(
    text: &str,
) -> Result<T, String> {
    if text.trim().is_empty() {
        return Ok(T::default());
    }
    serde_json::from_str(text).map_err(|error| format!("Not valid JSON: {error}"))
}

/// `value` as the file's text: pretty JSON with a final line break.
pub(crate) fn json_text(value: &impl Serialize) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_default();
    text.push('\n');
    text
}

/// A shared preset, as [`Preset::share`] writes it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shared {
    kind: String,
    name: String,
    #[serde(default)]
    instructions: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    temperature: Option<f32>,
    #[serde(default)]
    tools: Option<Vec<String>>,
}

/// The presets: `ai-presets.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct PresetsFile {
    /// The presets, in the order the user sees them.
    #[serde(default)]
    pub presets: Vec<Preset>,
}

/// `ai-presets.json` kept in step with the disk by a
/// [`ConfigStore`](spellbar_config::ConfigStore).
impl spellbar_config::ConfigDocument for PresetsFile {
    type Entry = Preset;

    fn parse(text: &str) -> Result<Self, String> {
        parse_json(text)
    }

    fn to_text(&self) -> String {
        json_text(self)
    }

    fn entries(&self) -> &[Preset] {
        &self.presets
    }

    fn warnings(&self) -> Vec<String> {
        self.presets
            .iter()
            .filter_map(|preset| {
                preset
                    .problem()
                    .map(|problem| format!("preset “{}”: {problem}", preset.id))
            })
            .collect()
    }
}

impl PresetsFile {
    /// The preset with ID `id`.
    pub fn get(&self, id: &str) -> Option<&Preset> {
        self.presets.iter().find(|preset| preset.id == id)
    }

    /// Adds `preset`, or replaces the one with its ID.
    ///
    /// # Errors
    ///
    /// What is wrong with it.
    pub fn save(&mut self, preset: Preset) -> Result<(), String> {
        if let Some(problem) = preset.problem() {
            return Err(problem);
        }
        match self.presets.iter_mut().find(|old| old.id == preset.id) {
            Some(old) => *old = preset,
            None => self.presets.push(preset),
        }
        Ok(())
    }

    /// Removes preset `id`.
    pub fn remove(&mut self, id: &str) {
        self.presets.retain(|preset| preset.id != id);
    }

    /// A new ID based on `name`.
    pub fn new_id(&self, name: &str) -> String {
        let mut base: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        while base.contains("--") {
            base = base.replace("--", "-");
        }
        let base = match base.trim_matches('-') {
            "" => "preset".to_owned(),
            trimmed => trimmed.to_owned(),
        };
        let mut id = base.clone();
        let mut number = 2;
        while self.get(&id).is_some() {
            id = format!("{base}-{number}");
            number += 1;
        }
        id
    }

    /// Adds the preset `text` shares, under a new ID; answers it.
    ///
    /// # Errors
    ///
    /// The text is not a shared preset, or the preset is not valid.
    pub fn import(&mut self, text: &str) -> Result<Preset, String> {
        let shared: Shared = serde_json::from_str(text.trim())
            .map_err(|error| format!("This is not a shared preset: {error}"))?;
        if shared.kind != SHARED_KIND {
            return Err("This is not a shared preset.".into());
        }
        let preset = Preset {
            id: self.new_id(&shared.name),
            name: shared.name,
            instructions: shared.instructions,
            model: shared.model,
            provider: shared.provider,
            temperature: shared.temperature,
            tools: shared.tools,
        };
        self.save(preset.clone())?;
        Ok(preset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(name: &str) -> Preset {
        Preset {
            id: String::new(),
            name: name.into(),
            instructions: "Answer like a pirate.".into(),
            model: None,
            provider: Some("ollama".into()),
            temperature: Some(0.3),
            tools: Some(vec!["spellbar:current-time".into()]),
        }
    }

    #[test]
    fn a_shared_preset_comes_back_under_a_new_id() {
        let mut file = PresetsFile::default();
        let mut pirate = preset("Pirate");
        pirate.id = file.new_id(&pirate.name);
        file.save(pirate.clone()).expect("save");
        let shared = pirate.share();
        assert!(!shared.contains("\"id\""), "{shared}");
        assert!(shared.contains(SHARED_KIND));
        assert!(shared.contains("\"temperature\": 0.3,"), "{shared}");
        let imported = file.import(&shared).expect("import");
        assert_eq!(imported.id, "pirate-2");
        assert_eq!(imported.tools, pirate.tools);
        assert_eq!(imported.temperature, Some(0.3));
        assert_eq!(file.presets.len(), 2);
    }

    #[test]
    fn rejects_what_is_not_a_preset() {
        let mut file = PresetsFile::default();
        assert!(file.import("{\"name\":\"x\"}").is_err());
        assert!(file.import("{\"kind\":\"other\",\"name\":\"x\"}").is_err());
        assert!(file.import("not json").is_err());
        let mut hot = preset("Hot");
        hot.temperature = Some(3.0);
        assert!(
            file.save(hot)
                .expect_err("too hot")
                .contains("between 0 and 2")
        );
        assert!(file.save(preset(" ")).is_err());
    }

    #[test]
    fn ids_come_from_names() {
        let file = PresetsFile::default();
        assert_eq!(file.new_id("Code Reviewer!"), "code-reviewer");
        assert_eq!(file.new_id("…"), "preset");
    }
}
