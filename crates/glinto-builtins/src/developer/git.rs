//! Git repositories: finding them below the project folders, and reading their branch,
//! remote and status.

use std::fs;
use std::path::{Path, PathBuf};

/// Folders that never hold the user's projects, or hold far too many files to walk.
const SKIPPED: &[&str] = &[
    "node_modules",
    "target",
    "vendor",
    "dist",
    "build",
    "out",
    "venv",
    "Library",
    "AppData",
    "Applications",
    "Pictures",
    "Music",
    "Movies",
    "Videos",
    "snap",
];
/// How deep below a project folder repositories are looked for.
pub(crate) const MAX_DEPTH: usize = 5;
/// Most folders read in one scan, against a home folder of millions.
const MAX_FOLDERS: usize = 100_000;
/// Most repositories listed.
pub(crate) const MAX_PROJECTS: usize = 2_000;

/// A repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Its folder.
    pub path: PathBuf,
    /// The folder's name.
    pub name: String,
    /// The branch checked out, or the short commit when none is.
    pub branch: Option<String>,
    /// The `origin` remote's URL, else the first remote's.
    pub remote: Option<String>,
    /// When the repository last changed (its index or `HEAD`), in milliseconds since the
    /// Unix epoch.
    pub changed_ms: i64,
}

/// What `git status` says about a repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Files changed, staged or not, and conflicts.
    pub changed: u32,
    /// Files git does not track.
    pub untracked: u32,
    /// Commits the branch is ahead of its upstream.
    pub ahead: u32,
    /// Commits it is behind.
    pub behind: u32,
}

impl Status {
    /// Whether anything is uncommitted.
    pub fn is_dirty(&self) -> bool {
        self.changed > 0 || self.untracked > 0
    }
}

/// Every repository below `roots`, most recently changed first.
pub(crate) fn find(roots: &[PathBuf]) -> Vec<Project> {
    let mut found = Vec::new();
    let mut folders = 0;
    for root in roots {
        walk(root, 0, &mut found, &mut folders);
    }
    found.sort_by(|a: &Project, b| b.changed_ms.cmp(&a.changed_ms).then(a.name.cmp(&b.name)));
    found.dedup_by(|a, b| a.path == b.path);
    found
}

fn walk(folder: &Path, depth: usize, found: &mut Vec<Project>, folders: &mut usize) {
    if found.len() >= MAX_PROJECTS || *folders >= MAX_FOLDERS {
        return;
    }
    *folders += 1;
    if let Some(project) = read(folder) {
        // A repository's own folders are its business: nested checkouts and submodules
        // belong to it.
        found.push(project);
        return;
    }
    if depth >= MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| !name.starts_with('.') && !SKIPPED.contains(&name))
        })
        .map(|entry| entry.path())
        .collect();
    children.sort();
    for child in children {
        walk(&child, depth + 1, found, folders);
    }
}

/// The repository at `folder`, if it is one: a `.git` folder, or a `.git` file pointing
/// to one (worktrees and submodules).
pub(crate) fn read(folder: &Path) -> Option<Project> {
    let dot_git = folder.join(".git");
    let meta = fs::metadata(&dot_git).ok()?;
    let git_dir = if meta.is_dir() {
        dot_git
    } else {
        let text = fs::read_to_string(&dot_git).ok()?;
        let target = text.trim().strip_prefix("gitdir:")?.trim();
        let target = Path::new(target);
        if target.is_absolute() {
            target.to_path_buf()
        } else {
            folder.join(target)
        }
    };
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    // A worktree keeps its configuration in the main repository (`commondir`).
    let common = fs::read_to_string(git_dir.join("commondir"))
        .ok()
        .map_or_else(|| git_dir.clone(), |dir| git_dir.join(dir.trim()));
    let remote = fs::read_to_string(common.join("config"))
        .ok()
        .and_then(|config| remote_url(&config));
    let changed_ms = ["index", "HEAD"]
        .iter()
        .filter_map(|name| fs::metadata(git_dir.join(name)).ok()?.modified().ok())
        .max()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        });
    Some(Project {
        name: folder.file_name()?.to_string_lossy().into_owned(),
        path: folder.to_path_buf(),
        branch: branch(&head),
        remote,
        changed_ms,
    })
}

/// The branch a `HEAD` file names, or the first 7 characters of a detached commit.
pub(crate) fn branch(head: &str) -> Option<String> {
    let head = head.trim();
    if let Some(reference) = head.strip_prefix("ref:") {
        let reference = reference.trim();
        return Some(
            reference
                .strip_prefix("refs/heads/")
                .unwrap_or(reference)
                .to_owned(),
        );
    }
    (head.len() >= 7 && head.chars().all(|c| c.is_ascii_hexdigit())).then(|| head[..7].to_owned())
}

/// The URL of the `origin` remote in a git config file, else of the first remote.
pub(crate) fn remote_url(config: &str) -> Option<String> {
    let mut section: Option<String> = None;
    let mut first = None;
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = header
                .strip_prefix("remote ")
                .map(|name| name.trim().trim_matches('"').to_owned());
            continue;
        }
        let Some(remote) = &section else { continue };
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("url") {
            continue;
        }
        let url = value.trim().trim_matches('"').to_owned();
        if remote == "origin" {
            return Some(url);
        }
        first.get_or_insert(url);
    }
    first
}

/// The web page of a remote on a hosting service: `git@host:owner/repo.git` and
/// `ssh://git@host/owner/repo` become `https://host/owner/repo`. `None` for local paths.
pub fn web_url(remote: &str) -> Option<String> {
    let remote = remote.trim();
    let (host, path) = if let Some(rest) = remote
        .strip_prefix("https://")
        .or_else(|| remote.strip_prefix("http://"))
    {
        let rest = rest.rsplit_once('@').map_or(rest, |(_, after)| after);
        rest.split_once('/')?
    } else if let Some(rest) = remote
        .strip_prefix("ssh://")
        .or_else(|| remote.strip_prefix("git://"))
    {
        let rest = rest.rsplit_once('@').map_or(rest, |(_, after)| after);
        let (host, path) = rest.split_once('/')?;
        // A port belongs to SSH, not to the web page.
        (host.split_once(':').map_or(host, |(name, _)| name), path)
    } else {
        // scp-like `user@host:path`.
        let (user_host, path) = remote.split_once(':')?;
        if user_host.contains('/') || path.starts_with('/') || user_host.len() < 2 {
            return None;
        }
        let host = user_host.rsplit_once('@').map_or(user_host, |(_, h)| h);
        (host, path)
    };
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some(format!("https://{host}/{path}"))
}

/// Reads `git status --porcelain=v2 --branch` output.
pub(crate) fn parse_status(output: &str) -> Status {
    let mut status = Status::default();
    for line in output.lines() {
        if let Some(counts) = line.strip_prefix("# branch.ab ") {
            for part in counts.split_whitespace() {
                if let Some(ahead) = part.strip_prefix('+') {
                    status.ahead = ahead.parse().unwrap_or(0);
                } else if let Some(behind) = part.strip_prefix('-') {
                    status.behind = behind.parse().unwrap_or(0);
                }
            }
        } else if line.starts_with("1 ") || line.starts_with("2 ") || line.starts_with("u ") {
            status.changed += 1;
        } else if line.starts_with("? ") {
            status.untracked += 1;
        }
    }
    status
}
