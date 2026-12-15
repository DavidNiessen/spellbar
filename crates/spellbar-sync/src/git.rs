//! Syncing the config folder through a git repository (SET-4), with the built-in git client
//! (gitoxide), so no git installation is needed.
//!
//! The config folder is the repository's working folder. Only synced files
//! ([`crate::scope`]) are committed; other files in the repository (a README, say) are
//! kept as they are. A sync:
//!
//! 1. commits the synced files when they differ from the last commit;
//! 2. fetches the branch from `origin`;
//! 3. when both sides have new commits, merges them file by file and line by line
//!    ([`crate::merge`]); conflicts stop the sync, nothing is written, and the conflicts are
//!    returned for the user to decide, after which the same sync runs again with the
//!    decisions;
//! 4. writes what changed into the config folder (after the caller's backup) and pushes.
//!
//! The index is rewritten after each commit, so `git status` in the folder agrees.
//! Pushing speaks the receive-pack protocol through gitoxide's transports: HTTPS with a
//! token from the OS credential store or the user's git credential helpers, SSH through
//! the `ssh` program and its agent, and local repositories.

use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use gix::bstr::ByteSlice;
use gix::objs::tree::EntryKind;
use gix::protocol::transport::client::blocking_io::Transport as _;
use gix::protocol::transport::client::{MessageKind, WriteMode};
use gix::{ObjectId, Repository};
use serde::Serialize;
use sha1::{Digest as _, Sha1};

use crate::diff::{self, FileChange};
use crate::merge::{ConflictKind, Resolution, TreeMerge, merge_trees};
use crate::scope;
use crate::tree::{self, File, Tree};

/// The branch used when none is given.
pub const DEFAULT_BRANCH: &str = "main";
/// The remote's name.
const REMOTE: &str = "origin";
const GITIGNORE: &str = ".gitignore";
/// The email of commits when git has none configured.
const FALLBACK_EMAIL: &str = "spellbar@localhost";

/// Why a sync failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct GitError(pub String);

fn fail(context: impl std::fmt::Display, cause: impl std::fmt::Display) -> GitError {
    GitError(format!("{context}: {cause}"))
}

/// Credentials for HTTPS remotes; SSH remotes use the `ssh` program and its agent.
#[derive(Clone, Default)]
pub struct Credentials {
    /// A user name; most hosts accept any with a token.
    pub username: Option<String>,
    /// A personal access token or password, from the OS credential store. Without one the
    /// user's git credential helpers are asked.
    pub token: Option<String>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("token", &self.token.as_ref().map(|_| "…"))
            .finish()
    }
}

/// A file both computers changed, for the user to decide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct SyncConflict {
    /// The path in the config folder.
    pub path: String,
    /// What happened.
    pub kind: ConflictKind,
    /// This computer's text; `None` when deleted or not text.
    pub ours: Option<String>,
    /// The other computer's text; `None` when deleted or not text.
    pub theirs: Option<String>,
    /// Both texts merged with conflict markers, to edit by hand; `None` when not text.
    pub marked: Option<String>,
    /// Whether the file is not text, so only a side can be picked.
    pub binary: bool,
}

/// What a sync did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum SyncOutcome {
    /// Both sides had the same files.
    UpToDate,
    /// Changes went one or both ways.
    Synced {
        /// Files of the config folder that changed (brought from the other side).
        pulled: Vec<String>,
        /// Whether commits were pushed.
        pushed: bool,
    },
    /// Both sides changed the same files: nothing was written or pushed.
    Conflicts {
        /// The files to decide.
        conflicts: Vec<SyncConflict>,
    },
}

/// The repository as the settings window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct RepoStatus {
    /// Whether the config folder is a git repository.
    pub initialized: bool,
    /// The remote's URL.
    pub remote: Option<String>,
    /// The branch.
    pub branch: String,
    /// The last commit, abbreviated.
    pub head: Option<String>,
    /// Synced files changed since the last commit.
    pub changes: Vec<FileChange>,
}

/// The config folder as a git repository.
#[derive(Debug, Clone)]
pub struct GitSync {
    dir: PathBuf,
    machine: String,
    interrupt: Arc<AtomicBool>,
}

impl GitSync {
    /// The repository in `dir`, committing as `machine`.
    pub fn new(dir: impl Into<PathBuf>, machine: impl Into<String>) -> Self {
        spellbar_market::install_tls_provider();
        Self {
            dir: dir.into(),
            machine: machine.into(),
            interrupt: Arc::new(AtomicBool::new(false)),
        }
    }

    fn open(&self) -> Result<Repository, GitError> {
        let repo = gix::open(&self.dir)
            .map_err(|cause| fail("The config folder is not a git repository", cause))?;
        with_identity(repo, &format!("Spellbar on {}", self.machine))
    }

    /// Makes the config folder a repository (when it is not one) whose `origin` is `url`
    /// on `branch`, with a `.gitignore` for the files that are not synced. The next
    /// [`GitSync::sync`] joins what the remote has with the files here.
    ///
    /// # Errors
    ///
    /// Fails when the repository cannot be created or configured.
    pub fn connect(&self, url: &str, branch: &str) -> Result<(), GitError> {
        set_remote(&self.dir, url, branch)?;
        let ignore = self.dir.join(GITIGNORE);
        if !ignore.exists() {
            tree::write_atomic(&ignore, scope::gitignore().as_bytes(), false)
                .map_err(|cause| fail(ignore.display(), cause))?;
        }
        Ok(())
    }

