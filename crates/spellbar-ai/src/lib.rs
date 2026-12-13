//! Spellbar's on-device AI (AI spec): what the app needs to run language models locally.
//!
//! - [`manifest`]: the models Spellbar offers, published on this repository's releases.
//! - [`models`]: downloading, checking and deleting models on disk; [`hardware`]: memory and
//!   disk space, for recommending a model.
//! - [`chats`]: the chat window's conversations, in SQLite.
//! - [`ipc`]: the framed protocol between the app and the `spellbar-ai-host` sidecar.
//! - [`engine`]: the sidecar's generation loop, written against a [`engine::Model`] so it is
//!   tested without one.
//! - [`supervisor`]: the app's side: starts the sidecar, streams answers, stops it when idle
//!   and restarts it after a crash.

#![warn(missing_docs)]

pub mod chats;
pub mod engine;
pub mod hardware;
pub mod ipc;
pub mod manifest;
pub mod models;
pub mod supervisor;

pub use supervisor::{AiError, AiHost, HostConfig, Sink, StreamEvent};
