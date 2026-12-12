//! The built-in git client (extensions spec, section 7.1): marketplaces and plugins in git
//! repositories, read with gitoxide, so no git installation is needed.
//!
//! - **Remote repositories** (`https://`, `ssh://`, `git@host:path`) are cloned bare and
//!   shallow (depth 1) into the cache folder, one clone per repository and revision: the
//!   branch or tag asked for, a commit by its ID, or the remote's default branch. Fetching
//!   again replaces the clone, so there is never history to keep. HTTPS goes through the
//!   system's proxy settings (`HTTPS_PROXY`, `ALL_PROXY`, `NO_PROXY`) and certificate store;
//!   private repositories use the user's git credential helpers or SSH agent.
//! - **Local repositories** (an absolute path or `file://` URL) are opened where they are.
//!
//! Either way a [`Snapshot`] reads files from the tree of one commit, never from a working
//! copy, and a commit the source pins must be exactly the one the reference resolves to.

use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gix::bstr::ByteSlice;
use gix::objs::tree::EntryKind;
use gix::{ObjectId, ThreadSafeRepository};

use crate::package::{MAX_FILE_BYTES, MAX_FILES, MAX_UNPACKED_BYTES, is_package_file, sha256_hex};
use crate::source::{GitSource, local_path};

/// Why a repository could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct GitError(pub String);

fn error(context: impl std::fmt::Display, cause: impl std::fmt::Display) -> GitError {
    GitError(format!("{context}: {cause}"))
}

/// Clones and opens repositories.
#[derive(Debug, Clone)]
pub struct GitClient {
    /// Where clones go.
    cache: PathBuf,
    /// Set to stop a fetch in progress.
    interrupt: Arc<AtomicBool>,
}

/// One commit of a repository, to read files from.
#[derive(Debug, Clone)]
pub struct Snapshot {
    repo: ThreadSafeRepository,
    commit: ObjectId,
}

