//! External providers in the desktop app (AI-7): `ai-providers.json` in the config folder,
//! API keys in the system's credential store, and which feature answers with which.
//!
//! Nothing uses a provider until the user picks it for a feature; then that feature's
//! requests go to it instead of the on-device model.

use std::path::Path;
use std::sync::{Arc, PoisonError, RwLock};

use serde::{Deserialize, Serialize};
use spellbar_ai::agent::Request;
use spellbar_ai::ipc::Outcome;
use spellbar_ai::providers::{self, Calls, Provider, ProviderKind, ProvidersConfig};
use spellbar_ai::{Sink, StreamEvent};
use spellbar_broker::AuditEntry;
use spellbar_config::{ConfigStore, FileWatch, UserFile};
use spellbar_platform::secrets::{Secrets, Storage};
use tauri::State;

use super::ipc::{blocking, failed, runtime};
use crate::error::CommandError;
use crate::state::AppState;

/// The providers and the per-feature choice, in the config folder.
const CONFIG_FILE: &str = "ai-providers.json";
/// The audit log's capability for requests to providers.
pub const AI_PROVIDER: &str = "ai.provider";

/// Writes an audit entry.
type Audit = Arc<dyn Fn(&AuditEntry) + Send + Sync>;

/// The name of provider `id`'s API key in the credential store.
fn key_name(id: &str) -> String {
    format!("ai-provider-key:{id}")
}

/// External providers as the app runs them.
pub struct ProviderRuntime {
    /// `ai-providers.json`, in step with the disk.
    store: Arc<ConfigStore<ProvidersConfig>>,
    _watch: Option<FileWatch>,
    secrets: Secrets,
    calls: Calls,
    audit: RwLock<Option<Audit>>,
}

impl std::fmt::Debug for ProviderRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderRuntime")
            .field("calls", &self.calls)
            .finish_non_exhaustive()
    }
}

