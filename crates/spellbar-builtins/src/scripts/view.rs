//! The views of script commands: the output of a running script, a script's problems, and
//! the overview of all scripts and their folders.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use spellbar_core::protocol::{
    ActionSpec as Action, DetailView, EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView,
    Metadata, SearchBar, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, Outcome, ToastStyle, ViewController,
    ViewNotifier,
};

use super::header::Severity;
use super::output::{self, code_block};
use super::run::{Event, ScriptRun, Status};
use super::{
    EDIT, Folder, MAKE_EXECUTABLE, Mode, REVEAL, RUN, RUN_WITH_OUTPUT, Script, Scripts, ViewCell,
    icon, invocation, lock,
};

/// Lines of output a view shows; Copy Output copies everything kept.
const VIEW_LINES: usize = 2000;

const COPY: &str = "copy";
const STOP: &str = "stop";
const RUN_AGAIN: &str = "run-again";

/// Runs a script and shows its output as it arrives (mode `full`, or any script run with
/// "Run and Show Output"). Closing the view stops the script.
pub struct OutputView {
    scripts: Arc<Scripts>,
    script: Arc<Script>,
    args: Vec<String>,
    run: Arc<ScriptRun>,
    notifier: Arc<ViewCell>,
}

impl std::fmt::Debug for OutputView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutputView")
            .field("script", &self.script.path)
            .field("status", &self.run.status())
            .finish_non_exhaustive()
    }
}

impl OutputView {
    /// Starts `script` with `args`.
    pub fn new(scripts: Arc<Scripts>, script: Arc<Script>, args: Vec<String>) -> Self {
        let notifier: Arc<ViewCell> = Arc::new(Mutex::new(None));
        let run = start(&script, args.clone(), &notifier);
        Self {
            scripts,
            script,
            args,
            run,
            notifier,
        }
    }
}

/// Starts a run that tells the view about its output.
fn start(script: &Script, args: Vec<String>, notifier: &Arc<ViewCell>) -> Arc<ScriptRun> {
    let cell = Arc::downgrade(notifier);
    ScriptRun::start(invocation(script, args), None, move |_, _: Event| {
        if let Some(cell) = cell.upgrade()
            && let Some(notifier) = lock(&cell).as_ref()
        {
            notifier.notify();
        }
    })
}

impl Drop for OutputView {
    fn drop(&mut self) {
        self.run.stop();
    }
}

impl ViewController for OutputView {
    fn title(&self) -> String {
        self.script.title()
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        *lock(&self.notifier) = Some(notifier);
    }

    fn render(&mut self, _query: &str) -> View {
        let summary = self.run.summary();
        let running = summary.status == Status::Running;
        let markdown = match &summary.status {
            Status::NotStarted(reason) => format!("**The script could not start.** {reason}"),
            _ if !self.run.has_output() => {
                if running {
                    "_Waiting for output…_".to_owned()
                } else {
                    "_The script printed nothing._".to_owned()
                }
            }
            _ => {
                let (text, partial) = self.run.tail(VIEW_LINES);
                let mut markdown = String::new();
                if partial {
                    let _ = writeln!(
                        markdown,
                        "_Earlier output is left out here; Copy Output copies all of it._\n"
                    );
                }
                markdown.push_str(&code_block(&text));
                markdown
            }
        };
        let mut metadata = vec![
            Metadata::Label {
                title: "Status".into(),
                text: summary.status.label(),
            },
            Metadata::Label {
                title: if running { "Running For" } else { "Duration" }.into(),
                text: format_duration(summary.duration),
            },
            Metadata::Separator,
            Metadata::Label {
                title: "Script".into(),
                text: self.script.file_name(),
            },
            Metadata::Label {
                title: "Folder".into(),
                text: self.run.invocation().working_dir.display().to_string(),
            },
        ];
        if let Some(header) = &self.script.header {
            let shown: Vec<String> = header
                .arguments
                .iter()
                .zip(&self.args)
                .filter(|(_, value)| !value.is_empty())
                .map(|(argument, value)| match argument.kind {
                    super::ArgumentType::Password => "••••••".to_owned(),
                    _ => value.clone(),
                })
                .collect();
            if !shown.is_empty() {
                metadata.push(Metadata::Tags {
                    title: "Arguments".into(),
                    tags: shown,
                });
            }
        }
        let mut actions = vec![Action::new(COPY, "Copy Output").with_shortcut("Enter")];
        if running {
            actions.push(Action::new(STOP, "Stop Script").with_shortcut("mod+."));
        } else {
            actions.push(Action::new(RUN_AGAIN, "Run Again").with_shortcut("mod+r"));
        }
        actions.push(Action::new(EDIT, "Edit Script").with_shortcut("mod+e"));
        actions
            .push(Action::new(REVEAL, "Show Script in File Manager").with_shortcut("mod+shift+f"));
        DetailView {
            markdown,
            metadata,
            actions,
            loading: running,
        }
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        match action_id {
            COPY => {
                let text = self.run.output();
                if text.trim().is_empty() {
                    return Ok(ActionOutcome::Toast {
                        style: ToastStyle::Failure,
                        message: "There Is No Output to Copy".into(),
                    }
                    .into());
                }
                Ok(ActionOutcome::CopyText { text }.into())
            }
            STOP => {
                self.run.stop();
                // The view updates once the script has ended.
                Ok(Outcome::Refresh)
            }
            RUN_AGAIN => {
                self.run.stop();
                self.run = start(&self.script, self.args.clone(), &self.notifier);
                Ok(Outcome::Refresh)
            }
            EDIT | REVEAL => self.scripts.perform(&self.script, action_id, &[], false),
            other => Err(ActionError::Unsupported {
                item: String::new(),
                action: other.to_owned(),
            }),
        }
    }
}

