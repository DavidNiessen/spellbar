//! Where plugins and marketplaces come from.
//!
//! Two spellings exist:
//!
//! - What a person types for a direct install or a new marketplace ([`Spec::parse`]):
//!   `owner/repo[@ref]`, `github:owner/repo[@ref]`, `git+https://host/path.git[#ref]`,
//!   `https://host/path.git`, `ssh://…`, `git@host:path.git`, `file:///abs/path`, a folder
//!   or a `.spellbar` file.
//! - The `source` of a catalogue entry in `spellbar-marketplace.json` ([`PluginSource`]): a
//!   path inside the marketplace's repository, or a pinned `github`, `git` or `bundle`
//!   source.

use std::fmt;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::PACKAGE_EXTENSION;

/// A source as a person gave it, resolved to one of the three kinds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spec {
    /// A git repository, remote or local.
    Git(GitSource),
    /// A folder on this computer that is not a git repository.
    Folder(PathBuf),
    /// A `.spellbar` package: a URL or a file.
    Bundle(String),
}

/// A git repository and the revision to use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct GitSource {
    /// `https://…`, `ssh://…`, `git@host:path`, or an absolute path for a local repository.
    pub url: String,
    /// The branch or tag; the remote's default branch when `None`.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// The commit it must resolve to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

impl GitSource {
    /// Whether the repository is on this computer.
    pub fn is_local(&self) -> bool {
        local_path(&self.url).is_some()
    }
}

impl fmt::Display for GitSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&display_url(&self.url))?;
        if let Some(reference) = &self.reference {
            write!(f, "@{reference}")?;
        }
        Ok(())
    }
}

/// A URL for people: `github.com/acme/tools` for `https://github.com/acme/tools.git`.
pub fn display_url(url: &str) -> String {
    let trimmed = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    trimmed.strip_suffix(".git").unwrap_or(trimmed).to_owned()
}

/// Why a source cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SpecError(pub String);

/// The path of a `file://` URL or an absolute path, for repositories and bundles on this
/// computer.
pub fn local_path(url: &str) -> Option<PathBuf> {
    if let Some(rest) = url.strip_prefix("file://") {
        let path = PathBuf::from(percent_decode(rest));
        return path.is_absolute().then_some(path);
    }
    let path = Path::new(url);
    path.is_absolute().then(|| path.to_path_buf())
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2]))
        {
            out.push(high * 16 + low);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    char::from(byte)
        .to_digit(16)
        .and_then(|digit| u8::try_from(digit).ok())
}

/// The HTTPS URL of a GitHub repository.
pub fn github_url(repo: &str) -> Result<String, SpecError> {
    let valid = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    };
    match repo.split('/').collect::<Vec<_>>()[..] {
        [owner, name] if valid(owner) && valid(name) => {
            let name = name.strip_suffix(".git").unwrap_or(name);
            Ok(format!("https://github.com/{owner}/{name}.git"))
        }
        _ => Err(SpecError(format!(
            "\"{repo}\" is not a GitHub repository (owner/name)"
        ))),
    }
}

/// Splits `text@ref` (or `text#ref` for URLs) into the text and the reference.
fn split_reference(text: &str, separator: char) -> (&str, Option<String>) {
    match text.rsplit_once(separator) {
        Some((head, reference)) if !reference.is_empty() && !reference.contains('/') => {
            (head, Some(reference.to_owned()))
        }
        Some((head, reference)) if !reference.is_empty() && separator == '#' => {
            (head, Some(reference.to_owned()))
        }
        _ => (text, None),
    }
}

