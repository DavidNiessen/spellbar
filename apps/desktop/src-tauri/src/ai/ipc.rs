//! Commands and events of on-device AI: Settings › AI, the onboarding's AI step and the
//! chat window.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use spellbar_ai::chats::{Attachment, Chat, ChatSummary};
use spellbar_ai::hardware;
use spellbar_ai::manifest::{Capability, ModelEntry};
use spellbar_ai::models::{ModelStatus, Progress};
use spellbar_builtins::ai::tools::{Choice, Policy, ToolCard, ToolInfo};
use spellbar_builtins::ai::{AiCommandFields, EditError, StoreError};
use spellbar_platform::clipboard::Clipboard;
use tauri::{AppHandle, State};

use super::AiRuntime;
use super::chat::{self, ChatTarget};
use crate::error::CommandError;
use crate::state::AppState;

/// Something on Settings › AI changed: a download started or ended, a model was deleted,
/// the sidecar stopped, the AI commands file changed. Windows ask for [`ai_state`] again.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct AiChanged;

/// How far a model's download is.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct AiDownloadProgress {
    /// The model.
    pub id: String,
    /// Its progress.
    pub progress: Progress,
}

/// More of an answer in the chat window, or its end.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct ChatStream {
    /// The conversation.
    #[specta(type = u32)]
    pub conversation: i64,
    /// The text of the answer's current step so far.
    pub text: String,
    /// The answer ended; once ended it is in the conversation (unless it was empty).
    pub done: bool,
    /// Why it failed.
    pub error: Option<String>,
    /// A message was saved: the window shows the conversation again.
    pub saved: bool,
    /// A tool call waiting for the user's answer (`chat_tool_decide`).
    pub card: Option<ToolCard>,
    /// The title of a tool that runs now.
    pub running: Option<String>,
}

impl ChatStream {
    /// The text of the current step.
    pub fn text(conversation: i64, text: String) -> Self {
        Self {
            conversation,
            text,
            done: false,
            error: None,
            saved: false,
            card: None,
            running: None,
        }
    }

    /// A tool runs.
    pub fn running(conversation: i64, title: Option<String>) -> Self {
        Self {
            running: Some(title.unwrap_or_else(|| "a tool".into())),
            ..Self::text(conversation, String::new())
        }
    }

    /// The answer ended.
    pub fn ended(conversation: i64, error: Option<String>) -> Self {
        Self {
            done: true,
            error,
            saved: true,
            ..Self::text(conversation, String::new())
        }
    }
}

/// Conversations were added, renamed, answered or deleted: the sidebar lists them again.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct ChatsChanged;

/// The chat window should show what [`chat_take_target`] answers.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct ShowChat;

/// Tells the windows that something on Settings › AI changed.
pub fn changed(app: &AppHandle) {
    super::emit_all(app, &AiChanged);
}

/// Tells the windows how far the download of `id` is.
pub fn progress(app: &AppHandle, id: &str, progress: Progress) {
    super::emit_all(
        app,
        &AiDownloadProgress {
            id: id.to_owned(),
            progress,
        },
    );
}

/// One model of the manifest, with where it stands on this computer.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AiModel {
    /// Stable ID, such as `chat-small`.
    pub id: String,
    /// Its name in the list.
    pub title: String,
    /// The model it is built from.
    pub family: String,
    /// What it is good for.
    pub description: String,
    /// SPDX licence ID.
    pub license: String,
    /// The licence's text.
    pub license_url: String,
    /// Quantization, such as `Q4_K_M`.
    pub quantization: String,
    /// The longest context it was trained for, in tokens.
    pub context_length: u32,
    /// Memory the computer should have.
    pub min_ram_gb: u32,
    /// What it can do.
    pub capabilities: Vec<Capability>,
    /// Bytes to download.
    #[specta(type = f64)]
    pub size: u64,
    /// Bytes it takes on disk now.
    #[specta(type = f64)]
    pub on_disk: u64,
    /// Where it stands.
    pub status: ModelStatus,
    /// Its download, while one runs.
    pub progress: Option<Progress>,
    /// Why its last download failed.
    pub error: Option<String>,
    /// Whether it answers now.
    pub in_use: bool,
}

