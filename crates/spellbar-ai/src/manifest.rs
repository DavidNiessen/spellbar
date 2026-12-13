//! The model manifest (AI spec, section 3): which models Spellbar offers, where their files
//! are and how to check them.
//!
//! The manifest is `models/manifest.json` in the repository. A copy is built into the app
//! ([`Manifest::pinned`]), and the app refreshes it from the repository on request; a
//! refreshed manifest is used only when it parses, passes [`Manifest::validate`] and every
//! file it names is a release asset of this repository.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// The manifest built into the app.
pub const PINNED: &str = include_str!("../../../models/manifest.json");

/// Where the app refreshes the manifest from.
pub const REFRESH_URL: &str =
    "https://raw.githubusercontent.com/DavidNiessen/spellbar/master/models/manifest.json";

/// The only place official model files are downloaded from: this repository's releases.
pub const RELEASES_PREFIX: &str = "https://github.com/DavidNiessen/spellbar/releases/download/";

/// The manifest's format version this app reads.
pub const FORMAT: u32 = 1;

/// The model manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    /// [`FORMAT`].
    pub format: u32,
    /// The release the files belong to, such as `models-2026.12`.
    pub release: String,
    /// The models, the recommended one for most computers first.
    pub models: Vec<ModelEntry>,
}

/// What a model can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum Capability {
    /// Conversation and writing.
    Chat,
    /// Calls tools with structured input.
    Tools,
    /// Reads images.
    Vision,
    /// Turns text into vectors for search.
    Embeddings,
}

/// One file of a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ModelFile {
    /// The file's name on disk, such as `chat-small.Q4_K_M.gguf`.
    pub name: String,
    /// Bytes.
    #[cfg_attr(feature = "specta", specta(type = f64))]
    pub size: u64,
    /// Lower-case hex SHA-256 of the file.
    pub sha256: String,
    /// Where it is downloaded from.
    pub url: String,
}

/// One model the app offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ModelEntry {
    /// Stable ID, such as `chat-small`; also the folder it is kept in.
    pub id: String,
    /// Shown in the model list.
    pub title: String,
    /// The model it is built from, such as `Qwen3.5 2B Instruct`.
    pub family: String,
    /// One sentence on what it is good for.
    #[serde(default)]
    pub description: String,
    /// SPDX licence ID, shown before the download.
    pub license: String,
    /// The licence's text.
    pub license_url: String,
    /// Quantization, such as `Q4_K_M`.
    pub quantization: String,
    /// The longest context the model was trained for, in tokens.
    pub context_length: u32,
    /// Memory the computer should have for it to run well.
    pub min_ram_gb: u32,
    /// What it can do.
    pub capabilities: Vec<Capability>,
    /// Its files; the first is the one to load (a split model's other parts follow).
    pub files: Vec<ModelFile>,
}

impl ModelEntry {
    /// Bytes of all its files.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// Whether it can chat.
    pub fn chats(&self) -> bool {
        self.capabilities.contains(&Capability::Chat)
    }
}

/// Why a manifest is not usable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("model manifest: {0}")]
pub struct ManifestError(pub String);

