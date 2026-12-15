//! The store (extensions spec, section 7): marketplaces, what they list, and installing,
//! updating and uninstalling plugins.
//!
//! **Marketplaces.** The official one reads its signed catalogue (`index.json` and
//! `index.json.minisig`) from a URL; added ones are git repositories or folders with a
//! `spellbar-marketplace.json`, which the app turns into a catalogue of the same format when
//! it refreshes them: it reads each plugin's `spellbar.json` (from the marketplace's own
//! repository, from the pinned repository the entry names, or from the package a `bundle`
//! entry names) and copies icons, READMEs and screenshots into the cache. The store then
//! works from the cache, without the network, until the next refresh.
//!
//! **Installing** is two steps, so the user sees what they agree to: [`Market::prepare`]
//! fetches and checks the package into a staging folder and returns an [`InstallPlan`]
//! (source and trust, commit or checksum, every capability, and what is new since the
//! installed version); [`Market::commit`] moves it into the plugins folder and records it in
//! `plugins.lock` with the approved capabilities. [`Market::cancel`] drops a plan.
//!
//! The network is used only for what the user added (and the official marketplace once the
//! user opened the store), through [`Fetcher`] for files and [`GitClient`] for repositories.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};
use spellbar_broker::{
    Broker, Grant, GrantSource, Install, LockedMarketplace, LockedSource, Resolved,
};
use spellbar_plugin::manifest::Category;
use spellbar_plugin::{Capabilities, CapabilityInfo, MANIFEST_FILE, Manifest, Package, PluginId};

use crate::formats::{
    Catalogue, CatalogueCommand, CatalogueEntry, CatalogueMarketplace, CatalogueWidget,
    EntrySource, FORMAT_VERSION, MarketplaceManifest, PackageRef, RESERVED_NAMES,
};
use crate::git::{GitClient, Snapshot};
use crate::package::{self, sha256_hex, tree_sha256};
use crate::signature::{self, TrustedKeys};
use crate::source::{
    GitSource, PinnedSource, PluginSource, Spec, display_url, github_url, local_path,
    repository_path,
};
use crate::{CATALOGUE_FILE, MARKETPLACE_FILE, OFFICIAL, OFFICIAL_COPY};

/// The largest catalogue or marketplace manifest read.
const MAX_INDEX_BYTES: u64 = 16 * 1024 * 1024;
/// The largest README shown.
const MAX_README_BYTES: u64 = 512 * 1024;
/// The largest icon or screenshot copied.
const MAX_IMAGE_BYTES: u64 = 4 * 1024 * 1024;
/// The most screenshots shown per plugin.
const MAX_SCREENSHOTS: usize = 8;
/// Where the official catalogue is published.
pub const OFFICIAL_INDEX_URL: &str =
    "https://davidniessen.github.io/spellbar/extensions/index.json";

/// Fetches files over HTTPS (or from this computer), through the system's proxy.
pub trait Fetcher: Send + Sync {
    /// The bytes at `url` (`https://…`, `file://…` or an absolute path), at most `max`.
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String>;
}

/// Reads local files only; remote URLs fail. For tests and offline use.
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalFetcher;

impl Fetcher for LocalFetcher {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String> {
        read_local(url, max).unwrap_or_else(|| Err(format!("{url}: not available offline")))
    }
}

fn read_local(url: &str, max: u64) -> Option<Result<Vec<u8>, String>> {
    let path = local_path(url)?;
    Some((|| {
        let size = fs::metadata(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?
            .len();
        if size > max {
            return Err(format!("{}: larger than {max} bytes", path.display()));
        }
        fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))
    })())
}

/// HTTPS with `ureq`, which reads `HTTPS_PROXY`, `ALL_PROXY` and `NO_PROXY`.
#[derive(Debug)]
pub struct HttpFetcher {
    agent: ureq::Agent,
}

impl HttpFetcher {
    /// A fetcher with the app's TLS setup and a user agent naming the app.
    #[expect(
        deprecated,
        reason = "ring is the TLS provider the app ships; it lacks only post-quantum key exchange"
    )]
    pub fn new(user_agent: &str) -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_mins(5)))
            .user_agent(user_agent)
            .build()
            .new_agent();
        Self { agent }
    }
}

impl Fetcher for HttpFetcher {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String> {
        if let Some(local) = read_local(url, max) {
            return local;
        }
        if !url.starts_with("https://") {
            return Err(format!("{url}: only https:// URLs are fetched"));
        }
        let response = self
            .agent
            .get(url)
            .call()
            .map_err(|error| format!("{url}: {error}"))?;
        response
            .into_body()
            .with_config()
            .limit(max)
            .read_to_vec()
            .map_err(|error| format!("{url}: {error}"))
    }
}

/// How far a listing or install is to be trusted, for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Trust {
    /// The official marketplace: reviewed, built by its CI, signed.
    Official,
    /// An added marketplace: not reviewed by Spellbar.
    Marketplace {
        /// Its name.
        name: String,
        /// Its title.
        title: String,
    },
    /// Installed directly from a source.
    Direct,
}

/// Where the official catalogue comes from and which keys sign it.
#[derive(Debug, Clone)]
pub struct OfficialSource {
    /// `index.json`'s URL, or an absolute path for tests.
    pub index_url: String,
    /// The keys its signature is checked against.
    pub keys: TrustedKeys,
}

impl Default for OfficialSource {
    fn default() -> Self {
        Self {
            index_url: OFFICIAL_INDEX_URL.to_owned(),
            keys: TrustedKeys::official(),
        }
    }
}

/// Where the store keeps things.
#[derive(Debug, Clone)]
pub struct MarketPaths {
    /// Installed plugins, one folder per plugin ID.
    pub plugins: PathBuf,
    /// Installed themes, one folder per theme ID with its `theme.json`.
    pub themes: PathBuf,
    /// Catalogues, clones, packages and assets.
    pub cache: PathBuf,
}

/// Why something in the store failed, for the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct MarketError(pub String);

impl From<io::Error> for MarketError {
    fn from(error: io::Error) -> Self {
        Self(error.to_string())
    }
}

impl From<crate::git::GitError> for MarketError {
    fn from(error: crate::git::GitError) -> Self {
        Self(error.0)
    }
}

impl From<package::PackageFileError> for MarketError {
    fn from(error: package::PackageFileError) -> Self {
        Self(error.to_string())
    }
}

fn fail<T>(message: impl Into<String>) -> Result<T, MarketError> {
    Err(MarketError(message.into()))
}

/// A marketplace, for the store's tabs and its settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketplaceInfo {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// What it is.
    pub description: String,
    /// Who runs it.
    pub owner: String,
    /// Where it comes from, for people.
    pub source: String,
    /// Whether it is the official one.
    pub official: bool,
    /// How many plugins it lists.
    pub plugins: usize,
    /// The commit its catalogue was read at.
    pub commit: Option<String>,
    /// When it was last refreshed, in milliseconds since the Unix epoch.
    pub fetched_at: Option<u64>,
    /// Why its last refresh failed, or why some of its entries were left out.
    pub problems: Vec<String>,
}

/// A plugin in the store.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    /// The marketplace it is listed in.
    pub marketplace: String,
    /// That marketplace's title.
    pub marketplace_title: String,
    /// What the catalogue says.
    pub entry: CatalogueEntry,
    /// The icon on this computer, when there is one.
    pub icon: Option<PathBuf>,
    /// The installed version, if installed (from any source).
    pub installed: Option<String>,
    /// Whether the installed copy came from this listing's marketplace.
    pub installed_here: bool,
    /// Whether this listing is newer than the installed copy from the same marketplace.
    pub update: bool,
    /// Why this version was revoked, if it was.
    pub revoked: Option<String>,
    /// Why it cannot be installed here (another platform, a newer plugin API).
    pub incompatible: Option<String>,
}

/// A plugin in the store with everything its page shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingDetail {
    /// The listing.
    pub listing: Listing,
    /// How far to trust it.
    pub trust: Trust,
    /// Its README as Markdown.
    pub readme: Option<String>,
    /// Screenshots on this computer.
    pub screenshots: Vec<PathBuf>,
    /// Its capabilities in words.
    pub capabilities: Vec<CapabilityInfo>,
    /// Where it comes from, for people.
    pub source: String,
}

/// An installed plugin, as `plugins.lock` records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledInfo {
    /// Its ID.
    pub id: PluginId,
    /// Its version.
    pub version: String,
    /// Its marketplace, or `None` for a direct install.
    pub marketplace: Option<String>,
    /// Where it came from, for people.
    pub source: String,
    /// The commit or checksum installed.
    pub pinned: String,
    /// Its folder.
    pub folder: PathBuf,
    /// A newer version its marketplace lists.
    pub update: Option<String>,
    /// Why its marketplace revoked this version.
    pub revoked: Option<String>,
    /// Whether its folder is missing (the lock came from another computer).
    pub missing: bool,
}