impl ProviderRuntime {
    /// Reads `ai-providers.json` in `config_dir` and follows its edits on disk.
    pub fn open(config_dir: &Path, secrets: Secrets) -> Self {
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
            secrets,
            calls: Calls::new(),
            audit: RwLock::new(None),
        }
    }

    /// Records each request in the audit log through `audit` from now on.
    pub fn set_audit(&self, audit: impl Fn(&AuditEntry) + Send + Sync + 'static) {
        *self.audit.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(audit));
    }

    /// Calls `listener` after the providers or the features' choices changed, in the app or
    /// on disk.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        self.store.on_change(listener);
    }

    /// The configuration.
    pub fn config(&self) -> ProvidersConfig {
        self.store.read(Clone::clone)
    }

    /// Changes the configuration and saves it, starting from the file on disk.
    fn change<T>(
        &self,
        edit: impl FnOnce(&mut ProvidersConfig) -> Result<T, String>,
    ) -> Result<T, String> {
        self.store.edit(edit).map_err(|error| error.to_string())
    }

    /// The provider `feature` answers with, or `None` for the on-device model.
    pub fn for_feature(&self, feature: Option<&str>) -> Option<Provider> {
        let feature = feature?;
        self.store
            .read(|config| config.for_feature(feature).cloned())
    }

    /// The provider with ID `id`.
    pub fn provider(&self, id: &str) -> Option<Provider> {
        self.store.read(|config| config.provider(id).cloned())
    }

    /// Provider `id`'s API key.
    fn key(&self, id: &str) -> Option<String> {
        self.secrets
            .get(&key_name(id))
            .inspect_err(|error| log::warn!("could not read the key of {id}: {error}"))
            .ok()
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok())
    }

    fn has_key(&self, id: &str) -> bool {
        self.secrets
            .get(&key_name(id))
            .is_ok_and(|key| key.is_some_and(|key| !key.is_empty()))
    }

    /// Starts answering `request` with `provider`.
    ///
    /// # Errors
    ///
    /// A message for the user.
    pub fn generate(
        &self,
        provider: Provider,
        request: Request,
        mut sink: Sink,
    ) -> Result<u64, String> {
        let key = self.key(&provider.id);
        let audit = self
            .audit
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(audit) = audit {
            // What was sent and to where, never the text itself.
            let detail = format!(
                "{} · {} · {}",
                provider.name,
                provider.model,
                request.feature.as_deref().unwrap_or("chat")
            );
            let host = host_of(&provider.base_url);
            sink = Box::new(move |event| {
                if let StreamEvent::Done(outcome) = &event {
                    audit(&AuditEntry {
                        time: now_ms(),
                        plugin: "spellbar".into(),
                        capability: AI_PROVIDER.into(),
                        detail: format!("{detail} · {host}"),
                        allowed: true,
                        reason: None,
                        method: Some("POST".into()),
                        status: None,
                        bytes: None,
                        error: match outcome {
                            Outcome::Failed { error } => Some(error.clone()),
                            Outcome::Finished { .. } => None,
                        },
                        ..AuditEntry::default()
                    });
                }
                sink(event);
            });
        }
        self.calls.start(provider, key, request, sink)
    }

    /// Stops `call`, when it is one of these; answers whether it was.
    pub fn cancel(&self, call: u64) -> bool {
        if !Calls::owns(call) {
            return false;
        }
        self.calls.cancel(call);
        true
    }

    /// Adds or changes a provider; `key` replaces its API key when given, an empty one
    /// deletes it.
    ///
    /// # Errors
    ///
    /// A message for the user.
    pub fn save(&self, fields: &ProviderFields, key: Option<&str>) -> Result<String, String> {
        if fields.id.is_none() {
            return self.add(fields, key.map(str::trim).filter(|key| !key.is_empty()));
        }
        let id = self.change(|config| {
            let id = match &fields.id {
                Some(id) if config.provider(id).is_some() => id.clone(),
                Some(id) => return Err(format!("No provider {id}")),
                None => config.new_id(&fields.name),
            };
            let provider = fields.provider(id.clone());
            if let Some(problem) = provider.problem() {
                return Err(problem);
            }
            config.save(provider);
            Ok(id)
        })?;
        match key.map(str::trim) {
            None => {}
            Some("") => self
                .secrets
                .delete(&key_name(&id))
                .map_err(|error| format!("Could not delete the API key: {error}"))?,
            Some(key) => self
                .secrets
                .set(&key_name(&id), key.as_bytes())
                .map_err(|error| format!("Could not keep the API key: {error}"))?,
        }
        Ok(id)
    }

    /// Adds a provider, keeping its API key first: when the key cannot be kept, nothing is
    /// added, so the form can be sent again without making a second provider.
    fn add(&self, fields: &ProviderFields, key: Option<&str>) -> Result<String, String> {
        let id = self.store.read(|config| config.new_id(&fields.name));
        let provider = fields.provider(id.clone());
        if let Some(problem) = provider.problem() {
            return Err(problem);
        }
        if let Some(key) = key {
            self.secrets
                .set(&key_name(&id), key.as_bytes())
                .map_err(|error| format!("Could not keep the API key: {error}"))?;
        }
        let saved = self.change(|config| {
            if config.provider(&id).is_some() {
                return Err(format!("A provider named {id} was just added: try again"));
            }
            config.save(provider);
            Ok(())
        });
        if let Err(error) = saved {
            if key.is_some() {
                drop(self.secrets.delete(&key_name(&id)));
            }
            return Err(error);
        }
        Ok(id)
    }

    /// Removes provider `id` and its API key.
    ///
    /// # Errors
    ///
    /// A message for the user.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.change(|config| {
            config.remove(id);
            Ok(())
        })?;
        if let Err(error) = self.secrets.delete(&key_name(id)) {
            log::warn!("could not delete the key of {id}: {error}");
        }
        Ok(())
    }

    /// Makes `feature` answer with `provider`, or the on-device model for `None`.
    ///
    /// # Errors
    ///
    /// A message for the user.
    pub fn choose(&self, feature: &str, provider: Option<&str>) -> Result<(), String> {
        self.change(|config| config.choose(feature, provider))
    }

    /// The models of a provider, with `key` or the one kept for it.
    ///
    /// # Errors
    ///
    /// A message for the user.
    pub fn models(
        &self,
        fields: &ProviderFields,
        key: Option<&str>,
    ) -> Result<Vec<String>, String> {
        let stored = match (key, &fields.id) {
            (Some(key), _) if !key.trim().is_empty() => Some(key.trim().to_owned()),
            (_, Some(id)) => self.key(id),
            _ => None,
        };
        let mut provider = fields.provider(String::new());
        if provider.name.trim().is_empty() {
            provider.name = provider.kind.title().into();
        }
        providers::models(&provider, stored.as_deref())
    }

    /// Settings › AI's view of the providers.
    pub fn state(&self) -> ProvidersState {
        let config = self.config();
        ProvidersState {
            providers: config
                .providers
                .iter()
                .map(|provider| ProviderRow {
                    has_key: self.has_key(&provider.id),
                    leaves_device: provider.leaves_device(),
                    problem: provider.problem(),
                    provider: provider.clone(),
                })
                .collect(),
            features: providers::FEATURES
                .iter()
                .map(|feature| FeatureChoice {
                    feature: (*feature).to_owned(),
                    provider: config.features.get(*feature).cloned(),
                })
                .collect(),
            error: self.store.error(),
            keys_in_file: self.secrets.storage() == Storage::EncryptedFile,
            kinds: ProviderKind::ALL
                .iter()
                .map(|kind| KindInfo {
                    kind: *kind,
                    title: kind.title().to_owned(),
                    base_url: kind.default_base_url().to_owned(),
                })
                .collect(),
        }
    }
}

