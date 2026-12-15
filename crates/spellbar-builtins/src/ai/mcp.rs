//! MCP in the app (AI-6): the servers the user added, kept connected, their tools offered to
//! the model; and what Spellbar's own server serves.
//!
//! `mcp.json` in the config folder holds the servers and the local server's settings
//! ([`McpConfig`]). Each enabled server is connected in the background when the app starts
//! and whenever its entry changes; a server that announces a changed tool list is listed
//! again. Its tools are keyed `mcp:<server>/<tool>` and ask before every call unless the server
//! marks them read-only (then once per chat), until the user picks another policy.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;
use spellbar_ai::agent::{CancelToken, check_arguments};
use spellbar_ai::ipc::{ToolCall, ToolSpec};
use spellbar_config::UserFile;
use spellbar_mcp::server::Admission;
use spellbar_mcp::{
    Client, ClientEntry, ConnectOptions, LocalServer, LocalTool, McpConfig, RemoteTool,
    ServerConfig, ServerHandler, Transport,
};

use super::tools::{Policy, Tool, ToolHub, ToolProvider, ToolRunner, ToolSource};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

fn write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Where a server stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum ServerState {
    /// Turned off.
    Off,
    /// Being connected.
    Connecting,
    /// Connected, with its tools listed.
    Ready,
    /// It could not be reached.
    Failed,
}

/// A server as Settings shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ServerStatus {
    /// What the user entered.
    pub config: ServerConfig,
    /// Where it stands.
    pub state: ServerState,
    /// Why it failed.
    pub error: Option<String>,
    /// The protocol version agreed on.
    pub version: Option<String>,
    /// Its tools' names.
    pub tools: Vec<String>,
}

enum Connection {
    Connecting,
    Ready {
        client: Arc<Client>,
        tools: Vec<RemoteTool>,
    },
    Failed(String),
}

type Listener = Arc<dyn Fn() + Send + Sync>;

/// The MCP servers the user added, and the local server's settings.
pub struct McpManager {
    file: Option<UserFile>,
    config: RwLock<McpConfig>,
    /// The connection of each server, with the attempt it belongs to.
    connections: Mutex<HashMap<String, (u64, Connection)>>,
    attempts: Mutex<u64>,
    options: ConnectOptions,
    on_change: RwLock<Option<Listener>>,
    me: Weak<Self>,
}

impl std::fmt::Debug for McpManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpManager")
            .field("servers", &read(&self.config).servers.len())
            .finish_non_exhaustive()
    }
}

impl McpManager {
    /// The servers of `file` (none when it is missing or broken); `options` name the app in
    /// handshakes. Nothing connects until [`connect_all`](Self::connect_all).
    pub fn open(file: Option<UserFile>, options: ConnectOptions) -> Arc<Self> {
        let config = file
            .as_ref()
            .and_then(|file| file.read().ok().flatten())
            .and_then(|text| {
                serde_json::from_str::<McpConfig>(&text)
                    .inspect_err(|error| log::warn!("mcp.json is broken: {error}"))
                    .ok()
            })
            .unwrap_or_default();
        Arc::new_cyclic(|me| Self {
            file,
            config: RwLock::new(config),
            connections: Mutex::new(HashMap::new()),
            attempts: Mutex::new(0),
            options,
            on_change: RwLock::new(None),
            me: me.clone(),
        })
    }