/// One of the user's AI commands.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AiCommandRow {
    /// Its ID in the file.
    pub id: String,
    /// What it holds.
    pub fields: AiCommandFields,
}

/// Everything Settings › AI shows.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AiState {
    /// The models of the manifest, the recommended one for most computers first.
    pub models: Vec<AiModel>,
    /// The model recommended for this computer.
    pub recommended: Option<String>,
    /// This computer's memory, in GB.
    pub memory_gb: Option<u32>,
    /// Free bytes where models are kept.
    #[specta(type = Option<f64>)]
    pub free_space: Option<u64>,
    /// The models folder.
    pub models_dir: String,
    /// The manifest's release.
    pub release: String,
    /// Whether the manifest is a development one, which is not refreshed.
    pub custom_manifest: bool,
    /// Whether a model is loaded in the sidecar.
    pub running: bool,
    /// The inference backends the sidecar reported, such as `CPU` or `Vulkan0`.
    pub backends: Vec<String>,
    /// The user's AI commands.
    pub commands: Vec<AiCommandRow>,
    /// What is wrong in `ai-commands.toml`.
    pub problems: Vec<String>,
    /// The path of `ai-commands.toml`.
    pub commands_path: String,
    /// Conversations in the chat history.
    #[specta(type = f64)]
    pub chats: u64,
    /// The tools the model may call, with the user's policies.
    pub tools: Vec<ToolInfo>,
    /// The languages Translate offers, by English name.
    pub languages: Vec<String>,
    /// The system's language, which Translate writes unless the user picks one.
    pub system_language: Option<String>,
    /// Who answers for each feature: the on-device model or an external provider.
    pub routes: Vec<FeatureRoute>,
}

/// Who answers for one feature.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FeatureRoute {
    /// `chat`, `quick-ai`, `commands` or `translate`.
    pub feature: String,
    /// The name of the external provider that answers, or `null` for the on-device model.
    pub provider: Option<String>,
    /// Whether that provider is off this computer.
    pub leaves_device: bool,
}

pub(super) fn failed(error: impl std::fmt::Display) -> CommandError {
    CommandError::Failed(error.to_string())
}

pub(super) fn runtime(state: &AppState) -> Result<Arc<AiRuntime>, CommandError> {
    state
        .ai
        .clone()
        .ok_or_else(|| CommandError::Unsupported("On-device AI is not available".into()))
}

/// Runs blocking work off the async runtime's threads.
pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(failed)?
}

fn edit_error(error: StoreError) -> CommandError {
    match error {
        StoreError::Edit(EditError::Field(_, message)) => CommandError::InvalidArgument(message),
        StoreError::Edit(error) => CommandError::InvalidArgument(error.to_string()),
        other => failed(other),
    }
}

impl AiRuntime {
    fn model_row(&self, entry: &ModelEntry, in_use: Option<&str>) -> AiModel {
        let (progress, error) = self.download_state(&entry.id);
        AiModel {
            id: entry.id.clone(),
            title: entry.title.clone(),
            family: entry.family.clone(),
            description: entry.description.clone(),
            license: entry.license.clone(),
            license_url: entry.license_url.clone(),
            quantization: entry.quantization.clone(),
            context_length: entry.context_length,
            min_ram_gb: entry.min_ram_gb,
            capabilities: entry.capabilities.clone(),
            size: entry.size(),
            on_disk: self.disk_usage(&entry.id),
            status: self.status(entry),
            progress,
            error,
            in_use: in_use == Some(entry.id.as_str()),
        }
    }

