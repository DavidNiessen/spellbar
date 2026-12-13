//! What a workflow's steps reach: commands of the bar through the search engine (plugin
//! commands through their host and the broker, as when run from the bar), scripts through
//! the script runner, and the app for the AI model, the clipboard and the bar.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use spellbar_core::protocol::View;
use spellbar_core::{ActionContext, ActionOutcome, ItemId, SearchEngine, ToastStyle};
use spellbar_flows::{AiCall, Cancel, Effect, Host, ScriptCall};

use super::WorkflowApp;
use crate::scripts::{Invocation, ScriptRun, Status};

/// How often a waiting step checks whether its run was cancelled.
const POLL: Duration = Duration::from_millis(50);

/// The host of every workflow run. Effects go to `effects`, which the run decides about
/// (performed, shown in the bar's run view, or only recorded in a test run).
pub(crate) struct StepHost {
    pub(crate) engine: Weak<SearchEngine>,
    pub(crate) app: Arc<dyn WorkflowApp>,
    pub(crate) effects: Box<dyn Fn(Effect) -> Result<(), String> + Send + Sync>,
}

impl Host for StepHost {
    fn command(
        &self,
        command: &str,
        action: Option<&str>,
        arguments: &[String],
        cancel: &Cancel,
        timeout: Duration,
    ) -> Result<String, String> {
        let engine = self
            .engine
            .upgrade()
            .ok_or_else(|| "Spellbar is shutting down".to_owned())?;
        run_command(&engine, command, action, arguments, cancel, timeout)
    }

    fn script(
        &self,
        call: &ScriptCall,
        cancel: &Cancel,
        timeout: Duration,
    ) -> Result<String, String> {
        run_script(call, cancel, timeout)
    }

    fn ai(&self, call: &AiCall, cancel: &Cancel, timeout: Duration) -> Result<String, String> {
        self.app.ai(call, cancel, timeout)
    }

    fn clipboard(&self) -> Option<String> {
        self.app.clipboard_text()
    }

    fn effect(&self, effect: Effect) -> Result<(), String> {
        (self.effects)(effect)
    }
}

/// Does an effect for real.
pub(crate) fn perform(app: &dyn WorkflowApp, effect: Effect) -> Result<(), String> {
    match effect {
        Effect::Copy(text) => app.copy(&text),
        Effect::Paste(text) => app.paste(&text),
        Effect::Notify { title, body } => {
            app.notify(&title, &body);
            Ok(())
        }
        Effect::Hud(message) => {
            app.hud(&message);
            Ok(())
        }
        Effect::Open(target) => open(&target),
        Effect::Show(shown) => {
            app.present(Box::new(super::view::ShownView::new(shown)));
            Ok(())
        }
    }
}

/// Opens a link in the browser or a file or folder in its application.
fn open(target: &str) -> Result<(), String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("There is nothing to open".into());
    }
    let lower = target.to_ascii_lowercase();
    let is_link = ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme));
    if is_link {
        spellbar_platform::shell::open_url(target).map_err(|error| error.to_string())
    } else {
        let path = spellbar_flows::compile::expand_home(target);
        if !path.exists() {
            return Err(format!("{} does not exist", path.display()));
        }
        spellbar_platform::shell::open_path(&path).map_err(|error| error.to_string())
    }
}

/// Runs a command of the bar and answers its text: what it would copy or paste, the message
/// it shows, or the text of the view it opens (a detail view's Markdown, a list's rows).
pub(crate) fn run_command(
    engine: &SearchEngine,
    command: &str,
    action: Option<&str>,
    arguments: &[String],
    cancel: &Cancel,
    timeout: Duration,
) -> Result<String, String> {
    if !command.contains(':') {
        return Err(format!(
            "“{command}” is not a command ID; IDs look like provider:command"
        ));
    }
    let id = ItemId::from(command);
    let item = engine
        .item(&id)
        .ok_or_else(|| format!("There is no command “{command}”"))?;
    let action = match action {
        Some(action) => action.to_owned(),
        None => item
            .primary_action()
            .map(|action| action.id.clone())
            .ok_or_else(|| format!("“{}” has nothing to run", item.title))?,
    };
    let context = ActionContext {
        arguments: arguments.to_vec(),
        ..ActionContext::default()
    };
    let outcome = engine
        .perform(&item.id, &action, &context)
        .map_err(|error| error.to_string())?;
    match outcome {
        ActionOutcome::CopyText { text } | ActionOutcome::PasteText { text } => Ok(text),
        ActionOutcome::Toast {
            style: ToastStyle::Failure,
            message,
        } => Err(message),
        ActionOutcome::Hud { message } | ActionOutcome::Toast { message, .. } => Ok(message),
        ActionOutcome::Invalid { errors } => Err(errors
            .message
            .or_else(|| errors.fields.first().map(|field| field.message.clone()))
            .unwrap_or_else(|| "The command did not accept its arguments".into())),
        ActionOutcome::Confirm { confirmation } => Err(format!(
            "“{}” asks first (“{}”); run it from the bar",
            item.title, confirmation.title
        )),
        ActionOutcome::Push { view } => {
            let text = view_text(engine, view.id, view.view, cancel, timeout);
            engine.views().close(view.id);
            text
        }
        ActionOutcome::Update { view } => {
            text_of(&view).ok_or_else(|| "The command shows a form".to_owned())
        }
        _ => Ok(String::new()),
    }
}

