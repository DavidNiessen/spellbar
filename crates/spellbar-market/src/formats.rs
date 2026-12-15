//! The two marketplace files (extensions spec, section 7.1 and 7.4):
//!
//! - [`MarketplaceManifest`]: `spellbar-marketplace.json` at the root of a marketplace's
//!   repository or folder, written by its owner. JSON Schema:
//!   `schemas/marketplace.v1.json`.
//! - [`Catalogue`]: `index.json`, what a marketplace publishes once its packages are built:
//!   every plugin's metadata, its package's URL and SHA-256 and the signed build
//!   attestation, and a list of revoked versions. The official marketplace publishes it on
//!   GitHub Pages, signed as `index.json.minisig`; the app writes the same format for the git
//!   marketplaces it reads, so the store has one shape to show. JSON Schema:
//!   `schemas/catalogue.v1.json`.

use std::collections::{BTreeMap, BTreeSet};

use semver::{Version, VersionReq};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use spellbar_plugin::manifest::{Category, CommandMode, Platform};
use spellbar_plugin::{Capabilities, ManifestError, ManifestErrors, PluginId};

use crate::source::{PinnedSource, PluginSource, github_url, is_commit_id, repository_path};

/// Version of the marketplace manifest and catalogue formats.
pub const FORMAT_VERSION: u32 = 1;

/// Names no added marketplace may take: the official marketplace's and words that would
/// pass for it.
pub const RESERVED_NAMES: &[&str] = &["spellbar", "official", "local", "direct"];

/// `spellbar-marketplace.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MarketplaceManifest {
    /// The JSON Schema, for editors.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Lowercase words joined by hyphens, unique among the user's marketplaces; plugins are
    /// shown as `plugin@name`.
    pub name: String,
    /// The name shown in the store.
    pub title: String,
    /// One or two sentences.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Who runs it.
    pub owner: Owner,
    /// A web page about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// The plugins it lists.
    #[serde(default)]
    pub plugins: Vec<ManifestEntry>,
    /// The themes it lists (EXT-10).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<ThemeEntry>,
    /// Versions it took back: copies installed from it are turned off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked: Vec<Revocation>,
}

/// The owner of a marketplace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Owner {
    /// A person's or organisation's name.
    pub name: String,
    /// Their web page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// How to reach them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

/// One plugin of a marketplace manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestEntry {
    /// The plugin's ID; its `spellbar.json` must have the same.
    pub id: PluginId,
    /// Where the plugin is.
    pub source: PluginSource,
    /// Store categories, in addition to those of the plugin's manifest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<Category>,
    /// Shown first in the store.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub featured: bool,
    /// Who maintains it besides the marketplace's owner (user names on the marketplace's
    /// git host). For the people running the marketplace; the app does not use it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub maintainers: Vec<String>,
    /// A maintainer's recorded sign-off for broad capabilities ([`SIGN_OFF_CAPABILITIES`]):
    /// the capability, then why the plugin needs it. For the people running the marketplace
    /// (its checks stop asking for a sign-off it already has); the app does not use it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sign_offs: BTreeMap<String, String>,
}

/// The capabilities whose broad grants need a maintainer's sign-off, and so may carry one in
/// a marketplace entry's `signOffs`: any host, broad file access, running programs and the
/// clipboard history.
pub const SIGN_OFF_CAPABILITIES: &[&str] = &[
    "network",
    "fs.read",
    "fs.write",
    "shell",
    "clipboard.history",
];

/// One theme of a marketplace manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeEntry {
    /// The theme's ID.
    pub id: PluginId,
    /// Where it is.
    pub source: PluginSource,
    /// Who maintains it besides the marketplace's owner, as for plugins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub maintainers: Vec<String>,
}