/// A full commit ID: 40 hexadecimal digits.
pub fn is_commit_id(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn git_with_reference(url: String, reference: Option<String>) -> Spec {
    // `@<commit>` pins a commit rather than naming a branch or tag.
    let (reference, commit) = match reference {
        Some(reference) if is_commit_id(&reference) => (None, Some(reference.to_lowercase())),
        other => (other, None),
    };
    Spec::Git(GitSource {
        url,
        reference,
        commit,
    })
}

impl Spec {
    /// Reads what a person typed; relative paths are taken from `base`.
    pub fn parse(text: &str, base: &Path) -> Result<Self, SpecError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(SpecError("Enter a repository, a folder or a file".into()));
        }
        if let Some(rest) = text.strip_prefix("github:") {
            let (repo, reference) = split_reference(rest, '@');
            return Ok(git_with_reference(github_url(repo)?, reference));
        }
        if let Some(rest) = text.strip_prefix("git+") {
            let (url, reference) = split_reference(rest, '#');
            check_remote_url(url)?;
            return Ok(git_with_reference(url.to_owned(), reference));
        }
        if text.starts_with("https://") || text.starts_with("http://") {
            let (url, reference) = split_reference(text, '#');
            if is_bundle_name(url) {
                if text.starts_with("http://") {
                    return Err(SpecError("Packages are only downloaded over HTTPS".into()));
                }
                return Ok(Self::Bundle(url.to_owned()));
            }
            check_remote_url(url)?;
            return Ok(git_with_reference(github_web_url(url), reference));
        }
        if text.starts_with("ssh://") || is_scp_like(text) {
            let (url, reference) = split_reference(text, '#');
            return Ok(git_with_reference(url.to_owned(), reference));
        }
        if let Some(path) = text.strip_prefix("file://") {
            let path = PathBuf::from(percent_decode(path));
            if !path.is_absolute() {
                return Err(SpecError(format!(
                    "{text}: file URLs need an absolute path"
                )));
            }
            return Self::local(&path, None);
        }
        let looks_like_path = text.starts_with('.')
            || text.starts_with('/')
            || text.starts_with('~')
            || Path::new(text).is_absolute()
            || text.contains('\\')
            || is_bundle_name(text);
        if !looks_like_path && text.matches('/').count() == 1 {
            let (repo, reference) = split_reference(text, '@');
            return Ok(git_with_reference(github_url(repo)?, reference));
        }
        let (path, reference) = split_reference(text, '#');
        let path = expand_home(path);
        let path = if path.is_absolute() {
            path
        } else {
            base.join(path)
        };
        Self::local(&normalise(&path), reference)
    }

    /// A folder, a local git repository or a package file.
    fn local(path: &Path, reference: Option<String>) -> Result<Self, SpecError> {
        if is_bundle_name(&path.to_string_lossy()) {
            return if path.is_file() {
                Ok(Self::Bundle(path.to_string_lossy().into_owned()))
            } else {
                Err(SpecError(format!("{}: no such file", path.display())))
            };
        }
        if !path.is_dir() {
            return Err(SpecError(format!("{}: no such folder", path.display())));
        }
        let is_repository = path.join(".git").exists()
            || (path.join("HEAD").is_file() && path.join("objects").is_dir());
        let has_manifest = path.join(spellbar_plugin::MANIFEST_FILE).is_file()
            || path.join(crate::MARKETPLACE_FILE).is_file();
        if is_repository && (reference.is_some() || !has_manifest) {
            Ok(git_with_reference(
                path.to_string_lossy().into_owned(),
                reference,
            ))
        } else if reference.is_some() {
            Err(SpecError(format!(
                "{}: is not a git repository, so it has no #{}",
                path.display(),
                reference.unwrap_or_default()
            )))
        } else {
            Ok(Self::Folder(path.to_path_buf()))
        }
    }
}

/// `https://github.com/owner/repo` (a page URL) becomes the repository's git URL.
fn github_web_url(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("https://github.com/") {
        let rest = rest.trim_end_matches('/');
        if let Ok(git) = github_url(rest) {
            return git;
        }
    }
    url.to_owned()
}

fn check_remote_url(url: &str) -> Result<(), SpecError> {
    if url.starts_with("https://") || url.starts_with("ssh://") || is_scp_like(url) {
        Ok(())
    } else if url.starts_with("http://") {
        Err(SpecError(
            "Repositories are only fetched over HTTPS or SSH".into(),
        ))
    } else if url.starts_with("file://") {
        Ok(())
    } else {
        Err(SpecError(format!("{url} is not a git URL")))
    }
}

/// `git@github.com:acme/tools.git`.
fn is_scp_like(text: &str) -> bool {
    let Some((user_host, path)) = text.split_once(':') else {
        return false;
    };
    user_host.contains('@')
        && !user_host.contains('/')
        && !path.starts_with("//")
        && !path.is_empty()
}

fn is_bundle_name(text: &str) -> bool {
    text.ends_with(PACKAGE_EXTENSION)
}

fn expand_home(path: &str) -> PathBuf {
    if path == "~" {
        return std::env::home_dir().unwrap_or_default();
    }
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = std::env::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(path)
}

/// Removes `.` and resolves `..` without touching the disk.
fn normalise(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The `source` of a catalogue entry in `spellbar-marketplace.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PluginSource {
    /// A folder in the marketplace's own repository: `./plugins/issues`.
    Path(String),
    /// A pinned source elsewhere.
    Pinned(PinnedSource),
}

/// A source outside the marketplace's repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum PinnedSource {
    /// A GitHub repository.
    Github {
        /// `owner/name`.
        repo: String,
        /// A tag or branch.
        #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        /// The full commit ID the reference must resolve to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
        /// The plugin's folder in the repository; its root when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    /// Any git repository.
    Git {
        /// `https://…` or `ssh://…`.
        url: String,
        /// A tag or branch.
        #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        /// The full commit ID the reference must resolve to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
        /// The plugin's folder in the repository; its root when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    /// A built `.spellbar` package.
    Bundle {
        /// An `https://` URL, or a path relative to the marketplace's root.
        url: String,
        /// The package's SHA-256, in hexadecimal.
        sha256: String,
    },
}

