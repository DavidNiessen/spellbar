//! Which files and folders the index leaves out.
//!
//! In order, the first rule that decides wins:
//!
//! 1. Hidden entries (a leading dot; the hidden or system attribute on Windows), unless the
//!    preferences include them.
//! 2. Another root below the one being crawled: it is crawled as its own root.
//! 3. Excluded folders and names from the [preferences](crate::IndexPreferences).
//! 4. The user's own ignore file, in `.gitignore` syntax, matched relative to each root. Its
//!    `!pattern` lines bring back what a repository's ignore files leave out.
//! 5. `.ignore` files in any folder, and `.gitignore` files, `.git/info/exclude` and the
//!    global git excludes file inside git repositories, as git and most search tools read
//!    them: patterns in deeper folders win.
//!
//! Folders with a valid `CACHEDIR.TAG` file are caches by the Cache Directory Tagging
//! specification and are left out with their contents.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::IndexPreferences;
use crate::tree::{NONE, Tree, flags};

/// Signature that starts a valid `CACHEDIR.TAG` file.
const CACHEDIR_SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

/// Names with a meaning for the rules, noticed while a folder is read.
pub(crate) const GITIGNORE: &str = ".gitignore";
pub(crate) const IGNORE: &str = ".ignore";
pub(crate) const GIT: &str = ".git";
pub(crate) const CACHEDIR_TAG: &str = "CACHEDIR.TAG";

/// The rules for one configuration.
#[derive(Debug)]
pub(crate) struct Rules {
    pub(crate) roots: Vec<PathBuf>,
    excluded: HashSet<PathBuf>,
    excluded_names: HashSet<String>,
    include_hidden: bool,
    pub(crate) max_entries: usize,
    /// The user's ignore file, built once per root.
    own: Vec<(PathBuf, Gitignore)>,
    global: Option<Gitignore>,
}

/// The ignore files that apply in one folder: its own and those of the folders above.
#[derive(Debug, Clone, Default)]
pub(crate) struct Scope {
    frames: Option<Arc<Frame>>,
    in_repo: bool,
}

#[derive(Debug)]
struct Frame {
    matcher: Gitignore,
    parent: Option<Arc<Frame>>,
}

/// What a folder holds that matters for the rules.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Markers {
    pub(crate) git: bool,
    pub(crate) gitignore: bool,
    pub(crate) ignore: bool,
}

impl Markers {
    pub(crate) fn notice(&mut self, name: &OsStr) {
        if name == GIT {
            self.git = true;
        } else if name == GITIGNORE {
            self.gitignore = true;
        } else if name == IGNORE {
            self.ignore = true;
        }
    }

    pub(crate) fn from_flags(node_flags: u8) -> Self {
        let files = node_flags & flags::IGNORE_FILES != 0;
        Self {
            git: node_flags & flags::REPO != 0,
            gitignore: files,
            ignore: files,
        }
    }

    pub(crate) fn flags(self) -> u8 {
        let mut out = 0;
        if self.git {
            out |= flags::REPO;
        }
        if self.gitignore || self.ignore {
            out |= flags::IGNORE_FILES;
        }
        out
    }
}

impl Rules {
    pub(crate) fn new(prefs: &IndexPreferences, ignore_file: &str) -> Self {
        let own = prefs
            .roots
            .iter()
            .filter_map(|root| {
                let mut builder = GitignoreBuilder::new(root);
                for line in ignore_file.lines() {
                    if let Err(err) = builder.add_line(None, line) {
                        log::warn!("ignoring a line of the file index's ignore file: {err}");
                    }
                }
                match builder.build() {
                    Ok(matcher) => Some((root.clone(), matcher)),
                    Err(err) => {
                        log::warn!("the file index's ignore file is not used: {err}");
                        None
                    }
                }
            })
            .collect();
        let (global, error) = Gitignore::global();
        if let Some(err) = error {
            log::debug!("global git excludes: {err}");
        }
        Self {
            roots: prefs.roots.clone(),
            excluded: prefs.excluded.iter().cloned().collect(),
            excluded_names: prefs
                .excluded_names
                .iter()
                .map(|name| name.to_lowercase())
                .collect(),
            include_hidden: prefs.include_hidden,
            max_entries: prefs.max_entries,
            own,
            global: (!global.is_empty()).then_some(global),
        }
    }