/// `"0.4 s"`, `"12 s"`, `"3 min 4 s"`.
fn format_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds < 10 {
        format!("{:.1} s", duration.as_secs_f64())
    } else if seconds < 60 {
        format!("{seconds} s")
    } else if seconds < 3600 {
        format!("{} min {} s", seconds / 60, seconds % 60)
    } else {
        format!("{} h {} min", seconds / 3600, seconds % 3600 / 60)
    }
}

/// What is wrong with a script whose header has errors.
pub(crate) struct ProblemsView {
    scripts: Arc<Scripts>,
    script: Arc<Script>,
}

impl ProblemsView {
    pub(crate) fn new(scripts: Arc<Scripts>, script: Arc<Script>) -> Self {
        Self { scripts, script }
    }
}

impl ViewController for ProblemsView {
    fn title(&self) -> String {
        self.script.title()
    }

    fn render(&mut self, _query: &str) -> View {
        // Show the file as it is now; the user may have fixed it meanwhile.
        if let Some(current) = self.scripts.library.get(&self.script.path) {
            self.script = current;
        }
        DetailView {
            markdown: problems_markdown(&self.script),
            metadata: script_metadata(&self.script),
            actions: vec![
                Action::new(EDIT, "Edit Script").with_shortcut("Enter"),
                Action::new(REVEAL, "Show Script in File Manager").with_shortcut("mod+shift+f"),
            ],
            loading: false,
        }
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        self.scripts.perform(&self.script, action_id, &[], false)
    }
}

/// The problems of a script as Markdown.
fn problems_markdown(script: &Script) -> String {
    let mut markdown = String::new();
    if script.header.is_none() {
        let _ = writeln!(
            markdown,
            "**{} is not a working script command yet.** Fix these lines in its header:\n",
            script.file_name()
        );
    } else if !script.problems.is_empty() {
        let _ = writeln!(markdown, "**Settings Spellbar ignored:**\n");
    }
    for problem in &script.problems {
        let mark = match problem.severity {
            Severity::Error => "Error",
            Severity::Warning => "Warning",
        };
        let _ = writeln!(markdown, "- {mark}: {}", escape(&problem.to_string()));
    }
    if script.header.is_some() && script.problems.is_empty() {
        markdown.push_str("The header is fine.\n");
    }
    if !script.executable && spellbar_platform::script::NEEDS_EXECUTABLE_BIT {
        let _ = writeln!(
            markdown,
            "\nThe file is not executable; use **Make Executable** or run `chmod +x` on it."
        );
    }
    markdown
}

/// Escapes Markdown punctuation in text from a header.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' | '!'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Facts about a script for detail panes.
fn script_metadata(script: &Script) -> Vec<Metadata> {
    let mut metadata = Vec::new();
    if let Some(header) = &script.header {
        metadata.push(Metadata::Label {
            title: "Mode".into(),
            text: mode_title(header.mode).into(),
        });
        if let Some(refresh) = header.refresh {
            metadata.push(Metadata::Label {
                title: "Refreshes Every".into(),
                text: format_duration(refresh),
            });
        }
        if !header.arguments.is_empty() {
            metadata.push(Metadata::Tags {
                title: "Arguments".into(),
                tags: header
                    .arguments
                    .iter()
                    .map(|argument| argument.placeholder.clone())
                    .collect(),
            });
        }
        if !header.keywords.is_empty() {
            metadata.push(Metadata::Tags {
                title: "Keywords".into(),
                tags: header.keywords.clone(),
            });
        }
        if header.needs_confirmation {
            metadata.push(Metadata::Label {
                title: "Asks First".into(),
                text: "Yes".into(),
            });
        }
        if let Some(author) = &header.author {
            metadata.push(match &header.author_url {
                Some(url) => Metadata::Link {
                    title: "Author".into(),
                    text: author.clone(),
                    url: url.clone(),
                },
                None => Metadata::Label {
                    title: "Author".into(),
                    text: author.clone(),
                },
            });
        }
        metadata.push(Metadata::Separator);
    }
    metadata.push(Metadata::Label {
        title: "File".into(),
        text: script.file_name(),
    });
    metadata.push(Metadata::Label {
        title: "Folder".into(),
        text: script.folder().display().to_string(),
    });
    if spellbar_platform::script::NEEDS_EXECUTABLE_BIT {
        metadata.push(Metadata::Label {
            title: "Executable".into(),
            text: if script.executable { "Yes" } else { "No" }.into(),
        });
    }
    metadata
}

