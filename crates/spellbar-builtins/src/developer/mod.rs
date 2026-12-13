//! Developer projects and SSH hosts (DEV-1).
//!
//! "Search Projects" lists the git repositories below the project folders (the settings'
//! `developer.project-roots`, else the usual ones such as `~/code` and `~/Projects`), most
//! recently changed first, with their branch, remote and uncommitted changes, and opens
//! them in the user's editor or terminal. "Search SSH Hosts" lists the hosts of
//! `~/.ssh/config` and the files it includes, and connects to one in the terminal.
//!
//! Repositories are found on a background thread when the list opens, so it shows the last
//! scan at once; `git status` then runs for each repository, the list updating as answers
//! come in. The [`DeveloperHost`] opens editors and terminals and runs git.

mod front_project;
pub mod git;
pub mod ssh;
pub mod terminal;
#[cfg(test)]
mod tests;
mod view;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use spellbar_core::SectionKind;
use spellbar_core::protocol::{ActionSpec as Action, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{ActionContext, Outcome, ViewNotifier};

pub use git::{Project, Status, web_url};
pub use ssh::SshHost;
pub use view::{ProjectsView, SshHostsView};

/// Provider ID of the developer commands.
pub const PROVIDER: &str = "developer";
/// Folders projects are looked for in when the settings name none, below the home folder.
const DEFAULT_ROOTS: &[&str] = &[
    "code",
    "Code",
    "Projects",
    "projects",
    "Developer",
    "Development",
    "dev",
    "src",
    "repos",
    "git",
    "GitHub",
    "workspace",
    "Workspace",
    "source/repos",
];
/// Open lists refreshed while scanning; older ones are forgotten.
const MAX_NOTIFIERS: usize = 8;
/// Lists are refreshed after this many status answers.
const STATUS_BATCH: usize = 8;

/// An application projects open in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolApp {
    /// Its name, for action titles.
    pub name: String,
    /// Its icon.
    pub icon: Icon,
}

/// What developer commands need from the app.
pub trait DeveloperHost: Send + Sync {
    /// The editor projects open in, if there is one.
    fn editor(&self) -> Option<ToolApp>;
    /// The terminal projects and hosts open in, if there is one.
    fn terminal(&self) -> Option<ToolApp>;
    /// Opens `folder` in the editor, or with its default application when there is none.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn open_in_editor(&self, folder: &Path) -> Result<(), String>;
    /// Opens a terminal in `folder`.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn open_in_terminal(&self, folder: &Path) -> Result<(), String>;
    /// Runs `command` in a new terminal window.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn run_in_terminal(&self, command: &[String]) -> Result<(), String>;
    /// The output of `git status --porcelain=v2 --branch` in `repository`; `None` when git
    /// is not installed or fails.
    fn git_status(&self, repository: &Path) -> Option<String>;
    /// Opens a web page.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn open_url(&self, url: &str) -> Result<(), String>;
    /// Shows a file or folder in the file manager.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn reveal(&self, path: &Path) -> Result<(), String>;
    /// Opens a text file in the text editor.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn edit_file(&self, path: &Path) -> Result<(), String>;
}

#[derive(Debug, Default)]
struct State {
    /// The project folders as the settings write them; empty for the defaults.
    roots: Vec<String>,
    projects: Arc<Vec<Project>>,
    statuses: HashMap<PathBuf, Status>,
    /// Whether a scan finished since the folders last changed.
    scanned: bool,
    scanning: bool,
    /// Counts changes of the folders, so a scan of old folders is thrown away.
    generation: u64,
}

/// Projects and SSH hosts.
pub struct Developer {
    host: Arc<dyn DeveloperHost>,
    home: Option<PathBuf>,
    state: Mutex<State>,
    notifiers: Mutex<Vec<ViewNotifier>>,
}

