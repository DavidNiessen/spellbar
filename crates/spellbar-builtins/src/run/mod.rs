//! The run dialog (RUN-1): "Run Command" takes a shell command, a program, a path or a link,
//! completes programs on the `PATH` and paths with Tab, runs commands in the user's shell or
//! in a terminal, and remembers what ran. Typing `>` in root search opens it (a scope,
//! BAR-17) with the rest of the query.
//!
//! What a line does ([`classify`]): a link (`https://…`, `mailto:`, settings links such as
//! `ms-settings:display`) opens with its application; an existing file or folder (`~` and
//! environment variables expanded) opens with its default application, unless it is a program,
//! which runs; anything else runs in the user's shell. Commands run in the home folder.

mod complete;
mod history;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, EmptyView, Icon, ListItem, ListSection, ListView, SearchBar,
    View,
};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, ItemId, Outcome, ScopeSpec, ScopeTarget,
    SectionKind, ViewController,
};

pub use complete::{Completion, CompletionKind, common_line, complete, last_word_start};
pub use history::{History, MAX_HISTORY};

/// Provider ID of the run command.
pub const PROVIDER: &str = "run";

const RUN: &str = "run";
const RUN_IN_TERMINAL: &str = "run-in-terminal";
const OPEN: &str = "open";
const COMPLETE: &str = "complete";
const COPY: &str = "copy";
const FORGET: &str = "forget";

/// Completions shown at most.
const MAX_COMPLETIONS: usize = 30;
/// History entries shown at most.
const MAX_HISTORY_ROWS: usize = 50;
/// How long the list of programs is reused before the `PATH` is read again.
const PROGRAMS_TTL: Duration = Duration::from_mins(1);

/// What the run dialog needs from the app.
pub trait RunHost: Send + Sync {
    /// Runs `command` in the user's shell, without a window of its own.
    ///
    /// # Errors
    ///
    /// When it cannot start, as a message for the user.
    fn run(&self, command: &str) -> Result<(), String>;
    /// Runs `command` in the user's shell in a new terminal window, which stays open.
    ///
    /// # Errors
    ///
    /// When it cannot start, as a message for the user.
    fn run_in_terminal(&self, command: &str) -> Result<(), String>;
    /// Opens a file or folder with its default application.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn open_path(&self, path: &Path) -> Result<(), String>;
    /// Opens a link with the application for its scheme.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn open_url(&self, url: &str) -> Result<(), String>;
}

/// What a line in the run dialog does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Open a link.
    Url(String),
    /// Open a file or folder.
    Path(PathBuf),
    /// Run in the shell.
    Command(String),
}

/// Schemes without `//` that are still links: mail, phones and the settings apps.
const PLAIN_SCHEMES: &[&str] = &["mailto", "tel", "sms", "x-apple.systempreferences"];

/// Whether `line` is a link: `scheme://…`, a scheme of [`PLAIN_SCHEMES`] or `ms-…:`.
fn is_url(line: &str) -> bool {
    if line.contains(char::is_whitespace) {
        return false;
    }
    let Some((scheme, rest)) = line.split_once(':') else {
        return false;
    };
    let valid = scheme.len() >= 2
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    let scheme = scheme.to_ascii_lowercase();
    valid
        && (rest.starts_with("//")
            || PLAIN_SCHEMES.contains(&scheme.as_str())
            || scheme.starts_with("ms-"))
}

/// `line` with `~` at its start and environment variables (`$NAME`, `${NAME}`, and on
/// Windows `%NAME%`) replaced, for finding paths. Unknown variables stay as they are.
pub fn expand(line: &str, home: Option<&Path>, var: &dyn Fn(&str) -> Option<String>) -> String {
    let mut text = match (line.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            format!("{}{rest}", home.display())
        }
        _ => line.to_owned(),
    };
    // `${NAME}` and `$NAME`.
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(c) = text[index..].chars().next() {
        if c == '$' {
            let after = &text[index + 1..];
            let (name, used) = if let Some(braced) = after.strip_prefix('{') {
                braced
                    .find('}')
                    .map_or(("", 0), |end| (&braced[..end], end + 2))
            } else {
                let end = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(after.len());
                (&after[..end], end)
            };
            if let Some(value) = (!name.is_empty()).then(|| var(name)).flatten() {
                out.push_str(&value);
                index += 1 + used;
                continue;
            }
        }
        out.push(c);
        index += c.len_utf8();
    }
    text = out;
    if cfg!(windows) {
        let mut out = String::with_capacity(text.len());
        let mut parts = text.split('%');
        if let Some(first) = parts.next() {
            out.push_str(first);
        }
        let parts: Vec<&str> = parts.collect();
        let mut index = 0;
        while index < parts.len() {
            let name = parts[index];
            if let Some(value) = (index + 1 < parts.len()).then(|| var(name)).flatten() {
                out.push_str(&value);
                out.push_str(parts[index + 1]);
                index += 2;
            } else {
                out.push('%');
                out.push_str(name);
                index += 1;
            }
        }
        text = out;
    }
    text
}