    /// The repository's state, without the network.
    pub fn status(&self) -> RepoStatus {
        let Ok(repo) = self.open() else {
            return RepoStatus {
                initialized: false,
                remote: None,
                branch: DEFAULT_BRANCH.to_owned(),
                head: None,
                changes: Vec::new(),
            };
        };
        let head = repo.head_id().ok().map(gix::Id::detach);
        let committed = head
            .and_then(|head| read_commit(&repo, head).ok())
            .unwrap_or_default();
        let committed: Tree = committed
            .into_iter()
            .filter(|(path, _)| scope::is_synced(path))
            .collect();
        let local = tree::collect(&self.dir, scope::is_synced).unwrap_or_default();
        RepoStatus {
            initialized: true,
            remote: remote_url(&repo),
            branch: branch_name(&repo),
            head: head.map(|id| id.to_hex_with_len(7).to_string()),
            changes: diff::changes(&committed, &local),
        }
    }

    /// Syncs with the remote (see the module documentation). `decisions` decide the
    /// conflicts a sync before returned; `before_write` runs before files of the config
    /// folder are replaced (the caller makes a backup), and stops the sync when it fails.
    ///
    /// # Errors
    ///
    /// Fails when the repository cannot be read, the remote cannot be reached or refuses
    /// the push, or a decision does not fit the conflicts.
    pub fn sync(
        &self,
        credentials: &Credentials,
        decisions: Option<&BTreeMap<String, Resolution>>,
        before_write: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<SyncOutcome, GitError> {
        let repo = self.open()?;
        let url =
            remote_url(&repo).ok_or_else(|| GitError("The repository has no remote".into()))?;
        let branch = branch_name(&repo);
        let reference = format!("refs/heads/{branch}");

        // 1. Commit what changed here.
        let mut head = repo.head_id().ok().map(gix::Id::detach);
        let committed = match head {
            Some(head) => read_commit(&repo, head)?,
            None => Tree::new(),
        };
        let local = self.working_tree(&committed)?;
        if head.is_none() && local.keys().all(|path| path == GITIGNORE) {
            // Nothing here yet: only take what the remote has.
        } else if head.is_none() || local != committed {
            let tree = write_tree(&repo, &local)?;
            let message = format!("Settings changed on {}", self.machine);
            head = Some(self.commit(
                &repo,
                &reference,
                &message,
                tree,
                head.into_iter().collect(),
            )?);
        }

        // 2. Fetch.
        let remote = fetch(&repo, &url, &branch, credentials, &self.interrupt)?;

        // 3. Compare and merge.
        let Some(remote) = remote else {
            return match head {
                Some(head) => {
                    push(&repo, &url, &reference, None, head, credentials)?;
                    Ok(SyncOutcome::Synced {
                        pulled: Vec::new(),
                        pushed: true,
                    })
                }
                None => Ok(SyncOutcome::UpToDate),
            };
        };
        let Some(head_id) = head else {
            let theirs = read_commit(&repo, remote)?;
            before_write().map_err(GitError)?;
            let pulled = self.write_files(&theirs)?;
            set_branch(&repo, &reference, remote)?;
            Self::write_index(&repo, remote)?;
            return Ok(SyncOutcome::Synced {
                pulled,
                pushed: false,
            });
        };
        if remote == head_id {
            return Ok(SyncOutcome::UpToDate);
        }
        let base = repo
            .merge_base(head_id, remote)
            .ok()
            .flatten()
            .map(gix::Id::detach);
        if base == Some(remote) {
            push(&repo, &url, &reference, Some(remote), head_id, credentials)?;
            return Ok(SyncOutcome::Synced {
                pulled: Vec::new(),
                pushed: true,
            });
        }
        let theirs = read_commit(&repo, remote)?;
        if base == Some(head_id) {
            before_write().map_err(GitError)?;
            let pulled = self.write_files(&theirs)?;
            set_branch(&repo, &reference, remote)?;
            Self::write_index(&repo, remote)?;
            return Ok(SyncOutcome::Synced {
                pulled,
                pushed: false,
            });
        }
        let base_tree = match base {
            Some(base) => read_commit(&repo, base)?,
            // Unrelated histories: this computer's first sync with a repository that has
            // settings already. Files only one side has are kept.
            None => Tree::new(),
        };
        let ours = read_commit(&repo, head_id)?;
        let context = MergeContext {
            url: &url,
            branch: &branch,
            reference: &reference,
            head: head_id,
            remote,
        };
        self.merge(
            &repo,
            &context,
            (&base_tree, &ours, &theirs),
            decisions,
            credentials,
            before_write,
        )
    }

    /// Merges the commits of both sides and, once every conflict is decided, writes,
    /// commits and pushes the result.
    fn merge(
        &self,
        repo: &Repository,
        context: &MergeContext<'_>,
        (base, ours, theirs): (&Tree, &Tree, &Tree),
        decisions: Option<&BTreeMap<String, Resolution>>,
        credentials: &Credentials,
        before_write: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<SyncOutcome, GitError> {
        let merge = merge_trees(base, ours, theirs);
        let merged = resolve(&merge, decisions)?;
        let Some(merged) = merged else {
            return Ok(SyncOutcome::Conflicts {
                conflicts: merge.conflicts.iter().map(conflict_view).collect(),
            });
        };
        before_write().map_err(GitError)?;
        let tree = write_tree(repo, &merged)?;
        let message = format!("Merge settings from {} on {}", context.branch, self.machine);
        let merge_commit = self.commit(
            repo,
            context.reference,
            &message,
            tree,
            vec![context.head, context.remote],
        )?;
        let pulled = self.write_files(&merged)?;
        Self::write_index(repo, merge_commit)?;
        push(
            repo,
            context.url,
            context.reference,
            Some(context.remote),
            merge_commit,
            credentials,
        )?;
        Ok(SyncOutcome::Synced {
            pulled,
            pushed: true,
        })
    }

    /// The tree to commit: the synced files here, and the other files of the last commit.
    fn working_tree(&self, committed: &Tree) -> Result<Tree, GitError> {
        let mut tree: Tree = committed
            .iter()
            .filter(|(path, _)| !scope::is_synced(path))
            .map(|(path, file)| (path.clone(), file.clone()))
            .collect();
        tree.extend(
            tree::collect(&self.dir, scope::is_synced)
                .map_err(|cause| fail(self.dir.display(), cause))?,
        );
        if !tree.contains_key(GITIGNORE) {
            let text = std::fs::read(self.dir.join(GITIGNORE))
                .unwrap_or_else(|_| scope::gitignore().into_bytes());
            tree.insert(
                GITIGNORE.to_owned(),
                File {
                    bytes: text,
                    executable: false,
                },
            );
        }
        Ok(tree)
    }

    /// Writes the synced files of `tree` into the config folder; returns those changed.
    fn write_files(&self, tree: &Tree) -> Result<Vec<String>, GitError> {
        let synced: Tree = tree
            .iter()
            .filter(|(path, _)| scope::is_synced(path))
            .map(|(path, file)| (path.clone(), file.clone()))
            .collect();
        tree::apply(&self.dir, &synced, scope::is_synced)
            .map_err(|cause| fail(self.dir.display(), cause))
    }

    fn commit(
        &self,
        repo: &Repository,
        reference: &str,
        message: &str,
        tree: ObjectId,
        parents: Vec<ObjectId>,
    ) -> Result<ObjectId, GitError> {
        let config = repo.config_snapshot();
        let name = config.string("user.name").map_or_else(
            || format!("Spellbar on {}", self.machine),
            |name| name.to_string(),
        );
        let email = config
            .string("user.email")
            .map_or_else(|| FALLBACK_EMAIL.to_owned(), |email| email.to_string());
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0));
        let signature = gix::actor::Signature {
            name: name.into(),
            email: email.into(),
            time: gix::date::Time::new(seconds, 0),
        };
        let mut buffer = gix::date::parse::TimeBuf::default();
        let signature = signature.to_ref(&mut buffer);
        let id = repo
            .commit_as(signature, signature, reference, message, tree, parents)
            .map_err(|cause| fail("Could not commit", cause))?
            .detach();
        Self::write_index(repo, id)?;
        Ok(id)
    }

