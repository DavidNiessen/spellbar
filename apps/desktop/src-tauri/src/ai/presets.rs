//! Presets in the desktop app (AI-11): `ai-presets.json` in the config folder, offered as
//! bar commands and in the chat window.

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use spellbar_ai::presets::{Preset, PresetsFile};
use spellbar_config::{ConfigStore, FileWatch, UserFile};
use spellbar_platform::clipboard::Clipboard;
use tauri::State;

use super::AiRuntime;
use super::ipc::{blocking, failed, runtime};
use crate::error::CommandError;
use crate::state::AppState;

/// The presets, in the config folder.
const CONFIG_FILE: &str = "ai-presets.json";

/// The presets as the app keeps them: in step with `ai-presets.json`, also when it is edited
/// by hand.
#[derive(Debug)]
pub struct PresetStore {
    store: Arc<ConfigStore<PresetsFile>>,
    _watch: Option<FileWatch>,
}

impl PresetStore {
    /// Reads `ai-presets.json` in `config_dir` and follows its edits on disk.
    pub fn open(config_dir: &Path) -> Self {
        let store = Arc::new(ConfigStore::open(UserFile::new(
            config_dir.join(CONFIG_FILE),
        )));
        let watch = store
            .watch()
            .inspect_err(|error| log::warn!("not watching {CONFIG_FILE}: {error}"))
            .ok();
        Self {
            store,
            _watch: watch,
        }
    }

    /// Calls `listener` after the presets changed, in the app or on disk.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        self.store.on_change(listener);
    }

    /// Every preset.
    pub fn all(&self) -> Vec<Preset> {
        self.store.entries().to_vec()
    }

    /// The preset with ID `id`.
    pub fn get(&self, id: &str) -> Option<Preset> {
        self.store.read(|file| file.get(id).cloned())
    }

    /// The file's path.
    pub fn path(&self) -> &Path {
        self.store.path()
    }

    /// Why the file cannot be read, if it cannot; the last good presets stay in use.
    pub fn error(&self) -> Option<String> {
        self.store.error()
    }

    /// Changes the presets with `edit` and saves them, starting from the file on disk.
    ///
    /// # Errors
    ///
    /// What `edit` refused, the file has an error, or it could not be written.
    pub fn change<T>(
        &self,
        edit: impl FnOnce(&mut PresetsFile) -> Result<T, String>,
    ) -> Result<T, String> {
        self.store.edit(edit).map_err(|error| error.to_string())
    }
}

/// A preset as Settings edits it.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PresetFields {
    /// The preset changed, or `None` to add one.
    pub id: Option<String>,
    /// Its name.
    pub name: String,
    /// Instructions for the model; empty for the default ones.
    pub instructions: String,
    /// The on-device model, by ID; the default one when `None`.
    pub model: Option<String>,
    /// The external provider, by ID.
    pub provider: Option<String>,
    /// Sampling temperature, 0 to 2.
    pub temperature: Option<f32>,
    /// The tools the model may call in chat; all when `None`.
    pub tools: Option<Vec<String>>,
}

/// A preset in Settings, with what this computer lacks of it.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PresetRow {
    /// The preset.
    pub preset: Preset,
    /// What it names that is not here: a model, a provider or tools.
    pub problems: Vec<String>,
}

/// Everything Settings › AI › Presets shows.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PresetsState {
    /// The presets.
    pub presets: Vec<PresetRow>,
    /// The path of `ai-presets.json`.
    pub path: String,
    /// Why `ai-presets.json` cannot be read; the last good presets stay in use.
    pub error: Option<String>,
}

/// A preset the chat window offers.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatPreset {
    /// Its ID.
    pub id: String,
    /// Its name.
    pub name: String,
}

impl AiRuntime {
    /// Gives the bar the current presets.
    pub fn publish_presets(&self) {
        self.ai.set_presets(self.presets.all());
    }

    /// What `preset` names that this computer lacks.
    fn preset_problems(&self, preset: &Preset) -> Vec<String> {
        let mut problems = Vec::new();
        if let Some(provider) = &preset.provider
            && self.providers.provider(provider).is_none()
        {
            problems.push(format!(
                "No provider “{provider}” here; the feature's own model answers."
            ));
        }
        if let Some(model) = &preset.model
            && preset.provider.is_none()
            && self.manifest().model(model).is_none()
        {
            problems.push(format!("No model “{model}”; the default model answers."));
        }
        if let Some(tools) = &preset.tools {
            let known: Vec<String> = self.tools.all().into_iter().map(|tool| tool.key).collect();
            let missing: Vec<&str> = tools
                .iter()
                .filter(|key| !known.contains(key))
                .map(String::as_str)
                .collect();
            if !missing.is_empty() {
                problems.push(format!("Tools not available: {}.", missing.join(", ")));
            }
        }
        problems
    }

    /// Settings' view of the presets.
    pub fn presets_state(&self) -> PresetsState {
        PresetsState {
            presets: self
                .presets
                .all()
                .into_iter()
                .map(|preset| PresetRow {
                    problems: self.preset_problems(&preset),
                    preset,
                })
                .collect(),
            path: self.presets.path().display().to_string(),
            error: self.presets.error(),
        }
    }

    /// Changes the presets; the store's listener gives the bar and the windows the new ones.
    fn change_presets<T>(
        &self,
        edit: impl FnOnce(&mut PresetsFile) -> Result<T, String>,
    ) -> Result<T, String> {
        self.presets.change(edit)
    }
}