fn mode_title(mode: Mode) -> &'static str {
    match mode {
        Mode::Full => "Full: output in a view",
        Mode::Compact => "Compact: last line in the HUD",
        Mode::Silent => "Silent: only failures",
        Mode::Inline => "Inline: output in search",
        Mode::List => "List: JSON items in the bar",
        Mode::Dmenu => "dmenu: lines to choose from",
        Mode::JsonRpc => "JSON-RPC: a running process answers",
    }
}

const OPEN_FOLDER: &str = "open-folder";
const REMOVE_FOLDER: &str = "remove-folder";
const SHOW_PROBLEMS: &str = super::SHOW_PROBLEMS;
const FOLDER_PREFIX: &str = "folder:";

/// Every script and folder, with what is wrong with them.
pub struct ScriptsView {
    scripts: Arc<Scripts>,
    notifier: Arc<ViewCell>,
}

impl std::fmt::Debug for ScriptsView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptsView").finish_non_exhaustive()
    }
}

impl ScriptsView {
    /// The overview of `scripts`.
    pub fn new(scripts: Arc<Scripts>) -> Self {
        let notifier: Arc<ViewCell> = Arc::new(Mutex::new(None));
        scripts.follow(&notifier);
        Self { scripts, notifier }
    }

    fn script_row(script: &Script) -> ListItem {
        let mut row = ListItem::new(script.path.display().to_string(), script.title())
            .with_icon(icon(script))
            .with_keywords([script.file_name()])
            .with_detail(ItemDetail {
                markdown: (!script.problems.is_empty()
                    || !script.executable && spellbar_platform::script::NEEDS_EXECUTABLE_BIT)
                    .then(|| problems_markdown(script)),
                metadata: script_metadata(script),
            });
        if let Some(header) = &script.header {
            row.subtitle.clone_from(&header.package_name);
            let runnable = header.arguments.iter().all(|argument| argument.optional);
            if runnable {
                row.actions
                    .push(Action::new(RUN, "Run Script").with_shortcut("Enter"));
                if !matches!(header.mode, Mode::Full) && !header.mode.is_adapter() {
                    row.actions.push(
                        Action::new(RUN_WITH_OUTPUT, "Run and Show Output")
                            .with_shortcut("mod+Enter"),
                    );
                }
            }
            if script
                .problems
                .iter()
                .any(|p| p.severity == Severity::Warning)
            {
                row.accessories.push(spellbar_core::Accessory::Tag {
                    text: "Warnings".into(),
                });
            }
        } else {
            row.subtitle = script.errors().next().map(ToString::to_string);
            row.accessories.push(spellbar_core::Accessory::Tag {
                text: "Error".into(),
            });
            row.actions
                .push(Action::new(SHOW_PROBLEMS, "Show Problems").with_shortcut("Enter"));
        }
        if !script.executable {
            row.accessories.push(spellbar_core::Accessory::Tag {
                text: "Not Executable".into(),
            });
        }
        row.actions
            .push(Action::new(EDIT, "Edit Script").with_shortcut("mod+e"));
        row.actions
            .push(Action::new(REVEAL, crate::files::reveal_title()).with_shortcut("mod+shift+f"));
        if !script.executable {
            row.actions
                .push(Action::new(MAKE_EXECUTABLE, "Make Executable"));
        }
        row
    }

    fn folder_row(folder: &Folder, count: usize) -> ListItem {
        let mut row = ListItem::new(
            format!("{FOLDER_PREFIX}{}", folder.path.display()),
            folder.path.display().to_string(),
        )
        .with_icon(Icon::Glyph {
            name: "folder".into(),
        })
        .with_subtitle(match (&folder.problem, count) {
            (Some(problem), _) => problem.clone(),
            (None, 1) => "1 script command".to_owned(),
            (None, n) => format!("{n} script commands"),
        })
        .with_action(Action::new(OPEN_FOLDER, "Open Folder").with_shortcut("Enter"));
        if folder.is_default {
            row.accessories.push(spellbar_core::Accessory::Tag {
                text: "Default".into(),
            });
        } else {
            row.actions.push(
                Action::new(REMOVE_FOLDER, "Remove from Script Directories")
                    .with_shortcut("ctrl+x")
                    .destructive(),
            );
        }
        if folder.problem.is_some() {
            row.accessories.push(spellbar_core::Accessory::Tag {
                text: "Missing".into(),
            });
        }
        row
    }
}