/// `index.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Catalogue {
    /// The JSON Schema, for editors.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// [`FORMAT_VERSION`].
    pub format: u32,
    /// The marketplace.
    pub marketplace: CatalogueMarketplace,
    /// When it was generated, RFC 3339.
    pub generated: String,
    /// Every plugin.
    #[serde(default)]
    pub plugins: Vec<CatalogueEntry>,
    /// Every theme (EXT-10).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<CatalogueTheme>,
    /// Versions the marketplace took back: installed copies are turned off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked: Vec<Revocation>,
}

/// The marketplace a catalogue describes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogueMarketplace {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// What it is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Who runs it.
    pub owner: Owner,
    /// A web page about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// The git repository it is built from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    /// The commit of that repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

/// One plugin of a catalogue: what the store shows and where its package is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogueEntry {
    /// The plugin's ID.
    pub id: PluginId,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: Version,
    /// What it does.
    #[serde(default)]
    pub description: String,
    /// Its author.
    #[serde(default)]
    pub author: String,
    /// Its licence (SPDX).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Store categories.
    #[serde(default)]
    pub categories: Vec<Category>,
    /// Where it runs; every platform when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<Platform>,
    /// The plugin API range it needs.
    pub engine: VersionReq,
    /// What it asks for.
    #[serde(default)]
    pub capabilities: Capabilities,
    /// Its commands.
    #[serde(default)]
    pub commands: Vec<CatalogueCommand>,
    /// Its widgets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub widgets: Vec<CatalogueWidget>,
    /// Its icon: a URL, or a path relative to the catalogue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Its README (Markdown): a URL, or a path relative to the catalogue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readme: Option<String>,
    /// Store screenshots: URLs, or paths relative to the catalogue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<String>,
    /// Where it was built from.
    pub source: EntrySource,
    /// The built package; without one, the app installs from `source`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<PackageRef>,
    /// Shown first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub featured: bool,
    /// When this version was published, RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
}

/// One theme of a catalogue: what the store shows and where its `theme.json` is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogueTheme {
    /// The theme's ID.
    pub id: PluginId,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: Version,
    /// What it looks like.
    #[serde(default)]
    pub description: String,
    /// Its author.
    #[serde(default)]
    pub author: String,
    /// Its licence (SPDX).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Meant for people who need more contrast.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub high_contrast: bool,
    /// `light`, `dark` or both.
    pub appearances: Vec<String>,
    /// Panel, text, accent and selection colors per appearance, for the store's cards.
    #[serde(default)]
    pub swatches: Vec<Vec<String>>,
    /// The theme file: a URL or a path relative to the catalogue, with its SHA-256.
    pub file: PackageRef,
    /// Its README (Markdown): a URL, or a path relative to the catalogue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readme: Option<String>,
    /// Store screenshots: URLs, or paths relative to the catalogue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<String>,
    /// Where it was read from.
    pub source: EntrySource,
    /// When this version was published, RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
}

/// A command, for the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogueCommand {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// How it runs.
    pub mode: CommandMode,
    /// What it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A widget, for the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogueWidget {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
}

/// Where a catalogue entry was built from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum EntrySource {
    /// A folder of the marketplace's repository, at the catalogue's commit.
    Path {
        /// The folder.
        path: String,
        /// The commit it was read at.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
    },
    /// Another git repository, pinned.
    Git {
        /// The repository.
        url: String,
        /// Its tag or branch.
        #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        /// The commit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
        /// The plugin's folder in it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    /// A package someone else built.
    Bundle {
        /// Its URL.
        url: String,
    },
}

/// A built package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageRef {
    /// Where to download it: a URL, or a path relative to the catalogue.
    pub url: String,
    /// Its SHA-256 in lowercase hexadecimal.
    pub sha256: String,
    /// Its size in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// Its build attestation, a minisign signature: a URL, or a path relative to the
    /// catalogue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attestation: Option<String>,
}

/// Versions of a plugin the marketplace took back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Revocation {
    /// The plugin.
    pub id: PluginId,
    /// The versions: a semver range (`*` for every version).
    pub versions: VersionReq,
    /// Why, for the user.
    pub reason: String,
}