impl std::fmt::Debug for Developer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Developer").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Developer {
    /// Projects below the default folders of `home` until [`set_roots`](Self::set_roots)
    /// names others, and the SSH hosts of `home`'s SSH config.
    pub fn new(host: Arc<dyn DeveloperHost>, home: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            host,
            home,
            state: Mutex::new(State::default()),
            notifiers: Mutex::new(Vec::new()),
        })
    }

    /// Changes the project folders, as the settings write them (`~` for the home folder);
    /// empty for the defaults. The next list scans them.
    pub fn set_roots(&self, roots: Vec<String>) {
        let mut state = lock(&self.state);
        if state.roots == roots {
            return;
        }
        state.roots = roots;
        state.generation += 1;
        state.projects = Arc::new(Vec::new());
        state.statuses.clear();
        state.scanned = false;
    }

    /// The folders projects are looked for in.
    pub fn roots(&self) -> Vec<PathBuf> {
        let configured = lock(&self.state).roots.clone();
        self.resolve(&configured)
    }

    fn resolve(&self, configured: &[String]) -> Vec<PathBuf> {
        if !configured.is_empty() {
            return configured
                .iter()
                .map(|root| crate::general::expand_root(root, self.home.as_deref()))
                .collect();
        }
        default_roots(self.home.as_deref())
    }

    /// Scans for projects and then their status on a background thread, unless a scan
    /// runs already.
    pub fn scan_in_background(self: &Arc<Self>) {
        {
            let mut state = lock(&self.state);
            if state.scanning {
                return;
            }
            state.scanning = true;
        }
        let developer = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("projects".into())
            .spawn(move || developer.scan());
        if let Err(error) = spawned {
            log::warn!("could not look for projects: {error}");
            lock(&self.state).scanning = false;
        }
    }

    /// Scans for projects, then asks git for the status of each. Tests call it directly.
    pub fn scan(&self) {
        let (roots, generation) = {
            let mut state = lock(&self.state);
            state.scanning = true;
            (self.resolve(&state.roots), state.generation)
        };
        let started = std::time::Instant::now();
        let projects = Arc::new(git::find(&roots));
        log::debug!(
            "found {} projects in {:?}",
            projects.len(),
            started.elapsed()
        );
        {
            let mut state = lock(&self.state);
            if state.generation != generation {
                state.scanning = false;
                return;
            }
            state.projects = Arc::clone(&projects);
            state.scanned = true;
        }
        self.refresh_views();
        for (done, project) in projects.iter().enumerate() {
            let Some(output) = self.host.git_status(&project.path) else {
                continue;
            };
            let status = git::parse_status(&output);
            {
                let mut state = lock(&self.state);
                if state.generation != generation {
                    break;
                }
                state.statuses.insert(project.path.clone(), status);
            }
            if done % STATUS_BATCH == STATUS_BATCH - 1 {
                self.refresh_views();
            }
        }
        lock(&self.state).scanning = false;
        self.refresh_views();
    }

    /// The projects of the last scan, and whether there was one.
    pub(crate) fn projects(&self) -> (Arc<Vec<Project>>, bool) {
        let state = lock(&self.state);
        (Arc::clone(&state.projects), state.scanned)
    }

    /// What git said about the project at `path`, once it did.
    pub(crate) fn status(&self, path: &Path) -> Option<Status> {
        lock(&self.state).statuses.get(path).cloned()
    }

    /// The user's SSH config file.
    pub fn ssh_config(&self) -> Option<PathBuf> {
        self.home
            .as_ref()
            .map(|home| home.join(".ssh").join("config"))
    }

    /// The hosts of the SSH config, read now.
    pub fn ssh_hosts(&self) -> Vec<SshHost> {
        let Some(home) = &self.home else {
            return Vec::new();
        };
        let dir = home.join(".ssh");
        ssh::read(&dir.join("config"), &dir, Some(home))
    }

    pub(crate) fn host(&self) -> &dyn DeveloperHost {
        self.host.as_ref()
    }

    pub(crate) fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    fn attach(&self, notifier: ViewNotifier) {
        let mut notifiers = lock(&self.notifiers);
        notifiers.push(notifier);
        let excess = notifiers.len().saturating_sub(MAX_NOTIFIERS);
        notifiers.drain(..excess);
    }

    fn refresh_views(&self) {
        for notifier in lock(&self.notifiers).iter() {
            notifier.notify();
        }
    }
}

/// The usual project folders that exist below `home`, else `home` itself.
pub fn default_roots(home: Option<&Path>) -> Vec<PathBuf> {
    let Some(home) = home else {
        return Vec::new();
    };
    let mut roots: Vec<PathBuf> = DEFAULT_ROOTS
        .iter()
        .map(|name| home.join(name))
        .filter(|path| path.is_dir())
        .collect();
    // Case-insensitive file systems list `code` and `Code` as one folder.
    roots.dedup_by(|a, b| {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    });
    if roots.is_empty() {
        roots.push(home.to_path_buf());
    }
    roots
}

/// "Search Projects" and "Search SSH Hosts".
pub fn commands(developer: &Arc<Developer>) -> CommandsProvider {
    let projects = {
        let developer = Arc::clone(developer);
        Command::new(
            "projects",
            "Search Projects",
            move |_: &str, _: &ActionContext| {
                developer.scan_in_background();
                Ok(Outcome::Push(Box::new(ProjectsView::new(Arc::clone(
                    &developer,
                )))))
            },
        )
        .with_subtitle("Git repositories in your project folders")
        .with_icon(Icon::Glyph {
            name: "git-branch".into(),
        })
        .with_keywords(&[
            "git",
            "repository",
            "repo",
            "code",
            "open project",
            "editor",
            "developer",
        ])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
    };
    let hosts = {
        let developer = Arc::clone(developer);
        Command::new(
            "ssh-hosts",
            "Search SSH Hosts",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(SshHostsView::new(Arc::clone(
                    &developer,
                )))))
            },
        )
        .with_subtitle("Connect to a host from your SSH config")
        .with_icon(Icon::Glyph {
            name: "server".into(),
        })
        .with_keywords(&["ssh", "server", "connect", "remote", "host", "terminal"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
    };
    CommandsProvider::new(PROVIDER, SectionKind::Commands, vec![projects, hosts])
}