/// What an install or update will do, shown before the user agrees.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPlan {
    /// Pass to [`Market::commit`] or [`Market::cancel`].
    pub token: u64,
    /// The plugin.
    pub id: PluginId,
    /// Its name.
    pub name: String,
    /// The version to install.
    pub version: String,
    /// Its author.
    pub author: String,
    /// The installed version, for an update.
    pub installed_version: Option<String>,
    /// The marketplace, or `None` for a direct install.
    pub marketplace: Option<String>,
    /// How far to trust it.
    pub trust: Trust,
    /// Where it comes from, for people.
    pub source: String,
    /// The git commit, for git sources.
    pub commit: Option<String>,
    /// The package's SHA-256, for packages.
    pub sha256: Option<String>,
    /// Whether a build attestation was checked.
    pub attested: bool,
    /// Every capability it declares.
    pub capabilities: Vec<CapabilityInfo>,
    /// Capabilities that are new or wider than what was approved: the user must agree.
    pub added: Vec<CapabilityInfo>,
    /// Capability keys the new version no longer declares.
    pub removed: Vec<String>,
    /// The source of an installed copy from elsewhere that this replaces.
    pub replaces: Option<String>,
}

/// What [`Market::prepare`] keeps until the user decides.
#[derive(Debug)]
struct Pending {
    plan: InstallPlan,
    staging: PathBuf,
    declared: Capabilities,
    install: Install,
}

/// A marketplace's catalogue as the store has it.
#[derive(Debug, Clone)]
struct Loaded {
    catalogue: Catalogue,
    /// Locations in the catalogue are relative to this: the official catalogue's URL, or
    /// the path of a catalogue the app wrote in the cache.
    base: String,
    problems: Vec<String>,
    fetched_at: Option<u64>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// `location` (a URL or a relative path) against `base`, the catalogue's own URL or path.
fn resolve_location(base: &str, location: &str) -> String {
    if location.contains("://") || Path::new(location).is_absolute() {
        return location.to_owned();
    }
    let location = location.trim_start_matches("./");
    if base.contains("://") {
        match base.rfind('/') {
            Some(index) => format!("{}/{location}", &base[..index]),
            None => location.to_owned(),
        }
    } else {
        // Catalogues write locations with `/`; the path gets the system's separators.
        let folder = Path::new(base).parent().unwrap_or_else(|| Path::new(base));
        location
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .fold(folder.to_path_buf(), |path, part| path.join(part))
            .to_string_lossy()
            .into_owned()
    }
}

/// What a source string means to people.
fn describe_locked(source: &LockedSource) -> String {
    match source {
        LockedSource::Git {
            url,
            reference,
            path,
        } => {
            let mut text = display_url(url);
            if let Some(path) = path {
                let _ = write!(text, " ({path})");
            }
            if let Some(reference) = reference {
                let _ = write!(text, " at {reference}");
            }
            text
        }
        LockedSource::Bundle { url } => display_url(url),
        LockedSource::Path { path } => path.clone(),
    }
}

fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

/// The store. Cheap to share; every method may block on the disk or the network, so call
/// them off the UI thread.
#[derive(Debug)]
pub struct Market {
    paths: MarketPaths,
    official: OfficialSource,
    broker: Arc<Broker>,
    fetcher: Arc<dyn Fetcher>,
    git: GitClient,
    loaded: Mutex<BTreeMap<String, Loaded>>,
    pending: Mutex<HashMap<u64, Pending>>,
    next_token: AtomicU64,
    /// Why the official catalogue could not be fetched last time.
    official_problem: Mutex<Option<String>>,
}

impl std::fmt::Debug for dyn Fetcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Fetcher")
    }
}

impl Market {
    /// The store with its files in `paths`, recording installs through `broker`.
    /// Catalogues read before are loaded from the cache.
    pub fn new(
        paths: MarketPaths,
        official: OfficialSource,
        broker: Arc<Broker>,
        fetcher: Arc<dyn Fetcher>,
    ) -> Self {
        let git = GitClient::new(paths.cache.join("git"));
        let market = Self {
            paths,
            official,
            broker,
            fetcher,
            git,
            loaded: Mutex::default(),
            pending: Mutex::default(),
            next_token: AtomicU64::new(1),
            official_problem: Mutex::default(),
        };
        market.load_cached();
        market.clean_staging();
        market.clean_theme_staging();
        market
    }

    /// The folder of installed plugins, for the plugin loader.
    pub fn plugins_folder(&self) -> &Path {
        &self.paths.plugins
    }

    fn catalogue_folder(&self, name: &str) -> PathBuf {
        self.paths.cache.join("marketplaces").join(name)
    }