    /// Rewrites the index from the commit's tree, so `git status` agrees with the folder.
    #[expect(clippy::default_trait_access, reason = "the type is not re-exported")]
    fn write_index(repo: &Repository, commit: ObjectId) -> Result<(), GitError> {
        let tree = repo
            .find_commit(commit)
            .and_then(|commit| commit.tree_id().map(gix::Id::detach))
            .map_err(|cause| fail("Could not read the commit", cause))?;
        let mut index = repo
            .index_from_tree(&tree)
            .map_err(|cause| fail("Could not build the index", cause))?;
        index
            .write(
                gix::index::write::Options::default(),
                // `gix_fs::SharedPermissions`, which gitoxide does not re-export.
                Default::default(),
            )
            .map_err(|cause| fail("Could not write the index", cause))
    }
}

/// Fetches `branch`; its commit, or `None` when the remote does not have it yet.
fn fetch(
    repo: &Repository,
    url: &str,
    branch: &str,
    credentials: &Credentials,
    interrupt: &AtomicBool,
) -> Result<Option<ObjectId>, GitError> {
    let tracking = format!("refs/remotes/{REMOTE}/{branch}");
    let remote = repo
        .remote_at(url)
        .map_err(|cause| fail(url, cause))?
        .with_refspecs(
            [format!("+refs/heads/{branch}:{tracking}").as_str()],
            gix::remote::Direction::Fetch,
        )
        .map_err(|cause| fail(url, cause))?
        .with_fetch_tags(gix::remote::fetch::Tags::None);
    let mut connection = remote
        .connect(gix::remote::Direction::Fetch)
        .map_err(|cause| fail(format!("Cannot reach {url}"), cause))?;
    if let Some(token) = credentials.token.clone() {
        let username = credentials.username.clone();
        connection
            .set_credentials(move |action| Ok(token_outcome(action, username.as_deref(), &token)));
    }
    let prepared = connection.prepare_fetch(
        gix::progress::Discard,
        gix::remote::ref_map::Options::default(),
    );
    match prepared {
        Ok(prepared) => {
            if let Err(cause) = prepared.receive(gix::progress::Discard, interrupt) {
                if no_branch(&cause) {
                    return Ok(None);
                }
                return Err(fail(format!("Cannot fetch from {url}"), cause));
            }
        }
        Err(cause) => {
            // An empty repository, or one without the branch yet, has nothing to
            // fetch; gitoxide says so only in words.
            if !no_branch(&cause) {
                return Err(fail(format!("Cannot fetch from {url}"), cause));
            }
            return Ok(None);
        }
    }
    Ok(repo
        .find_reference(tracking.as_str())
        .ok()
        .and_then(|mut reference| reference.peel_to_id().ok())
        .map(gix::Id::detach))
}

