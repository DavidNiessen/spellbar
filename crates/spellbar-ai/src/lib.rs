//! Spellbar's on-device AI (AI spec): what the app needs to run language models locally.
//!
//! - [`manifest`]: the models Spellbar offers, published on this repository's releases.
//! - [`models`]: downloading, checking and deleting models on disk; [`hardware`]: memory and
//!   disk space, for recommending a model.
//! - [`agent`]: the tool loop: model calls, tool calls with the user's approval, results.
//! - [`eval`]: the evaluation harness: task suites, checks and pass rates.
//! - [`chats`]: the chat window's conversations, in SQLite.
//! - [`ipc`]: the framed protocol between the app and the `spellbar-ai-host` sidecar.
//! - [`engine`]: the sidecar's generation loop, written against a [`engine::Model`] so it is
//!   tested without one.
//! - [`presets`]: named assistants with their own instructions, model and tools.
//! - [`providers`]: optional external providers, chosen per feature.
//! - [`tools`]: tool calling with models that have no native tool format.
//! - [`supervisor`]: the app's side: starts the sidecar, streams answers, stops it when idle
//!   and restarts it after a crash.

#![warn(missing_docs)]

pub mod agent;
pub mod chats;
pub mod engine;
pub mod eval;
pub mod hardware;
pub mod ipc;
pub mod manifest;
pub mod models;
pub mod presets;
pub mod providers;
pub mod supervisor;
pub mod tools;

pub use supervisor::{AiError, AiHost, HostConfig, Sink, StreamEvent};
