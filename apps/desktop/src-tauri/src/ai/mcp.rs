//! MCP in the desktop app (AI-6): the servers in `mcp.json`, connected in the background and
//! offered to the model, and Spellbar's own server on `127.0.0.1`, which runs while it is
//! turned on in Settings › AI.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use spellbar_builtins::ai::mcp::{LocalTools, McpManager, McpTools, ServerStatus};
use spellbar_builtins::ai::tools::{ToolHub, ToolSource};
use spellbar_config::UserFile;
use spellbar_mcp::server::random_hex;
use spellbar_mcp::{ClientEntry, ConnectOptions, Server, ServerConfig};
use tauri::{AppHandle, State};

use super::ipc::{blocking, failed, runtime};
use crate::error::CommandError;
use crate::state::AppState;

/// The servers and the local server's settings, in the config folder.
const CONFIG_FILE: &str = "mcp.json";
/// The local server's token, in the data folder.
const TOKEN_FILE: &str = "mcp-token";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// MCP as the app runs it.
pub struct McpRuntime {
    /// The servers the user added and the local server's settings.
    pub manager: Arc<McpManager>,
    hub: Arc<ToolHub>,
    token_path: PathBuf,
    /// The local server while it runs, or why it could not start.
    server: Mutex<Result<Option<Server>, String>>,
}

impl std::fmt::Debug for McpRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpRuntime")
            .field("manager", &self.manager)
            .finish_non_exhaustive()
    }
}

/// Opens `mcp.json`, offers the servers' tools through `hub` and connects them in the
/// background; starts the local server when it is on. The token lives in the data folder,
/// which never syncs; one left in the config folder by an earlier version moves there.
pub fn start(
    app: &AppHandle,
    config_dir: &Path,
    data_dir: &Path,
    hub: &Arc<ToolHub>,
) -> Arc<McpRuntime> {
    let token_path = data_dir.join(TOKEN_FILE);
    let old_token = config_dir.join(TOKEN_FILE);
    if old_token != token_path
        && old_token.exists()
        && !token_path.exists()
        && let Err(error) = std::fs::create_dir_all(data_dir)
            .and_then(|()| std::fs::copy(&old_token, &token_path).map(|_| ()))
            .and_then(|()| std::fs::remove_file(&old_token))
    {
        log::warn!("could not move the MCP token to the data folder: {error}");
    }
    let options = ConnectOptions {
        client_version: app.package_info().version.to_string(),
        ..ConnectOptions::default()
    };
    let manager = McpManager::open(Some(UserFile::new(config_dir.join(CONFIG_FILE))), options);
    hub.add_provider(Arc::new(McpTools(Arc::clone(&manager))));
    let runtime = Arc::new(McpRuntime {
        manager: Arc::clone(&manager),
        hub: Arc::clone(hub),
        token_path,
        server: Mutex::new(Ok(None)),
    });
    let weak = Arc::downgrade(&runtime);
    let notify = app.clone();
    manager.on_change(move || {
        if let Some(runtime) = weak.upgrade() {
            runtime.apply_local_server();
        }
        super::ipc::changed(&notify);
    });
    manager.connect_all();
    runtime.apply_local_server();
    runtime
}

/// Reads the token file, writing a new token first when there is none. Only the user can
/// read it.
fn token(path: &Path) -> std::io::Result<String> {
    if let Ok(text) = std::fs::read_to_string(path) {
        let token = text.trim();
        if token.len() >= 32 {
            return Ok(token.to_owned());
        }
    }
    let token = random_hex(32)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    std::io::Write::write_all(&mut options.open(path)?, format!("{token}\n").as_bytes())?;
    Ok(token)
}

impl McpRuntime {
    /// Starts, restarts or stops the local server to match the settings.
    fn apply_local_server(&self) {
        let local = self.manager.local();
        let mut server = lock(&self.server);
        let running_port = match &*server {
            Ok(Some(running)) => Some(running.address().port()),
            _ => None,
        };
        if !local.enabled {
            if running_port.is_some() || server.is_err() {
                *server = Ok(None);
            }
            return;
        }
        if running_port == Some(local.port) {
            return;
        }
        // Stops the old one first, so the port is free.
        *server = Ok(None);
        let handler = Arc::new(LocalTools {
            hub: Arc::clone(&self.hub),
            manager: Arc::clone(&self.manager),
        });
        *server = token(&self.token_path)
            .and_then(|token| Server::start(local.port, token, handler))
            .map(Some)
            .map_err(|error| {
                log::warn!("the MCP server could not start: {error}");
                format!("Could not listen on port {}: {error}", local.port)
            });
    }

    /// Settings › AI's view of MCP.
    pub fn state(&self) -> McpState {
        let local = self.manager.local();
        let (url, error) = match &*lock(&self.server) {
            Ok(Some(server)) => (Some(server.url()), None),
            Ok(None) => (None, None),
            Err(error) => (None, Some(error.clone())),
        };
        McpState {
            servers: self.manager.statuses(),
            local: LocalServerState {
                enabled: local.enabled,
                port: local.port,
                url,
                error,
                token_path: self.token_path.display().to_string(),
                exposed: local.exposed,
                clients: local.clients,
                tools: self
                    .hub
                    .all()
                    .into_iter()
                    .filter(|tool| tool.source == ToolSource::Spellbar)
                    .map(|tool| ExposableTool {
                        key: tool.key,
                        title: tool.title,
                    })
                    .collect(),
            },
        }
    }
}