/// Makes `dir` a git repository (when it is not one) whose `origin` is `url`, on `branch`.
///
/// # Errors
///
/// Fails when the URL or branch is not valid, or the repository cannot be written.
pub fn set_remote(dir: &Path, url: &str, branch: &str) -> Result<(), GitError> {
    let url = url.trim();
    if url.is_empty() {
        return Err(GitError("Enter the repository's URL".into()));
    }
    gix::url::parse(gix::bstr::BStr::new(url))
        .map_err(|cause| fail(format!("\"{url}\" is not a git URL"), cause))?;
    let branch = branch.trim();
    gix::validate::reference::name_partial(branch.into())
        .map_err(|cause| fail(format!("\"{branch}\" is not a branch name"), cause))?;
    std::fs::create_dir_all(dir).map_err(|cause| fail(dir.display(), cause))?;
    if gix::open(dir).is_err() {
        gix::init(dir).map_err(|cause| fail("Could not create the repository", cause))?;
    }
    let git_dir = dir.join(".git");
    // A repository without commits names its branch in HEAD.
    let repo = gix::open(dir).map_err(|cause| fail(dir.display(), cause))?;
    if repo.head_id().is_err() {
        std::fs::write(git_dir.join("HEAD"), format!("ref: refs/heads/{branch}\n"))
            .map_err(|cause| fail("Could not set the branch", cause))?;
    }
    let config_path = git_dir.join("config");
    let mut config =
        gix::config::File::from_path_no_includes(config_path.clone(), gix::config::Source::Local)
            .map_err(|cause| fail(config_path.display(), cause))?;
    let set = |config: &mut gix::config::File, key: &str, value: &str| {
        config
            .set_raw_value_by("remote", Some(REMOTE.into()), key, value)
            .map(|_| ())
            .map_err(|cause| fail(key, cause))
    };
    set(&mut config, "url", url)?;
    set(
        &mut config,
        "fetch",
        &format!("+refs/heads/*:refs/remotes/{REMOTE}/*"),
    )?;
    config
        .set_raw_value_by("branch", Some(branch.into()), "remote", REMOTE)
        .map_err(|cause| fail("branch", cause))?;
    config
        .set_raw_value_by(
            "branch",
            Some(branch.into()),
            "merge",
            format!("refs/heads/{branch}").as_str(),
        )
        .map_err(|cause| fail("branch", cause))?;
    let mut text = Vec::new();
    config
        .write_to(&mut text)
        .map_err(|cause| fail(config_path.display(), cause))?;
    tree::write_atomic(&config_path, &text, false)
        .map_err(|cause| fail(config_path.display(), cause))?;
    Ok(())
}

/// Where a merge happens.
struct MergeContext<'a> {
    url: &'a str,
    branch: &'a str,
    reference: &'a str,
    head: ObjectId,
    remote: ObjectId,
}

/// Whether a fetch failed because the remote does not have the branch (yet): an empty
/// repository, or one this computer is the first to sync to. gitoxide says so only in
/// words.
fn no_branch(error: &impl std::fmt::Display) -> bool {
    error.to_string().contains("None of the refspec")
}

fn resolve(
    merge: &TreeMerge,
    decisions: Option<&BTreeMap<String, Resolution>>,
) -> Result<Option<Tree>, GitError> {
    if merge.conflicts.is_empty() {
        return Ok(Some(merge.tree.clone()));
    }
    match decisions {
        None => Ok(None),
        Some(decisions) => merge
            .resolve(decisions)
            .map(Some)
            .map_err(|error| GitError(error.to_string())),
    }
}

fn conflict_view(conflict: &crate::merge::FileConflict) -> SyncConflict {
    let text = |file: &Option<File>| {
        file.as_ref()
            .and_then(|file| file.as_text().map(ToOwned::to_owned))
    };
    let binary = [&conflict.ours, &conflict.theirs]
        .iter()
        .any(|file| file.as_ref().is_some_and(|file| file.as_text().is_none()));
    SyncConflict {
        path: conflict.path.clone(),
        kind: conflict.kind,
        ours: text(&conflict.ours),
        theirs: text(&conflict.theirs),
        marked: conflict.marked.clone(),
        binary,
    }
}

fn token_outcome(
    action: gix::credentials::helper::Action,
    username: Option<&str>,
    token: &str,
) -> Option<gix::credentials::protocol::Outcome> {
    match action {
        gix::credentials::helper::Action::Get(context) => {
            Some(gix::credentials::protocol::Outcome {
                credentials: gix::sec::identity::Credentials::UsernamePassword {
                    username: username.unwrap_or("x-access-token").to_owned(),
                    password: token.to_owned(),
                    oauth_refresh_token: None,
                },
                next: context.into(),
            })
        }
        _ => None,
    }
}

/// `repo`, committing as `name` when git has no identity configured (no `user.name` and
/// `user.email`, as on a fresh computer). Fetching and moving branches write reflog entries
/// that need a committer, and without one they fail.
fn with_identity(mut repo: Repository, name: &str) -> Result<Repository, GitError> {
    repo.committer_or_set_fallback(name, FALLBACK_EMAIL)
        .map_err(|cause| fail("Could not set the committer", cause))?;
    Ok(repo)
}

fn remote_url(repo: &Repository) -> Option<String> {
    repo.config_snapshot()
        .string(format!("remote.{REMOTE}.url").as_str())
        .map(|url| url.to_string())
}

fn branch_name(repo: &Repository) -> String {
    repo.head_name().ok().flatten().map_or_else(
        || DEFAULT_BRANCH.to_owned(),
        |name| name.shorten().to_string(),
    )
}

fn set_branch(repo: &Repository, reference: &str, id: ObjectId) -> Result<(), GitError> {
    repo.reference(
        reference,
        id,
        gix::refs::transaction::PreviousValue::Any,
        "spellbar: sync",
    )
    .map(|_| ())
    .map_err(|cause| fail("Could not move the branch", cause))
}

/// Every file of a commit.
fn read_commit(repo: &Repository, commit: ObjectId) -> Result<Tree, GitError> {
    let tree = repo
        .find_commit(commit)
        .map_err(|cause| fail(commit, cause))?
        .tree_id()
        .map_err(|cause| fail(commit, cause))?
        .detach();
    let mut out = Tree::new();
    read_tree(repo, tree, "", &mut out)?;
    Ok(out)
}

fn read_tree(
    repo: &Repository,
    id: ObjectId,
    prefix: &str,
    out: &mut Tree,
) -> Result<(), GitError> {
    let tree = repo.find_tree(id).map_err(|cause| fail(prefix, cause))?;
    let decoded = tree.decode().map_err(|cause| fail(prefix, cause))?;
    for entry in &decoded.entries {
        let name = entry.filename.to_str_lossy();
        let path = if prefix.is_empty() {
            name.into_owned()
        } else {
            format!("{prefix}/{name}")
        };
        if !tree::is_safe_path(&path) {
            continue;
        }
        match entry.mode.kind() {
            EntryKind::Tree => read_tree(repo, entry.oid.into(), &path, out)?,
            kind @ (EntryKind::Blob | EntryKind::BlobExecutable) => {
                let object = repo
                    .find_object(entry.oid)
                    .map_err(|cause| fail(&path, cause))?;
                out.insert(
                    path,
                    File {
                        bytes: object.data.clone(),
                        executable: kind == EntryKind::BlobExecutable,
                    },
                );
            }
            _ => {}
        }
    }
    Ok(())
}