/// What `line` does: see the [module documentation](self). `is_program` tells whether an
/// existing file is a program, which runs instead of opening.
pub fn classify(
    line: &str,
    home: Option<&Path>,
    var: &dyn Fn(&str) -> Option<String>,
    is_program: &dyn Fn(&Path) -> Option<bool>,
) -> Target {
    let line = line.trim();
    if is_url(line) {
        return Target::Url(line.to_owned());
    }
    let expanded = expand(line, home, var);
    let unquoted = expanded.trim_matches('"');
    let path = Path::new(unquoted);
    if path.is_absolute()
        && let Some(program) = is_program(path)
        && !program
    {
        return Target::Path(path.to_path_buf());
    }
    Target::Command(line.to_owned())
}

/// Whether `path` exists and is a program: `Some(true)` for executable files (on Windows,
/// files with a `PATHEXT` extension), `Some(false)` for other files and folders, `None` when
/// it does not exist.
pub fn program_status(path: &Path) -> Option<bool> {
    let metadata = std::fs::metadata(path).ok()?;
    if metadata.is_dir() {
        return Some(false);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        Some(metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let extension = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        Some(extension.is_some_and(|extension| {
            extensions.split(';').any(|wanted| {
                wanted
                    .trim_start_matches('.')
                    .eq_ignore_ascii_case(&extension)
            })
        }))
    }
}

/// The run dialog's state: history, programs on the `PATH`, and the app's services.
pub struct RunService {
    host: Arc<dyn RunHost>,
    history: History,
    home: Option<PathBuf>,
    programs: Mutex<Option<(Instant, Arc<[String]>)>>,
    /// Where programs come from; replaced in tests.
    path_var: Option<std::ffi::OsString>,
}

impl std::fmt::Debug for RunService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunService")
            .field("history", &self.history)
            .finish_non_exhaustive()
    }
}

impl RunService {
    /// The run dialog, remembering what ran in `history_file`.
    pub fn new(host: Arc<dyn RunHost>, history_file: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            host,
            history: History::open(history_file),
            home: std::env::home_dir(),
            programs: Mutex::new(None),
            path_var: std::env::var_os("PATH"),
        })
    }

    // The tests that build a run dialog with a fake PATH and home use Unix paths.
    #[cfg(all(test, unix))]
    fn for_tests(host: Arc<dyn RunHost>, home: PathBuf, path_var: std::ffi::OsString) -> Arc<Self> {
        Arc::new(Self {
            host,
            history: History::open(None),
            home: Some(home),
            programs: Mutex::new(None),
            path_var: Some(path_var),
        })
    }

    /// The commands that ran, newest first.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// The programs on the `PATH`, read at most once a minute.
    fn programs(&self) -> Arc<[String]> {
        let mut slot = self.programs.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((read, programs)) = slot.as_ref()
            && read.elapsed() < PROGRAMS_TTL
        {
            return Arc::clone(programs);
        }
        let programs: Arc<[String]> = self
            .path_var
            .as_deref()
            .map(complete::programs)
            .unwrap_or_default()
            .into();
        *slot = Some((Instant::now(), Arc::clone(&programs)));
        programs
    }

    fn target(&self, line: &str) -> Target {
        classify(
            line,
            self.home.as_deref(),
            &|name| std::env::var(name).ok(),
            &program_status,
        )
    }

    /// Carries out a line: opens it, or runs it (in a terminal with `terminal`), and
    /// remembers it.
    fn execute(&self, line: &str, terminal: bool) -> Result<Outcome, ActionError> {
        let line = line.trim();
        if line.is_empty() {
            return Err(ActionError::InvalidArgument {
                argument: "command".into(),
                reason: "Type a command to run".into(),
            });
        }
        let result = match self.target(line) {
            Target::Url(url) => self.host.open_url(&url),
            Target::Path(path) if !terminal => self.host.open_path(&path),
            Target::Path(_) | Target::Command(_) if terminal => self.host.run_in_terminal(line),
            Target::Path(_) | Target::Command(_) => self.host.run(line),
        };
        result.map_err(ActionError::Failed)?;
        self.history.add(line);
        Ok(ActionOutcome::Close.into())
    }

    fn completions(&self, line: &str) -> Vec<Completion> {
        complete(
            line,
            &self.programs(),
            &complete::list_folder,
            self.home.as_deref(),
            MAX_COMPLETIONS,
        )
    }
}

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

