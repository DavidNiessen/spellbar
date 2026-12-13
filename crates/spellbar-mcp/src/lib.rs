//! The Model Context Protocol (AI-6): a client for MCP servers the user adds, over stdio or
//! Streamable HTTP, and a local server that offers Spellbar's own tools to other agents on
//! this computer.
//!
//! The client speaks protocol 2025-11-25 (and the versions a server answers with that this
//! crate knows), starting with `initialize`. A server that has no `initialize` (the
//! stateless revision) is used without it. The server answers both.

pub mod client;
pub mod config;
pub mod jsonrpc;
pub mod server;

pub use client::{CallResult, Client, ConnectOptions, McpError, RemoteTool};
pub use config::{ClientEntry, LocalServer, McpConfig, ServerConfig, Transport};
pub use server::{LocalTool, Server, ServerHandler};

/// The protocol version the client asks for and the server prefers.
pub const PROTOCOL_VERSION: &str = "2025-11-25";

/// The stateless revision, which has no `initialize`.
pub const STATELESS_VERSION: &str = "2026-07-28";

/// The versions this crate speaks, newest first.
pub const SUPPORTED_VERSIONS: &[&str] = &[
    STATELESS_VERSION,
    PROTOCOL_VERSION,
    "2025-06-18",
    "2025-03-26",
];