fn write_tree(repo: &Repository, files: &Tree) -> Result<ObjectId, GitError> {
    let mut editor = repo
        .edit_tree(ObjectId::empty_tree(repo.object_hash()))
        .map_err(|cause| fail("Could not build the tree", cause))?;
    for (path, file) in files {
        let blob = repo
            .write_blob(&file.bytes)
            .map_err(|cause| fail(path, cause))?
            .detach();
        let kind = if file.executable {
            EntryKind::BlobExecutable
        } else {
            EntryKind::Blob
        };
        editor
            .upsert(path.as_str(), kind, blob)
            .map_err(|cause| fail(path, cause))?;
    }
    Ok(editor
        .write()
        .map_err(|cause| fail("Could not write the tree", cause))?
        .detach())
}

// ----- Pack repositories --------------------------------------------------------------

/// Commits every file of `dir` (a pack's folder; hidden files only as the last commit has
/// them), making it a repository on [`DEFAULT_BRANCH`] when it is not one. Returns the new
/// commit, or `None` when nothing changed.
///
/// # Errors
///
/// Fails when the folder cannot be read or the repository written.
pub fn commit_folder(dir: &Path, message: &str, author: &str) -> Result<Option<String>, GitError> {
    if gix::open(dir).is_err() {
        gix::init(dir).map_err(|cause| fail("Could not create the repository", cause))?;
        std::fs::write(
            dir.join(".git").join("HEAD"),
            format!("ref: refs/heads/{DEFAULT_BRANCH}\n"),
        )
        .map_err(|cause| fail("Could not set the branch", cause))?;
    }
    let repo = gix::open(dir).map_err(|cause| fail(dir.display(), cause))?;
    let repo = with_identity(repo, &format!("Spellbar on {author}"))?;
    let head = repo.head_id().ok().map(gix::Id::detach);
    let committed = match head {
        Some(head) => read_commit(&repo, head)?,
        None => Tree::new(),
    };
    let mut files: Tree = committed
        .into_iter()
        .filter(|(path, _)| path.split('/').any(|part| part.starts_with('.')))
        .collect();
    files.extend(tree::collect(dir, |_| true).map_err(|cause| fail(dir.display(), cause))?);
    let tree = write_tree(&repo, &files)?;
    if let Some(head) = head
        && repo
            .find_commit(head)
            .and_then(|commit| commit.tree_id().map(gix::Id::detach))
            .is_ok_and(|current| current == tree)
    {
        return Ok(None);
    }
    let git = GitSync::new(dir, author);
    let reference = format!("refs/heads/{}", branch_name(&repo));
    let id = git.commit(&repo, &reference, message, tree, head.into_iter().collect())?;
    Ok(Some(id.to_hex().to_string()))
}

/// Pushes the branch of the repository in `dir` to its `origin`, when it has one and the
/// remote has nothing this repository lacks. Returns whether anything was pushed.
///
/// # Errors
///
/// Fails when the remote cannot be reached, has commits this repository lacks, or refuses
/// the push.
pub fn publish(dir: &Path, credentials: &Credentials) -> Result<bool, GitError> {
    let repo = gix::open(dir).map_err(|cause| fail(dir.display(), cause))?;
    let repo = with_identity(repo, "Spellbar")?;
    let Some(url) = remote_url(&repo) else {
        return Ok(false);
    };
    let Ok(head) = repo.head_id().map(gix::Id::detach) else {
        return Ok(false);
    };
    let branch = branch_name(&repo);
    let remote = fetch(&repo, &url, &branch, credentials, &AtomicBool::new(false))?;
    let reference = format!("refs/heads/{branch}");
    match remote {
        Some(remote) if remote == head => Ok(false),
        Some(remote)
            if repo
                .merge_base(head, remote)
                .ok()
                .flatten()
                .map(gix::Id::detach)
                != Some(remote) =>
        {
            Err(GitError(format!(
                "{url} has commits this folder lacks; bring them in with git first"
            )))
        }
        remote => {
            push(&repo, &url, &reference, remote, head, credentials)?;
            Ok(true)
        }
    }
}

// ----- Pushing ------------------------------------------------------------------------