    /// Whether an entry of a folder is left out. `root` is the root being crawled; `hidden`
    /// is the platform's hidden attribute.
    pub(crate) fn excludes(
        &self,
        scope: &Scope,
        root: &Path,
        path: &Path,
        is_dir: bool,
        hidden: bool,
    ) -> bool {
        let Some(name) = path.file_name() else {
            return true;
        };
        let name_str = name.to_string_lossy();
        if !self.include_hidden && (hidden || name_str.starts_with('.')) {
            return true;
        }
        if is_dir && path != root && self.roots.iter().any(|other| other == path) {
            return true;
        }
        if self.excluded.contains(path) || self.excluded_names.contains(&name_str.to_lowercase()) {
            return true;
        }
        if let Some((_, own)) = self.own.iter().find(|(own_root, _)| own_root == root) {
            let decision = own.matched(path, is_dir);
            if decision.is_ignore() {
                return true;
            }
            if decision.is_whitelist() {
                return false;
            }
        }
        let mut frame = scope.frames.as_deref();
        while let Some(current) = frame {
            let decision = current.matcher.matched(path, is_dir);
            if !decision.is_none() {
                return decision.is_ignore();
            }
            frame = current.parent.as_deref();
        }
        if scope.in_repo
            && let Some(global) = &self.global
        {
            return global.matched(path, is_dir).is_ignore();
        }
        false
    }
}

impl Scope {
    /// The scope inside folder `dir`, a child of this scope's folder, given what `dir`
    /// holds. Reads the folder's ignore files.
    pub(crate) fn enter(&self, dir: &Path, markers: Markers) -> Scope {
        let parent = self;
        let in_repo = parent.in_repo || markers.git;
        let mut files: Vec<PathBuf> = Vec::new();
        if markers.git {
            let exclude = dir.join(".git/info/exclude");
            if exclude.is_file() {
                files.push(exclude);
            }
        }
        if markers.gitignore && in_repo {
            files.push(dir.join(GITIGNORE));
        }
        if markers.ignore {
            files.push(dir.join(IGNORE));
        }
        let mut builder = GitignoreBuilder::new(dir);
        let mut added = false;
        for file in &files {
            // Later files win, so `.ignore` overrides `.gitignore`, which overrides excludes.
            if file.is_file() {
                if let Some(err) = builder.add(file) {
                    log::debug!("{}: {err}", file.display());
                }
                added = true;
            }
        }
        let frames = if added {
            match builder.build() {
                Ok(matcher) if !matcher.is_empty() => Some(Arc::new(Frame {
                    matcher,
                    parent: parent.frames.clone(),
                })),
                Ok(_) => parent.frames.clone(),
                Err(err) => {
                    log::debug!("ignore files in {}: {err}", dir.display());
                    parent.frames.clone()
                }
            }
        } else {
            parent.frames.clone()
        };
        Scope { frames, in_repo }
    }

    /// The scope inside an indexed folder, from the folders above it in the tree.
    pub(crate) fn of(tree: &Tree, dir: u32) -> Scope {
        let mut chain = Vec::new();
        let mut current = dir;
        while current != NONE {
            chain.push(current);
            current = tree.node(current).parent;
        }
        let mut scope = Scope::default();
        let mut path = PathBuf::new();
        for &node in chain.iter().rev() {
            path.push(crate::text::os_name(tree.name(node)));
            let markers = Markers::from_flags(tree.node(node).flags);
            if markers != Markers::default() {
                scope = scope.enter(&path, markers);
            }
        }
        scope
    }
}

impl Rules {
    /// The root that `path` is crawled under: the deepest root containing it.
    pub(crate) fn root_of<'a>(&'a self, path: &Path) -> Option<&'a Path> {
        self.roots
            .iter()
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.as_os_str().len())
            .map(PathBuf::as_path)
    }
}