    /// Calls `listener` when servers, their tools or the local server's settings change.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        *write(&self.on_change) = Some(Arc::new(listener));
    }

    fn changed(&self) {
        let listener = read(&self.on_change).clone();
        if let Some(listener) = listener {
            listener();
        }
    }

    /// Everything in `mcp.json`.
    pub fn config(&self) -> McpConfig {
        read(&self.config).clone()
    }

    fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&*read(&self.config))
            .map_err(|error| error.to_string())?;
        if let Some(file) = &self.file {
            file.write(&format!("{text}\n"))
                .map_err(|error| format!("Could not save mcp.json: {error}"))?;
        }
        Ok(())
    }

    /// Connects every enabled server, each on its own thread.
    pub fn connect_all(&self) {
        let names: Vec<String> = read(&self.config)
            .servers
            .iter()
            .filter(|server| server.enabled)
            .map(|server| server.name.clone())
            .collect();
        for name in names {
            self.connect(&name);
        }
    }

    /// Connects (again) to server `name`, dropping its current connection.
    pub fn connect(&self, name: &str) {
        let Some(config) = read(&self.config)
            .servers
            .iter()
            .find(|server| server.name == name)
            .cloned()
        else {
            return;
        };
        let attempt = {
            let mut attempts = lock(&self.attempts);
            *attempts += 1;
            *attempts
        };
        if !config.enabled {
            lock(&self.connections).remove(name);
            self.changed();
            return;
        }
        lock(&self.connections).insert(name.to_owned(), (attempt, Connection::Connecting));
        self.changed();
        let me = self.me.clone();
        let mut options = self.options.clone();
        let server = name.to_owned();
        let listening = self.me.clone();
        options.on_notification = Some(Arc::new(move |method: &str| {
            if method == "notifications/tools/list_changed"
                && let Some(manager) = listening.upgrade()
            {
                manager.refresh_tools(&server);
            }
        }));
        let spawned = std::thread::Builder::new()
            .name("mcp-connect".into())
            .spawn(move || {
                let connection = Client::connect(&config, &options).and_then(|client| {
                    let tools = client.list_tools()?;
                    Ok(Connection::Ready {
                        client: Arc::new(client),
                        tools,
                    })
                });
                let connection = connection.unwrap_or_else(|error| {
                    log::warn!("MCP server {}: {error}", config.name);
                    Connection::Failed(error.to_string())
                });
                if let Some(manager) = me.upgrade() {
                    manager.settle(&config.name, attempt, connection);
                }
            });
        if let Err(error) = spawned {
            self.settle(name, attempt, Connection::Failed(error.to_string()));
        }
    }

    /// Keeps a finished attempt, unless a newer one started.
    fn settle(&self, name: &str, attempt: u64, connection: Connection) {
        {
            let mut connections = lock(&self.connections);
            match connections.get(name) {
                Some((current, _)) if *current == attempt => {
                    connections.insert(name.to_owned(), (attempt, connection));
                }
                _ => return,
            }
        }
        self.changed();
    }

    /// Lists server `name`'s tools again, after it said they changed.
    fn refresh_tools(&self, name: &str) {
        let me = self.me.clone();
        let name = name.to_owned();
        let _ = std::thread::Builder::new()
            .name("mcp-tools".into())
            .spawn(move || {
                let Some(manager) = me.upgrade() else {
                    return;
                };
                let Some((attempt, client)) = manager.client(&name) else {
                    return;
                };
                if let Ok(tools) = client.list_tools() {
                    manager.settle(&name, attempt, Connection::Ready { client, tools });
                }
            });
    }

    fn client(&self, name: &str) -> Option<(u64, Arc<Client>)> {
        match lock(&self.connections).get(name) {
            Some((attempt, Connection::Ready { client, .. })) => {
                Some((*attempt, Arc::clone(client)))
            }
            _ => None,
        }
    }

    /// Every server with where it stands.
    pub fn statuses(&self) -> Vec<ServerStatus> {
        let connections = lock(&self.connections);
        read(&self.config)
            .servers
            .iter()
            .map(|config| {
                let (state, error, version, tools) = match connections.get(&config.name) {
                    _ if !config.enabled => (ServerState::Off, None, None, Vec::new()),
                    Some((_, Connection::Ready { client, tools })) => (
                        ServerState::Ready,
                        None,
                        Some(client.version().to_owned()),
                        tools.iter().map(|tool| tool.name.clone()).collect(),
                    ),
                    Some((_, Connection::Failed(error))) => {
                        (ServerState::Failed, Some(error.clone()), None, Vec::new())
                    }
                    Some((_, Connection::Connecting)) | None => {
                        (ServerState::Connecting, None, None, Vec::new())
                    }
                };
                ServerStatus {
                    config: config.clone(),
                    state,
                    error,
                    version,
                    tools,
                }
            })
            .collect()
    }

    /// Adds a server, or changes the one named `original`, then connects it.
    ///
    /// # Errors
    ///
    /// When the entry is wrong, its name is taken, or the file cannot be written.
    pub fn save_server(&self, original: Option<&str>, server: &ServerConfig) -> Result<(), String> {
        if let Some(problem) = server.problem() {
            return Err(problem);
        }
        {
            let mut config = write(&self.config);
            if config
                .servers
                .iter()
                .any(|other| other.name == server.name && Some(other.name.as_str()) != original)
            {
                return Err(format!("A server is already named “{}”", server.name));
            }
            match original.and_then(|name| config.servers.iter().position(|s| s.name == name)) {
                Some(index) => config.servers[index] = server.clone(),
                None => config.servers.push(server.clone()),
            }
        }
        self.save()?;
        if let Some(original) = original.filter(|name| *name != server.name) {
            lock(&self.connections).remove(original);
        }
        self.connect(&server.name);
        Ok(())
    }

    /// Removes server `name` and closes its connection.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn remove_server(&self, name: &str) -> Result<(), String> {
        write(&self.config)
            .servers
            .retain(|server| server.name != name);
        self.save()?;
        lock(&self.connections).remove(name);
        self.changed();
        Ok(())
    }

    /// Turns server `name` on (connecting it) or off (closing it).
    ///
    /// # Errors
    ///
    /// When there is no such server or the file cannot be written.
    pub fn set_enabled(&self, name: &str, enabled: bool) -> Result<(), String> {
        {
            let mut config = write(&self.config);
            let server = config
                .servers
                .iter_mut()
                .find(|server| server.name == name)
                .ok_or_else(|| format!("No server “{name}”"))?;
            server.enabled = enabled;
        }
        self.save()?;
        self.connect(name);
        Ok(())
    }

    /// Changes the local server's settings; its clients are kept as they are.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn set_local(&self, enabled: bool, port: u16, exposed: Vec<String>) -> Result<(), String> {
        {
            let mut config = write(&self.config);
            config.server.enabled = enabled;
            config.server.port = port;
            config.server.exposed = exposed;
        }
        self.save()?;
        self.changed();
        Ok(())
    }

    /// The local server's settings.
    pub fn local(&self) -> LocalServer {
        read(&self.config).server.clone()
    }

    /// Whether client `name` may use the local server; a new client is recorded, waiting
    /// for the user.
    pub fn admit(&self, name: &str) -> Admission {
        let (admission, added) = {
            let mut config = write(&self.config);
            let clients = &mut config.server.clients;
            if let Some(client) = clients.iter_mut().find(|client| client.name == name) {
                client.last_seen = Some(now_ms());
                let admission = if client.approved {
                    Admission::Allowed
                } else {
                    Admission::Waiting
                };
                (admission, false)
            } else {
                clients.push(ClientEntry {
                    name: name.to_owned(),
                    approved: false,
                    last_seen: Some(now_ms()),
                });
                (Admission::Waiting, true)
            }
        };
        if added {
            if let Err(error) = self.save() {
                log::warn!("{error}");
            }
            self.changed();
        }
        admission
    }

    /// Approves client `name` (`Some(true)`), takes its approval back (`Some(false)`) or
    /// forgets it (`None`; it will ask again).
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn set_client(&self, name: &str, approved: Option<bool>) -> Result<(), String> {
        {
            let mut config = write(&self.config);
            let clients = &mut config.server.clients;
            match approved {
                Some(approved) => {
                    if let Some(client) = clients.iter_mut().find(|client| client.name == name) {
                        client.approved = approved;
                    }
                }
                None => clients.retain(|client| client.name != name),
            }
        }
        self.save()?;
        self.changed();
        Ok(())
    }
}

