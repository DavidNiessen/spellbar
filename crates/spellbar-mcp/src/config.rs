//! `mcp.json`: the MCP servers the user added, and Spellbar's own server.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How to reach a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum Transport {
    /// A program Spellbar starts, speaking over its standard input and output.
    Stdio {
        /// The program.
        command: String,
        /// Its arguments.
        #[serde(default)]
        args: Vec<String>,
        /// Extra environment variables.
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    /// A server at a URL (Streamable HTTP).
    Http {
        /// The MCP endpoint: `https://…`, or `http://` on this computer.
        url: String,
        /// Extra headers, such as `Authorization`.
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

/// A server the user added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ServerConfig {
    /// Its name: letters, digits, `-` and `_`; unique.
    pub name: String,
    /// Whether Spellbar connects to it and offers its tools.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// How to reach it.
    pub transport: Transport,
}

fn yes() -> bool {
    true
}

impl ServerConfig {
    /// What is wrong with it, if anything.
    pub fn problem(&self) -> Option<String> {
        if self.name.is_empty()
            || self.name.len() > 40
            || !self
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Some("The name uses letters, digits, “-” and “_”, at most 40 of them".into());
        }
        match &self.transport {
            Transport::Stdio { command, .. } if command.trim().is_empty() => {
                Some("Enter the command that starts the server".into())
            }
            Transport::Http { url, .. } => url_problem(url),
            Transport::Stdio { .. } => None,
        }
    }
}

/// Whether `url` is an address on this computer.
pub fn is_local(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = if host.starts_with('[') {
        host.split_once(']').map_or(host, |(inside, _)| inside)
    } else {
        host.split(':').next().unwrap_or(host)
    };
    let host = host.trim_start_matches('[');
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

fn url_problem(url: &str) -> Option<String> {
    if url.starts_with("https://") || (url.starts_with("http://") && is_local(url)) {
        None
    } else {
        Some("Enter an https:// URL, or http:// for a server on this computer".into())
    }
}

/// A program that asked to use Spellbar's server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ClientEntry {
    /// The name it gives (`clientInfo.name`).
    pub name: String,
    /// Whether the user let it in.
    pub approved: bool,
    /// When it last connected, in milliseconds since the Unix epoch.
    #[serde(default)]
    #[cfg_attr(feature = "specta", specta(type = Option<f64>))]
    pub last_seen: Option<u64>,
}

/// Spellbar's own MCP server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct LocalServer {
    /// Whether it runs.
    #[serde(default)]
    pub enabled: bool,
    /// Its port on 127.0.0.1.
    #[serde(default = "default_port")]
    pub port: u16,
    /// Keys of the tools it offers.
    #[serde(default = "default_exposed")]
    pub exposed: Vec<String>,
    /// The programs that asked to use it.
    #[serde(default)]
    pub clients: Vec<ClientEntry>,
}

/// The port Spellbar's server listens on unless the user picks another.
pub const DEFAULT_PORT: u16 = 47_731;

fn default_port() -> u16 {
    DEFAULT_PORT
}

/// The tools offered until the user picks: those that only read.
fn default_exposed() -> Vec<String> {
    [
        "spellbar:current-time",
        "spellbar:search-files",
        "spellbar:calendar-today",
        "spellbar:list-timers",
    ]
    .map(String::from)
    .to_vec()
}

impl Default for LocalServer {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_PORT,
            exposed: default_exposed(),
            clients: Vec::new(),
        }
    }
}

/// Everything in `mcp.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConfig {
    /// The servers the user added.
    #[serde(default)]
    pub servers: Vec<ServerConfig>,
    /// Spellbar's own server.
    #[serde(default)]
    pub server: LocalServer,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_is_for_this_computer_only() {
        assert!(is_local("http://127.0.0.1:3000/mcp"));
        assert!(is_local("http://localhost/mcp"));
        assert!(is_local("http://[::1]:8080/mcp"));
        assert!(!is_local("http://localhost.example.com/mcp"));
        assert!(!is_local("http://127.0.0.1@evil.example/mcp"));
        let server = |url: &str| ServerConfig {
            name: "docs".into(),
            enabled: true,
            transport: Transport::Http {
                url: url.into(),
                headers: BTreeMap::new(),
            },
        };
        assert!(server("https://mcp.example.com/mcp").problem().is_none());
        assert!(server("http://localhost:3000/mcp").problem().is_none());
        assert!(server("http://mcp.example.com/mcp").problem().is_some());
        let mut named = server("https://a.example/mcp");
        named.name = "has space".into();
        assert!(named.problem().is_some());
    }

    #[test]
    fn the_file_reads_with_defaults() {
        let config: McpConfig = serde_json::from_str(
            r#"{"servers":[{"name":"fs","transport":{"kind":"stdio","command":"mcp-fs"}}]}"#,
        )
        .expect("parsed");
        assert!(config.servers[0].enabled);
        assert!(!config.server.enabled);
        assert_eq!(config.server.port, DEFAULT_PORT);
        assert!(
            config
                .server
                .exposed
                .contains(&"spellbar:search-files".into())
        );
    }
}