impl Manifest {
    /// The manifest built into the app.
    ///
    /// # Panics
    ///
    /// Never in a released app: the pinned manifest is checked by a test.
    #[expect(
        clippy::expect_used,
        reason = "checked by the pinned_manifest_is_valid test"
    )]
    pub fn pinned() -> Self {
        Self::parse(PINNED, &[RELEASES_PREFIX]).expect("the pinned manifest is valid")
    }

    /// Reads and checks a manifest whose files must be downloaded from a URL starting with
    /// one of `allowed`.
    ///
    /// # Errors
    ///
    /// What is wrong, with the model it concerns.
    pub fn parse(json: &str, allowed: &[&str]) -> Result<Self, ManifestError> {
        let manifest: Self =
            serde_json::from_str(json).map_err(|error| ManifestError(error.to_string()))?;
        manifest.validate(allowed)?;
        Ok(manifest)
    }

    /// Checks what the format cannot express.
    ///
    /// # Errors
    ///
    /// The first problem.
    pub fn validate(&self, allowed: &[&str]) -> Result<(), ManifestError> {
        if self.format != FORMAT {
            return Err(ManifestError(format!(
                "format {} is not supported (this app reads {FORMAT})",
                self.format
            )));
        }
        let mut ids = HashSet::new();
        for model in &self.models {
            let problem = |what: String| ManifestError(format!("{}: {what}", model.id));
            if !is_id(&model.id) {
                return Err(problem(
                    "IDs are lower-case letters, digits and dashes".into(),
                ));
            }
            if !ids.insert(model.id.as_str()) {
                return Err(problem("listed twice".into()));
            }
            if model.files.is_empty() {
                return Err(problem("has no files".into()));
            }
            if model.context_length < 512 {
                return Err(problem("context length below 512 tokens".into()));
            }
            let mut names = HashSet::new();
            for file in &model.files {
                let valid_name = !file.name.is_empty()
                    && file.name.len() <= 128
                    && file
                        .name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
                    && !file.name.starts_with('.')
                    && std::path::Path::new(&file.name)
                        .extension()
                        .is_some_and(|extension| extension == "gguf");
                if !valid_name {
                    return Err(problem(format!("{:?} is not a GGUF file name", file.name)));
                }
                if !names.insert(file.name.as_str()) {
                    return Err(problem(format!("{} is listed twice", file.name)));
                }
                if file.size == 0 {
                    return Err(problem(format!("{} has no size", file.name)));
                }
                if file.sha256.len() != 64
                    || !file
                        .sha256
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                {
                    return Err(problem(format!(
                        "{} needs a lower-case hex SHA-256",
                        file.name
                    )));
                }
                if !allowed.iter().any(|prefix| file.url.starts_with(prefix)) {
                    return Err(problem(format!(
                        "{} is not downloaded from this project's releases",
                        file.name
                    )));
                }
            }
        }
        Ok(())
    }

    /// The model with `id`.
    pub fn model(&self, id: &str) -> Option<&ModelEntry> {
        self.models.iter().find(|model| model.id == id)
    }

    /// The chat model to suggest for a computer with `ram_gb` of memory: the most capable one
    /// it has room for, else the smallest.
    pub fn recommend(&self, ram_gb: u32) -> Option<&ModelEntry> {
        let chat = || self.models.iter().filter(|model| model.chats());
        chat()
            .filter(|model| model.min_ram_gb <= ram_gb)
            .max_by_key(|model| (model.min_ram_gb, model.size()))
            .or_else(|| chat().min_by_key(|model| model.size()))
    }
}

fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(models: &str) -> String {
        format!(r#"{{"format": 1, "release": "models-test", "models": [{models}]}}"#)
    }

    fn model(id: &str, ram: u32, size: u64) -> String {
        format!(
            r#"{{"id": "{id}", "title": "T", "family": "F", "license": "Apache-2.0",
            "licenseUrl": "https://example.com/l", "quantization": "Q4_K_M",
            "contextLength": 4096, "minRamGb": {ram}, "capabilities": ["chat"],
            "files": [{{"name": "{id}.gguf", "size": {size}, "sha256": "{}",
            "url": "https://releases.test/{id}.gguf"}}]}}"#,
            "ab".repeat(32)
        )
    }

    #[test]
    fn pinned_manifest_is_valid() {
        let pinned = Manifest::pinned();
        assert!(!pinned.models.is_empty());
        assert!(
            pinned
                .models
                .iter()
                .all(|model| model.files.iter().all(|file| file
                    .url
                    .starts_with(&format!("{RELEASES_PREFIX}{}/", pinned.release))))
        );
        for model in &pinned.models {
            assert!(
                matches!(model.license.as_str(), "Apache-2.0" | "MIT"),
                "{}: only permissive licences are redistributed",
                model.id
            );
        }
    }

    #[test]
    fn recommends_the_largest_model_that_fits() {
        let json = manifest(&[model("small", 8, 10), model("big", 16, 20)].join(","));
        let manifest = Manifest::parse(&json, &["https://releases.test/"]).expect("valid");
        assert_eq!(manifest.recommend(8).map(|m| m.id.as_str()), Some("small"));
        assert_eq!(manifest.recommend(32).map(|m| m.id.as_str()), Some("big"));
        assert_eq!(manifest.recommend(4).map(|m| m.id.as_str()), Some("small"));
    }

    #[test]
    fn refuses_files_from_elsewhere_and_bad_entries() {
        let json = manifest(&model("small", 8, 10));
        let error = Manifest::parse(&json, &[RELEASES_PREFIX]).expect_err("elsewhere");
        assert!(error.0.contains("releases"), "{error}");

        let twice = manifest(&[model("a", 8, 10), model("a", 8, 10)].join(","));
        assert!(Manifest::parse(&twice, &["https://releases.test/"]).is_err());
        let empty = manifest(&model("a", 8, 0));
        assert!(Manifest::parse(&empty, &["https://releases.test/"]).is_err());
        let upper = manifest(&model("A", 8, 1));
        assert!(Manifest::parse(&upper, &["https://releases.test/"]).is_err());
        let traversal = manifest(&model("a", 8, 1)).replace("a.gguf\"", "../a.gguf\"");
        assert!(Manifest::parse(&traversal, &["https://releases.test/"]).is_err());
    }
}