/// A model-facing name: `<server>_<tool>` with anything but letters, digits, `_` and `-`
/// turned into `_`.
fn model_name(server: &str, tool: &str) -> String {
    format!("{server}_{tool}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// What a server reaches, for the tool card.
fn reach(config: &ServerConfig) -> String {
    match &config.transport {
        Transport::Stdio { command, .. } => format!("Runs a program on this computer: {command}"),
        Transport::Http { url, .. } if spellbar_mcp::config::is_local(url) => {
            format!("Talks to a server on this computer: {url}")
        }
        Transport::Http { url, .. } => format!("Sends data to {url}"),
    }
}

/// The connected servers' tools, for the [`ToolHub`].
#[derive(Debug, Clone)]
pub struct McpTools(pub Arc<McpManager>);

impl ToolProvider for McpTools {
    fn tools(&self) -> Vec<Tool> {
        let manager = &self.0;
        let configs = read(&manager.config).servers.clone();
        let connections = lock(&manager.connections);
        let mut tools = Vec::new();
        for config in configs.iter().filter(|config| config.enabled) {
            let Some((_, Connection::Ready { tools: remote, .. })) = connections.get(&config.name)
            else {
                continue;
            };
            for tool in remote {
                tools.push(Tool {
                    key: format!("mcp:{}/{}", config.name, tool.name),
                    spec: ToolSpec {
                        name: model_name(&config.name, &tool.name),
                        description: tool.description.clone(),
                        input_schema: tool.input_schema.clone(),
                    },
                    title: tool.title.clone().unwrap_or_else(|| tool.name.clone()),
                    summary: None,
                    source: ToolSource::Mcp {
                        server: config.name.clone(),
                    },
                    default_policy: if tool.read_only {
                        Policy::AskOnce
                    } else {
                        Policy::Ask
                    },
                    capabilities: vec![reach(config)],
                    runner: Arc::new(McpRunner {
                        manager: Arc::downgrade(manager),
                        server: config.name.clone(),
                        tool: tool.name.clone(),
                    }),
                    consent: None,
                });
            }
        }
        tools
    }
}

struct McpRunner {
    manager: Weak<McpManager>,
    server: String,
    tool: String,
}

impl ToolRunner for McpRunner {
    fn run(&self, arguments: &Value, cancel: &CancelToken) -> Result<String, String> {
        let manager = self
            .manager
            .upgrade()
            .ok_or_else(|| "Spellbar is quitting".to_owned())?;
        let (_, client) = manager
            .client(&self.server)
            .ok_or_else(|| format!("The MCP server “{}” is not connected", self.server))?;
        let result = client
            .call_tool(&self.tool, arguments, &|| cancel.is_cancelled())
            .map_err(|error| format!("{}: {error}", self.server))?;
        if result.is_error {
            Err(result.text)
        } else {
            Ok(result.text)
        }
    }
}

/// What Spellbar's own server serves: Spellbar's tools the user exposed, to clients the
/// user approved. Calls are audited like the model's.
#[derive(Debug, Clone)]
pub struct LocalTools {
    /// Where the tools come from.
    pub hub: Arc<ToolHub>,
    /// The exposed tools and the clients.
    pub manager: Arc<McpManager>,
}

impl LocalTools {
    fn exposed(&self) -> Vec<Tool> {
        let exposed = read(&self.manager.config).server.exposed.clone();
        self.hub
            .all()
            .into_iter()
            .filter(|tool| {
                tool.source == ToolSource::Spellbar
                    && exposed.contains(&tool.key)
                    && self.hub.policy(&tool.key, tool.default_policy) != Policy::Off
            })
            .collect()
    }
}

impl ServerHandler for LocalTools {
    fn tools(&self) -> Vec<LocalTool> {
        self.exposed()
            .into_iter()
            .map(|tool| LocalTool {
                name: tool.spec.name,
                title: tool.title,
                description: tool.spec.description,
                input_schema: tool.spec.input_schema,
            })
            .collect()
    }

    fn admit(&self, client: &str) -> Admission {
        self.manager.admit(client)
    }

    fn call(&self, client: &str, name: &str, arguments: &Value) -> Result<String, String> {
        let mut tool = self
            .exposed()
            .into_iter()
            .find(|tool| tool.spec.name == name)
            .ok_or_else(|| format!("No tool “{name}”"))?;
        let call = ToolCall {
            id: format!("mcp-{}", now_ms()),
            name: name.to_owned(),
            arguments: arguments.to_string(),
        };
        let checked = check_arguments(&tool.spec, &call.arguments);
        let result =
            checked.and_then(|arguments| tool.runner.run(&arguments, &CancelToken::default()));
        tool.title = format!("{} (for {client})", tool.title);
        self.hub.record(&tool, &call, true, Some(result.is_ok()));
        result
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn manager() -> (Arc<McpManager>, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = UserFile::new(dir.path().join("mcp.json"));
        (McpManager::open(Some(file), ConnectOptions::default()), dir)
    }

    fn stdio(name: &str, command: &str) -> ServerConfig {
        ServerConfig {
            name: name.into(),
            enabled: true,
            transport: Transport::Stdio {
                command: command.into(),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
        }
    }

    fn wait_for(manager: &McpManager, name: &str, state: ServerState) -> ServerStatus {
        for _ in 0..200 {
            if let Some(status) = manager
                .statuses()
                .into_iter()
                .find(|status| status.config.name == name && status.state == state)
            {
                return status;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("{name} never became {state:?}: {:?}", manager.statuses());
    }

    #[test]
    fn servers_are_saved_checked_and_connected() {
        let (manager, dir) = manager();
        assert!(manager.save_server(None, &stdio("bad name", "x")).is_err());
        manager
            .save_server(None, &stdio("missing", "/nonexistent/mcp-server"))
            .expect("saved");
        assert!(
            manager
                .save_server(None, &stdio("missing", "/other"))
                .expect_err("taken")
                .contains("already")
        );
        let failed = wait_for(&manager, "missing", ServerState::Failed);
        assert!(failed.error.expect("why").contains("Could not start"));
        manager.set_enabled("missing", false).expect("off");
        wait_for(&manager, "missing", ServerState::Off);
        assert!(McpTools(Arc::clone(&manager)).tools().is_empty());

        let saved = std::fs::read_to_string(dir.path().join("mcp.json")).expect("file");
        let reopened = McpManager::open(
            Some(UserFile::new(dir.path().join("mcp.json"))),
            ConnectOptions::default(),
        );
        assert_eq!(reopened.config().servers.len(), 1, "{saved}");
        manager.remove_server("missing").expect("removed");
        assert!(manager.statuses().is_empty());
    }

    #[test]
    fn new_clients_wait_for_the_user() {
        let (manager, _dir) = manager();
        assert_eq!(manager.admit("agent"), Admission::Waiting);
        assert_eq!(manager.local().clients[0].name, "agent");
        manager.set_client("agent", Some(true)).expect("approved");
        assert_eq!(manager.admit("agent"), Admission::Allowed);
        manager.set_client("agent", None).expect("forgotten");
        assert!(manager.local().clients.is_empty());
    }

    #[test]
    fn the_local_server_offers_the_exposed_tools_to_approved_clients() {
        use crate::ai::tools::builtin::{BuiltinTools, current_time, tool};

        let (manager, _dir) = manager();
        let hub = Arc::new(ToolHub::new(None));
        let secret = tool(
            "secret",
            "secret",
            "Secret",
            "Not exposed",
            serde_json::json!({ "type": "object" }),
            |_: &Value, _: &CancelToken| Ok("no".to_owned()),
        );
        hub.add_provider(Arc::new(BuiltinTools(vec![current_time(), secret])));
        let local = LocalTools {
            hub: Arc::clone(&hub),
            manager: Arc::clone(&manager),
        };
        let names: Vec<String> = local.tools().into_iter().map(|tool| tool.name).collect();
        assert_eq!(names, ["current_time"]);
        assert!(
            local
                .call("agent", "secret", &serde_json::json!({}))
                .is_err()
        );
        let time = local
            .call("agent", "current_time", &serde_json::json!({}))
            .expect("the time");
        assert!(time.contains("time zone"), "{time}");
        hub.set_policy("spellbar:current-time", Some(Policy::Off))
            .expect("off");
        assert!(local.tools().is_empty());
    }

    #[test]
    fn names_are_valid_for_the_model() {
        assert_eq!(model_name("files", "read.file"), "files_read_file");
        assert!(reach(&stdio("a", "npx")).contains("npx"));
    }
}