/// A row of the view.
#[derive(Debug, Clone)]
enum Row {
    /// The typed line itself.
    Line(String),
    /// A completion of it.
    Completion(String),
    /// A command from the history.
    History(String),
}

/// "Run Command": the line as typed, its completions and the history.
#[derive(Debug)]
pub struct RunView {
    service: Arc<RunService>,
    rows: HashMap<String, Row>,
    /// What Tab completes the typed line to.
    tab: Option<String>,
}

impl RunView {
    /// The view.
    pub fn new(service: Arc<RunService>) -> Self {
        Self {
            service,
            rows: HashMap::new(),
            tab: None,
        }
    }

    fn line_row(&self, line: &str) -> ListItem {
        let (title, subtitle, icon, primary) = match self.service.target(line) {
            Target::Url(_) => (
                "Open Link",
                line.to_owned(),
                "globe",
                Action::new(OPEN, "Open Link"),
            ),
            Target::Path(path) => (
                if path.is_dir() {
                    "Open Folder"
                } else {
                    "Open File"
                },
                path.display().to_string(),
                if path.is_dir() { "folder" } else { "file" },
                Action::new(OPEN, "Open"),
            ),
            Target::Command(_) => (
                "Run in Shell",
                shell_name(),
                "terminal",
                Action::new(RUN, "Run Command"),
            ),
        };
        let mut item = ListItem::new("line", line)
            .with_subtitle(subtitle)
            .with_icon(glyph(icon))
            .with_accessory(Accessory::Tag { text: title.into() })
            .with_action(primary.with_shortcut("Enter"))
            .with_action(
                Action::new(RUN_IN_TERMINAL, "Run in Terminal").with_shortcut("mod+Enter"),
            );
        if self.tab.is_some() {
            item = item.with_action(Action::new(COMPLETE, "Complete").with_shortcut("Tab"));
        }
        item.with_action(Action::new(COPY, "Copy Command").with_shortcut("mod+shift+c"))
    }

    fn completion_row(id: &str, completion: &Completion) -> ListItem {
        let (icon, kind) = match completion.kind {
            CompletionKind::Program => ("terminal", "Program"),
            CompletionKind::Folder => ("folder", "Folder"),
            CompletionKind::File => ("file", "File"),
        };
        let line = completion.line.trim_end();
        let mut row = ListItem::new(id, line);
        // A program completed on its own would repeat its name.
        if completion.label != line {
            row = row.with_subtitle(completion.label.clone());
        }
        row.with_icon(glyph(icon))
            .with_accessory(Accessory::Tag { text: kind.into() })
            .with_action(Action::new(COMPLETE, "Complete").with_shortcut("Tab"))
            .with_action(Action::new(RUN, "Run Command").with_shortcut("mod+shift+Enter"))
            .with_action(Action::new(RUN_IN_TERMINAL, "Run in Terminal").with_shortcut("mod+Enter"))
    }

    fn history_row(id: &str, command: &str) -> ListItem {
        ListItem::new(id, command)
            .with_icon(glyph("history"))
            .with_action(Action::new(RUN, "Run Command").with_shortcut("Enter"))
            .with_action(Action::new(RUN_IN_TERMINAL, "Run in Terminal").with_shortcut("mod+Enter"))
            .with_action(Action::new(COMPLETE, "Edit Command").with_shortcut("Tab"))
            .with_action(Action::new(COPY, "Copy Command").with_shortcut("mod+shift+c"))
            .with_action(
                Action::new(FORGET, "Remove from History")
                    .with_shortcut("ctrl+x")
                    .destructive(),
            )
    }
}