/// A tool of Spellbar's that its server can offer.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ExposableTool {
    /// Its key.
    pub key: String,
    /// Its title.
    pub title: String,
}

/// Spellbar's own server.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalServerState {
    /// Turned on.
    pub enabled: bool,
    /// Its port.
    pub port: u16,
    /// Its endpoint while it runs.
    pub url: Option<String>,
    /// Why it does not run although it is on.
    pub error: Option<String>,
    /// The file with the token clients send.
    pub token_path: String,
    /// Keys of the tools it offers.
    pub exposed: Vec<String>,
    /// The programs that asked to use it.
    pub clients: Vec<ClientEntry>,
    /// Spellbar's tools it could offer.
    pub tools: Vec<ExposableTool>,
}

/// Everything Settings › AI › MCP shows.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct McpState {
    /// The servers the user added.
    pub servers: Vec<ServerStatus>,
    /// Spellbar's own server.
    pub local: LocalServerState,
}

/// The local server's settings, as Settings changes them.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalServerFields {
    /// Turned on.
    pub enabled: bool,
    /// Its port, 1024 or above.
    pub port: u16,
    /// Keys of the tools it offers.
    pub exposed: Vec<String>,
}

fn mcp(state: &AppState) -> Result<Arc<McpRuntime>, CommandError> {
    Ok(Arc::clone(&runtime(state)?.mcp))
}

/// The MCP servers and Spellbar's own server.
#[tauri::command]
pub async fn mcp_state(state: State<'_, AppState>) -> Result<McpState, CommandError> {
    let mcp = mcp(&state)?;
    blocking(move || Ok(mcp.state())).await
}

/// Adds a server, or changes the one named `original`, and connects it.
#[tauri::command]
pub async fn mcp_save_server(
    state: State<'_, AppState>,
    original: Option<String>,
    server: ServerConfig,
) -> Result<McpState, CommandError> {
    let mcp = mcp(&state)?;
    blocking(move || {
        mcp.manager
            .save_server(original.as_deref(), &server)
            .map_err(CommandError::InvalidArgument)?;
        Ok(mcp.state())
    })
    .await
}

/// Removes a server.
#[tauri::command]
pub async fn mcp_remove_server(
    state: State<'_, AppState>,
    name: String,
) -> Result<McpState, CommandError> {
    let mcp = mcp(&state)?;
    blocking(move || {
        mcp.manager.remove_server(&name).map_err(failed)?;
        Ok(mcp.state())
    })
    .await
}

/// Turns a server on or off.
#[tauri::command]
pub async fn mcp_set_server_enabled(
    state: State<'_, AppState>,
    name: String,
    enabled: bool,
) -> Result<McpState, CommandError> {
    let mcp = mcp(&state)?;
    blocking(move || {
        mcp.manager.set_enabled(&name, enabled).map_err(failed)?;
        Ok(mcp.state())
    })
    .await
}

/// Connects a server again.
#[tauri::command]
pub async fn mcp_reconnect(
    state: State<'_, AppState>,
    name: String,
) -> Result<McpState, CommandError> {
    let mcp = mcp(&state)?;
    blocking(move || {
        mcp.manager.connect(&name);
        Ok(mcp.state())
    })
    .await
}

/// Changes Spellbar's own server: on or off, its port and the tools it offers.
#[tauri::command]
pub async fn mcp_set_local_server(
    state: State<'_, AppState>,
    fields: LocalServerFields,
) -> Result<McpState, CommandError> {
    if fields.port < 1024 {
        return Err(CommandError::InvalidArgument(
            "Pick a port from 1024 to 65535".into(),
        ));
    }
    let mcp = mcp(&state)?;
    blocking(move || {
        mcp.manager
            .set_local(fields.enabled, fields.port, fields.exposed)
            .map_err(failed)?;
        Ok(mcp.state())
    })
    .await
}

/// Approves a client of Spellbar's server (`true`), takes the approval back (`false`) or
/// forgets it (`null`).
#[tauri::command]
pub async fn mcp_set_client(
    state: State<'_, AppState>,
    name: String,
    approved: Option<bool>,
) -> Result<McpState, CommandError> {
    let mcp = mcp(&state)?;
    blocking(move || {
        mcp.manager.set_client(&name, approved).map_err(failed)?;
        Ok(mcp.state())
    })
    .await
}

/// Copies the server's token, making one first when there is none.
#[tauri::command]
pub async fn mcp_copy_token(state: State<'_, AppState>) -> Result<(), CommandError> {
    let mcp = mcp(&state)?;
    let output = Arc::clone(&state.output);
    blocking(move || {
        let token = token(&mcp.token_path).map_err(failed)?;
        output.copy_text(&token).map_err(failed)
    })
    .await
}