fn preset_of(fields: PresetFields, id: String) -> Preset {
    let blank = |value: Option<String>| value.filter(|value| !value.trim().is_empty());
    Preset {
        id,
        name: fields.name.trim().to_owned(),
        instructions: fields.instructions.trim().to_owned(),
        model: blank(fields.model),
        provider: blank(fields.provider),
        temperature: fields.temperature,
        tools: fields.tools,
    }
}

/// The presets.
#[tauri::command]
pub async fn ai_presets(state: State<'_, AppState>) -> Result<PresetsState, CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || Ok(runtime.presets_state())).await
}

/// Adds or changes a preset.
#[tauri::command]
pub async fn ai_save_preset(
    state: State<'_, AppState>,
    preset: PresetFields,
) -> Result<PresetsState, CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        runtime
            .change_presets(|file| {
                let id = match &preset.id {
                    Some(id) if file.get(id).is_some() => id.clone(),
                    Some(id) => return Err(format!("No preset {id}")),
                    None => file.new_id(&preset.name),
                };
                file.save(preset_of(preset, id))
            })
            .map_err(CommandError::InvalidArgument)?;
        Ok(runtime.presets_state())
    })
    .await
}

/// Removes a preset; chats that used it go back to the default assistant.
#[tauri::command]
pub async fn ai_remove_preset(
    state: State<'_, AppState>,
    id: String,
) -> Result<PresetsState, CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        runtime
            .change_presets(|file| {
                file.remove(&id);
                Ok(())
            })
            .map_err(failed)?;
        Ok(runtime.presets_state())
    })
    .await
}

/// Copies a preset, as a document to share, to the clipboard; answers the document.
#[tauri::command]
pub async fn ai_share_preset(
    state: State<'_, AppState>,
    id: String,
) -> Result<String, CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        let preset = runtime
            .presets
            .get(&id)
            .ok_or_else(|| CommandError::NotFound(format!("No preset {id}")))?;
        let text = preset.share();
        Clipboard::new()
            .and_then(|mut clipboard| clipboard.write_text(&text))
            .map_err(failed)?;
        Ok(text)
    })
    .await
}

/// Adds a shared preset; `text` is the document, else the clipboard's text.
#[tauri::command]
pub async fn ai_import_preset(
    state: State<'_, AppState>,
    text: Option<String>,
) -> Result<PresetsState, CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        let text = match text {
            Some(text) => text,
            None => Clipboard::new()
                .map_err(failed)?
                .read_text()
                .ok_or_else(|| {
                    CommandError::InvalidArgument("The clipboard holds no text.".into())
                })?,
        };
        runtime
            .change_presets(|file| file.import(&text).map(|_| ()))
            .map_err(CommandError::InvalidArgument)?;
        Ok(runtime.presets_state())
    })
    .await
}

/// The presets the chat window offers.
#[tauri::command]
pub async fn chat_presets(state: State<'_, AppState>) -> Result<Vec<ChatPreset>, CommandError> {
    let runtime = runtime(&state)?;
    Ok(runtime
        .presets
        .all()
        .into_iter()
        .map(|preset| ChatPreset {
            id: preset.id,
            name: preset.name,
        })
        .collect())
}

/// Makes a preset answer in a conversation from now on; the default assistant for `null`.
#[tauri::command]
pub async fn chat_set_preset(
    state: State<'_, AppState>,
    id: u32,
    preset: Option<String>,
) -> Result<(), CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        runtime
            .chats()
            .set_preset(i64::from(id), preset.as_deref())
            .map_err(failed)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_kept_in_their_file() {
        let dir = tempfile::tempdir().expect("dir");
        let store = PresetStore::open(dir.path());
        let id = store
            .change(|file| {
                let id = file.new_id("Reviewer");
                let fields = PresetFields {
                    id: None,
                    name: " Reviewer ".into(),
                    instructions: "Review code.".into(),
                    model: Some(String::new()),
                    provider: None,
                    temperature: Some(0.2),
                    tools: Some(vec![]),
                };
                file.save(preset_of(fields, id.clone()))?;
                Ok(id)
            })
            .expect("saved");
        let reopened = PresetStore::open(dir.path());
        let preset = reopened.get(&id).expect("preset");
        assert_eq!(preset.name, "Reviewer");
        assert_eq!(preset.model, None);
        assert_eq!(preset.tools, Some(vec![]));
    }

    #[test]
    fn edits_on_disk_apply_without_a_restart() {
        let dir = tempfile::tempdir().expect("dir");
        let store = PresetStore::open(dir.path());
        let (sender, receiver) = std::sync::mpsc::channel();
        store.on_change(move || {
            let _ = sender.send(());
        });
        std::fs::write(
            dir.path().join(CONFIG_FILE),
            r#"{ "presets": [{ "id": "pirate", "name": "Pirate", "instructions": "Arr." }] }"#,
        )
        .expect("written");
        receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the change was heard");
        assert_eq!(store.get("pirate").expect("preset").instructions, "Arr.");

        // A broken file keeps the last good presets and says what is wrong.
        std::fs::write(dir.path().join(CONFIG_FILE), "{ not json").expect("written");
        receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the error was heard");
        assert!(store.error().is_some());
        assert_eq!(store.all().len(), 1);
        assert!(
            store.change(|_| Ok(())).is_err(),
            "no edit over a broken file"
        );
    }
}