    /// Everything Settings › AI shows.
    pub fn state(&self) -> AiState {
        let manifest = self.manifest();
        let current = self.current_model().map(|model| model.id);
        let memory_gb = hardware::memory_gb();
        let recommended = manifest
            .recommend(memory_gb.unwrap_or(8))
            .map(|model| model.id.clone());
        let store = self.ai.store();
        AiState {
            models: manifest
                .models
                .iter()
                .map(|entry| self.model_row(entry, current.as_deref()))
                .collect(),
            recommended,
            memory_gb,
            free_space: hardware::free_space(self.models_dir()),
            models_dir: self.models_dir().display().to_string(),
            release: manifest.release,
            custom_manifest: self.custom_manifest,
            running: self.is_running(),
            backends: self.backends(),
            commands: store.read(|file| {
                file.commands()
                    .iter()
                    .map(|command| AiCommandRow {
                        id: command.id.clone(),
                        fields: AiCommandFields::from(command),
                    })
                    .collect()
            }),
            problems: self.ai.problems().iter().map(ToString::to_string).collect(),
            commands_path: store.path().display().to_string(),
            chats: self.chats().count().unwrap_or(0),
            tools: self.tools.infos(),
            languages: spellbar_builtins::ai::translate::LANGUAGES
                .iter()
                .map(|language| language.name.to_owned())
                .collect(),
            system_language: spellbar_builtins::ai::translate::system_language()
                .map(|language| language.name.to_owned()),
            routes: spellbar_ai::providers::FEATURES
                .iter()
                .map(|feature| {
                    let provider = self.providers.for_feature(Some(feature));
                    FeatureRoute {
                        feature: (*feature).to_owned(),
                        leaves_device: provider
                            .as_ref()
                            .is_some_and(spellbar_ai::providers::Provider::leaves_device),
                        provider: provider.map(|provider| provider.name),
                    }
                })
                .collect(),
        }
    }
}

/// Everything Settings › AI shows.
#[tauri::command]
pub async fn ai_state(state: State<'_, AppState>) -> Result<AiState, CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || Ok(runtime.state())).await
}

/// Starts downloading a model; [`AiDownloadProgress`] and [`AiChanged`] follow.
#[tauri::command]
pub async fn ai_download_model(state: State<'_, AppState>, id: String) -> Result<(), CommandError> {
    runtime(&state)?.download(&id).map_err(failed)
}

/// Stops a model's download; what was downloaded is kept for the next try.
#[tauri::command]
pub async fn ai_cancel_download(
    state: State<'_, AppState>,
    id: String,
) -> Result<(), CommandError> {
    runtime(&state)?.cancel_download(&id);
    Ok(())
}

/// Deletes a model's files.
#[tauri::command]
pub async fn ai_delete_model(state: State<'_, AppState>, id: String) -> Result<(), CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || runtime.delete(&id).map_err(failed)).await
}

/// Fetches the model list from the project's repository.
#[tauri::command]
pub async fn ai_refresh_manifest(state: State<'_, AppState>) -> Result<AiState, CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        runtime.refresh_manifest().map_err(failed)?;
        Ok(runtime.state())
    })
    .await
}

/// Stops the sidecar now, freeing the model's memory.
#[tauri::command]
pub async fn ai_unload(state: State<'_, AppState>) -> Result<(), CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        runtime.stop();
        Ok(())
    })
    .await
}

/// Adds an AI command to `ai-commands.toml`.
#[tauri::command]
pub async fn ai_add_command(
    state: State<'_, AppState>,
    fields: AiCommandFields,
) -> Result<AiCommandRow, CommandError> {
    let runtime = runtime(&state)?;
    let command = runtime
        .ai
        .store()
        .edit(|file| file.add(&fields))
        .map_err(edit_error)?;
    Ok(AiCommandRow {
        fields: AiCommandFields::from(&command),
        id: command.id,
    })
}