/// The host of `url`, for the audit log.
fn host_of(url: &str) -> String {
    url.split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// A provider as Settings edits it.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderFields {
    /// The provider changed, or `None` to add one.
    pub id: Option<String>,
    /// Its name.
    pub name: String,
    /// The API it speaks.
    pub kind: ProviderKind,
    /// Where the API is.
    pub base_url: String,
    /// The model that answers.
    pub model: String,
}

impl ProviderFields {
    fn provider(&self, id: String) -> Provider {
        Provider {
            id,
            name: self.name.trim().to_owned(),
            kind: self.kind,
            base_url: self.base_url.trim().to_owned(),
            model: self.model.trim().to_owned(),
        }
    }
}

/// A provider in Settings.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRow {
    /// The provider.
    pub provider: Provider,
    /// Whether an API key is kept for it.
    pub has_key: bool,
    /// Whether requests to it leave this computer.
    pub leaves_device: bool,
    /// Why it cannot be used.
    pub problem: Option<String>,
}

/// Which provider a feature answers with.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FeatureChoice {
    /// `chat`, `quick-ai`, `commands` or `translate`.
    pub feature: String,
    /// The provider's ID, or `null` for the on-device model.
    pub provider: Option<String>,
}

/// A kind of provider Settings offers.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct KindInfo {
    /// The kind.
    pub kind: ProviderKind,
    /// Its name.
    pub title: String,
    /// The base URL a new provider starts with.
    pub base_url: String,
}

/// Everything Settings › AI › Providers shows.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersState {
    /// The providers the user added.
    pub providers: Vec<ProviderRow>,
    /// The choice of each feature.
    pub features: Vec<FeatureChoice>,
    /// The kinds of provider.
    pub kinds: Vec<KindInfo>,
    /// Why `ai-providers.json` cannot be read; the last good providers stay in use.
    pub error: Option<String>,
    /// Whether API keys are kept in an encrypted file because no keyring is available.
    pub keys_in_file: bool,
}

fn provider_runtime(state: &AppState) -> Result<Arc<ProviderRuntime>, CommandError> {
    Ok(Arc::clone(&runtime(state)?.providers))
}

/// The providers and which feature uses which.
#[tauri::command]
pub async fn ai_providers(state: State<'_, AppState>) -> Result<ProvidersState, CommandError> {
    let providers = provider_runtime(&state)?;
    blocking(move || Ok(providers.state())).await
}

/// Adds or changes a provider. `key` replaces its API key when given; an empty one deletes
/// it.
#[tauri::command]
pub async fn ai_save_provider(
    state: State<'_, AppState>,
    provider: ProviderFields,
    key: Option<String>,
) -> Result<ProvidersState, CommandError> {
    let providers = provider_runtime(&state)?;
    blocking(move || {
        providers
            .save(&provider, key.as_deref())
            .map_err(CommandError::InvalidArgument)?;
        Ok(providers.state())
    })
    .await
}

/// Removes a provider and its API key; the features that used it go back on the device.
#[tauri::command]
pub async fn ai_remove_provider(
    state: State<'_, AppState>,
    id: String,
) -> Result<ProvidersState, CommandError> {
    let providers = provider_runtime(&state)?;
    blocking(move || {
        providers.remove(&id).map_err(failed)?;
        Ok(providers.state())
    })
    .await
}

/// Makes a feature answer with a provider, or with the on-device model for `null`.
#[tauri::command]
pub async fn ai_choose_provider(
    state: State<'_, AppState>,
    feature: String,
    provider: Option<String>,
) -> Result<ProvidersState, CommandError> {
    let providers = provider_runtime(&state)?;
    blocking(move || {
        providers
            .choose(&feature, provider.as_deref())
            .map_err(CommandError::InvalidArgument)?;
        Ok(providers.state())
    })
    .await
}