/// The name of the user's shell, for the subtitle.
fn shell_name() -> String {
    let shell = spellbar_platform::shell::user_shell();
    let name = Path::new(&shell)
        .file_stem()
        .map_or_else(|| shell.clone(), |stem| stem.to_string_lossy().into_owned());
    format!("in {name}, in your home folder")
}

impl ViewController for RunView {
    fn title(&self) -> String {
        "Run Command".into()
    }

    fn render(&mut self, query: &str) -> View {
        self.rows.clear();
        self.tab = None;
        let mut sections = Vec::new();
        let line = query.trim_start();
        if !line.trim().is_empty() {
            let completions = self.service.completions(line);
            self.tab = common_line(line, &completions)
                .or_else(|| (completions.len() == 1).then(|| completions[0].line.clone()));
            self.rows
                .insert("line".into(), Row::Line(line.trim().to_owned()));
            sections.push(ListSection {
                title: None,
                items: vec![self.line_row(line.trim())],
            });
            let items: Vec<ListItem> = completions
                .iter()
                .enumerate()
                .map(|(index, completion)| {
                    let id = format!("completion:{index}");
                    self.rows
                        .insert(id.clone(), Row::Completion(completion.line.clone()));
                    Self::completion_row(&id, completion)
                })
                .collect();
            if !items.is_empty() {
                sections.push(ListSection {
                    title: Some("Completions".into()),
                    items,
                });
            }
        }
        let needle = line.trim().to_lowercase();
        let items: Vec<ListItem> = self
            .service
            .history
            .commands()
            .iter()
            .filter(|command| needle.is_empty() || command.to_lowercase().contains(&needle))
            .filter(|command| command.as_str() != line.trim())
            .take(MAX_HISTORY_ROWS)
            .enumerate()
            .map(|(index, command)| {
                let id = format!("history:{index}");
                self.rows.insert(id.clone(), Row::History(command.clone()));
                Self::history_row(&id, command)
            })
            .collect();
        if !items.is_empty() {
            sections.push(ListSection {
                title: Some("Recent Commands".into()),
                items,
            });
        }
        ListView {
            search: SearchBar {
                placeholder: Some("Type a command, program, path or link…".into()),
                filtering: false,
                dropdown: None,
            },
            sections,
            empty: Some(EmptyView {
                title: "Run a Command".into(),
                description: Some(
                    "Type a shell command, a program, a path or a link. Tab completes programs \
                     and paths; ⌘↵ runs in a terminal."
                        .into(),
                ),
                icon: glyph("terminal"),
            }),
            show_detail: false,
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
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let row = self
            .rows
            .get(item_id)
            .cloned()
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let line = match &row {
            Row::Line(line) | Row::Completion(line) | Row::History(line) => line.clone(),
        };
        match action_id {
            OPEN | RUN => self.service.execute(&line, false),
            RUN_IN_TERMINAL => self.service.execute(&line, true),
            COMPLETE => {
                let query = match row {
                    Row::Line(_) => self.tab.clone().unwrap_or(line),
                    Row::Completion(line) | Row::History(line) => line,
                };
                Ok(ActionOutcome::SetQuery { query }.into())
            }
            COPY => Ok(ActionOutcome::CopyText { text: line }.into()),
            FORGET => {
                self.service.history.remove(&line);
                Ok(Outcome::Refresh)
            }
            other => Err(ActionError::Unsupported {
                item: item_id.to_owned(),
                action: other.to_owned(),
            }),
        }
    }
}

/// The "Run Command" command, with the `>` scope that opens it from root search.
pub fn commands(service: &Arc<RunService>) -> CommandsProvider {
    let open = Arc::clone(service);
    let command = Command::new("run", "Run Command", move |_: &str, _: &ActionContext| {
        Ok(Outcome::Push(Box::new(RunView::new(Arc::clone(&open)))))
    })
    .with_subtitle("Run a shell command, program, path or link")
    .with_icon(glyph("terminal"))
    .with_keywords(&[
        "run", "shell", "execute", "command", "terminal", "exec", "cmd",
    ])
    .with_action(Action::new("open", "Open Command").with_shortcut("Enter"));
    CommandsProvider::new(PROVIDER, SectionKind::Commands, vec![command]).with_scope(
        ScopeSpec::new(
            "run",
            "Run Command",
            &[">"],
            ScopeTarget::Command(ItemId::new(PROVIDER, "run")),
        )
        .with_icon(glyph("terminal"))
        .with_placeholder("Type a command, program, path or link…"),
    )
}

#[cfg(test)]
mod tests;