/// Whether `dir` holds a valid `CACHEDIR.TAG`, given that its listing has an entry of that name.
pub(crate) fn is_cache_dir(dir: &Path) -> bool {
    let mut start = [0u8; CACHEDIR_SIGNATURE.len()];
    fs::File::open(dir.join(CACHEDIR_TAG))
        .and_then(|mut file| file.read_exact(&mut start))
        .is_ok_and(|()| start == CACHEDIR_SIGNATURE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(root: &Path, ignore_file: &str) -> Rules {
        let prefs = IndexPreferences {
            roots: vec![root.to_path_buf(), root.join("hidden/.rooted")],
            excluded: vec![root.join("skip")],
            excluded_names: vec!["node_modules".into()],
            include_hidden: false,
            max_entries: 100,
        };
        Rules::new(&prefs, ignore_file)
    }

    #[test]
    fn hidden_excluded_and_nested_roots() {
        let root = Path::new("/r");
        let rules = rules(root, "");
        let scope = Scope::default();
        let excludes =
            |path: &str, dir: bool| rules.excludes(&scope, root, Path::new(path), dir, false);
        assert!(excludes("/r/.config", true));
        assert!(excludes("/r/skip", true));
        assert!(excludes("/r/a/Node_Modules", true));
        assert!(excludes("/r/hidden/.rooted", true));
        assert!(!excludes("/r/docs", true));
        assert!(!excludes("/r/docs/a.txt", false));
        assert!(rules.excludes(&scope, root, Path::new("/r/x"), false, true));
    }

    #[test]
    fn own_ignore_file_wins_over_repositories() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        fs::create_dir_all(root.join("repo/.git/info")).expect("mkdir");
        fs::write(root.join("repo/.gitignore"), "*.log\nbuild/\n").expect("write");
        fs::write(root.join("repo/.ignore"), "!keep.log\n").expect("write");
        fs::write(root.join("repo/.git/info/exclude"), "secret.txt\n").expect("write");
        let rules = rules(root, "*.tmp\n!build/\n");
        let repo = root.join("repo");
        let markers = Markers {
            git: true,
            gitignore: true,
            ignore: true,
        };
        let scope = Scope::default().enter(&repo, markers);
        let excludes =
            |name: &str, dir: bool| rules.excludes(&scope, root, &repo.join(name), dir, false);
        assert!(excludes("debug.log", false));
        assert!(!excludes("keep.log", false), ".ignore beats .gitignore");
        assert!(excludes("secret.txt", false), "excludes of the repository");
        assert!(excludes("x.tmp", false), "the user's ignore file");
        assert!(
            !excludes("build", true),
            "the user's whitelist beats .gitignore"
        );
        assert!(!excludes("main.rs", false));

        // Outside a repository, .gitignore files do not count.
        let plain = root.join("plain");
        let scope = Scope::default().enter(
            &plain,
            Markers {
                gitignore: true,
                ..Markers::default()
            },
        );
        fs::create_dir_all(&plain).expect("mkdir");
        fs::write(plain.join(".gitignore"), "*.log\n").expect("write");
        assert!(!rules.excludes(&scope, root, &plain.join("a.log"), false, false));
    }

    #[test]
    fn cache_dirs_need_the_signature() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(!is_cache_dir(dir.path()));
        fs::write(dir.path().join(CACHEDIR_TAG), "not a tag").expect("write");
        assert!(!is_cache_dir(dir.path()));
        fs::write(
            dir.path().join(CACHEDIR_TAG),
            "Signature: 8a477f597d28d172789f06886806bc55\n# a cache\n",
        )
        .expect("write");
        assert!(is_cache_dir(dir.path()));
    }

    #[test]
    fn markers_round_trip_through_flags() {
        let mut markers = Markers::default();
        markers.notice(OsStr::new(".git"));
        markers.notice(OsStr::new(".ignore"));
        markers.notice(OsStr::new("main.rs"));
        let restored = Markers::from_flags(markers.flags());
        assert!(restored.git && restored.ignore);
        assert_eq!(Markers::from_flags(0), Markers::default());
    }
}
