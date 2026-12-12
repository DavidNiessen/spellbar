//! Themes in the store (EXT-10): listing the themes of every marketplace, a theme's page,
//! and installing, updating and uninstalling themes.
//!
//! A theme is one file, `theme.json`, which the app reads as data: it runs nothing and asks
//! for nothing, so installing needs no approval step. When a marketplace is refreshed each
//! listed theme's file is read (from the marketplace's repository, from the pinned
//! repository the entry names, or from the URL of a `bundle` entry, which for themes is the
//! `theme.json` itself), checked with [`check_theme`] and copied into the catalogue's folder
//! with its README and screenshots and its SHA-256. The official catalogue lists the same
//! for every theme, signed with the catalogue. Installing reads that copy, checks its
//! SHA-256 and the theme again, writes it to the themes folder (`<id>/theme.json`) and
//! records it under `[themes]` in `plugins.lock`.

use super::{
    EntrySource, Files, Loaded, LockedSource, Market, MarketError, Origin, PackageRef, PathBuf,
    PinnedSource, PluginSource, Resolved, Serialize, Trust, Version, copy_assets,
    describe_entry_source, describe_locked, display_url, fail, fs, github_url, is_repository,
    local_path, lock, now_ms, repository_path, resolve_location, sha256_hex, short,
};
use crate::MARKETPLACE_FILE;
use crate::formats::{CatalogueTheme, ThemeEntry};
use crate::source::GitSource;
use crate::theme::{MAX_THEME_BYTES, THEME_FILE, check_theme};
use spellbar_broker::Install;
use spellbar_plugin::PluginId;
use std::path::Path;

/// A theme in the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeListing {
    /// The marketplace it is listed in.
    pub marketplace: String,
    /// That marketplace's title.
    pub marketplace_title: String,
    /// What the catalogue says.
    pub entry: CatalogueTheme,
    /// The installed version, if installed (from any marketplace).
    pub installed: Option<String>,
    /// Whether the installed copy came from this listing's marketplace.
    pub installed_here: bool,
    /// Whether this listing is newer than the installed copy from the same marketplace.
    pub update: bool,
}

/// A theme with everything its page shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeDetail {
    /// The listing.
    pub listing: ThemeListing,
    /// How far to trust it.
    pub trust: Trust,
    /// Its README as Markdown.
    pub readme: Option<String>,
    /// Screenshots on this computer.
    pub screenshots: Vec<PathBuf>,
    /// Where it comes from, for people.
    pub source: String,
    /// The theme file's text, checked against the catalogue's SHA-256, for the preview.
    pub text: String,
}

/// An installed theme, as `plugins.lock` records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledTheme {
    /// Its ID.
    pub id: PluginId,
    /// Its version.
    pub version: String,
    /// Its marketplace, or `None` once that marketplace was removed.
    pub marketplace: Option<String>,
    /// Where it came from, for people.
    pub source: String,
    /// The commit or checksum installed.
    pub pinned: String,
    /// Its file.
    pub file: PathBuf,
    /// A newer version its marketplace lists.
    pub update: Option<String>,
    /// Whether its file is missing (the lock came from another computer).
    pub missing: bool,
}

/// A listed theme's folder (with its README and screenshots) or none, where it comes from,
/// and the file when it was downloaded on its own.
type ThemeFiles = (Option<Files>, EntrySource, Option<Vec<u8>>);

impl Market {
    /// The folder of installed themes, for the app to read them from.
    pub fn themes_folder(&self) -> &Path {
        &self.paths.themes
    }