/// A folder inside a repository, checked: relative, `/`-separated, without `..`.
pub fn repository_path(path: &str) -> Result<String, String> {
    let trimmed = path.trim_start_matches("./").trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "." {
        return Ok(String::new());
    }
    if trimmed.starts_with('/') || trimmed.contains('\\') || trimmed.contains(':') {
        return Err(format!(
            "\"{path}\" must be a relative path with / separators"
        ));
    }
    if trimmed
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(format!("\"{path}\" must not contain empty, . or .. parts"));
    }
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(url: &str, reference: Option<&str>, commit: Option<&str>) -> Spec {
        Spec::Git(GitSource {
            url: url.into(),
            reference: reference.map(Into::into),
            commit: commit.map(Into::into),
        })
    }

    #[test]
    fn remote_spellings() {
        let base = Path::new("/nowhere");
        let sha = "3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c";
        let table: &[(&str, Spec)] = &[
            (
                "acme/tools",
                git("https://github.com/acme/tools.git", None, None),
            ),
            (
                "acme/tools@v1.2.0",
                git("https://github.com/acme/tools.git", Some("v1.2.0"), None),
            ),
            (
                "github:acme/tools@main",
                git("https://github.com/acme/tools.git", Some("main"), None),
            ),
            (
                &format!("acme/tools@{sha}"),
                git("https://github.com/acme/tools.git", None, Some(sha)),
            ),
            (
                "https://github.com/acme/tools",
                git("https://github.com/acme/tools.git", None, None),
            ),
            (
                "git+https://git.example.com/wiki.git#v2.0.1",
                git("https://git.example.com/wiki.git", Some("v2.0.1"), None),
            ),
            (
                "https://git.example.com/team/wiki.git#feature/x",
                git(
                    "https://git.example.com/team/wiki.git",
                    Some("feature/x"),
                    None,
                ),
            ),
            (
                "git@github.com:acme/tools.git",
                git("git@github.com:acme/tools.git", None, None),
            ),
            (
                "ssh://git@example.com/acme/tools.git#v1",
                git("ssh://git@example.com/acme/tools.git", Some("v1"), None),
            ),
            (
                "https://example.com/acme.tools-1.0.0.spellbar",
                Spec::Bundle("https://example.com/acme.tools-1.0.0.spellbar".into()),
            ),
        ];
        for (text, expected) in table {
            assert_eq!(&Spec::parse(text, base).expect(text), expected, "{text}");
        }
    }

    #[test]
    fn refused_spellings() {
        let base = Path::new("/nowhere");
        for text in [
            "",
            "http://example.com/a.git",
            "http://example.com/a.spellbar",
            "github:acme",
            "github:../x",
            "./missing-folder",
            "file://relative/path",
        ] {
            assert!(Spec::parse(text, base).is_err(), "{text}");
        }
    }

    #[test]
    fn local_spellings() {
        let dir = tempfile::tempdir().expect("tempdir");
        let plugin = dir.path().join("plugin");
        std::fs::create_dir_all(&plugin).expect("mkdir");
        std::fs::write(plugin.join("spellbar.json"), "{}").expect("write");
        let bundle = dir.path().join("acme.x-1.0.0.spellbar");
        std::fs::write(&bundle, b"zip").expect("write");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join(".git")).expect("mkdir");

        assert_eq!(
            Spec::parse("./plugin", dir.path()).expect("folder"),
            Spec::Folder(plugin.clone())
        );
        assert_eq!(
            Spec::parse(&format!("file://{}", plugin.display()), dir.path()).expect("file url"),
            Spec::Folder(plugin.clone())
        );
        assert_eq!(
            Spec::parse("acme.x-1.0.0.spellbar", dir.path()).expect("bundle"),
            Spec::Bundle(bundle.to_string_lossy().into_owned())
        );
        assert_eq!(
            Spec::parse("./repo#v1", dir.path()).expect("repo"),
            git(&repo.to_string_lossy(), Some("v1"), None)
        );
        assert_eq!(
            Spec::parse("./repo", dir.path()).expect("repo"),
            git(&repo.to_string_lossy(), None, None)
        );
        assert!(Spec::parse("./plugin#v1", dir.path()).is_err());
    }

    #[test]
    fn catalogue_sources() {
        let entries: Vec<PluginSource> = serde_json::from_str(
            r#"[
                "./plugins/issues",
                { "type": "github", "repo": "acme/timer", "ref": "v1.4.0", "commit": "3f9c" },
                { "type": "git", "url": "https://git.example.com/wiki.git", "ref": "v2.0.1" },
                { "type": "bundle", "url": "https://example.com/r.spellbar", "sha256": "00" }
            ]"#,
        )
        .expect("parse");
        assert_eq!(entries[0], PluginSource::Path("./plugins/issues".into()));
        assert!(matches!(
            &entries[1],
            PluginSource::Pinned(PinnedSource::Github { repo, .. }) if repo == "acme/timer"
        ));
        assert!(serde_json::from_str::<PluginSource>(r#"{ "type": "svn", "url": "x" }"#).is_err());
    }

    #[test]
    fn repository_paths() {
        assert_eq!(
            repository_path("./plugins/issues/").as_deref(),
            Ok("plugins/issues")
        );
        assert_eq!(repository_path(".").as_deref(), Ok(""));
        assert!(repository_path("../x").is_err());
        assert!(repository_path("/abs").is_err());
        assert!(repository_path("a//b").is_err());
        assert!(repository_path("C:\\x").is_err());
    }
}
