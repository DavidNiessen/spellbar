//! Sync, backups and shareable packs for the config folder (SET-4, SET-5, SET-11).
//!
//! - [`scope`]: which files of the config folder are synced, which stay on one computer,
//!   which are secret.
//! - [`tree`]: sets of files read from and written to a folder, atomically.
//! - [`diff`] and [`merge`]: what changed, and three-way merges with conflicts for the user
//!   to decide.
//! - [`archive`]: settings archives for export, import and backups.
//! - [`backup`]: automatic local backups with retention and restore.
//! - [`git`]: syncing the config folder through a git repository with the built-in client.
//! - [`pack`]: shareable packs of quicklinks, snippets, script commands, AI commands,
//!   workflows, window layouts and themes in a git repository.

#![warn(missing_docs)]

pub mod archive;
pub mod backup;
pub mod diff;
pub mod git;
pub mod merge;
pub mod pack;
pub mod scope;
pub mod tree;