    /// Reads one theme of a marketplace manifest into a catalogue entry, copying its file,
    /// README and screenshots to `assets`.
    pub(super) fn read_theme_entry(
        &self,
        origin: &Origin,
        entry: &ThemeEntry,
        assets: &Path,
    ) -> Result<CatalogueTheme, MarketError> {
        let (files, source, downloaded) = self.theme_files(origin, entry)?;
        let bytes = match (downloaded, &files) {
            (Some(bytes), _) => bytes,
            (None, Some(files)) => files
                .read(THEME_FILE, MAX_THEME_BYTES)?
                .ok_or_else(|| MarketError(format!("{THEME_FILE} is missing")))?,
            (None, None) => return fail(format!("{THEME_FILE} is missing")),
        };
        let text = String::from_utf8(bytes)
            .map_err(|_| MarketError(format!("{THEME_FILE} is not UTF-8 text")))?;
        let info = check_theme(&text)
            .map_err(|problems| MarketError(format!("{THEME_FILE}: {}", problems.join("; "))))?;
        if info.id != entry.id {
            return fail(format!(
                "its {THEME_FILE} has the ID {}, not {}",
                info.id, entry.id
            ));
        }
        let version = Version::parse(&info.version)
            .map_err(|error| MarketError(format!("{THEME_FILE}: version: {error}")))?;
        let folder = assets.join("themes").join(entry.id.as_str());
        fs::create_dir_all(&folder)?;
        let file = folder.join(THEME_FILE);
        fs::write(&file, &text)?;
        let relative = |path: &Path| -> String {
            path.strip_prefix(assets)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/")
        };
        let (readme, screenshots) = match &files {
            Some(files) => {
                let copied = copy_assets(files, None, &folder)?;
                (
                    copied.readme.as_deref().map(relative),
                    copied
                        .screenshots
                        .iter()
                        .map(|path| relative(path))
                        .collect(),
                )
            }
            None => (None, Vec::new()),
        };
        Ok(CatalogueTheme {
            id: info.id,
            name: info.name,
            version,
            description: info.description,
            author: info.author,
            license: info.license,
            high_contrast: info.high_contrast,
            appearances: info.appearances,
            swatches: info.swatches,
            file: PackageRef {
                url: relative(&file),
                sha256: sha256_hex(text.as_bytes()),
                size: Some(text.len() as u64),
                attestation: None,
            },
            readme,
            screenshots,
            source,
            updated: None,
        })
    }

    /// Where a listed theme's files are: a folder (with its README and screenshots), or
    /// the downloaded file of a `bundle` entry.
    fn theme_files(
        &self,
        origin: &Origin,
        entry: &ThemeEntry,
    ) -> Result<ThemeFiles, MarketError> {
        let pinned = |url: String, reference: Option<&String>, commit: Option<&String>| GitSource {
            url,
            reference: reference.cloned(),
            commit: commit.cloned(),
        };
        Ok(match &entry.source {
            PluginSource::Path(path) => {
                let path = repository_path(path).map_err(MarketError)?;
                let source = EntrySource::Path {
                    path: path.clone(),
                    commit: origin.commit(),
                };
                (Some(Files::Origin(origin.clone(), path)), source, None)
            }
            PluginSource::Pinned(PinnedSource::Github {
                repo,
                reference,
                commit,
                path,
            }) => {
                let url = github_url(repo).map_err(|error| MarketError(error.0))?;
                let (files, source) = self.pinned_files(
                    pinned(url, reference.as_ref(), commit.as_ref()),
                    path.as_ref(),
                )?;
                (Some(files), source, None)
            }
            PluginSource::Pinned(PinnedSource::Git {
                url,
                reference,
                commit,
                path,
            }) => {
                let (files, source) = self.pinned_files(
                    pinned(url.clone(), reference.as_ref(), commit.as_ref()),
                    path.as_ref(),
                )?;
                (Some(files), source, None)
            }
            PluginSource::Pinned(PinnedSource::Bundle { url, sha256 }) => {
                let url = match origin {
                    Origin::Folder(folder) if !url.contains("://") => {
                        resolve_location(&folder.join(MARKETPLACE_FILE).to_string_lossy(), url)
                    }
                    _ if !url.contains("://") => {
                        return fail("a theme file in a git marketplace needs an https:// URL");
                    }
                    _ => url.clone(),
                };
                let bytes = self
                    .fetcher
                    .get(&url, MAX_THEME_BYTES)
                    .map_err(MarketError)?;
                let actual = sha256_hex(&bytes);
                if !actual.eq_ignore_ascii_case(sha256) {
                    return fail(format!(
                        "{}: the theme file's SHA-256 is {actual}, not {sha256}",
                        display_url(&url)
                    ));
                }
                (None, EntrySource::Bundle { url }, Some(bytes))
            }
        })
    }

    /// Every theme of every marketplace, by name.
    pub fn theme_listings(&self) -> Vec<ThemeListing> {
        let lock_file = self.broker.plugins_lock();
        let loaded = lock(&self.loaded);
        let mut out: Vec<ThemeListing> = loaded
            .iter()
            .flat_map(|(name, marketplace)| {
                marketplace
                    .catalogue
                    .themes
                    .iter()
                    .map(|entry| theme_listing(name, marketplace, entry, &lock_file))
                    .collect::<Vec<_>>()
            })
            .collect();
        out.sort_by(|a, b| {
            a.entry
                .name
                .to_lowercase()
                .cmp(&b.entry.name.to_lowercase())
                .then_with(|| a.marketplace.cmp(&b.marketplace))
        });
        out
    }