    /// Reads the catalogues of earlier refreshes.
    fn load_cached(&self) {
        let lock_file = self.broker.plugins_lock();
        let mut names: Vec<String> = lock_file.marketplaces.keys().cloned().collect();
        names.push(OFFICIAL.to_owned());
        let mut loaded = lock(&self.loaded);
        for name in names {
            let folder = self.catalogue_folder(&name);
            let Ok(text) = fs::read_to_string(folder.join(CATALOGUE_FILE)) else {
                continue;
            };
            let catalogue = if name == OFFICIAL {
                let signature = fs::read_to_string(folder.join("index.json.minisig"));
                match signature
                    .map_err(|error| error.to_string())
                    .and_then(|signature| self.check_official(text.as_bytes(), &signature))
                {
                    Ok(catalogue) => catalogue,
                    Err(error) => {
                        log::warn!("the cached official catalogue is not valid: {error}");
                        continue;
                    }
                }
            } else {
                match Catalogue::parse(&text) {
                    Ok(catalogue) => catalogue,
                    Err(error) => {
                        log::warn!("{}: {error}", folder.display());
                        continue;
                    }
                }
            };
            let problems = fs::read(folder.join("problems.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            let base = if name == OFFICIAL {
                self.official.index_url.clone()
            } else {
                folder.join(CATALOGUE_FILE).to_string_lossy().into_owned()
            };
            let fetched_at = lock_file
                .marketplaces
                .get(&name)
                .and_then(|record| record.fetched_at)
                .or_else(|| modified_ms(&folder.join(CATALOGUE_FILE)));
            loaded.insert(
                name,
                Loaded {
                    catalogue,
                    base,
                    problems,
                    fetched_at,
                },
            );
        }
    }

    /// Removes staging folders a crash left behind.
    fn clean_staging(&self) {
        let Ok(children) = fs::read_dir(&self.paths.plugins) else {
            return;
        };
        for child in children.filter_map(Result::ok) {
            let name = child.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(".staging-") || name.starts_with(".removed-") {
                let _ = fs::remove_dir_all(child.path());
            }
        }
    }

    // ----- Marketplaces -------------------------------------------------------------------

    /// The official marketplace, then the added ones by name.
    pub fn marketplaces(&self) -> Vec<MarketplaceInfo> {
        let lock_file = self.broker.plugins_lock();
        let loaded = lock(&self.loaded);
        let mut out = Vec::new();
        let official = loaded.get(OFFICIAL);
        out.push(MarketplaceInfo {
            name: OFFICIAL.to_owned(),
            title: official.map_or_else(
                || "Spellbar".to_owned(),
                |loaded| loaded.catalogue.marketplace.title.clone(),
            ),
            description: official.map_or_else(
                || "Plugins reviewed by Spellbar's maintainers and built from source.".to_owned(),
                |loaded| loaded.catalogue.marketplace.description.clone(),
            ),
            owner: "Spellbar".to_owned(),
            source: display_url(&self.official.index_url),
            official: true,
            plugins: official.map_or(0, |loaded| loaded.catalogue.plugins.len()),
            commit: official.and_then(|loaded| loaded.catalogue.marketplace.commit.clone()),
            fetched_at: official.and_then(|loaded| loaded.fetched_at),
            problems: lock(&self.official_problem)
                .iter()
                .cloned()
                .chain(
                    official
                        .map(|loaded| loaded.problems.clone())
                        .unwrap_or_default(),
                )
                .collect(),
        });
        for (name, record) in &lock_file.marketplaces {
            let entry = loaded.get(name);
            out.push(MarketplaceInfo {
                name: name.clone(),
                title: entry.map_or_else(
                    || name.clone(),
                    |loaded| loaded.catalogue.marketplace.title.clone(),
                ),
                description: entry
                    .map(|loaded| loaded.catalogue.marketplace.description.clone())
                    .unwrap_or_default(),
                owner: entry
                    .map(|loaded| loaded.catalogue.marketplace.owner.name.clone())
                    .unwrap_or_default(),
                source: display_url(&record.url),
                official: false,
                plugins: entry.map_or(0, |loaded| loaded.catalogue.plugins.len()),
                commit: record.commit.clone(),
                fetched_at: record.fetched_at,
                problems: entry
                    .map(|loaded| loaded.problems.clone())
                    .unwrap_or_default(),
            });
        }
        out
    }

    /// Adds the marketplace at `spec` (see [`Spec::parse`]; relative paths from `base`):
    /// fetches it, checks its `spellbar-marketplace.json` and reads its plugins.
    pub fn add_marketplace(&self, spec: &str, base: &Path) -> Result<MarketplaceInfo, MarketError> {
        let (url, reference) =
            match Spec::parse(spec, base).map_err(|error| MarketError(error.0))? {
                Spec::Git(git) => {
                    if git.commit.is_some() {
                        return fail("A marketplace follows a branch or tag, not a fixed commit");
                    }
                    (git.url, git.reference)
                }
                Spec::Folder(folder) => (folder.to_string_lossy().into_owned(), None),
                Spec::Bundle(_) => return fail("A package is a plugin, not a marketplace"),
            };
        let lock_file = self.broker.plugins_lock();
        if let Some((name, _)) = lock_file
            .marketplaces
            .iter()
            .find(|(_, record)| record.url == url && record.reference == reference)
        {
            return fail(format!("This marketplace is added already as \"{name}\""));
        }
        let record = LockedMarketplace {
            url,
            reference,
            commit: None,
            fetched_at: None,
            auto_update: false,
        };
        let (manifest, origin) = self.read_marketplace(&record)?;
        let name = added_name(&manifest.name);
        if RESERVED_NAMES.contains(&name.as_str()) {
            return fail(format!("The name \"{name}\" is reserved"));
        }
        if lock_file.marketplaces.contains_key(&name) {
            return fail(format!(
                "A marketplace named \"{name}\" is added already; remove it first"
            ));
        }
        self.store_marketplace(&name, record, &manifest, &origin)?;
        self.marketplaces()
            .into_iter()
            .find(|info| info.name == name)
            .ok_or_else(|| MarketError(format!("{name} was not added")))
    }

    /// Removes an added marketplace. Its plugins and themes are uninstalled when
    /// `uninstall`, and otherwise kept as direct installs from the same source. Returns the
    /// plugins uninstalled.
    pub fn remove_marketplace(
        &self,
        name: &str,
        uninstall: bool,
    ) -> Result<Vec<PluginId>, MarketError> {
        if name == OFFICIAL {
            return fail("The official marketplace cannot be removed");
        }
        let lock_file = self.broker.plugins_lock();
        if !lock_file.marketplaces.contains_key(name) {
            return fail(format!("There is no marketplace named \"{name}\""));
        }
        let plugins: Vec<PluginId> = lock_file
            .installed()
            .filter(|(_, install)| install.marketplace.as_deref() == Some(name))
            .map(|(id, _)| id.clone())
            .collect();
        if uninstall {
            for id in &plugins {
                self.uninstall(id)?;
            }
            let themes: Vec<PluginId> = lock_file
                .themes
                .iter()
                .filter(|(_, install)| install.marketplace.as_deref() == Some(name))
                .map(|(id, _)| id.clone())
                .collect();
            for id in &themes {
                self.uninstall_theme(id)?;
            }
        }
        self.broker.update_lock(|lock_file| {
            lock_file.marketplaces.remove(name);
            for install in lock_file.themes.values_mut() {
                if install.marketplace.as_deref() == Some(name) {
                    install.marketplace = None;
                }
            }
            for plugin in lock_file.plugins.values_mut() {
                if let Some(install) = &mut plugin.install
                    && install.marketplace.as_deref() == Some(name)
                {
                    install.marketplace = None;
                }
            }
        })?;
        lock(&self.loaded).remove(name);
        let _ = fs::remove_dir_all(self.catalogue_folder(name));
        Ok(if uninstall { plugins } else { Vec::new() })
    }

    /// Fetches the marketplace `name` again (the official one too).
    pub fn refresh(&self, name: &str) -> Result<MarketplaceInfo, MarketError> {
        if name == OFFICIAL {
            let result = self.refresh_official();
            *lock(&self.official_problem) = result.as_ref().err().map(|error| error.0.clone());
            result?;
        } else {
            let lock_file = self.broker.plugins_lock();
            let Some(record) = lock_file.marketplaces.get(name).cloned() else {
                return fail(format!("There is no marketplace named \"{name}\""));
            };
            match self.read_marketplace(&record) {
                Ok((manifest, origin)) => {
                    if added_name(&manifest.name) != name {
                        return fail(format!(
                            "The marketplace now calls itself \"{}\"; remove and add it again",
                            manifest.name
                        ));
                    }
                    self.store_marketplace(name, record, &manifest, &origin)?;
                }
                Err(error) => {
                    if let Some(loaded) = lock(&self.loaded).get_mut(name) {
                        loaded.problems = vec![error.0.clone()];
                    }
                    return Err(error);
                }
            }
        }
        self.marketplaces()
            .into_iter()
            .find(|info| info.name == name)
            .ok_or_else(|| MarketError(format!("{name} is gone")))
    }

    /// Refreshes the marketplaces last fetched longer than `age` ago: every added one, and
    /// the official one when the user opened the store before (its catalogue is cached).
    /// Returns the names refreshed and the failures.
    pub fn refresh_due(&self, age: Duration) -> Vec<(String, Result<(), MarketError>)> {
        let now = now_ms();
        let age = u64::try_from(age.as_millis()).unwrap_or(u64::MAX);
        let due = |fetched: Option<u64>| fetched.is_none_or(|at| now.saturating_sub(at) >= age);
        let mut names = Vec::new();
        {
            let loaded = lock(&self.loaded);
            if let Some(official) = loaded.get(OFFICIAL)
                && due(official.fetched_at)
            {
                names.push(OFFICIAL.to_owned());
            }
        }
        for (name, record) in self.broker.plugins_lock().marketplaces {
            if due(record.fetched_at) {
                names.push(name);
            }
        }
        names
            .into_iter()
            .map(|name| {
                let result = self.refresh(&name).map(|_| ());
                (name, result)
            })
            .collect()
    }

    fn check_official(&self, index: &[u8], signature: &str) -> Result<Catalogue, String> {
        let catalogue = Catalogue::parse(&String::from_utf8_lossy(index))
            .map_err(|error| format!("the official catalogue is not valid: {error}"))?;
        if catalogue.marketplace.name != OFFICIAL {
            return Err(format!(
                "the official catalogue is named \"{}\"",
                catalogue.marketplace.name
            ));
        }
        signature::verify_catalogue(
            &self.official.keys,
            index,
            signature,
            OFFICIAL,
            &catalogue.generated,
        )
        .map_err(|error| format!("the official catalogue's signature: {error}"))?;
        Ok(catalogue)
    }

    fn refresh_official(&self) -> Result<(), MarketError> {
        if self.official.keys.is_empty() {
            return fail("The official marketplace has not published a signed catalogue yet");
        }
        let index = self
            .fetcher
            .get(&self.official.index_url, MAX_INDEX_BYTES)
            .map_err(MarketError)?;
        let signature_url = format!("{}.minisig", self.official.index_url);
        let signature = self
            .fetcher
            .get(&signature_url, 64 * 1024)
            .map_err(MarketError)?;
        let signature = String::from_utf8_lossy(&signature).into_owned();
        let catalogue = self
            .check_official(&index, &signature)
            .map_err(MarketError)?;
        // Never go back to an older catalogue: a replayed one would hide revocations.
        if let Some(current) = lock(&self.loaded).get(OFFICIAL)
            && current.catalogue.generated > catalogue.generated
        {
            return fail("The official catalogue is older than the one already read");
        }
        let folder = self.catalogue_folder(OFFICIAL);
        fs::create_dir_all(&folder)?;
        spellbar_broker::lock::write_atomically(&folder.join(CATALOGUE_FILE), &index)?;
        spellbar_broker::lock::write_atomically(
            &folder.join("index.json.minisig"),
            signature.as_bytes(),
        )?;
        lock(&self.loaded).insert(
            OFFICIAL.to_owned(),
            Loaded {
                catalogue,
                base: self.official.index_url.clone(),
                problems: Vec::new(),
                fetched_at: Some(now_ms()),
            },
        );
        Ok(())
    }

    /// Fetches an added marketplace and reads its manifest.
    fn read_marketplace(
        &self,
        record: &LockedMarketplace,
    ) -> Result<(MarketplaceManifest, Origin), MarketError> {
        let origin = match local_path(&record.url) {
            Some(path) if !is_repository(&path) => Origin::Folder(path),
            _ => Origin::Git(Box::new(self.git.fetch(&GitSource {
                url: record.url.clone(),
                reference: record.reference.clone(),
                commit: None,
            })?)),
        };
        let Some(bytes) = origin.read(MARKETPLACE_FILE, MAX_INDEX_BYTES)? else {
            return fail(format!(
                "{} has no {MARKETPLACE_FILE} at its root",
                display_url(&record.url)
            ));
        };
        let manifest = MarketplaceManifest::parse(&String::from_utf8_lossy(&bytes))
            .map_err(|error| MarketError(format!("{MARKETPLACE_FILE}: {error}")))?;
        Ok((manifest, origin))
    }

    /// Turns a marketplace manifest into a catalogue in the cache, and records the
    /// marketplace in the lock.
    fn store_marketplace(
        &self,
        name: &str,
        mut record: LockedMarketplace,
        manifest: &MarketplaceManifest,
        origin: &Origin,
    ) -> Result<(), MarketError> {
        let folder = self.catalogue_folder(name);
        let partial = folder.with_extension("partial");
        if partial.exists() {
            fs::remove_dir_all(&partial)?;
        }
        fs::create_dir_all(&partial)?;
        let commit = origin.commit();
        let mut plugins = Vec::new();
        let mut problems = Vec::new();
        for (index, entry) in manifest.plugins.iter().enumerate() {
            match self.read_entry(origin, entry, &partial) {
                Ok(listed) => plugins.push(listed),
                Err(error) => problems.push(format!("plugins[{index}] ({}): {error}", entry.id)),
            }
        }
        let mut themes = Vec::new();
        for (index, entry) in manifest.themes.iter().enumerate() {
            match self.read_theme_entry(origin, entry, &partial) {
                Ok(listed) => themes.push(listed),
                Err(error) => problems.push(format!("themes[{index}] ({}): {error}", entry.id)),
            }
        }
        let catalogue = Catalogue {
            schema: None,
            format: FORMAT_VERSION,
            marketplace: CatalogueMarketplace {
                name: name.to_owned(),
                // A copy of the official marketplace must not pass for it.
                title: if manifest.name == OFFICIAL {
                    format!("{} (copy)", manifest.title)
                } else {
                    manifest.title.clone()
                },
                description: manifest.description.clone(),
                owner: manifest.owner.clone(),
                homepage: manifest.homepage.clone(),
                repository: Some(record.url.clone()),
                commit: commit.clone(),
            },
            generated: jiff::Timestamp::now().to_string(),
            plugins,
            themes,
            revoked: manifest.revoked.clone(),
        };
        fs::write(partial.join(CATALOGUE_FILE), catalogue.to_json())?;
        fs::write(
            partial.join("problems.json"),
            serde_json::to_vec(&problems).unwrap_or_default(),
        )?;
        if folder.exists() {
            fs::remove_dir_all(&folder)?;
        }
        fs::rename(&partial, &folder)?;
        let fetched_at = now_ms();
        record.commit = commit;
        record.fetched_at = Some(fetched_at);
        self.broker.update_lock(|lock_file| {
            let auto_update = lock_file
                .marketplaces
                .get(name)
                .is_some_and(|previous| previous.auto_update);
            record.auto_update = auto_update;
            lock_file.marketplaces.insert(name.to_owned(), record);
        })?;
        lock(&self.loaded).insert(
            name.to_owned(),
            Loaded {
                catalogue,
                base: folder.join(CATALOGUE_FILE).to_string_lossy().into_owned(),
                problems,
                fetched_at: Some(fetched_at),
            },
        );
        Ok(())
    }

    /// Reads one manifest entry into a catalogue entry, copying its assets to `assets`.
    fn read_entry(
        &self,
        origin: &Origin,
        entry: &crate::formats::ManifestEntry,
        assets: &Path,
    ) -> Result<CatalogueEntry, MarketError> {
        let (manifest, files, source, package) = match &entry.source {
            PluginSource::Path(path) => {
                let path = repository_path(path).map_err(MarketError)?;
                let manifest = read_manifest(origin, &path)?;
                let source = EntrySource::Path {
                    path: path.clone(),
                    commit: origin.commit(),
                };
                (manifest, Files::Origin(origin.clone(), path), source, None)
            }
            PluginSource::Pinned(PinnedSource::Github {
                repo,
                reference,
                commit,
                path,
            }) => {
                let url = github_url(repo).map_err(|error| MarketError(error.0))?;
                self.read_pinned_git(url, reference.as_ref(), commit.as_ref(), path.as_ref())?
            }
            PluginSource::Pinned(PinnedSource::Git {
                url,
                reference,
                commit,
                path,
            }) => self.read_pinned_git(
                url.clone(),
                reference.as_ref(),
                commit.as_ref(),
                path.as_ref(),
            )?,
            PluginSource::Pinned(PinnedSource::Bundle { url, sha256 }) => {
                let url = match origin {
                    Origin::Folder(folder) if !url.contains("://") => {
                        resolve_location(&folder.join(MARKETPLACE_FILE).to_string_lossy(), url)
                    }
                    _ if !url.contains("://") => {
                        return fail("a bundle in a git marketplace needs an https:// URL");
                    }
                    _ => url.clone(),
                };
                let unpacked = self.cached_bundle(&url, sha256)?;
                let manifest = Package::load(&unpacked)
                    .map_err(|error| MarketError(error.to_string()))?
                    .manifest;
                (
                    manifest,
                    Files::Folder(unpacked),
                    EntrySource::Bundle { url: url.clone() },
                    Some(PackageRef {
                        url,
                        sha256: sha256.clone(),
                        size: None,
                        attestation: None,
                    }),
                )
            }
        };
        if manifest.id != entry.id {
            return fail(format!(
                "its {MANIFEST_FILE} has the ID {}, not {}",
                manifest.id, entry.id
            ));
        }
        let copied = copy_assets(
            &files,
            manifest.icon.as_deref(),
            &assets.join("assets").join(entry.id.as_str()),
        )?;
        let relative = |path: PathBuf| -> String {
            path.strip_prefix(assets)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/")
        };
        let mut listed = catalogue_entry(&manifest, source, package);
        for category in &entry.categories {
            if !listed.categories.contains(category) {
                listed.categories.push(*category);
            }
        }
        listed.featured = entry.featured;
        listed.icon = copied.icon.map(relative);
        listed.readme = copied.readme.map(relative);
        listed.screenshots = copied.screenshots.into_iter().map(relative).collect();
        Ok(listed)
    }

    fn read_pinned_git(
        &self,
        url: String,
        reference: Option<&String>,
        commit: Option<&String>,
        path: Option<&String>,
    ) -> Result<(Manifest, Files, EntrySource, Option<PackageRef>), MarketError> {
        let source = GitSource {
            url,
            reference: reference.cloned(),
            commit: commit.cloned(),
        };
        let (files, entry_source) = self.pinned_files(source, path)?;
        let Files::Origin(origin, folder) = &files else {
            unreachable!("pinned files are in a repository")
        };
        let manifest = read_manifest(origin, folder)?;
        Ok((manifest, files, entry_source, None))
    }

    /// The folder `path` of the repository `source`, at its commit.
    fn pinned_files(
        &self,
        source: GitSource,
        path: Option<&String>,
    ) -> Result<(Files, EntrySource), MarketError> {
        let snapshot = self.snapshot(&source)?;
        let folder = match path {
            Some(path) => repository_path(path).map_err(MarketError)?,
            None => String::new(),
        };
        let origin = Origin::Git(Box::new(snapshot));
        let entry_source = EntrySource::Git {
            url: source.url,
            reference: source.reference,
            commit: origin.commit(),
            path: (!folder.is_empty()).then(|| folder.clone()),
        };
        Ok((Files::Origin(origin, folder), entry_source))
    }

    /// A snapshot of `source`: from the cache when it pins a commit that is there.
    fn snapshot(&self, source: &GitSource) -> Result<Snapshot, MarketError> {
        if let Some(commit) = &source.commit
            && let Some(snapshot) = self.git.cached(source, commit)
        {
            return Ok(snapshot);
        }
        Ok(self.git.fetch(source)?)
    }

    /// Downloads (once) and unpacks the bundle at `url`, checked against `sha256`; returns
    /// the unpacked folder in the cache.
    fn cached_bundle(&self, url: &str, sha256: &str) -> Result<PathBuf, MarketError> {
        let folder = self.paths.cache.join("packages").join(sha256);
        if folder.join(MANIFEST_FILE).is_file() {
            return Ok(folder);
        }
        let bytes = self.download_package(url, Some(sha256))?;
        let partial = folder.with_extension("partial");
        if partial.exists() {
            fs::remove_dir_all(&partial)?;
        }
        fs::create_dir_all(partial.parent().unwrap_or(&self.paths.cache))?;
        package::unpack(&bytes, &partial)?;
        if folder.exists() {
            fs::remove_dir_all(&folder)?;
        }
        fs::rename(&partial, &folder)?;
        Ok(folder)
    }

    fn download_package(&self, url: &str, sha256: Option<&str>) -> Result<Vec<u8>, MarketError> {
        let bytes = self
            .fetcher
            .get(url, package::MAX_PACKAGE_BYTES)
            .map_err(MarketError)?;
        if let Some(expected) = sha256 {
            let actual = sha256_hex(&bytes);
            if !actual.eq_ignore_ascii_case(expected) {
                return fail(format!(
                    "{}: the package's SHA-256 is {actual}, not {expected}",
                    display_url(url)
                ));
            }
        }
        Ok(bytes)
    }

    // ----- Listings -----------------------------------------------------------------------

    /// Every plugin of every marketplace, featured first, then by name.
    pub fn listings(&self) -> Vec<Listing> {
        let lock_file = self.broker.plugins_lock();
        let loaded = lock(&self.loaded);
        let mut out = Vec::new();
        for (name, marketplace) in loaded.iter() {
            for entry in &marketplace.catalogue.plugins {
                out.push(self.listing(name, marketplace, entry, &lock_file));
            }
        }
        out.sort_by(|a, b| {
            b.entry
                .featured
                .cmp(&a.entry.featured)
                .then_with(|| {
                    a.entry
                        .name
                        .to_lowercase()
                        .cmp(&b.entry.name.to_lowercase())
                })
                .then_with(|| a.marketplace.cmp(&b.marketplace))
        });
        out
    }

    fn listing(
        &self,
        name: &str,
        marketplace: &Loaded,
        entry: &CatalogueEntry,
        lock_file: &spellbar_broker::PluginsLock,
    ) -> Listing {
        let installed = lock_file
            .plugins
            .get(&entry.id)
            .and_then(|plugin| plugin.install.as_ref());
        let installed_here =
            installed.is_some_and(|install| install.marketplace.as_deref() == Some(name));
        let update = installed_here
            && installed.is_some_and(|install| {
                Version::parse(&install.version).is_ok_and(|version| entry.version > version)
            });
        let incompatible = if !entry.engine.matches(&spellbar_plugin::API_VERSION) {
            Some(format!(
                "Needs a newer Spellbar (plugin API {})",
                entry.engine
            ))
        } else if !entry.platforms.is_empty()
            && !entry
                .platforms
                .contains(&spellbar_plugin::manifest::Platform::current())
        {
            Some("Not available on this operating system".to_owned())
        } else {
            None
        };
        Listing {
            marketplace: name.to_owned(),
            marketplace_title: marketplace.catalogue.marketplace.title.clone(),
            icon: entry
                .icon
                .as_ref()
                .and_then(|icon| self.local_asset(marketplace, icon)),
            installed: installed.map(|install| install.version.clone()),
            installed_here,
            update,
            revoked: marketplace
                .catalogue
                .revocation(&entry.id, &entry.version.to_string())
                .map(|revocation| revocation.reason.clone()),
            incompatible,
            entry: entry.clone(),
        }
    }

    /// An asset of a catalogue on this computer: for catalogues the app wrote, the file in
    /// the cache; for the official one, a copy downloaded once.
    fn local_asset(&self, marketplace: &Loaded, location: &str) -> Option<PathBuf> {
        let resolved = resolve_location(&marketplace.base, location);
        if let Some(path) = local_path(&resolved) {
            return path.is_file().then_some(path);
        }
        let extension = Path::new(location)
            .extension()
            .map(|extension| extension.to_string_lossy().into_owned())
            .unwrap_or_default();
        let cached = self.paths.cache.join("assets").join(format!(
            "{}.{extension}",
            &sha256_hex(resolved.as_bytes())[..32]
        ));
        cached.is_file().then_some(cached)
    }

    /// Downloads an asset of the official catalogue into the cache.
    fn fetch_asset(&self, marketplace: &Loaded, location: &str, max: u64) -> Option<PathBuf> {
        if let Some(path) = self.local_asset(marketplace, location) {
            return Some(path);
        }
        let resolved = resolve_location(&marketplace.base, location);
        let bytes = match self.fetcher.get(&resolved, max) {
            Ok(bytes) => bytes,
            Err(error) => {
                log::warn!("cannot fetch {resolved}: {error}");
                return None;
            }
        };
        let extension = Path::new(location)
            .extension()
            .map(|extension| extension.to_string_lossy().into_owned())
            .unwrap_or_default();
        let folder = self.paths.cache.join("assets");
        let path = folder.join(format!(
            "{}.{extension}",
            &sha256_hex(resolved.as_bytes())[..32]
        ));
        fs::create_dir_all(&folder).ok()?;
        fs::write(&path, bytes).ok()?;
        Some(path)
    }

    /// Downloads the icons of the official catalogue that are not cached yet.
    pub fn fetch_icons(&self) {
        let official = lock(&self.loaded).get(OFFICIAL).cloned();
        if let Some(official) = official {
            for entry in &official.catalogue.plugins {
                if let Some(icon) = &entry.icon {
                    self.fetch_asset(&official, icon, MAX_IMAGE_BYTES);
                }
            }
        }
    }

    /// The store page of plugin `id` in `marketplace`, with its README and screenshots.
    pub fn detail(&self, marketplace: &str, id: &PluginId) -> Result<ListingDetail, MarketError> {
        let loaded = lock(&self.loaded).get(marketplace).cloned();
        let Some(loaded) = loaded else {
            return fail(format!("There is no marketplace named \"{marketplace}\""));
        };
        let Some(entry) = loaded
            .catalogue
            .plugins
            .iter()
            .find(|entry| &entry.id == id)
        else {
            return fail(format!("{marketplace} does not list {id}"));
        };
        let lock_file = self.broker.plugins_lock();
        let mut listing = self.listing(marketplace, &loaded, entry, &lock_file);
        if listing.icon.is_none()
            && let Some(icon) = &entry.icon
        {
            listing.icon = self.fetch_asset(&loaded, icon, MAX_IMAGE_BYTES);
        }
        let readme = entry
            .readme
            .as_ref()
            .and_then(|readme| self.fetch_asset(&loaded, readme, MAX_README_BYTES))
            .and_then(|path| fs::read_to_string(path).ok());
        let screenshots = entry
            .screenshots
            .iter()
            .filter_map(|shot| self.fetch_asset(&loaded, shot, MAX_IMAGE_BYTES))
            .collect();
        Ok(ListingDetail {
            trust: self.trust(marketplace),
            readme,
            screenshots,
            capabilities: entry.capabilities.describe(),
            source: describe_entry_source(&entry.source),
            listing,
        })
    }

    fn trust(&self, marketplace: &str) -> Trust {
        if marketplace == OFFICIAL {
            return Trust::Official;
        }
        let title = lock(&self.loaded).get(marketplace).map_or_else(
            || marketplace.to_owned(),
            |loaded| loaded.catalogue.marketplace.title.clone(),
        );
        Trust::Marketplace {
            name: marketplace.to_owned(),
            title,
        }
    }

    // ----- Installed plugins --------------------------------------------------------------

    /// The installed plugins, by ID.
    pub fn installed(&self) -> Vec<InstalledInfo> {
        let lock_file = self.broker.plugins_lock();
        let loaded = lock(&self.loaded);
        lock_file
            .installed()
            .map(|(id, install)| {
                let catalogue = install
                    .marketplace
                    .as_ref()
                    .and_then(|name| loaded.get(name));
                let entry = catalogue.and_then(|loaded| {
                    loaded
                        .catalogue
                        .plugins
                        .iter()
                        .find(|entry| &entry.id == id)
                });
                let update = entry
                    .filter(|entry| {
                        Version::parse(&install.version)
                            .is_ok_and(|version| entry.version > version)
                    })
                    .map(|entry| entry.version.to_string());
                let revoked = catalogue
                    .and_then(|loaded| loaded.catalogue.revocation(id, &install.version))
                    .map(|revocation| revocation.reason.clone());
                let folder = self.paths.plugins.join(id.as_str());
                InstalledInfo {
                    id: id.clone(),
                    version: install.version.clone(),
                    marketplace: install.marketplace.clone(),
                    source: describe_locked(&install.source),
                    pinned: install
                        .resolved
                        .commit
                        .as_deref()
                        .map(|commit| format!("commit {}", short(commit)))
                        .or_else(|| {
                            install
                                .resolved
                                .sha256
                                .as_deref()
                                .map(|sha| format!("sha256 {}", short(sha)))
                        })
                        .unwrap_or_default(),
                    missing: !folder.join(MANIFEST_FILE).is_file(),
                    folder,
                    update,
                    revoked,
                }
            })
            .collect()
    }

    /// Installed plugins whose marketplace revoked the installed version, with the reason.
    pub fn revoked(&self) -> BTreeMap<PluginId, String> {
        self.installed()
            .into_iter()
            .filter_map(|info| info.revoked.map(|reason| (info.id, reason)))
            .collect()
    }

    // ----- Installing ---------------------------------------------------------------------

    /// Prepares installing (or updating to) plugin `id` from `marketplace`.
    pub fn prepare(&self, marketplace: &str, id: &PluginId) -> Result<InstallPlan, MarketError> {
        let loaded = lock(&self.loaded).get(marketplace).cloned();
        let Some(loaded) = loaded else {
            return fail(format!("There is no marketplace named \"{marketplace}\""));
        };
        let Some(entry) = loaded
            .catalogue
            .plugins
            .iter()
            .find(|entry| &entry.id == id)
            .cloned()
        else {
            return fail(format!(
                "{} does not list {id}",
                loaded.catalogue.marketplace.title
            ));
        };
        if let Some(revocation) = loaded.catalogue.revocation(id, &entry.version.to_string()) {
            return fail(format!(
                "{} {} was revoked: {}",
                entry.name, entry.version, revocation.reason
            ));
        }
        let staging = self.staging()?;
        let result = self.stage_entry(marketplace, &loaded, &entry, &staging);
        let (source, resolved, attested) = match result {
            Ok(found) => found,
            Err(error) => {
                let _ = fs::remove_dir_all(&staging);
                return Err(error);
            }
        };
        self.plan(
            staging,
            Some(marketplace.to_owned()),
            self.trust(marketplace),
            source,
            resolved,
            attested,
            Some(&entry.id),
        )
    }

    /// Fetches the package of `entry` into `staging`.
    fn stage_entry(
        &self,
        marketplace: &str,
        loaded: &Loaded,
        entry: &CatalogueEntry,
        staging: &Path,
    ) -> Result<(LockedSource, Resolved, bool), MarketError> {
        if let Some(package) = &entry.package {
            let url = resolve_location(&loaded.base, &package.url);
            let bytes = self.download_package(&url, Some(&package.sha256))?;
            let attested = match &package.attestation {
                Some(attestation) => {
                    let keys = if marketplace == OFFICIAL {
                        &self.official.keys
                    } else {
                        return fail("Only the official marketplace signs its packages");
                    };
                    let signature = self
                        .fetcher
                        .get(&resolve_location(&loaded.base, attestation), 64 * 1024)
                        .map_err(MarketError)?;
                    signature::verify_attestation(
                        keys,
                        &bytes,
                        &String::from_utf8_lossy(&signature),
                        entry.id.as_str(),
                        &entry.version.to_string(),
                        &package.sha256,
                    )
                    .map_err(|error| MarketError(format!("The build attestation: {error}")))?;
                    true
                }
                None if marketplace == OFFICIAL => {
                    return fail("The official package has no build attestation");
                }
                None => false,
            };
            package::unpack(&bytes, staging)?;
            return Ok((
                LockedSource::Bundle { url },
                Resolved {
                    sha256: Some(package.sha256.clone()),
                    ..Resolved::default()
                },
                attested,
            ));
        }
        if marketplace == OFFICIAL {
            return fail("The official catalogue lists no package for this plugin");
        }
        match &entry.source {
            EntrySource::Path { path, commit } => {
                self.stage_marketplace_path(marketplace, path, commit.as_ref(), staging)
            }
            EntrySource::Git {
                url,
                reference,
                commit,
                path,
            } => {
                let snapshot = self.snapshot(&GitSource {
                    url: url.clone(),
                    reference: reference.clone(),
                    commit: commit.clone(),
                })?;
                snapshot.extract_package(path.as_deref().unwrap_or_default(), staging)?;
                Ok((
                    LockedSource::Git {
                        url: url.clone(),
                        reference: reference.clone(),
                        path: path.clone(),
                    },
                    Resolved {
                        commit: Some(snapshot.commit()),
                        ..Resolved::default()
                    },
                    false,
                ))
            }
            EntrySource::Bundle { .. } => {
                fail("The catalogue lists the bundle without its checksum")
            }
        }
    }

    /// Copies a plugin stored in an added marketplace's own repository or folder.
    fn stage_marketplace_path(
        &self,
        marketplace: &str,
        path: &str,
        commit: Option<&String>,
        staging: &Path,
    ) -> Result<(LockedSource, Resolved, bool), MarketError> {
        let record = self
            .broker
            .plugins_lock()
            .marketplaces
            .get(marketplace)
            .cloned()
            .ok_or_else(|| MarketError(format!("{marketplace} is not added")))?;
        match local_path(&record.url) {
            Some(folder) if !is_repository(&folder) => {
                package::copy_folder(&folder.join(path), staging)?;
                Ok((
                    LockedSource::Path {
                        path: folder.join(path).to_string_lossy().into_owned(),
                    },
                    Resolved::default(),
                    false,
                ))
            }
            _ => {
                // The marketplace's clone from its last refresh has the catalogue's commit.
                let source = GitSource {
                    url: record.url.clone(),
                    reference: record.reference.clone(),
                    commit: None,
                };
                let snapshot = match commit {
                    Some(commit) => match self.git.cached(&source, commit) {
                        Some(snapshot) => snapshot,
                        // The cache lost it: fetch that commit.
                        None => self.git.fetch(&GitSource {
                            url: record.url.clone(),
                            reference: None,
                            commit: Some(commit.clone()),
                        })?,
                    },
                    None => self.git.fetch(&source)?,
                };
                snapshot.extract_package(path, staging)?;
                Ok((
                    LockedSource::Git {
                        url: record.url,
                        reference: record.reference,
                        path: (!path.is_empty()).then(|| path.to_owned()),
                    },
                    Resolved {
                        commit: Some(snapshot.commit()),
                        ..Resolved::default()
                    },
                    false,
                ))
            }
        }
    }

    /// Prepares a direct install from `spec` (see [`Spec::parse`]; relative paths from
    /// `base`).
    pub fn prepare_direct(&self, spec: &str, base: &Path) -> Result<InstallPlan, MarketError> {
        let spec = Spec::parse(spec, base).map_err(|error| MarketError(error.0))?;
        let staging = self.staging()?;
        match self.stage_spec(&spec, &staging) {
            Ok((source, resolved)) => {
                self.plan(staging, None, Trust::Direct, source, resolved, false, None)
            }
            Err(error) => {
                let _ = fs::remove_dir_all(&staging);
                Err(error)
            }
        }
    }

    fn stage_spec(
        &self,
        spec: &Spec,
        staging: &Path,
    ) -> Result<(LockedSource, Resolved), MarketError> {
        match spec {
            Spec::Git(source) => {
                let snapshot = self.git.fetch(source)?;
                snapshot.extract_package("", staging)?;
                Ok((
                    LockedSource::Git {
                        url: source.url.clone(),
                        reference: source.reference.clone(),
                        path: None,
                    },
                    Resolved {
                        commit: Some(snapshot.commit()),
                        ..Resolved::default()
                    },
                ))
            }
            Spec::Folder(folder) => {
                package::copy_folder(folder, staging)?;
                Ok((
                    LockedSource::Path {
                        path: folder.to_string_lossy().into_owned(),
                    },
                    Resolved::default(),
                ))
            }
            Spec::Bundle(url) => {
                let bytes = self.download_package(url, None)?;
                package::unpack(&bytes, staging)?;
                Ok((
                    LockedSource::Bundle { url: url.clone() },
                    Resolved {
                        sha256: Some(sha256_hex(&bytes)),
                        ..Resolved::default()
                    },
                ))
            }
        }
    }

    /// Prepares updating the installed plugin `id` from where it came from: its
    /// marketplace's listing, or its source again for a direct install.
    pub fn prepare_update(&self, id: &PluginId) -> Result<InstallPlan, MarketError> {
        let lock_file = self.broker.plugins_lock();
        let Some(install) = lock_file
            .plugins
            .get(id)
            .and_then(|plugin| plugin.install.clone())
        else {
            return fail(format!("{id} is not installed"));
        };
        if let Some(marketplace) = &install.marketplace {
            return self.prepare(marketplace, id);
        }
        let spec = match &install.source {
            LockedSource::Git {
                url,
                reference,
                path,
            } => {
                if path.is_some() {
                    return fail(
                        "Plugins from a folder of a repository update from their marketplace",
                    );
                }
                Spec::Git(GitSource {
                    url: url.clone(),
                    reference: reference.clone(),
                    commit: None,
                })
            }
            LockedSource::Bundle { url } => Spec::Bundle(url.clone()),
            LockedSource::Path { path } => Spec::Folder(PathBuf::from(path)),
        };
        let staging = self.staging()?;
        match self.stage_spec(&spec, &staging) {
            Ok((source, resolved)) => self.plan(
                staging,
                None,
                Trust::Direct,
                source,
                resolved,
                false,
                Some(id),
            ),
            Err(error) => {
                let _ = fs::remove_dir_all(&staging);
                Err(error)
            }
        }
    }

    fn staging(&self) -> Result<PathBuf, MarketError> {
        fs::create_dir_all(&self.paths.plugins)?;
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        Ok(self
            .paths
            .plugins
            .join(format!(".staging-{}-{token}", std::process::id())))
    }

    /// Checks the staged package and describes what installing it means.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parts of one plan, from three callers"
    )]
    fn plan(
        &self,
        staging: PathBuf,
        marketplace: Option<String>,
        trust: Trust,
        source: LockedSource,
        mut resolved: Resolved,
        attested: bool,
        expected: Option<&PluginId>,
    ) -> Result<InstallPlan, MarketError> {
        let checked = check_staged(&staging, expected);
        let manifest = match checked {
            Ok(manifest) => manifest,
            Err(error) => {
                let _ = fs::remove_dir_all(&staging);
                return Err(error);
            }
        };
        resolved.tree_sha256 = Some(tree_sha256(&staging)?);
        let lock_file = self.broker.plugins_lock();
        let current = lock_file.plugins.get(&manifest.id);
        let installed = current.and_then(|plugin| plugin.install.as_ref());
        let granted = current
            .and_then(|plugin| plugin.grant.as_ref())
            .map(|grant| grant.capabilities.clone())
            .unwrap_or_default();
        let diff = capability_diff(&granted, &manifest.capabilities);
        let replaces = installed.and_then(|install| {
            (install.marketplace != marketplace
                || (marketplace.is_none() && install.source != source))
                .then(|| match &install.marketplace {
                    Some(name) => format!("{} (from {name})", describe_locked(&install.source)),
                    None => describe_locked(&install.source),
                })
        });
        if installed.is_some_and(|install| {
            install.resolved.tree_sha256 == resolved.tree_sha256
                && install.version == manifest.version.to_string()
        }) && replaces.is_none()
            && self.paths.plugins.join(manifest.id.as_str()).is_dir()
        {
            let _ = fs::remove_dir_all(&staging);
            return fail(format!(
                "{} {} is installed already",
                manifest.name, manifest.version
            ));
        }
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        let plan = InstallPlan {
            token,
            id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.to_string(),
            author: manifest.author.clone(),
            installed_version: installed.map(|install| install.version.clone()),
            marketplace: marketplace.clone(),
            trust,
            source: describe_locked(&source),
            commit: resolved.commit.clone(),
            sha256: resolved.sha256.clone(),
            attested,
            capabilities: manifest.capabilities.describe(),
            added: diff.added,
            removed: diff.removed,
            replaces,
        };
        let install = Install {
            version: manifest.version.to_string(),
            installed_at: 0,
            marketplace,
            source,
            resolved,
            auto_update: installed.is_some_and(|install| install.auto_update),
        };
        lock(&self.pending).insert(
            token,
            Pending {
                plan: plan.clone(),
                staging,
                declared: manifest.capabilities,
                install,
            },
        );
        Ok(plan)
    }

    /// Drops a plan the user turned down.
    pub fn cancel(&self, token: u64) {
        if let Some(pending) = lock(&self.pending).remove(&token) {
            let _ = fs::remove_dir_all(pending.staging);
        }
    }

    /// Installs a prepared plan: the user agreed to it and to every capability it lists.
    pub fn commit(&self, token: u64) -> Result<InstallPlan, MarketError> {
        let Some(pending) = lock(&self.pending).remove(&token) else {
            return fail("This install expired; start it again");
        };
        let id = pending.plan.id.clone();
        let target = self.paths.plugins.join(id.as_str());
        let aside = self.paths.plugins.join(format!(".removed-{id}-{token}"));
        if target.exists() {
            fs::rename(&target, &aside)?;
        }
        if let Err(error) = fs::rename(&pending.staging, &target) {
            // Put the previous version back.
            if aside.exists() {
                let _ = fs::rename(&aside, &target);
            }
            let _ = fs::remove_dir_all(&pending.staging);
            return Err(error.into());
        }
        let mut install = pending.install;
        install.installed_at = now_ms();
        let declared = pending.declared;
        let result = self.broker.update_lock(|lock_file| {
            let entry = lock_file.plugins.entry(id.clone()).or_default();
            let revoked = entry
                .grant
                .as_ref()
                .map(|grant| {
                    // Keep what the user turned off, for keys the plugin still declares.
                    let keys: Vec<&str> = declared.describe().iter().map(|info| info.key).collect();
                    grant
                        .revoked
                        .iter()
                        .filter(|key| keys.contains(&key.as_str()))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            entry.install = Some(install);
            entry.grant = Some(Grant {
                capabilities: declared,
                revoked,
                source: GrantSource::User,
                approved_at: now_ms(),
            });
        });
        if let Err(error) = result {
            let _ = fs::remove_dir_all(&target);
            if aside.exists() {
                let _ = fs::rename(&aside, &target);
            }
            return Err(error.into());
        }
        if aside.exists() {
            let _ = fs::remove_dir_all(&aside);
        }
        Ok(pending.plan)
    }

    /// Uninstalls `id`: removes its folder and its lock entry with its approvals. The
    /// plugin's stored data is the caller's to clear.
    pub fn uninstall(&self, id: &PluginId) -> Result<(), MarketError> {
        let lock_file = self.broker.plugins_lock();
        if lock_file
            .plugins
            .get(id)
            .and_then(|plugin| plugin.install.as_ref())
            .is_none()
        {
            return fail(format!("{id} is not installed"));
        }
        let folder = self.paths.plugins.join(id.as_str());
        if folder.exists() {
            let aside = self
                .paths
                .plugins
                .join(format!(".removed-{id}-{}", now_ms()));
            fs::rename(&folder, &aside)?;
            let _ = fs::remove_dir_all(&aside);
        }
        self.broker.update_lock(|lock_file| {
            lock_file.plugins.remove(id);
        })?;
        Ok(())
    }

    /// Turns automatic updates of a marketplace on or off.
    pub fn set_auto_update(&self, marketplace: &str, on: bool) -> Result<(), MarketError> {
        self.broker.update_lock(|lock_file| {
            if let Some(record) = lock_file.marketplaces.get_mut(marketplace) {
                record.auto_update = on;
            }
        })?;
        Ok(())
    }

    /// Installs the updates that ask for nothing new of the plugins of marketplaces with
    /// automatic updates on. Updates that need approval wait for the user. Returns what was
    /// updated.
    pub fn auto_update(&self) -> Vec<PluginId> {
        let lock_file = self.broker.plugins_lock();
        let mut updated = Vec::new();
        for info in self.installed() {
            let Some(marketplace) = &info.marketplace else {
                continue;
            };
            let auto = lock_file
                .marketplaces
                .get(marketplace)
                .is_some_and(|record| record.auto_update);
            if !auto || info.update.is_none() {
                continue;
            }
            match self.prepare(marketplace, &info.id) {
                Ok(plan) if plan.added.is_empty() && plan.replaces.is_none() => {
                    if self.commit(plan.token).is_ok() {
                        updated.push(info.id);
                    }
                }
                Ok(plan) => self.cancel(plan.token),
                Err(error) => log::warn!("cannot update {}: {error}", info.id),
            }
        }
        updated
    }

    /// The categories of every listing, for the store's filter.
    pub fn categories(&self) -> Vec<Category> {
        let mut out: Vec<Category> = Vec::new();
        for listing in self.listings() {
            for category in listing.entry.categories {
                if !out.contains(&category) {
                    out.push(category);
                }
            }
        }
        out
    }
}

/// Reads and checks a staged package: its manifest and files, that it is the plugin
/// expected, and that it runs here.
fn check_staged(staging: &Path, expected: Option<&PluginId>) -> Result<Manifest, MarketError> {
    let package = Package::load(staging).map_err(|error| {
        MarketError(format!(
            "{error}{}",
            if staging.join("dist").is_dir() {
                ""
            } else {
                " (plugins are installed built: commit dist/ from `spellbar-plugin build`, or publish a .spellbar package)"
            }
        ))
    })?;
    let manifest = package.manifest;
    if let Some(expected) = expected
        && &manifest.id != expected
    {
        return fail(format!("The package is {}, not {expected}", manifest.id));
    }
    if !manifest.supports_api() {
        return fail(format!(
            "{} needs a newer Spellbar (plugin API {})",
            manifest.name, manifest.engine
        ));
    }
    if !manifest.supports_current_platform() {
        return fail(format!(
            "{} does not run on this operating system",
            manifest.name
        ));
    }
    Ok(manifest)
}

/// What a source of a catalogue entry means to people.
fn describe_entry_source(source: &EntrySource) -> String {
    match source {
        EntrySource::Path { path, commit } => match commit {
            Some(commit) => format!("{path} at commit {}", short(commit)),
            None => path.clone(),
        },
        EntrySource::Git {
            url,
            reference,
            commit,
            path,
        } => {
            let mut text = display_url(url);
            if let Some(path) = path {
                let _ = write!(text, " ({path})");
            }
            if let Some(reference) = reference {
                let _ = write!(text, " at {reference}");
            }
            if let Some(commit) = commit {
                let _ = write!(text, ", commit {}", short(commit));
            }
            text
        }
        EntrySource::Bundle { url } => display_url(url),
    }
}

fn modified_ms(path: &Path) -> Option<u64> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    let since = modified.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

/// The name an added marketplace is kept under: its own, except that a copy of the official
/// marketplace (a fork or checkout of its repository, whose manifest is named `spellbar`) is
/// kept as [`OFFICIAL_COPY`], so the official marketplace stays the only `spellbar` and the
/// copy shows as not reviewed.
fn added_name(manifest_name: &str) -> String {
    if manifest_name == OFFICIAL {
        OFFICIAL_COPY.to_owned()
    } else {
        manifest_name.to_owned()
    }
}

fn is_repository(path: &Path) -> bool {
    path.join(".git").exists() || (path.join("HEAD").is_file() && path.join("objects").is_dir())
}

/// Where a marketplace's files are read from.
#[derive(Debug, Clone)]
enum Origin {
    Git(Box<Snapshot>),
    Folder(PathBuf),
}

impl Origin {
    fn commit(&self) -> Option<String> {
        match self {
            Self::Git(snapshot) => Some(snapshot.commit()),
            Self::Folder(_) => None,
        }
    }

    fn read(&self, path: &str, max: u64) -> Result<Option<Vec<u8>>, MarketError> {
        match self {
            Self::Git(snapshot) => Ok(snapshot.read(path, max)?),
            Self::Folder(folder) => {
                let file = folder.join(path);
                if !file.is_file() {
                    return Ok(None);
                }
                if fs::metadata(&file)?.len() > max {
                    return fail(format!("{path} is too large"));
                }
                Ok(Some(fs::read(file)?))
            }
        }
    }

    fn list(&self, path: &str) -> Result<Vec<String>, MarketError> {
        match self {
            Self::Git(snapshot) => Ok(snapshot.list(path)?),
            Self::Folder(folder) => {
                let Ok(children) = fs::read_dir(folder.join(path)) else {
                    return Ok(Vec::new());
                };
                let mut names: Vec<String> = children
                    .filter_map(Result::ok)
                    .filter(|child| child.file_type().is_ok_and(|kind| kind.is_file()))
                    .map(|child| child.file_name().to_string_lossy().into_owned())
                    .collect();
                names.sort();
                Ok(names)
            }
        }
    }
}

/// The files of one plugin in a catalogue being written.
enum Files {
    /// A folder of a marketplace or plugin repository.
    Origin(Origin, String),
    /// An unpacked package.
    Folder(PathBuf),
}

impl Files {
    fn join(folder: &str, path: &str) -> String {
        if folder.is_empty() {
            path.to_owned()
        } else {
            format!("{folder}/{path}")
        }
    }

    fn read(&self, path: &str, max: u64) -> Result<Option<Vec<u8>>, MarketError> {
        match self {
            Self::Origin(origin, folder) => origin.read(&Self::join(folder, path), max),
            Self::Folder(folder) => Origin::Folder(folder.clone()).read(path, max),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<String>, MarketError> {
        match self {
            Self::Origin(origin, folder) => origin.list(&Self::join(folder, path)),
            Self::Folder(folder) => Origin::Folder(folder.clone()).list(path),
        }
    }

    /// Copies the file at `path` into `target` as `<stem>.<its extension>`.
    fn copy(
        &self,
        path: &str,
        target: &Path,
        stem: &str,
        max: u64,
    ) -> Result<Option<PathBuf>, MarketError> {
        let Ok(path) = repository_path(path) else {
            return Ok(None);
        };
        let Some(bytes) = self.read(&path, max).ok().flatten() else {
            return Ok(None);
        };
        let name = match Path::new(&path).extension() {
            Some(extension) => format!("{stem}.{}", extension.to_string_lossy()),
            None => stem.to_owned(),
        };
        fs::create_dir_all(target)?;
        let file = target.join(name);
        fs::write(&file, bytes)?;
        Ok(Some(file))
    }
}

/// A catalogue entry with what `manifest` says, without assets.
fn catalogue_entry(
    manifest: &Manifest,
    source: EntrySource,
    package: Option<PackageRef>,
) -> CatalogueEntry {
    CatalogueEntry {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        description: manifest.description.clone(),
        author: manifest.author.clone(),
        license: manifest.license.clone(),
        categories: manifest.categories.clone(),
        platforms: manifest.platforms.clone(),
        engine: manifest.engine.clone(),
        capabilities: manifest.capabilities.clone(),
        commands: manifest
            .commands
            .iter()
            .map(|command| CatalogueCommand {
                name: command.name.clone(),
                title: command.title.clone(),
                mode: command.mode,
                description: command.description.clone(),
            })
            .collect(),
        widgets: manifest
            .widgets
            .iter()
            .map(|widget| CatalogueWidget {
                name: widget.name.clone(),
                title: widget.title.clone(),
            })
            .collect(),
        icon: None,
        readme: None,
        screenshots: Vec::new(),
        source,
        package,
        featured: false,
        updated: None,
    }
}

/// A plugin's icon, README and screenshots, copied into the cache.
struct Assets {
    icon: Option<PathBuf>,
    readme: Option<PathBuf>,
    screenshots: Vec<PathBuf>,
}

/// Copies a plugin's icon, README and screenshots into `folder`.
fn copy_assets(files: &Files, icon: Option<&str>, folder: &Path) -> Result<Assets, MarketError> {
    let icon = match icon {
        Some(icon) => files.copy(icon, folder, "icon", MAX_IMAGE_BYTES)?,
        None => None,
    };
    let readme = files.copy("README.md", folder, "README", MAX_README_BYTES)?;
    let mut screenshots = Vec::new();
    for name in files.list("metadata")?.into_iter().take(MAX_SCREENSHOTS) {
        let image = Path::new(&name).extension().is_some_and(|extension| {
            ["png", "jpg", "jpeg", "webp", "gif"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        });
        if image
            && let Some(copied) = files.copy(
                &format!("metadata/{name}"),
                folder,
                &format!("screenshot-{}", screenshots.len() + 1),
                MAX_IMAGE_BYTES,
            )?
        {
            screenshots.push(copied);
        }
    }
    Ok(Assets {
        icon,
        readme,
        screenshots,
    })
}

fn read_manifest(origin: &Origin, folder: &str) -> Result<Manifest, MarketError> {
    let path = Files::join(folder, MANIFEST_FILE);
    let Some(bytes) = origin.read(&path, 256 * 1024)? else {
        return fail(format!("{path} is missing"));
    };
    Manifest::parse(&String::from_utf8_lossy(&bytes))
        .map_err(|error| MarketError(format!("{path}: {error}")))
}

/// How a plugin's capabilities change from `granted` to `declared`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilityDiff {
    /// Capabilities that are new or wider: the user must approve them.
    pub added: Vec<CapabilityInfo>,
    /// Keys no longer declared.
    pub removed: Vec<String>,
}

/// Compares what was approved with what a new version declares (EXT-3): a key is added
/// when `granted` does not cover everything `declared` lists under it.
pub fn capability_diff(granted: &Capabilities, declared: &Capabilities) -> CapabilityDiff {
    let declared_info = declared.describe();
    let added = declared_info
        .iter()
        .filter(|info| !spellbar_broker::key_covered(declared, granted, info.key))
        .cloned()
        .collect();
    let removed = granted
        .describe()
        .iter()
        .filter(|info| !declared_info.iter().any(|now| now.key == info.key))
        .map(|info| info.key.to_owned())
        .collect();
    CapabilityDiff { added, removed }
}

#[path = "market_themes.rs"]
mod themes;
pub use themes::{InstalledTheme, ThemeDetail, ThemeListing};

#[cfg(test)]
#[path = "market_tests.rs"]
mod tests;