impl ViewController for ScriptsView {
    fn title(&self) -> String {
        "Script Commands".into()
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        *lock(&self.notifier) = Some(notifier);
    }

    fn render(&mut self, _query: &str) -> View {
        let library = &self.scripts.library;
        let scripts = library.scripts();
        let (broken, working): (Vec<_>, Vec<_>) = scripts
            .iter()
            .partition(|script| script.header.is_none() || !script.executable);
        let folders = library.folders();
        let mut sections = Vec::new();
        if !broken.is_empty() {
            sections.push(ListSection {
                title: Some("Need Attention".into()),
                items: broken
                    .iter()
                    .map(|script| Self::script_row(script))
                    .collect(),
            });
        }
        if !working.is_empty() {
            sections.push(ListSection {
                title: Some("Script Commands".into()),
                items: working
                    .iter()
                    .map(|script| Self::script_row(script))
                    .collect(),
            });
        }
        let mut folder_rows: Vec<ListItem> = folders
            .iter()
            .map(|folder| {
                let count = scripts
                    .iter()
                    .filter(|script| script.folder() == folder.path)
                    .count();
                Self::folder_row(folder, count)
            })
            .collect();
        if let Some(error) = library.config_error() {
            folder_rows.push(
                ListItem::new("config", "scripts.toml has an error")
                    .with_icon(Icon::Glyph {
                        name: "warning".into(),
                    })
                    .with_subtitle(output::shorten(&error.replace('\n', " "), 120))
                    .with_action(
                        Action::new(OPEN_FOLDER, "Open scripts.toml").with_shortcut("Enter"),
                    ),
            );
        }
        sections.push(ListSection {
            title: Some("Script Directories".into()),
            items: folder_rows,
        });
        ListView {
            search: SearchBar {
                placeholder: Some("Search script commands".into()),
                filtering: true,
                dropdown: None,
            },
            sections,
            empty: Some(EmptyView {
                title: "No Script Commands".into(),
                description: Some("Create one with “Create Script Command”.".into()),
                icon: Icon::Glyph {
                    name: "script".into(),
                },
            }),
            show_detail: true,
            loading: false,
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let library = Arc::clone(&self.scripts.library);
        if item_id == "config" {
            self.scripts
                .host
                .edit_file(library.config_path())
                .map_err(ActionError::Failed)?;
            return Ok(ActionOutcome::Close.into());
        }
        if let Some(folder) = item_id.strip_prefix(FOLDER_PREFIX) {
            let folder = std::path::PathBuf::from(folder);
            return match action_id {
                OPEN_FOLDER => {
                    spellbar_platform::shell::open_path(&folder)
                        .map_err(|error| ActionError::Failed(error.to_string()))?;
                    Ok(ActionOutcome::Close.into())
                }
                REMOVE_FOLDER if !context.confirmed => Ok(ActionOutcome::Confirm {
                    confirmation: Confirmation {
                        title: "Remove this script directory?".into(),
                        message: Some(format!(
                            "Spellbar stops listing the scripts in {}. The folder and its files stay.",
                            folder.display()
                        )),
                        confirm_title: "Remove".into(),
                        destructive: true,
                    },
                }
                .into()),
                REMOVE_FOLDER => {
                    library
                        .remove_folder(&folder)
                        .map_err(|error| ActionError::Failed(error.to_string()))?;
                    Ok(Outcome::Refresh)
                }
                other => Err(ActionError::Unsupported {
                    item: item_id.to_owned(),
                    action: other.to_owned(),
                }),
            };
        }
        let script = library
            .get(std::path::Path::new(item_id))
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let outcome = self
            .scripts
            .perform(&script, action_id, &[], context.confirmed)?;
        // A toast after Make Executable comes with the updated list.
        Ok(match outcome {
            Outcome::Action(ActionOutcome::Toast { .. }) if action_id == MAKE_EXECUTABLE => {
                Outcome::Refresh
            }
            other => other,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_naturally() {
        assert_eq!(format_duration(Duration::from_millis(420)), "0.4 s");
        assert_eq!(format_duration(Duration::from_secs(12)), "12 s");
        assert_eq!(format_duration(Duration::from_secs(184)), "3 min 4 s");
        assert_eq!(format_duration(Duration::from_mins(121)), "2 h 1 min");
    }

    #[test]
    fn header_text_cannot_inject_markdown() {
        assert_eq!(escape("a *b* [c](d) `e`"), "a \\*b\\* \\[c\\](d) \\`e\\`");
    }
}