    fn loaded_theme(
        &self,
        marketplace: &str,
        id: &PluginId,
    ) -> Result<(Loaded, CatalogueTheme), MarketError> {
        let loaded = lock(&self.loaded).get(marketplace).cloned();
        let Some(loaded) = loaded else {
            return fail(format!("There is no marketplace named \"{marketplace}\""));
        };
        let Some(entry) = loaded
            .catalogue
            .themes
            .iter()
            .find(|entry| &entry.id == id)
            .cloned()
        else {
            return fail(format!("{marketplace} does not list the theme {id}"));
        };
        Ok((loaded, entry))
    }

    /// The text of a listed theme's file, checked against the catalogue's SHA-256.
    fn theme_text(&self, loaded: &Loaded, entry: &CatalogueTheme) -> Result<String, MarketError> {
        let url = resolve_location(&loaded.base, &entry.file.url);
        let bytes = self
            .fetcher
            .get(&url, MAX_THEME_BYTES)
            .map_err(MarketError)?;
        let actual = sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(&entry.file.sha256) {
            return fail(format!(
                "{}: the theme file's SHA-256 is {actual}, not {}",
                display_url(&url),
                entry.file.sha256
            ));
        }
        String::from_utf8(bytes).map_err(|_| MarketError(format!("{THEME_FILE} is not UTF-8 text")))
    }

    /// The store page of theme `id` in `marketplace`, with its file for the preview.
    pub fn theme_detail(
        &self,
        marketplace: &str,
        id: &PluginId,
    ) -> Result<ThemeDetail, MarketError> {
        let (loaded, entry) = self.loaded_theme(marketplace, id)?;
        let text = self.theme_text(&loaded, &entry)?;
        let readme = entry
            .readme
            .as_ref()
            .and_then(|readme| self.fetch_asset(&loaded, readme, super::MAX_README_BYTES))
            .and_then(|path| fs::read_to_string(path).ok());
        let screenshots = entry
            .screenshots
            .iter()
            .filter_map(|shot| self.fetch_asset(&loaded, shot, super::MAX_IMAGE_BYTES))
            .collect();
        let lock_file = self.broker.plugins_lock();
        Ok(ThemeDetail {
            listing: theme_listing(marketplace, &loaded, &entry, &lock_file),
            trust: self.trust(marketplace),
            readme,
            screenshots,
            source: describe_entry_source(&entry.source),
            text,
        })
    }

    /// Installs (or updates to) theme `id` from `marketplace`.
    pub fn install_theme(
        &self,
        marketplace: &str,
        id: &PluginId,
    ) -> Result<InstalledTheme, MarketError> {
        let (loaded, entry) = self.loaded_theme(marketplace, id)?;
        let text = self.theme_text(&loaded, &entry)?;
        let info = check_theme(&text)
            .map_err(|problems| MarketError(format!("{THEME_FILE}: {}", problems.join("; "))))?;
        if &info.id != id {
            return fail(format!("its {THEME_FILE} has the ID {}, not {id}", info.id));
        }
        let source = self.locked_theme_source(marketplace, &loaded, &entry.source);
        let commit = match &entry.source {
            EntrySource::Path { commit, .. } | EntrySource::Git { commit, .. } => commit.clone(),
            EntrySource::Bundle { .. } => None,
        };

        // Write next to the installed copy and swap, so a failure leaves the old one.
        fs::create_dir_all(&self.paths.themes)?;
        let staging = self
            .paths
            .themes
            .join(format!(".staging-{id}-{}", now_ms()));
        fs::create_dir_all(&staging)?;
        let written = fs::write(staging.join(THEME_FILE), &text);
        if let Err(error) = written {
            let _ = fs::remove_dir_all(&staging);
            return Err(error.into());
        }
        let folder = self.paths.themes.join(id.as_str());
        if folder.exists() {
            let aside = self
                .paths
                .themes
                .join(format!(".removed-{id}-{}", now_ms()));
            fs::rename(&folder, &aside)?;
            let _ = fs::remove_dir_all(&aside);
        }
        fs::rename(&staging, &folder)?;
        let install = Install {
            version: info.version.clone(),
            installed_at: now_ms(),
            marketplace: Some(marketplace.to_owned()),
            source,
            resolved: Resolved {
                commit,
                sha256: Some(entry.file.sha256.clone()),
                tree_sha256: None,
            },
            auto_update: false,
        };
        self.broker.update_lock(|lock_file| {
            lock_file.themes.insert(id.clone(), install);
        })?;
        self.installed_themes()
            .into_iter()
            .find(|installed| &installed.id == id)
            .ok_or_else(|| MarketError(format!("{id} was not recorded")))
    }