impl Revocation {
    /// Whether this revocation covers `version` of `id`.
    pub fn covers(&self, id: &PluginId, version: &str) -> bool {
        &self.id == id
            && Version::parse(version).is_ok_and(|version| self.versions.matches(&version))
    }
}

fn problem(path: impl Into<String>, message: impl Into<String>) -> ManifestError {
    ManifestError {
        path: path.into(),
        message: message.into(),
    }
}

/// Reads JSON, naming the place of the first shape problem.
fn parse_json<T: DeserializeOwned>(text: &str) -> Result<T, ManifestErrors> {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let value: T = serde_path_to_error::deserialize(&mut deserializer).map_err(|error| {
        let path = error.path().to_string();
        let inner = error.into_inner();
        let message = if inner.is_syntax() || inner.is_eof() {
            format!("not valid JSON: {inner}")
        } else {
            strip_position(&inner.to_string())
        };
        ManifestErrors(vec![problem(
            if path == "." { String::new() } else { path },
            message,
        )])
    })?;
    deserializer
        .end()
        .map_err(|error| ManifestErrors(vec![problem("", format!("not valid JSON: {error}"))]))?;
    Ok(value)
}

/// `serde_json` appends ` at line 3 column 7`; the path already says where.
fn strip_position(message: &str) -> String {
    match message.rfind(" at line ") {
        Some(index) => message[..index].to_owned(),
        None => message.to_owned(),
    }
}

