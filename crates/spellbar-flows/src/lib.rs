//! Workflows (FLOW-1): a trigger, then steps that pass text along, ending in actions, kept
//! as one plain TOML file per workflow.
//!
//! ```toml
//! name = "Summarize Copied Link"
//! icon = "✨"
//!
//! [[triggers]]
//! type = "clipboard"
//! pattern = "^https?://"
//!
//! [[steps]]
//! type = "command"
//! id = "page"
//! command = "web-reader:read"
//! arguments = ["{{input}}"]
//!
//! [[steps]]
//! type = "ai"
//! prompt = "Summarize in three bullet points:\n\n{{steps.page}}"
//!
//! [[steps]]
//! type = "show"
//! title = "Summary"
//! ```
//!
//! - [`spec`]: the file format, read with [`spec::parse`] and written with [`spec::to_toml`].
//!   `schemas/workflow.v1.json` describes the same shape for editors.
//! - [`compile()`]: checks a spec and builds a [`Plan`], with [`Problem`]s for the editor.
//! - [`engine`]: runs a plan through a [`Host`] the app provides, with step outputs as
//!   variables ([`template`]), time limits, cancellation and a [`RunRecord`] for the
//!   [`History`].
//! - [`Library`]: the workflows folder, read again when files change.
//!
//! The engine itself only reads and writes the files a `write-file` step names; commands,
//! scripts, the AI model, the clipboard and the bar are the app's ([`Host`]), so a plugin
//! command run by a workflow goes through the plugin broker as any other run does.

pub mod compile;
pub mod engine;
pub mod history;
pub mod library;
pub mod schedule;
pub mod spec;
pub mod template;
pub mod transform;

pub use compile::{FileEvents, Plan, Problem, Severity, Step, Trigger, compile, hotkey};
pub use engine::{
    AiCall, Cancel, Effect, Host, NoObserver, Observer, Outcome, RunRecord, RunStatus, ScriptCall,
    Shown, Start, StepRecord, StepStatus, run,
};
pub use history::History;
pub use library::{EditError, Library, Workflow};
pub use spec::{
    ArgumentSpec, ConditionSpec, StepSpec, StepType, TriggerSpec, TriggerType, WorkflowSpec,
};

#[cfg(test)]
mod schema_tests;
#[cfg(test)]
mod tests;