impl GitClient {
    /// A client that keeps its clones in `cache`.
    pub fn new(cache: impl Into<PathBuf>) -> Self {
        crate::install_tls_provider();
        Self {
            cache: cache.into(),
            interrupt: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Where the clone of `source` lives: one folder per repository and revision.
    fn clone_folder(&self, source: &GitSource) -> PathBuf {
        let key = format!(
            "{}\n{}\n{}",
            source.url,
            source.reference.as_deref().unwrap_or_default(),
            source.commit.as_deref().unwrap_or_default()
        );
        self.cache.join(&sha256_hex(key.as_bytes())[..24])
    }

    /// Fetches `source` (or opens it, when local) and returns the commit it resolves to.
    pub fn fetch(&self, source: &GitSource) -> Result<Snapshot, GitError> {
        if let Some(path) = local_path(&source.url) {
            return open_local(&path, source);
        }
        self.clone_remote(source)
    }

    /// Reopens a clone fetched before at `commit`, without the network. `None` when the
    /// cache no longer has it.
    pub fn cached(&self, source: &GitSource, commit: &str) -> Option<Snapshot> {
        let commit = ObjectId::from_hex(commit.as_bytes()).ok()?;
        let repo = match local_path(&source.url) {
            Some(path) => gix::open(path).ok()?,
            None => gix::open(self.clone_folder(source)).ok()?,
        };
        repo.find_commit(commit).ok()?;
        Some(Snapshot {
            repo: repo.into_sync(),
            commit,
        })
    }

    fn clone_remote(&self, source: &GitSource) -> Result<Snapshot, GitError> {
        let folder = self.clone_folder(source);
        fs::create_dir_all(&self.cache).map_err(|cause| error(self.cache.display(), cause))?;
        let partial = self.cache.join(format!(
            ".partial-{}",
            folder.file_name().unwrap_or_default().to_string_lossy()
        ));
        if partial.exists() {
            fs::remove_dir_all(&partial).map_err(|cause| error(partial.display(), cause))?;
        }
        let shallow = gix::remote::fetch::Shallow::DepthAtRemote(NonZeroU32::MIN);
        let mut prepare = gix::prepare_clone_bare(source.url.as_str(), &partial)
            .map_err(|cause| error(&source.url, cause))?
            .with_shallow(shallow);
        prepare = match (&source.reference, &source.commit) {
            (Some(reference), _) => prepare
                .with_ref_name(Some(reference.as_str()))
                .map_err(|cause| error(reference, cause))?,
            (None, Some(commit)) => prepare
                .with_revision(Some(commit.as_str()))
                .map_err(|cause| error(commit, cause))?,
            (None, None) => prepare,
        };
        let (repo, _) = prepare
            .fetch_only(gix::progress::Discard, &self.interrupt)
            .map_err(|cause| error(format!("cannot fetch {source}"), cause))?;
        let commit = resolve(&repo, source)?;
        drop(repo);
        if folder.exists() {
            fs::remove_dir_all(&folder).map_err(|cause| error(folder.display(), cause))?;
        }
        fs::rename(&partial, &folder).map_err(|cause| error(folder.display(), cause))?;
        let repo = gix::open(&folder).map_err(|cause| error(folder.display(), cause))?;
        Ok(Snapshot {
            repo: repo.into_sync(),
            commit,
        })
    }
}

fn open_local(path: &Path, source: &GitSource) -> Result<Snapshot, GitError> {
    let repo = gix::open(path).map_err(|cause| error(path.display(), cause))?;
    let commit = resolve(&repo, source)?;
    Ok(Snapshot {
        repo: repo.into_sync(),
        commit,
    })
}

/// The commit `source` names in `repo`, checked against the commit it pins.
fn resolve(repo: &gix::Repository, source: &GitSource) -> Result<ObjectId, GitError> {
    let found = match &source.reference {
        Some(reference) => {
            let spec = [
                reference.clone(),
                format!("refs/tags/{reference}"),
                format!("refs/heads/{reference}"),
                format!("refs/remotes/origin/{reference}"),
            ];
            let mut found = None;
            for candidate in spec {
                let commit = repo
                    .rev_parse_single(candidate.as_str())
                    .ok()
                    .and_then(|id| id.object().ok())
                    .and_then(|object| object.peel_to_commit().ok());
                if let Some(commit) = commit {
                    found = Some(commit.id);
                    break;
                }
            }
            // A shallow clone of one branch or tag has it as its HEAD.
            match found {
                Some(id) => id,
                None => head_commit(repo)
                    .filter(|_| !source.is_local())
                    .ok_or_else(|| GitError(format!("{source}: \"{reference}\" not found")))?,
            }
        }
        None => match &source.commit {
            Some(commit) => {
                let id =
                    ObjectId::from_hex(commit.as_bytes()).map_err(|cause| error(commit, cause))?;
                repo.find_commit(id)
                    .map_err(|_| GitError(format!("{source}: commit {commit} not found")))?;
                id
            }
            None => head_commit(repo)
                .ok_or_else(|| GitError(format!("{source}: the repository has no commits")))?,
        },
    };
    if let Some(commit) = &source.commit
        && !found.to_hex().to_string().eq_ignore_ascii_case(commit)
    {
        return Err(GitError(format!(
            "{source} is at commit {}, not at the pinned commit {commit}",
            found.to_hex()
        )));
    }
    Ok(found)
}

fn head_commit(repo: &gix::Repository) -> Option<ObjectId> {
    repo.head_commit().ok().map(|commit| commit.id)
}

impl Snapshot {
    /// The commit ID in hexadecimal.
    pub fn commit(&self) -> String {
        self.commit.to_hex().to_string()
    }

    /// The bytes of the file at `path` (`/`-separated, relative to the repository's root);
    /// `None` when there is no such file, an error when it is larger than `max`.
    pub fn read(&self, path: &str, max: u64) -> Result<Option<Vec<u8>>, GitError> {
        let repo = self.repo.to_thread_local();
        let tree = commit_tree(&repo, self.commit)?;
        let Some(entry) = tree
            .lookup_entry_by_path(path)
            .map_err(|cause| error(path, cause))?
        else {
            return Ok(None);
        };
        if entry.mode().kind() != EntryKind::Blob
            && entry.mode().kind() != EntryKind::BlobExecutable
        {
            return Ok(None);
        }
        let object = entry.object().map_err(|cause| error(path, cause))?;
        if object.data.len() as u64 > max {
            return Err(GitError(format!("{path} is larger than {max} bytes")));
        }
        Ok(Some(object.data.clone()))
    }

    /// The names of the files in the folder at `path` (`""` for the root), sorted.
    pub fn list(&self, path: &str) -> Result<Vec<String>, GitError> {
        let repo = self.repo.to_thread_local();
        let tree = commit_tree(&repo, self.commit)?;
        let tree = if path.is_empty() {
            tree
        } else {
            match tree
                .lookup_entry_by_path(path)
                .map_err(|cause| error(path, cause))?
            {
                Some(entry) if entry.mode().is_tree() => entry
                    .object()
                    .map_err(|cause| error(path, cause))?
                    .into_tree(),
                _ => return Ok(Vec::new()),
            }
        };
        let decoded = tree.decode().map_err(|cause| error(path, cause))?;
        let mut names: Vec<String> = decoded
            .entries
            .iter()
            .filter(|entry| entry.mode.is_blob())
            .map(|entry| entry.filename.to_str_lossy().into_owned())
            .collect();
        names.sort();
        Ok(names)
    }

    /// Writes the package files of the plugin in `folder` (`""` for the root) into `target`,
    /// which must not exist yet: `spellbar.json`, `dist/`, `assets/`, `metadata/` and the
    /// documents, never sources or anything else (see [`is_package_file`]). Links and
    /// submodules are skipped.
    pub fn extract_package(&self, folder: &str, target: &Path) -> Result<(), GitError> {
        let repo = self.repo.to_thread_local();
        let root = commit_tree(&repo, self.commit)?;
        let tree = if folder.is_empty() {
            root
        } else {
            match root
                .lookup_entry_by_path(folder)
                .map_err(|cause| error(folder, cause))?
            {
                Some(entry) if entry.mode().is_tree() => entry
                    .object()
                    .map_err(|cause| error(folder, cause))?
                    .into_tree(),
                _ => {
                    return Err(GitError(format!(
                        "{folder} is not a folder at commit {}",
                        self.commit()
                    )));
                }
            }
        };
        fs::create_dir(target).map_err(|cause| error(target.display(), cause))?;
        let mut budget = Budget::default();
        write_tree(&repo, tree.id, "", target, &mut budget)
    }
}

fn commit_tree(repo: &gix::Repository, commit: ObjectId) -> Result<gix::Tree<'_>, GitError> {
    repo.find_commit(commit)
        .map_err(|cause| error(commit, cause))?
        .tree()
        .map_err(|cause| error(commit, cause))
}

#[derive(Default)]
struct Budget {
    files: usize,
    bytes: u64,
}

fn write_tree(
    repo: &gix::Repository,
    tree: ObjectId,
    prefix: &str,
    target: &Path,
    budget: &mut Budget,
) -> Result<(), GitError> {
    let tree = repo.find_tree(tree).map_err(|cause| error(prefix, cause))?;
    let decoded = tree.decode().map_err(|cause| error(prefix, cause))?;
    for entry in &decoded.entries {
        let name = entry.filename.to_str_lossy();
        if name.contains(['/', '\\', ':']) || name == "." || name == ".." {
            continue;
        }
        let relative = if prefix.is_empty() {
            name.into_owned()
        } else {
            format!("{prefix}/{name}")
        };
        match entry.mode.kind() {
            EntryKind::Tree => {
                let top = relative.split('/').next().unwrap_or_default();
                if ["dist", "assets", "metadata"].contains(&top)
                    && !relative.split('/').any(|part| part.starts_with('.'))
                {
                    write_tree(repo, entry.oid.into(), &relative, target, budget)?;
                }
            }
            EntryKind::Blob | EntryKind::BlobExecutable if is_package_file(&relative) => {
                let object = repo
                    .find_object(entry.oid)
                    .map_err(|cause| error(&relative, cause))?;
                let size = object.data.len() as u64;
                budget.files += 1;
                budget.bytes += size;
                if size > MAX_FILE_BYTES
                    || budget.files > MAX_FILES
                    || budget.bytes > MAX_UNPACKED_BYTES
                {
                    return Err(GitError(format!(
                        "{relative}: the plugin is too large to install"
                    )));
                }
                let path = target.join(&relative);
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(|cause| error(parent.display(), cause))?;
                }
                fs::write(&path, &object.data).map_err(|cause| error(path.display(), cause))?;
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::process::Command;

    use super::*;

    /// A repository built with gitoxide alone: commits of `files` (path, content) on
    /// `main`, the last one tagged `tag` when given. Returns the commit IDs.
    pub(crate) fn commit_files(
        repo: &gix::Repository,
        files: &[(&str, &str)],
        message: &str,
    ) -> ObjectId {
        let mut editor = repo
            .edit_tree(ObjectId::empty_tree(repo.object_hash()))
            .expect("editor");
        for (path, content) in files {
            let blob = repo.write_blob(content.as_bytes()).expect("blob");
            editor
                .upsert(*path, EntryKind::Blob, blob.detach())
                .expect("upsert");
        }
        let tree = editor.write().expect("tree").detach();
        let parent = repo.head_id().ok().map(gix::Id::detach);
        repo.commit("refs/heads/main", message, tree, parent)
            .expect("commit")
            .detach()
    }

    /// A bare repository with `HEAD` on `main`.
    pub(crate) fn bare_repo(path: &Path) -> gix::Repository {
        gix::init_bare(path).expect("init");
        fs::write(path.join("HEAD"), "ref: refs/heads/main\n").expect("head");
        let mut repo = gix::open(path).expect("open");
        let mut config = repo.config_snapshot_mut();
        config.set_raw_value("user.name", "Test").expect("name");
        config
            .set_raw_value("user.email", "test@example.com")
            .expect("email");
        drop(config);
        repo
    }

    pub(crate) fn tag(repo: &gix::Repository, name: &str, commit: ObjectId) {
        repo.reference(
            format!("refs/tags/{name}"),
            commit,
            gix::refs::transaction::PreviousValue::Any,
            "tag",
        )
        .expect("tag");
    }

    fn plugin_files() -> Vec<(&'static str, &'static str)> {
        vec![
            ("plugins/hello/spellbar.json", "{\"id\":\"acme.hello\"}"),
            ("plugins/hello/dist/hello.js", "export default () => {}"),
            ("plugins/hello/src/hello.ts", "source"),
            ("plugins/hello/README.md", "# Hello"),
            ("plugins/hello/metadata/1.png", "png"),
            ("spellbar-marketplace.json", "{}"),
        ]
    }

    #[test]
    fn reads_a_local_bare_repository_by_file_url() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("market.git");
        let repo = bare_repo(&path);
        let first = commit_files(&repo, &plugin_files(), "first");
        tag(&repo, "v1.0.0", first);
        let mut files = plugin_files();
        files.push(("plugins/hello/CHANGELOG.md", "## 1.1.0"));
        let second = commit_files(&repo, &files, "second");

        let client = GitClient::new(dir.path().join("cache"));
        let url = format!("file://{}", path.display());
        let head = client
            .fetch(&GitSource {
                url: url.clone(),
                reference: None,
                commit: None,
            })
            .expect("head");
        assert_eq!(head.commit(), second.to_hex().to_string());
        assert!(
            head.read("plugins/hello/CHANGELOG.md", 1024)
                .expect("read")
                .is_some()
        );

        let tagged = client
            .fetch(&GitSource {
                url: url.clone(),
                reference: Some("v1.0.0".into()),
                commit: Some(first.to_hex().to_string()),
            })
            .expect("tag");
        assert_eq!(tagged.commit(), first.to_hex().to_string());
        assert!(
            tagged
                .read("plugins/hello/CHANGELOG.md", 1024)
                .expect("read")
                .is_none()
        );
        assert_eq!(
            tagged
                .read("spellbar-marketplace.json", 1024)
                .expect("read"),
            Some(b"{}".to_vec())
        );
        assert!(tagged.read("spellbar-marketplace.json", 1).is_err());
        assert_eq!(
            tagged.list("plugins/hello/metadata").expect("list"),
            ["1.png"]
        );

        // A pin the reference does not resolve to.
        let moved = client
            .fetch(&GitSource {
                url: url.clone(),
                reference: Some("main".into()),
                commit: Some(first.to_hex().to_string()),
            })
            .expect_err("moved");
        assert!(moved.0.contains("not at the pinned commit"), "{moved}");
        let missing = client
            .fetch(&GitSource {
                url,
                reference: Some("v9".into()),
                commit: None,
            })
            .expect_err("missing");
        assert!(missing.0.contains("not found"), "{missing}");

        let target = dir.path().join("out");
        tagged
            .extract_package("plugins/hello", &target)
            .expect("extract");
        assert!(target.join("spellbar.json").is_file());
        assert!(target.join("dist/hello.js").is_file());
        assert!(target.join("README.md").is_file());
        assert!(target.join("metadata/1.png").is_file());
        assert!(!target.join("src").exists());
        assert!(
            tagged
                .extract_package("plugins/missing", &dir.path().join("none"))
                .is_err()
        );
    }

    /// The same repository through gitoxide's transport, as a remote: a shallow clone of a
    /// tag, of a commit and of the default branch. The `file://` transport runs
    /// `git-upload-pack` on the other side, so this needs git on the test machine (the app
    /// never does: its remotes are HTTPS and SSH).
    #[test]
    fn clones_shallow_through_the_transport() {
        if Command::new("git").arg("--version").output().is_err() {
            eprintln!("git is not installed; skipping the transport test");
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("market.git");
        let repo = bare_repo(&path);
        let first = commit_files(&repo, &plugin_files(), "first");
        tag(&repo, "v1.0.0", first);
        let second = commit_files(&repo, &[("README.md", "two")], "second");
        let url = format!("file://{}", path.display());
        let client = GitClient::new(dir.path().join("cache"));

        for (reference, commit, expected) in [
            (Some("v1.0.0"), None, first),
            (None, Some(first.to_hex().to_string()), first),
            (None, None, second),
            (Some("main"), None, second),
        ] {
            let source = GitSource {
                url: url.clone(),
                reference: reference.map(Into::into),
                commit,
            };
            let snapshot = client.clone_remote(&source).expect("clone");
            assert_eq!(snapshot.commit, expected, "{source}");
            let shallow = client.clone_folder(&source).join("shallow");
            assert!(shallow.is_file(), "{source} is not shallow");
            // The clone stays for reading later without the network.
            assert!(client.cached(&source, &snapshot.commit()).is_some());
        }
        assert!(
            client
                .clone_remote(&GitSource {
                    url,
                    reference: Some("v1.0.0".into()),
                    commit: Some(second.to_hex().to_string()),
                })
                .is_err()
        );
    }
}