/// Pushes `new` to `reference` on the remote at `url`, which must be at `old` (`None`: the
/// remote does not have the branch yet).
pub(crate) fn push(
    repo: &Repository,
    url: &str,
    reference: &str,
    old: Option<ObjectId>,
    new: ObjectId,
    credentials: &Credentials,
) -> Result<(), GitError> {
    let pack = pack_for(repo, new, old)?;
    let parsed = gix::url::parse(gix::bstr::BStr::new(url)).map_err(|cause| fail(url, cause))?;
    let mut transport = gix::protocol::transport::client::blocking_io::connect::connect(
        parsed.clone(),
        gix::protocol::transport::client::blocking_io::connect::Options {
            version: gix::protocol::transport::Protocol::V1,
            ..Default::default()
        },
    )
    .map_err(|cause| fail(format!("Cannot reach {url}"), cause))?;

    let mut helpers = None;
    if credentials.token.is_none()
        && let Ok((cascade, _, mut prompt)) = repo.config_snapshot().credential_helpers(parsed)
    {
        // The app has no terminal to ask in.
        prompt.mode = gix::prompt::Mode::Disable;
        helpers = Some((cascade, prompt));
    }
    let token = credentials.token.clone();
    let username = credentials.username.clone();
    let authenticate = move |action: gix::credentials::helper::Action| {
        if let Some(token) = &token {
            return Ok(token_outcome(action, username.as_deref(), token));
        }
        match &mut helpers {
            Some((cascade, prompt)) => cascade.invoke(action, prompt.clone()),
            None => Ok(None),
        }
    };
    let handshake = gix::protocol::handshake(
        &mut transport,
        gix::protocol::transport::Service::ReceivePack,
        authenticate,
        Vec::new(),
        &mut gix::progress::Discard,
    )
    .map_err(|cause| fail(format!("Cannot push to {url}"), cause))?;

    // The remote must still be where the fetch found it.
    let current = handshake
        .refs
        .unwrap_or_default()
        .into_iter()
        .find_map(|found| {
            let (name, target, _) = found.unpack();
            (name == reference.as_bytes()).then(|| target.map(ToOwned::to_owned))
        })
        .flatten();
    if current != old {
        return Err(GitError(
            "The repository changed while syncing; sync again".into(),
        ));
    }

    let null = ObjectId::null(repo.object_hash());
    let mut writer = transport
        .request(WriteMode::Binary, MessageKind::Flush, false)
        .map_err(|cause| fail(format!("Cannot push to {url}"), cause))?;
    let command = format!(
        "{} {} {reference}\0report-status agent=spellbar\n",
        old.unwrap_or(null),
        new
    );
    writer
        .write_all(command.as_bytes())
        .and_then(|()| writer.write_message(MessageKind::Flush))
        .map_err(|cause| fail("Cannot push", cause))?;
    let (mut raw, mut reader) = writer.into_parts();
    raw.write_all(&pack)
        .and_then(|()| raw.flush())
        .map_err(|cause| fail("Cannot push", cause))?;
    drop(raw);

    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => lines.push(line.trim_end().to_owned()),
            Err(cause) => return Err(fail("The repository did not answer the push", cause)),
        }
    }
    report(&lines, reference)
}

/// Reads the receive-pack status report.
fn report(lines: &[String], reference: &str) -> Result<(), GitError> {
    if let Some(unpack) = lines.iter().find(|line| line.starts_with("unpack "))
        && unpack != "unpack ok"
    {
        return Err(GitError(format!(
            "The repository could not take the push: {unpack}"
        )));
    }
    if lines.iter().any(|line| *line == format!("ok {reference}")) {
        return Ok(());
    }
    let refused = lines
        .iter()
        .find_map(|line| line.strip_prefix(&format!("ng {reference} ")))
        .unwrap_or("no answer");
    Err(GitError(format!(
        "The repository refused the push: {refused}"
    )))
}

/// A pack with the objects of the commits from `new` back to `old` that `old`'s tree
/// does not have: no deltas, as config repositories are small.
fn pack_for(repo: &Repository, new: ObjectId, old: Option<ObjectId>) -> Result<Vec<u8>, GitError> {
    let mut have = HashSet::new();
    if let Some(old) = old
        && let Ok(commit) = repo.find_commit(old)
        && let Ok(tree) = commit.tree_id()
    {
        collect_tree(repo, tree.detach(), &mut have)?;
    }
    let walk = repo
        .rev_walk([new])
        .with_hidden(old)
        .all()
        .map_err(|cause| fail("Could not list the commits", cause))?;
    let mut objects = Vec::new();
    let mut seen = HashSet::new();
    for info in walk {
        let commit = info
            .map_err(|cause| fail("Could not list the commits", cause))?
            .id;
        if seen.insert(commit) {
            objects.push(commit);
        }
        let tree = repo
            .find_commit(commit)
            .and_then(|commit| commit.tree_id().map(gix::Id::detach))
            .map_err(|cause| fail(commit, cause))?;
        let mut trees = HashSet::new();
        collect_tree(repo, tree, &mut trees)?;
        for id in trees {
            if !have.contains(&id) && seen.insert(id) {
                objects.push(id);
            }
        }
    }
    let mut pack = Vec::new();
    pack.extend_from_slice(b"PACK");
    pack.extend_from_slice(&2_u32.to_be_bytes());
    let count = u32::try_from(objects.len()).map_err(|_| GitError("Too many objects".into()))?;
    pack.extend_from_slice(&count.to_be_bytes());
    for id in objects {
        let object = repo.find_object(id).map_err(|cause| fail(id, cause))?;
        let kind: u8 = match object.kind {
            gix::object::Kind::Commit => 1,
            gix::object::Kind::Tree => 2,
            gix::object::Kind::Blob => 3,
            gix::object::Kind::Tag => 4,
        };
        let mut size = object.data.len();
        let mut byte = (kind << 4) | u8::try_from(size & 0x0f).unwrap_or(0);
        size >>= 4;
        while size > 0 {
            pack.push(byte | 0x80);
            byte = u8::try_from(size & 0x7f).unwrap_or(0);
            size >>= 7;
        }
        pack.push(byte);
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(&object.data)
            .map_err(|cause| fail(id, cause))?;
        pack.extend(encoder.finish().map_err(|cause| fail(id, cause))?);
    }
    let checksum = Sha1::digest(&pack);
    pack.extend_from_slice(&checksum);
    Ok(pack)
}

/// The tree `id` and every tree and blob in it.
fn collect_tree(
    repo: &Repository,
    id: ObjectId,
    out: &mut HashSet<ObjectId>,
) -> Result<(), GitError> {
    if !out.insert(id) {
        return Ok(());
    }
    let tree = repo.find_tree(id).map_err(|cause| fail(id, cause))?;
    let decoded = tree.decode().map_err(|cause| fail(id, cause))?;
    for entry in &decoded.entries {
        match entry.mode.kind() {
            EntryKind::Tree => collect_tree(repo, entry.oid.into(), out)?,
            EntryKind::Blob | EntryKind::BlobExecutable => {
                out.insert(entry.oid.into());
            }
            _ => {}
        }
    }
    Ok(())
}

