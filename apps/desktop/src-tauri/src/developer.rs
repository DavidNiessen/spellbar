//! Developer projects and SSH hosts in the desktop app (DEV-1): the editor and terminal
//! from the settings or the installed applications, starting them, and running git.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use spellbar_builtins::developer::terminal::{self, Terminal};
use spellbar_builtins::developer::{Developer, DeveloperHost, ToolApp, commands};
use spellbar_builtins::general;
use spellbar_core::providers::ApplicationsProvider;
use spellbar_core::{Icon, SearchEngine};
use spellbar_platform::apps::{self, AppEntry, AppKind, LaunchOptions, OpenTarget};

/// Registers the developer commands with the project folders, editor and terminal of the
/// settings.
pub fn start(
    engine: &SearchEngine,
    apps: Arc<ApplicationsProvider>,
    settings: &general::Developer,
) -> DeveloperRuntime {
    let host = Arc::new(DesktopHost {
        apps,
        tools: Mutex::new(Tools::default()),
    });
    let developer = Developer::new(host.clone(), std::env::home_dir());
    engine.register(Arc::new(commands(&developer)));
    let runtime = DeveloperRuntime { developer, host };
    runtime.apply(settings);
    runtime
}

/// The developer commands, kept to apply changed settings.
pub struct DeveloperRuntime {
    developer: Arc<Developer>,
    host: Arc<DesktopHost>,
}

impl DeveloperRuntime {
    /// Applies the developer settings.
    pub fn apply(&self, settings: &general::Developer) {
        self.developer.set_roots(settings.project_roots.clone());
        *self
            .host
            .tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Tools {
            editor: settings.editor.clone(),
            terminal: settings.terminal.clone(),
        };
    }

    /// The repository a window titled `title` works in (BAR-15), among the projects found.
    pub fn project_in_window(&self, title: &str) -> Option<spellbar_builtins::developer::Project> {
        self.developer.project_in_window(title)
    }

    /// Runs `command` (program and arguments) in a new window of the terminal in use.
    pub fn run_in_terminal(&self, command: &[String]) -> Result<(), String> {
        self.host.run_in_terminal(command)
    }

    /// The editor and terminal in use, which the settings may leave to Spellbar.
    pub fn tools(&self) -> (Option<AppEntry>, Option<AppEntry>) {
        (self.host.editor_entry(), self.host.terminal_entry())
    }
}

/// The folders searched for projects when the settings name none.
pub fn default_roots() -> Vec<String> {
    spellbar_builtins::developer::default_roots(std::env::home_dir().as_deref())
        .iter()
        .map(|root| root.display().to_string())
        .collect()
}

/// The editor and terminal the settings name; empty for a known one.
#[derive(Debug, Default)]
struct Tools {
    editor: String,
    terminal: String,
}

/// Carries out what developer commands ask of the app.
struct DesktopHost {
    apps: Arc<ApplicationsProvider>,
    tools: Mutex<Tools>,
}

fn look(entry: AppEntry) -> ToolApp {
    ToolApp {
        icon: Icon::App {
            app_id: entry.id.as_str().to_owned(),
        },
        name: entry.name,
    }
}

impl DesktopHost {
    fn editor_entry(&self) -> Option<AppEntry> {
        let setting = self
            .tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .editor
            .clone();
        terminal::editor(&self.apps.entries(), Some(&setting))
    }

    fn terminal_entry(&self) -> Option<AppEntry> {
        let setting = self
            .tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .terminal
            .clone();
        terminal::terminal(&self.apps.entries(), Some(&setting))
    }
}

impl DeveloperHost for DesktopHost {
    fn editor(&self) -> Option<ToolApp> {
        self.editor_entry().map(look)
    }

    fn terminal(&self) -> Option<ToolApp> {
        self.terminal_entry().map(look)
    }

    fn open_in_editor(&self, folder: &Path) -> Result<(), String> {
        match self.editor_entry() {
            Some(editor) => apps::open_with(&editor, OpenTarget::Path(folder)),
            None => spellbar_platform::shell::open_path(folder),
        }
        .map_err(|error| error.to_string())
    }

    fn open_in_terminal(&self, folder: &Path) -> Result<(), String> {
        let Some(entry) = self.terminal_entry() else {
            return fallback_terminal(Some(folder), &[]);
        };
        if cfg!(target_os = "macos") {
            // Terminals there open a folder they are handed in a new window.
            return apps::open_with(&entry, OpenTarget::Path(folder))
                .map_err(|error| error.to_string());
        }
        let options = LaunchOptions {
            args: Terminal::of(&entry).folder_args(&folder.to_string_lossy()),
            // Packaged Windows apps cannot be given one; Windows Terminal takes `-d`.
            working_dir: (entry.kind != AppKind::Packaged).then(|| folder.to_path_buf()),
            ..LaunchOptions::default()
        };
        apps::launch(&entry, &options).map_err(|error| error.to_string())
    }

    fn run_in_terminal(&self, command: &[String]) -> Result<(), String> {
        let Some(entry) = self.terminal_entry() else {
            return fallback_terminal(None, command);
        };
        let kind = Terminal::of(&entry);
        if cfg!(target_os = "macos")
            && kind == Terminal::Other
            && let [program, host] = command
            && program == "ssh"
        {
            // Terminal, iTerm and Warp connect to `ssh://` links in a new window.
            return apps::open_with(&entry, OpenTarget::Url(&format!("ssh://{host}")))
                .map_err(|error| error.to_string());
        }
        let options = LaunchOptions {
            args: kind.command_args(command),
            ..LaunchOptions::default()
        };
        apps::launch(&entry, &options).map_err(|error| error.to_string())
    }

    fn git_status(&self, repository: &Path) -> Option<String> {
        let mut git = std::process::Command::new("git");
        git.arg("-C")
            .arg(repository)
            .args(["status", "--porcelain=v2", "--branch"])
            // Reading must not take locks a running git command needs.
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(std::process::Stdio::null());
        hide_console(&mut git);
        let output = git.output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        spellbar_platform::shell::open_url(url).map_err(|error| error.to_string())
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        spellbar_platform::shell::reveal(path).map_err(|error| error.to_string())
    }

    fn edit_file(&self, path: &Path) -> Result<(), String> {
        spellbar_platform::shell::edit_file(path).map_err(|error| error.to_string())
    }
}

/// Without a terminal application: a console window on Windows, which every Windows has.
fn fallback_terminal(folder: Option<&Path>, command: &[String]) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        /// A console window of its own.
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let (program, args) = match command.split_first() {
            Some((program, args)) => (program.as_str(), args),
            None => ("cmd.exe", &[][..]),
        };
        let mut console = std::process::Command::new(program);
        console.args(args).creation_flags(CREATE_NEW_CONSOLE);
        if let Some(folder) = folder {
            console.current_dir(folder);
        }
        console
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("Could not open a console: {error}"))
    }
    #[cfg(not(windows))]
    {
        let _ = (folder, command);
        Err("No terminal found. Choose one in Settings › Developer.".into())
    }
}

/// Keeps a console program from flashing a window on Windows.
fn hide_console(command: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        /// Do not flash a console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}