/// Changes an AI command.
#[tauri::command]
pub async fn ai_update_command(
    state: State<'_, AppState>,
    id: String,
    fields: AiCommandFields,
) -> Result<AiCommandRow, CommandError> {
    let runtime = runtime(&state)?;
    let command = runtime
        .ai
        .store()
        .edit(|file| file.update(&id, &fields))
        .map_err(edit_error)?;
    Ok(AiCommandRow {
        fields: AiCommandFields::from(&command),
        id: command.id,
    })
}

/// Removes an AI command.
#[tauri::command]
pub async fn ai_remove_command(state: State<'_, AppState>, id: String) -> Result<(), CommandError> {
    let runtime = runtime(&state)?;
    runtime
        .ai
        .store()
        .edit(|file| file.remove(&id))
        .map_err(edit_error)?;
    Ok(())
}

/// Changes how a tool's calls are approved; `None` goes back to the tool's default. Answers
/// the tools anew.
#[tauri::command]
pub async fn ai_set_tool_policy(
    state: State<'_, AppState>,
    key: String,
    policy: Option<Policy>,
) -> Result<Vec<ToolInfo>, CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        runtime.tools.set_policy(&key, policy).map_err(failed)?;
        Ok(runtime.tools.infos())
    })
    .await
}

/// Opens the chat window at a new conversation.
#[tauri::command]
pub async fn open_chat(app: AppHandle) -> Result<(), CommandError> {
    std::thread::spawn(move || chat::open(&app, ChatTarget::default()));
    Ok(())
}

/// What the chat window should show: once, after it opened or got [`ShowChat`].
#[tauri::command]
pub fn chat_take_target() -> ChatTarget {
    chat::take_target()
}

/// The external provider the chat answers with.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatProvider {
    /// Its name.
    pub name: String,
    /// Whether messages to it leave this computer.
    pub leaves_device: bool,
}

/// The external provider the chat answers with (with preset `preset`), or `null` for the
/// on-device model.
#[tauri::command]
pub async fn chat_provider(
    state: State<'_, AppState>,
    preset: Option<String>,
) -> Result<Option<ChatProvider>, CommandError> {
    let provider = runtime(&state)?.chat_provider(preset.as_deref());
    Ok(provider.map(|provider| ChatProvider {
        leaves_device: provider.leaves_device(),
        name: provider.name,
    }))
}

/// Why the chat cannot answer with preset `preset`, shown before anything is typed; `null`
/// when a provider or an on-device model can.
#[tauri::command]
pub async fn chat_unavailable(
    state: State<'_, AppState>,
    preset: Option<String>,
) -> Result<Option<String>, CommandError> {
    Ok(runtime(&state)?.chat_unavailable(preset.as_deref()))
}

/// The conversations, newest first; with a query, those whose title or messages contain it.
#[tauri::command]
pub async fn chat_list(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<ChatSummary>, CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || runtime.chats().list(&query).map_err(failed)).await
}

/// A conversation and whether it is being answered.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatView {
    /// The conversation.
    pub chat: Chat,
    /// Whether an answer is streaming; [`ChatStream`] events follow.
    pub answering: bool,
    /// A tool call of the answer waiting for the user.
    pub card: Option<ToolCard>,
}

/// One conversation.
#[tauri::command]
pub async fn chat_get(state: State<'_, AppState>, id: u32) -> Result<ChatView, CommandError> {
    let runtime = runtime(&state)?;
    let id = i64::from(id);
    blocking(move || {
        let chat = runtime
            .chats()
            .get(id)
            .map_err(|error| CommandError::NotFound(error.to_string()))?;
        Ok(ChatView {
            answering: runtime.is_answering(id),
            card: runtime.waiting_card(id),
            chat,
        })
    })
    .await
}

/// Sends a message, in a new conversation when `id` is `null`, and starts the answer.
#[tauri::command]
pub async fn chat_send(
    state: State<'_, AppState>,
    id: Option<u32>,
    text: String,
    attachments: Vec<Attachment>,
    preset: Option<String>,
) -> Result<Chat, CommandError> {
    let runtime = runtime(&state)?;
    let id = id.map(i64::from);
    blocking(move || {
        runtime
            .send(id, &text, &attachments, preset.as_deref())
            .map_err(CommandError::InvalidArgument)
    })
    .await
}