/// Whether `path` holds a git repository.
pub fn is_repository(path: &Path) -> bool {
    path.join(".git").exists() && gix::open(path).is_ok()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;

    fn git_installed() -> bool {
        // The `file://` transport runs `git-upload-pack` and `git-receive-pack` on the other
        // side; the app's remotes are HTTPS and SSH and need no git.
        Command::new("git").arg("--version").output().is_ok()
    }

    struct Setup {
        _dir: tempfile::TempDir,
        url: String,
        remote: PathBuf,
        laptop: PathBuf,
        desktop: PathBuf,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().expect("tempdir");
        let remote = dir.path().join("remote.git");
        gix::init_bare(&remote).expect("bare");
        fs::write(remote.join("HEAD"), "ref: refs/heads/main\n").expect("head");
        let laptop = dir.path().join("laptop");
        let desktop = dir.path().join("desktop");
        fs::create_dir_all(&laptop).expect("folder");
        fs::create_dir_all(&desktop).expect("folder");
        Setup {
            url: format!("file://{}", remote.display()),
            remote,
            laptop,
            desktop,
            _dir: dir,
        }
    }

    fn sync(git: &GitSync) -> SyncOutcome {
        git.sync(&Credentials::default(), None, &mut || Ok(()))
            .expect("synced")
    }

    fn read(dir: &Path, path: &str) -> String {
        fs::read_to_string(dir.join(path)).expect("readable")
    }

    const SETTINGS: &str = "[bar]\nwidth = 600\n\n[clipboard]\nlimit = 100\n";

    #[test]
    #[expect(clippy::too_many_lines, reason = "one story of two computers")]
    fn two_computers_sync_merge_and_resolve_conflicts() {
        if !git_installed() {
            eprintln!("git is not installed; skipping the sync test");
            return;
        }
        let s = setup();
        fs::write(s.laptop.join("settings.toml"), SETTINGS).expect("written");
        fs::write(s.laptop.join("plugins.lock"), "local").expect("written");
        fs::write(s.laptop.join("mcp-token"), "secret").expect("written");
        let laptop = GitSync::new(&s.laptop, "laptop");
        laptop.connect(&s.url, "main").expect("connected");
        assert_eq!(laptop.status().changes.len(), 1);
        assert_eq!(
            sync(&laptop),
            SyncOutcome::Synced {
                pulled: Vec::new(),
                pushed: true
            }
        );
        assert!(laptop.status().changes.is_empty());
        assert_eq!(sync(&laptop), SyncOutcome::UpToDate);
        // Only synced files (and the ignore file) went to the remote.
        let remote = gix::open(&s.remote).expect("remote");
        let pushed = read_commit(&remote, remote.head_id().expect("head").detach()).expect("tree");
        assert_eq!(
            pushed.keys().collect::<Vec<_>>(),
            [".gitignore", "settings.toml"]
        );

        // A second computer with its own settings joins: both added the file.
        fs::write(s.desktop.join("settings.toml"), "[bar]\nwidth = 900\n").expect("written");
        fs::write(s.desktop.join("snippets.toml"), "[[snippets]]\n").expect("written");
        let desktop = GitSync::new(&s.desktop, "desktop");
        desktop.connect(&s.url, "main").expect("connected");
        let SyncOutcome::Conflicts { conflicts } = sync(&desktop) else {
            panic!("expected a conflict");
        };
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].path, "settings.toml");
        assert_eq!(conflicts[0].kind, ConflictKind::BothAdded);
        assert_eq!(conflicts[0].theirs.as_deref(), Some(SETTINGS));
        // Nothing was written yet.
        assert_eq!(read(&s.desktop, "settings.toml"), "[bar]\nwidth = 900\n");
        let decisions: BTreeMap<_, _> = [("settings.toml".to_owned(), Resolution::Theirs)].into();
        let mut backed_up = false;
        let outcome = desktop
            .sync(&Credentials::default(), Some(&decisions), &mut || {
                backed_up = true;
                Ok(())
            })
            .expect("synced");
        assert!(backed_up);
        assert_eq!(
            outcome,
            SyncOutcome::Synced {
                pulled: vec!["settings.toml".into()],
                pushed: true
            }
        );
        assert_eq!(read(&s.desktop, "settings.toml"), SETTINGS);

        // The laptop takes the desktop's snippets by fast-forward.
        assert_eq!(
            sync(&laptop),
            SyncOutcome::Synced {
                pulled: vec!["snippets.toml".into()],
                pushed: false
            }
        );
        assert_eq!(read(&s.laptop, "snippets.toml"), "[[snippets]]\n");

        // Changes to different lines on both computers merge.
        fs::write(
            s.laptop.join("settings.toml"),
            SETTINGS.replace("width = 600", "width = 700"),
        )
        .expect("edited");
        sync(&laptop);
        fs::write(
            s.desktop.join("settings.toml"),
            SETTINGS.replace("limit = 100", "limit = 500"),
        )
        .expect("edited");
        assert_eq!(
            sync(&desktop),
            SyncOutcome::Synced {
                pulled: vec!["settings.toml".into()],
                pushed: true
            }
        );
        let both = "[bar]\nwidth = 700\n\n[clipboard]\nlimit = 500\n";
        assert_eq!(read(&s.desktop, "settings.toml"), both);
        sync(&laptop);
        assert_eq!(read(&s.laptop, "settings.toml"), both);

        // Changes to the same line conflict until decided; an edited text wins.
        fs::write(s.laptop.join("settings.toml"), both.replace("700", "710")).expect("edited");
        sync(&laptop);
        fs::write(s.desktop.join("settings.toml"), both.replace("700", "720")).expect("edited");
        let SyncOutcome::Conflicts { conflicts } = sync(&desktop) else {
            panic!("expected a conflict");
        };
        assert_eq!(conflicts[0].kind, ConflictKind::BothChanged);
        let marked = conflicts[0].marked.clone().expect("text");
        assert!(marked.contains("width = 720") && marked.contains("width = 710"));
        let wrong: BTreeMap<_, _> =
            [("settings.toml".to_owned(), Resolution::Edited(marked))].into();
        assert!(
            desktop
                .sync(&Credentials::default(), Some(&wrong), &mut || Ok(()))
                .is_err()
        );
        let edited = both.replace("700", "715");
        let decisions: BTreeMap<_, _> = [(
            "settings.toml".to_owned(),
            Resolution::Edited(edited.clone()),
        )]
        .into();
        desktop
            .sync(&Credentials::default(), Some(&decisions), &mut || Ok(()))
            .expect("resolved");
        sync(&laptop);
        assert_eq!(read(&s.laptop, "settings.toml"), edited);
        // Files that are not synced never left the laptop.
        assert!(!s.desktop.join("plugins.lock").exists());
        assert!(!s.desktop.join("mcp-token").exists());
        // What was pushed is a sound repository for git itself, and `git status` in the
        // config folder agrees with the commits.
        let fsck = Command::new("git")
            .arg("--git-dir")
            .arg(&s.remote)
            .args(["fsck", "--strict"])
            .output()
            .expect("fsck");
        assert!(
            fsck.status.success(),
            "{}",
            String::from_utf8_lossy(&fsck.stderr)
        );
        let status = Command::new("git")
            .arg("-C")
            .arg(&s.laptop)
            .args(["status", "--porcelain"])
            .output()
            .expect("status");
        assert_eq!(String::from_utf8_lossy(&status.stdout), "");
    }

    #[test]
    fn a_failed_backup_stops_the_sync_before_writing() {
        if !git_installed() {
            return;
        }
        let s = setup();
        fs::write(s.laptop.join("settings.toml"), SETTINGS).expect("written");
        let laptop = GitSync::new(&s.laptop, "laptop");
        laptop.connect(&s.url, "main").expect("connected");
        sync(&laptop);
        let desktop = GitSync::new(&s.desktop, "desktop");
        desktop.connect(&s.url, "main").expect("connected");
        let error = desktop
            .sync(&Credentials::default(), None, &mut || {
                Err("disk full".into())
            })
            .expect_err("stopped");
        assert_eq!(error.0, "disk full");
        assert!(!s.desktop.join("settings.toml").exists());
        assert!(!is_repository(&s.desktop.join("missing")));
        assert!(is_repository(&s.desktop));
    }

    #[test]
    fn pack_folders_are_committed_published_and_read_back() {
        if !git_installed() {
            return;
        }
        let s = setup();
        let pack = &s.laptop;
        fs::write(pack.join("README.md"), "# Team pack\n").expect("written");
        fs::write(
            pack.join(crate::pack::MANIFEST_FILE),
            r#"{"name": "team", "title": "Team"}"#,
        )
        .expect("written");
        fs::write(
            pack.join("snippets.toml"),
            "[[snippets]]\nname = \"Sig\"\ntext = \"Hi\"\n",
        )
        .expect("written");
        let first = commit_folder(pack, "Make the pack", "laptop").expect("committed");
        assert!(first.is_some());
        assert_eq!(
            commit_folder(pack, "Again", "laptop").expect("checked"),
            None
        );
        // Without a remote there is nothing to publish.
        assert!(!publish(pack, &Credentials::default()).expect("checked"));
        set_remote(pack, &s.url, "main").expect("connected");
        assert!(publish(pack, &Credentials::default()).expect("published"));
        assert!(!publish(pack, &Credentials::default()).expect("checked"));

        // A teammate reads it like a marketplace, through the market's git client.
        let client = spellbar_market::git::GitClient::new(s.desktop.join("cache"));
        let snapshot = client
            .fetch(&spellbar_market::source::GitSource {
                url: s.url.clone(),
                reference: None,
                commit: None,
            })
            .expect("fetched");
        let mine = s.desktop.join("config");
        let plan =
            crate::pack::plan(&mine, &snapshot, &s.url, None, snapshot.commit()).expect("plan");
        assert_eq!(plan.manifest.title, "Team");
        assert_eq!(plan.items.len(), 1);
        crate::pack::install(&mine, &plan, &std::collections::BTreeSet::new(), None, 1)
            .expect("installed");
        assert!(read(&mine, "snippets.toml").contains("Sig"));
    }

    #[test]
    fn moving_branches_works_without_a_configured_identity() {
        // A computer where git never learned the user's name: no global or system config.
        let dir = tempfile::tempdir().expect("tempdir");
        gix::init(dir.path()).expect("init");
        let repo = gix::open_opts(dir.path(), gix::open::Options::isolated()).expect("open");
        assert!(repo.committer().is_none());
        let tree = write_tree(&repo, &Tree::new()).expect("tree");
        let signature = gix::actor::Signature {
            name: "Someone".into(),
            email: "someone@example.com".into(),
            time: gix::date::Time::new(0, 0),
        };
        let mut buffer = gix::date::parse::TimeBuf::default();
        let signature = signature.to_ref(&mut buffer);
        let commit = repo
            .new_commit_as(signature, signature, "first", tree, Vec::<ObjectId>::new())
            .expect("commit")
            .id;
        assert!(set_branch(&repo, "refs/remotes/origin/main", commit).is_err());

        let repo = with_identity(repo, "Spellbar on laptop").expect("identity");
        set_branch(&repo, "refs/remotes/origin/main", commit).expect("moved");
        let committer = repo.committer().expect("committer").expect("valid");
        assert_eq!(committer.name, "Spellbar on laptop");
        assert_eq!(committer.email, FALLBACK_EMAIL);
    }

    #[test]
    fn status_reports_reports() {
        assert!(
            report(
                &["unpack ok".into(), "ok refs/heads/main".into()],
                "refs/heads/main"
            )
            .is_ok()
        );
        let refused = report(
            &[
                "unpack ok".into(),
                "ng refs/heads/main non-fast-forward".into(),
            ],
            "refs/heads/main",
        )
        .expect_err("refused");
        assert!(refused.0.contains("non-fast-forward"));
        assert!(report(&["unpack index-pack failed".into()], "refs/heads/main").is_err());
    }
}
