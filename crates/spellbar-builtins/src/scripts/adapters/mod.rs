//! Protocol adapters (EXT-9): scripts that talk to Spellbar in a plain protocol, shown through
//! the same view protocol as every other command.
//!
//! | Mode | Protocol |
//! | --- | --- |
//! | `list` | The script prints a JSON item list ([`items`]); Spellbar filters it, or with `@spellbar.filter script` runs it again for every query. |
//! | `dmenu` | The script prints lines; the chosen line is handed to it in a second run, whose lines (if any) are the next list. |
//! | `jsonrpc` | A long-running process speaks JSON-RPC 2.0 over standard input and output, one message per line ([`rpc`]). |
//!
//! Every run gets `SPELLBAR_ADAPTER` (the mode) in its environment.

pub mod items;
mod list;
pub mod rpc;

use std::time::Duration;

use spellbar_core::{ActionError, ActionOutcome, Outcome, ToastStyle};

pub use items::{ActionKind, ScriptAction, ScriptItem, ScriptList, ViewOptions};
pub use list::{AdapterListView, Format};
pub use rpc::{RpcClient, RpcView};

use super::run::{Invocation, ScriptRun, Status};

/// How long a list or dmenu script may take to print its list.
pub const LIST_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a script may take to act on a chosen row.
pub const ACTION_TIMEOUT: Duration = Duration::from_secs(30);

/// Runs `invocation` to its end and answers its standard output, or why it failed.
pub(crate) fn run_once(invocation: Invocation, timeout: Duration) -> Result<String, String> {
    let run = ScriptRun::start(invocation, Some(timeout), |_, _| {});
    // The run times itself out; the extra wait covers stopping it.
    if !run.wait(timeout + Duration::from_secs(5)) {
        run.stop();
        return Err("The script did not finish".into());
    }
    let summary = run.summary();
    if summary.status == Status::Succeeded {
        Ok(run.stdout().0)
    } else {
        Err(summary.failure())
    }
}

/// Does what a row's copy, paste, open or reveal action asks for with `value`.
/// Paths are relative to `folder`, the script's.
pub(crate) fn carry_out(
    kind: ActionKind,
    value: String,
    folder: &std::path::Path,
) -> Result<Outcome, ActionError> {
    match kind {
        ActionKind::Copy => Ok(ActionOutcome::CopyText { text: value }.into()),
        ActionKind::Paste => Ok(ActionOutcome::PasteText { text: value }.into()),
        ActionKind::Open => {
            open(&value, folder)?;
            Ok(ActionOutcome::Close.into())
        }
        ActionKind::Reveal => {
            spellbar_platform::shell::reveal(&super::library::resolve(&value, folder))
                .map_err(|error| ActionError::Failed(error.to_string()))?;
            Ok(ActionOutcome::Close.into())
        }
        ActionKind::Run => Err(ActionError::Failed("Running is up to the adapter".into())),
    }
}

/// Opens a web or mail link in the browser, anything else as a file or folder (relative to
/// `folder`).
pub(crate) fn open(value: &str, folder: &std::path::Path) -> Result<(), ActionError> {
    let lower = value.trim().to_ascii_lowercase();
    let result = if ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        spellbar_platform::shell::open_url(value.trim())
    } else {
        let path = super::library::resolve(value, folder);
        spellbar_platform::shell::open_path(&path)
    };
    result.map_err(|error| ActionError::Failed(error.to_string()))
}

/// A failure toast.
pub(crate) fn failure(message: impl Into<String>) -> Outcome {
    ActionOutcome::Toast {
        style: ToastStyle::Failure,
        message: message.into(),
    }
    .into()
}