    /// Where a listed theme comes from, concrete enough to fetch it again.
    fn locked_theme_source(
        &self,
        marketplace: &str,
        loaded: &Loaded,
        source: &EntrySource,
    ) -> LockedSource {
        match source {
            EntrySource::Path { path, .. } => {
                let record = self
                    .broker
                    .plugins_lock()
                    .marketplaces
                    .get(marketplace)
                    .cloned();
                match record {
                    Some(record) => match local_path(&record.url) {
                        Some(folder) if !is_repository(&folder) => LockedSource::Path {
                            path: folder.join(path).to_string_lossy().into_owned(),
                        },
                        _ => LockedSource::Git {
                            url: record.url,
                            reference: record.reference,
                            path: Some(path.clone()),
                        },
                    },
                    // The official marketplace: its repository, as the catalogue names it.
                    None => LockedSource::Git {
                        url: loaded
                            .catalogue
                            .marketplace
                            .repository
                            .clone()
                            .unwrap_or_else(|| loaded.base.clone()),
                        reference: None,
                        path: Some(path.clone()),
                    },
                }
            }
            EntrySource::Git {
                url,
                reference,
                path,
                ..
            } => LockedSource::Git {
                url: url.clone(),
                reference: reference.clone(),
                path: path.clone(),
            },
            EntrySource::Bundle { url } => LockedSource::Bundle { url: url.clone() },
        }
    }

    /// Uninstalls theme `id`: removes its folder and its lock entry.
    pub fn uninstall_theme(&self, id: &PluginId) -> Result<(), MarketError> {
        if !self.broker.plugins_lock().themes.contains_key(id) {
            return fail(format!("The theme {id} is not installed"));
        }
        let folder = self.paths.themes.join(id.as_str());
        if folder.exists() {
            let aside = self
                .paths
                .themes
                .join(format!(".removed-{id}-{}", now_ms()));
            fs::rename(&folder, &aside)?;
            let _ = fs::remove_dir_all(&aside);
        }
        self.broker.update_lock(|lock_file| {
            lock_file.themes.remove(id);
        })?;
        Ok(())
    }

    /// The installed themes, by ID.
    pub fn installed_themes(&self) -> Vec<InstalledTheme> {
        let lock_file = self.broker.plugins_lock();
        let loaded = lock(&self.loaded);
        lock_file
            .themes
            .iter()
            .map(|(id, install)| {
                let listed = install
                    .marketplace
                    .as_ref()
                    .and_then(|name| loaded.get(name))
                    .and_then(|loaded| {
                        loaded.catalogue.themes.iter().find(|entry| &entry.id == id)
                    });
                let update = listed
                    .filter(|entry| {
                        Version::parse(&install.version)
                            .is_ok_and(|version| entry.version > version)
                    })
                    .map(|entry| entry.version.to_string());
                let file = self.paths.themes.join(id.as_str()).join(THEME_FILE);
                InstalledTheme {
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
                    missing: !file.is_file(),
                    file,
                    update,
                }
            })
            .collect()
    }

    /// Removes staging folders a crash left in the themes folder.
    pub(super) fn clean_theme_staging(&self) {
        let Ok(children) = fs::read_dir(&self.paths.themes) else {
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
}

fn theme_listing(
    name: &str,
    marketplace: &Loaded,
    entry: &CatalogueTheme,
    lock_file: &spellbar_broker::PluginsLock,
) -> ThemeListing {
    let installed = lock_file.themes.get(&entry.id);
    let installed_here =
        installed.is_some_and(|install| install.marketplace.as_deref() == Some(name));
    let update = installed_here
        && installed.is_some_and(|install| {
            Version::parse(&install.version).is_ok_and(|version| entry.version > version)
        });
    ThemeListing {
        marketplace: name.to_owned(),
        marketplace_title: marketplace.catalogue.marketplace.title.clone(),
        entry: entry.clone(),
        installed: installed.map(|install| install.version.clone()),
        installed_here,
        update,
    }
}