/// Answers the last question again.
#[tauri::command]
pub async fn chat_regenerate(state: State<'_, AppState>, id: u32) -> Result<Chat, CommandError> {
    let runtime = runtime(&state)?;
    let id = i64::from(id);
    blocking(move || {
        runtime
            .regenerate(id)
            .map_err(CommandError::InvalidArgument)
    })
    .await
}

/// Stops the answer; what was written so far is kept.
#[tauri::command]
pub async fn chat_stop(state: State<'_, AppState>, id: u32) -> Result<(), CommandError> {
    let runtime = runtime(&state)?;
    let id = i64::from(id);
    blocking(move || {
        runtime.stop_answer(id);
        Ok(())
    })
    .await
}

/// Answers a tool card: run the call once, always for this tool, or not at all.
#[tauri::command]
pub async fn chat_tool_decide(
    state: State<'_, AppState>,
    id: u32,
    call: String,
    choice: Choice,
) -> Result<(), CommandError> {
    runtime(&state)?
        .decide_tool(i64::from(id), &call, choice)
        .map_err(CommandError::NotFound)
}

/// Renames a conversation.
#[tauri::command]
pub async fn chat_rename(
    state: State<'_, AppState>,
    id: u32,
    title: String,
) -> Result<(), CommandError> {
    let runtime = runtime(&state)?;
    let id = i64::from(id);
    let title = title.trim().to_owned();
    if title.is_empty() {
        return Err(CommandError::InvalidArgument("Type a title".into()));
    }
    blocking(move || {
        runtime.chats().rename(id, &title).map_err(failed)?;
        super::emit_all(&runtime.app, &ChatsChanged);
        Ok(())
    })
    .await
}

/// Sets a conversation's instructions for the model; blank for the default ones.
#[tauri::command]
pub async fn chat_set_system_prompt(
    state: State<'_, AppState>,
    id: u32,
    prompt: String,
) -> Result<(), CommandError> {
    let runtime = runtime(&state)?;
    let id = i64::from(id);
    blocking(move || {
        runtime
            .chats()
            .set_system_prompt(id, prompt.trim())
            .map_err(failed)
    })
    .await
}

/// Deletes a conversation.
#[tauri::command]
pub async fn chat_delete(state: State<'_, AppState>, id: u32) -> Result<(), CommandError> {
    let runtime = runtime(&state)?;
    let id = i64::from(id);
    blocking(move || {
        runtime.stop_answer(id);
        runtime.chats().delete(id).map_err(failed)?;
        super::emit_all(&runtime.app, &ChatsChanged);
        changed(&runtime.app);
        Ok(())
    })
    .await
}

/// Deletes every conversation.
#[tauri::command]
pub async fn chat_clear_all(state: State<'_, AppState>) -> Result<(), CommandError> {
    let runtime = runtime(&state)?;
    blocking(move || {
        runtime.chats().clear().map_err(failed)?;
        super::emit_all(&runtime.app, &ChatsChanged);
        changed(&runtime.app);
        Ok(())
    })
    .await
}

/// The clipboard's text as an attachment; `null` when it holds no text.
#[tauri::command]
pub async fn chat_clipboard() -> Result<Option<Attachment>, CommandError> {
    blocking(|| {
        let text = Clipboard::new().map_err(failed)?.read_text();
        Ok(text
            .filter(|text| !text.trim().is_empty())
            .map(|text| Attachment {
                title: "Clipboard".into(),
                text,
            }))
    })
    .await
}

/// Copies an answer or a message.
#[tauri::command]
pub async fn chat_copy(state: State<'_, AppState>, text: String) -> Result<(), CommandError> {
    let output = Arc::clone(&state.output);
    blocking(move || output.copy_text(&text).map_err(failed)).await
}