/// A marketplace name: lowercase words of letters and digits joined by hyphens, 2 to 40
/// characters.
pub fn valid_name(name: &str) -> bool {
    (2..=40).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn check_url(path: &str, url: &str, errors: &mut Vec<ManifestError>) {
    if !url.starts_with("https://") {
        errors.push(problem(path, format!("\"{url}\" must be an https:// URL")));
    }
}

/// A URL, or a path relative to the file that names it.
fn check_location(path: &str, location: &str, errors: &mut Vec<ManifestError>) {
    if location.contains("://") {
        check_url(path, location, errors);
    } else if let Err(message) = repository_path(location) {
        errors.push(problem(path, message));
    } else if location.trim_start_matches("./").is_empty() {
        errors.push(problem(path, "must name a file"));
    }
}

fn check_commit(path: &str, commit: Option<&String>, errors: &mut Vec<ManifestError>) {
    if let Some(commit) = commit
        && !is_commit_id(commit)
    {
        errors.push(problem(
            path,
            format!("\"{commit}\" is not a full commit ID (40 hexadecimal digits)"),
        ));
    }
}

impl MarketplaceManifest {
    /// Reads and checks `spellbar-marketplace.json`.
    pub fn parse(text: &str) -> Result<Self, ManifestErrors> {
        let manifest: Self = parse_json(text)?;
        let errors = manifest.validate();
        if errors.is_empty() {
            Ok(manifest)
        } else {
            Err(ManifestErrors(errors))
        }
    }

    /// The rules the shape cannot express.
    pub fn validate(&self) -> Vec<ManifestError> {
        let mut errors = Vec::new();
        if !valid_name(&self.name) {
            errors.push(problem(
                "name",
                format!(
                    "\"{}\" must be 2 to 40 lowercase letters, digits and single hyphens",
                    self.name
                ),
            ));
        }
        if self.title.trim().is_empty() {
            errors.push(problem("title", "must not be empty"));
        }
        if self.owner.name.trim().is_empty() {
            errors.push(problem("owner.name", "must not be empty"));
        }
        if let Some(url) = &self.owner.url {
            check_url("owner.url", url, &mut errors);
        }
        if let Some(url) = &self.homepage {
            check_url("homepage", url, &mut errors);
        }
        let mut seen = BTreeSet::new();
        for (index, entry) in self.plugins.iter().enumerate() {
            let at = format!("plugins[{index}]");
            if !seen.insert(entry.id.clone()) {
                errors.push(problem(
                    format!("{at}.id"),
                    format!("{} is listed twice", entry.id),
                ));
            }
            check_source(&format!("{at}.source"), &entry.source, true, &mut errors);
            check_maintainers(&at, &entry.maintainers, &mut errors);
            for (capability, reason) in &entry.sign_offs {
                let path = format!("{at}.signOffs.{capability}");
                if !SIGN_OFF_CAPABILITIES.contains(&capability.as_str()) {
                    errors.push(problem(
                        path,
                        format!("only {} take a sign-off", SIGN_OFF_CAPABILITIES.join(", ")),
                    ));
                } else if reason.trim().is_empty() {
                    errors.push(problem(path, "must say why the plugin needs it"));
                }
            }
        }
        let mut seen = BTreeSet::new();
        for (index, entry) in self.themes.iter().enumerate() {
            let at = format!("themes[{index}]");
            if !seen.insert(entry.id.clone()) {
                errors.push(problem(
                    format!("{at}.id"),
                    format!("{} is listed twice", entry.id),
                ));
            }
            check_source(&format!("{at}.source"), &entry.source, false, &mut errors);
            check_maintainers(&at, &entry.maintainers, &mut errors);
        }
        errors
    }
}

/// A user name as git hosts allow them: letters, digits and single inner hyphens, at most
/// 39 characters.
fn valid_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 39
        && !login.starts_with('-')
        && !login.ends_with('-')
        && !login.contains("--")
        && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn check_maintainers(at: &str, maintainers: &[String], errors: &mut Vec<ManifestError>) {
    let mut seen = BTreeSet::new();
    for (index, login) in maintainers.iter().enumerate() {
        let path = format!("{at}.maintainers[{index}]");
        if !valid_login(login) {
            errors.push(problem(
                path,
                format!("\"{login}\" is not a user name (letters, digits and hyphens, without @)"),
            ));
        } else if !seen.insert(login.as_str()) {
            errors.push(problem(path, format!("{login} is listed twice")));
        }
    }
}

/// Checks a manifest entry's source. External git sources of a plugin must name a commit
/// when `pinned` (the official marketplace's rule is stricter: a tag and a commit).
fn check_source(at: &str, source: &PluginSource, pinned: bool, errors: &mut Vec<ManifestError>) {
    match source {
        PluginSource::Path(path) => {
            if let Err(message) = repository_path(path) {
                errors.push(problem(at, message));
            }
        }
        PluginSource::Pinned(PinnedSource::Github {
            repo, commit, path, ..
        }) => {
            if let Err(error) = github_url(repo) {
                errors.push(problem(format!("{at}.repo"), error.0));
            }
            check_commit(&format!("{at}.commit"), commit.as_ref(), errors);
            if pinned && commit.is_none() {
                errors.push(problem(
                    format!("{at}.commit"),
                    "a plugin in another repository must be pinned to a commit",
                ));
            }
            if let Some(path) = path
                && let Err(message) = repository_path(path)
            {
                errors.push(problem(format!("{at}.path"), message));
            }
        }
        PluginSource::Pinned(PinnedSource::Git {
            url, commit, path, ..
        }) => {
            if !(url.starts_with("https://") || url.starts_with("ssh://")) {
                errors.push(problem(
                    format!("{at}.url"),
                    format!("\"{url}\" must be an https:// or ssh:// git URL"),
                ));
            }
            check_commit(&format!("{at}.commit"), commit.as_ref(), errors);
            if pinned && commit.is_none() {
                errors.push(problem(
                    format!("{at}.commit"),
                    "a plugin in another repository must be pinned to a commit",
                ));
            }
            if let Some(path) = path
                && let Err(message) = repository_path(path)
            {
                errors.push(problem(format!("{at}.path"), message));
            }
        }
        PluginSource::Pinned(PinnedSource::Bundle { url, sha256 }) => {
            check_location(&format!("{at}.url"), url, errors);
            if !is_sha256(sha256) {
                errors.push(problem(
                    format!("{at}.sha256"),
                    "must be 64 lowercase hexadecimal digits",
                ));
            }
        }
    }
}

impl Catalogue {
    /// Reads and checks `index.json`.
    pub fn parse(text: &str) -> Result<Self, ManifestErrors> {
        let catalogue: Self = parse_json(text)?;
        let errors = catalogue.validate();
        if errors.is_empty() {
            Ok(catalogue)
        } else {
            Err(ManifestErrors(errors))
        }
    }

    /// The rules the shape cannot express.
    pub fn validate(&self) -> Vec<ManifestError> {
        let mut errors = Vec::new();
        if self.format != FORMAT_VERSION {
            errors.push(problem(
                "format",
                format!(
                    "format {} is not known (expected {FORMAT_VERSION})",
                    self.format
                ),
            ));
        }
        if !valid_name(&self.marketplace.name) {
            errors.push(problem(
                "marketplace.name",
                format!("\"{}\" is not a valid name", self.marketplace.name),
            ));
        }
        check_commit(
            "marketplace.commit",
            self.marketplace.commit.as_ref(),
            &mut errors,
        );
        let mut seen = BTreeSet::new();
        for (index, entry) in self.plugins.iter().enumerate() {
            let at = format!("plugins[{index}]");
            if !seen.insert(entry.id.clone()) {
                errors.push(problem(
                    format!("{at}.id"),
                    format!("{} is listed twice", entry.id),
                ));
            }
            if entry.name.trim().is_empty() {
                errors.push(problem(format!("{at}.name"), "must not be empty"));
            }
            for (field, location) in [("icon", &entry.icon), ("readme", &entry.readme)] {
                if let Some(location) = location {
                    check_location(&format!("{at}.{field}"), location, &mut errors);
                }
            }
            for (shot, location) in entry.screenshots.iter().enumerate() {
                check_location(&format!("{at}.screenshots[{shot}]"), location, &mut errors);
            }
            match &entry.source {
                EntrySource::Path { path, commit } => {
                    if let Err(message) = repository_path(path) {
                        errors.push(problem(format!("{at}.source.path"), message));
                    }
                    check_commit(&format!("{at}.source.commit"), commit.as_ref(), &mut errors);
                }
                EntrySource::Git { commit, path, .. } => {
                    check_commit(&format!("{at}.source.commit"), commit.as_ref(), &mut errors);
                    if let Some(path) = path
                        && let Err(message) = repository_path(path)
                    {
                        errors.push(problem(format!("{at}.source.path"), message));
                    }
                }
                EntrySource::Bundle { url } => {
                    check_location(&format!("{at}.source.url"), url, &mut errors);
                }
            }
            if let Some(package) = &entry.package {
                check_location(&format!("{at}.package.url"), &package.url, &mut errors);
                if !is_sha256(&package.sha256) {
                    errors.push(problem(
                        format!("{at}.package.sha256"),
                        "must be 64 lowercase hexadecimal digits",
                    ));
                }
                if let Some(attestation) = &package.attestation {
                    check_location(
                        &format!("{at}.package.attestation"),
                        attestation,
                        &mut errors,
                    );
                }
            }
        }
        errors
    }

    /// The text, as the app writes it.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self)
            .unwrap_or_else(|error| unreachable!("a catalogue always serialises: {error}"))
    }

    /// The revocation that covers `version` of `id`, if any.
    pub fn revocation(&self, id: &PluginId, version: &str) -> Option<&Revocation> {
        self.revoked
            .iter()
            .find(|revocation| revocation.covers(id, version))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c";
    const HASH: &str = "8f434346648f6b96df89dda901c5176b10a6d83961dd3c1ac88b59b2dc327aa4";

    fn manifest(plugins: &str) -> String {
        format!(
            r#"{{
                "name": "acme-tools",
                "title": "Acme Tools",
                "owner": {{ "name": "Acme", "url": "https://example.com" }},
                "plugins": {plugins}
            }}"#
        )
    }

    #[test]
    fn reads_the_spec_example() {
        let text = format!(
            r#"{{
            "$schema": "https://davidniessen.github.io/spellbar/schemas/marketplace.v1.json",
            "name": "acme-tools",
            "title": "Acme Tools",
            "owner": {{ "name": "Acme", "url": "https://example.com" }},
            "description": "Plugins for Acme's internal services.",
            "plugins": [
                {{ "id": "acme.issues", "source": "./plugins/issues", "featured": true }},
                {{ "id": "acme.timer", "source": {{ "type": "github", "repo": "acme/timer", "ref": "v1.4.0", "commit": "{SHA}" }} }},
                {{ "id": "acme.wiki", "source": {{ "type": "git", "url": "https://git.example.com/wiki.git", "ref": "v2.0.1", "commit": "{SHA}" }}, "categories": ["documentation"] }},
                {{ "id": "acme.reports", "source": {{ "type": "bundle", "url": "https://example.com/acme.reports-1.0.0.spellbar", "sha256": "{HASH}" }} }}
            ],
            "themes": [ {{ "id": "acme.midnight", "source": "./themes/midnight" }} ]
        }}"#
        );
        let manifest = MarketplaceManifest::parse(&text).expect("valid");
        assert_eq!(manifest.plugins.len(), 4);
        assert!(manifest.plugins[0].featured);
        assert_eq!(manifest.plugins[2].categories, [Category::Documentation]);
    }

    /// Each case: the plugins array, and the problem it must report (path: message part).
    #[test]
    fn manifest_problems() {
        let cases: &[(&str, &str, &str)] = &[
            (
                r#"[{ "id": "acme.a", "source": "../outside" }]"#,
                "plugins[0].source",
                "must not contain",
            ),
            (
                r#"[{ "id": "acme.a", "source": "./a" }, { "id": "acme.a", "source": "./b" }]"#,
                "plugins[1].id",
                "listed twice",
            ),
            (
                r#"[{ "id": "acme.a", "source": { "type": "github", "repo": "acme/a", "ref": "v1" } }]"#,
                "plugins[0].source.commit",
                "pinned to a commit",
            ),
            (
                r#"[{ "id": "acme.a", "source": { "type": "github", "repo": "acme", "commit": "3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c" } }]"#,
                "plugins[0].source.repo",
                "not a GitHub repository",
            ),
            (
                r#"[{ "id": "acme.a", "source": { "type": "git", "url": "http://x/a.git", "commit": "3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c" } }]"#,
                "plugins[0].source.url",
                "https:// or ssh://",
            ),
            (
                r#"[{ "id": "acme.a", "source": { "type": "git", "url": "https://x/a.git", "commit": "abc" } }]"#,
                "plugins[0].source.commit",
                "full commit ID",
            ),
            (
                r#"[{ "id": "acme.a", "source": { "type": "bundle", "url": "https://x/a.spellbar", "sha256": "XYZ" } }]"#,
                "plugins[0].source.sha256",
                "64 lowercase",
            ),
        ];
        for (plugins, path, message) in cases {
            let errors = MarketplaceManifest::parse(&manifest(plugins)).expect_err(plugins);
            assert!(
                errors
                    .0
                    .iter()
                    .any(|error| error.path == *path && error.message.contains(message)),
                "{plugins}: {errors}"
            );
        }
    }

    #[test]
    fn shape_problems_name_their_place() {
        let errors = MarketplaceManifest::parse(&manifest(
            r#"[{ "id": "acme.a", "source": "./a", "colour": "red" }]"#,
        ))
        .expect_err("unknown key");
        assert_eq!(errors.0[0].path, "plugins[0].colour");
        assert!(
            errors.0[0].message.contains("unknown field `colour`"),
            "{errors}"
        );
        let errors =
            MarketplaceManifest::parse(&manifest(r#"[{ "id": "Acme A", "source": "./a" }]"#))
                .expect_err("bad id");
        assert_eq!(errors.0[0].path, "plugins[0].id");
        let errors = MarketplaceManifest::parse(
            r#"{ "name": "Spell Bar", "title": "", "owner": { "name": "x" } }"#,
        )
        .expect_err("bad name");
        let paths: Vec<&str> = errors.0.iter().map(|error| error.path.as_str()).collect();
        assert_eq!(paths, ["name", "title"]);
    }

    fn catalogue() -> String {
        format!(
            r#"{{
            "format": 1,
            "marketplace": {{ "name": "spellbar", "title": "Spellbar", "owner": {{ "name": "Spellbar" }},
                              "repository": "https://github.com/DavidNiessen/spellbar", "commit": "{SHA}" }},
            "generated": "2026-12-12T10:00:00Z",
            "plugins": [{{
                "id": "spellbar.timer",
                "name": "Timer",
                "version": "1.0.0",
                "description": "Timers.",
                "author": "Spellbar",
                "license": "MIT",
                "categories": ["productivity"],
                "engine": "^1.0.0",
                "capabilities": {{ "notifications": true }},
                "commands": [{{ "name": "start-timer", "title": "Start Timer", "mode": "view" }}],
                "icon": "assets/spellbar.timer/icon.png",
                "readme": "assets/spellbar.timer/README.md",
                "screenshots": ["assets/spellbar.timer/1.png"],
                "source": {{ "type": "path", "path": "extensions/spellbar.timer", "commit": "{SHA}" }},
                "package": {{ "url": "packages/spellbar.timer-1.0.0.spellbar", "sha256": "{HASH}", "size": 1234,
                              "attestation": "packages/spellbar.timer-1.0.0.spellbar.minisig" }}
            }}],
            "revoked": [{{ "id": "spellbar.timer", "versions": "<1.0.0", "reason": "Sent clipboard contents away." }}]
        }}"#
        )
    }

    #[test]
    fn reads_a_catalogue() {
        let catalogue = Catalogue::parse(&catalogue()).expect("valid");
        let entry = &catalogue.plugins[0];
        assert_eq!(entry.version, Version::new(1, 0, 0));
        assert!(entry.capabilities.notifications);
        let id = PluginId::parse("spellbar.timer").expect("id");
        assert!(catalogue.revocation(&id, "0.9.0").is_some());
        assert!(catalogue.revocation(&id, "1.0.0").is_none());
        assert!(catalogue.revocation(&id, "not a version").is_none());
        // What the app writes reads back the same.
        assert_eq!(
            Catalogue::parse(&catalogue.to_json()).expect("again"),
            catalogue
        );
    }

    #[test]
    fn catalogue_problems() {
        let cases: &[(&str, &str, &str)] = &[
            (r#""format": 1"#, r#""format": 2"#, "format"),
            (HASH, "abc", "plugins[0].package.sha256"),
            (
                "packages/spellbar.timer-1.0.0.spellbar\"",
                "http://example.com/x.spellbar\"",
                "plugins[0].package.url",
            ),
            (
                "assets/spellbar.timer/icon.png",
                "../icon.png",
                "plugins[0].icon",
            ),
        ];
        for (from, to, path) in cases {
            let text = catalogue().replacen(from, to, 1);
            let errors = Catalogue::parse(&text).expect_err(path);
            assert!(
                errors.0.iter().any(|error| error.path == *path),
                "{path}: {errors}"
            );
        }
    }

    #[test]
    fn names() {
        for name in ["acme-tools", "a1", "spellbar"] {
            assert!(valid_name(name), "{name}");
        }
        for name in [
            "a",
            "Acme",
            "acme--tools",
            "-acme",
            "acme_tools",
            &"a".repeat(41),
        ] {
            assert!(!valid_name(name), "{name}");
        }
    }
}