/// The text of an opened view, once it is done loading.
fn view_text(
    engine: &SearchEngine,
    id: spellbar_core::ViewId,
    mut view: View,
    cancel: &Cancel,
    timeout: Duration,
) -> Result<String, String> {
    let started = Instant::now();
    while is_loading(&view) {
        if cancel.is_cancelled() {
            return Err("Cancelled".into());
        }
        if started.elapsed() >= timeout {
            return Err("The command's view did not finish loading in time".into());
        }
        std::thread::sleep(POLL);
        view = engine
            .views()
            .search(id, "")
            .map_err(|error| error.to_string())?;
    }
    text_of(&view).ok_or_else(|| {
        "The command opens a form, which a workflow cannot fill in; run it from the bar".to_owned()
    })
}

fn is_loading(view: &View) -> bool {
    match view {
        View::List(list) => list.loading,
        View::Grid(grid) => grid.loading,
        View::Detail(detail) => detail.loading,
        _ => false,
    }
}

/// A view as text; `None` for a form.
fn text_of(view: &View) -> Option<String> {
    Some(match view {
        View::Detail(detail) => detail.markdown.clone(),
        View::List(list) => list
            .sections
            .iter()
            .flat_map(|section| &section.items)
            .map(|item| match &item.subtitle {
                Some(subtitle) if !subtitle.is_empty() => format!("{}\t{subtitle}", item.title),
                _ => item.title.clone(),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        View::Grid(grid) => grid
            .sections
            .iter()
            .flat_map(|section| &section.items)
            .map(|item| item.title.clone())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    })
}

/// Runs a script file or shell line with `call.input` on its standard input and answers
/// its standard output, without the final line break.
pub(crate) fn run_script(
    call: &ScriptCall,
    cancel: &Cancel,
    timeout: Duration,
) -> Result<String, String> {
    let (script, _temporary) = match (&call.path, &call.shell) {
        (Some(path), _) => (path.clone(), None),
        (None, Some(line)) => {
            let file = shell_file(line)
                .map_err(|error| format!("Could not run the command line: {error}"))?;
            (file.to_path_buf(), Some(file))
        }
        (None, None) => return Err("The step names no script".into()),
    };
    let working_dir = std::env::home_dir()
        .filter(|home| home.is_dir())
        .or_else(|| script.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let invocation = Invocation {
        script,
        args: call.arguments.clone(),
        working_dir,
        env: vec![("SPELLBAR_WORKFLOW".into(), "1".into())],
        stdin: Some(call.input.clone()),
    };
    let run = ScriptRun::start(invocation, Some(timeout), |_, _| {});
    while !run.wait(POLL) {
        if cancel.is_cancelled() {
            run.stop();
        }
    }
    let summary = run.summary();
    match summary.status {
        Status::Succeeded => {
            let (mut text, _) = run.stdout();
            if text.ends_with('\n') {
                text.pop();
                if text.ends_with('\r') {
                    text.pop();
                }
            }
            Ok(text)
        }
        Status::Stopped => Err("Cancelled".into()),
        _ => Err(summary.failure()),
    }
}

/// A script file holding `line`, run by `/bin/sh` (on Windows by `cmd`), removed when
/// dropped. The file is closed, so it can run.
fn shell_file(line: &str) -> std::io::Result<tempfile::TempPath> {
    use std::io::Write as _;
    let (suffix, text) = if cfg!(windows) {
        (".cmd", format!("@echo off\r\n{line}\r\n"))
    } else {
        (".sh", format!("#!/bin/sh\n{line}\n"))
    };
    let mut file = tempfile::Builder::new()
        .prefix("spellbar-workflow-")
        .suffix(suffix)
        .tempfile()?;
    file.write_all(text.as_bytes())?;
    file.flush()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(file.path(), std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(file.into_temp_path())
}
