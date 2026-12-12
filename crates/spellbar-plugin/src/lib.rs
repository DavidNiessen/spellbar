//! Spellbar plugins as the app sees them (extensions spec).
//!
//! - [`manifest`]: `spellbar.json`, its types and its validation, with errors that name the
//!   place in the file. The JSON Schema for editors is `schemas/plugin-manifest.v1.json`.
//! - [`package`]: a plugin folder on disk: the manifest, the command modules in `dist/` and
//!   the assets.
//! - [`ipc`]: the framed JSON protocol between the app and the plugin host sidecar.
//! - [`supervisor`]: the app's side of that protocol: starts the host, restarts it after a
//!   crash with a growing delay and disables a plugin that keeps crashing it.

#![warn(missing_docs)]

pub mod ipc;
pub mod manifest;
pub mod package;
pub mod supervisor;

pub use manifest::{
    API_VERSION, Capabilities, CapabilityInfo, Command, CommandMode, MANIFEST_FILE, Manifest,
    ManifestError, ManifestErrors, PluginId,
};
pub use package::{Package, PackageError};
pub use supervisor::{ApiHandler, HostConfig, HostError, PluginHost};