/// The models a provider offers: a check of its URL and key.
#[tauri::command]
pub async fn ai_provider_models(
    state: State<'_, AppState>,
    provider: ProviderFields,
    key: Option<String>,
) -> Result<Vec<String>, CommandError> {
    let providers = provider_runtime(&state)?;
    blocking(move || providers.models(&provider, key.as_deref()).map_err(failed)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(id: Option<&str>, url: &str) -> ProviderFields {
        ProviderFields {
            id: id.map(str::to_owned),
            name: "Ollama".into(),
            kind: ProviderKind::Ollama,
            base_url: url.into(),
            model: "llama3.2".into(),
        }
    }

    #[test]
    fn providers_are_saved_and_chosen_per_feature() {
        let dir = tempfile::tempdir().expect("dir");
        let runtime = ProviderRuntime::open(dir.path(), Secrets::new("spellbar-test"));
        assert_eq!(runtime.for_feature(Some("chat")), None);
        let id = runtime
            .save(&fields(None, "http://localhost:11434/v1"), None)
            .expect("save");
        assert_eq!(id, "ollama");
        runtime.choose("chat", Some(&id)).expect("choose");
        assert_eq!(runtime.for_feature(Some("quick-ai")), None);
        assert_eq!(runtime.for_feature(None), None);

        let reopened = ProviderRuntime::open(dir.path(), Secrets::new("spellbar-test"));
        let chat = reopened.for_feature(Some("chat")).expect("chat provider");
        assert_eq!(chat.model, "llama3.2");
        let state = reopened.state();
        assert!(!state.providers[0].leaves_device);
        assert_eq!(state.features.len(), 5);

        let error = reopened
            .save(&fields(Some("ollama"), "http://example.com/v1"), None)
            .expect_err("plain HTTP off this computer");
        assert!(error.contains("https"), "{error}");
        reopened.remove("ollama").expect("remove");
        assert_eq!(reopened.for_feature(Some("chat")), None);
    }

    #[test]
    fn a_new_provider_is_added_with_its_key_or_not_at_all() {
        let dir = tempfile::tempdir().expect("dir");
        let runtime = ProviderRuntime::open(dir.path(), Secrets::new("spellbar-test-add"));
        let result = runtime.save(&fields(None, "http://localhost:11434/v1"), Some("sk-test"));
        match result {
            // A system with a keychain keeps the key and adds the provider.
            Ok(id) => {
                assert!(runtime.config().provider(&id).is_some());
                runtime.remove(&id).expect("remove");
            }
            // Without one, and without a file to fall back to, nothing is added, so sending
            // the form again makes no duplicate.
            Err(error) => {
                assert!(error.contains("API key"), "{error}");
                assert!(runtime.config().providers.is_empty());
            }
        }
    }

    #[test]
    fn without_a_keychain_keys_are_kept_in_the_encrypted_file() {
        let dir = tempfile::tempdir().expect("dir");
        let secrets = Secrets::with_file("spellbar-test-file", &dir.path().join("data"));
        let runtime = ProviderRuntime::open(dir.path(), secrets.clone());
        let id = runtime
            .save(&fields(None, "http://localhost:11434/v1"), Some("sk-test"))
            .expect("added");
        assert_eq!(runtime.key(&id).as_deref(), Some("sk-test"));
        let state = runtime.state();
        assert!(state.providers[0].has_key);
        assert_eq!(
            state.keys_in_file,
            secrets.storage() == Storage::EncryptedFile
        );
        runtime.remove(&id).expect("remove");
        assert_eq!(runtime.key(&id), None);
    }

    #[test]
    fn edits_on_disk_apply_without_a_restart() {
        let dir = tempfile::tempdir().expect("dir");
        let runtime = ProviderRuntime::open(dir.path(), Secrets::new("spellbar-test"));
        let (sender, receiver) = std::sync::mpsc::channel();
        runtime.on_change(move || {
            let _ = sender.send(());
        });
        std::fs::write(
            dir.path().join(CONFIG_FILE),
            r#"{ "providers": [{ "id": "lm", "name": "LM Studio", "kind": "lmStudio",
                 "baseUrl": "http://localhost:1234/v1", "model": "qwen" }],
                 "features": { "translate": "lm" } }"#,
        )
        .expect("written");
        receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the change was heard");
        assert_eq!(
            runtime.for_feature(Some("translate")).map(|p| p.model),
            Some("qwen".into())
        );
        assert_eq!(runtime.state().error, None);
    }

    #[test]
    fn the_audit_names_the_host_only() {
        assert_eq!(
            host_of("https://key@api.example.com:8443/v1?x"),
            "api.example.com:8443"
        );
        assert_eq!(host_of("http://localhost:11434/v1"), "localhost:11434");
    }
}
