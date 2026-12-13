//! The store (EXT-7, EXT-12, EXT-13): the official marketplace and the ones the user added,
//! installs, updates and removals, in Settings › Store.
//!
//! [`spellbar_market::Market`] does the work; this module opens it, refreshes marketplaces
//! now and then, keeps plugins their marketplace revoked from loading, loads plugins again
//! after a change, and gives the settings window its commands. Nothing here touches the
//! network unless the user opened the store or added a marketplace.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use spellbar_broker::Broker;
use spellbar_builtins::plugins::Plugins;
use spellbar_core::providers::Command;
use spellbar_core::{ActionContext, ActionError, ActionOutcome, Icon, Outcome};
use spellbar_market::{
    HttpFetcher, InstallPlan, InstalledInfo, Listing, ListingDetail, Market, MarketPaths,
    MarketplaceInfo, OFFICIAL, OfficialSource, Trust,
};
use spellbar_plugin::{CapabilityInfo, PluginId};
use tauri::{AppHandle, Manager, State};
use tauri_specta::Event as _;

use crate::error::CommandError;
use crate::state::AppState;

/// The settings page of the store.
pub const PAGE: &str = "store";
/// How often added marketplaces are fetched again while the app runs.
const REFRESH_EVERY: Duration = Duration::from_hours(24);
/// How long after the start the first refresh waits, to stay out of the way of startup.
const FIRST_REFRESH: Duration = Duration::from_mins(2);
/// The largest screenshot sent to the window.
const MAX_SCREENSHOT: u64 = 4 * 1024 * 1024;
/// Debug builds only: the official catalogue's URL or path, for trying the store locally.
#[cfg(debug_assertions)]
const OFFICIAL_INDEX_ENV: &str = "SPELLBAR_OFFICIAL_INDEX";
/// Debug builds only: the minisign public key the official catalogue is checked against.
#[cfg(debug_assertions)]
const OFFICIAL_KEY_ENV: &str = "SPELLBAR_OFFICIAL_KEY";

#[path = "store_themes.rs"]
pub mod themes;
use themes::StoreTheme;

/// The store as the app runs it.
#[derive(Debug)]
pub struct StoreRuntime {
    /// The store.
    pub market: Arc<Market>,
    broker: Arc<Broker>,
    /// Whether the official catalogue was fetched since the app started.
    official_fetched: AtomicBool,
}

/// Where the store should open next: set by links, taken by the window.
static TARGET: Mutex<Option<StoreTarget>> = Mutex::new(None);

/// Opens the store with its files in the app's data and cache folders.
pub fn start(
    app: &AppHandle,
    broker: Arc<Broker>,
) -> Result<Arc<StoreRuntime>, Box<dyn std::error::Error>> {
    spellbar_market::install_tls_provider();
    let paths = MarketPaths {
        plugins: app
            .path()
            .app_data_dir()?
            .join(crate::plugins::INSTALLED_FOLDER),
        cache: app.path().app_cache_dir()?.join("store"),
        themes: app
            .path()
            .app_data_dir()?
            .join(crate::themes::THEMES_FOLDER),
    };
    std::fs::create_dir_all(&paths.plugins)?;
    let market = Market::new(
        paths,
        official_source(),
        Arc::clone(&broker),
        Arc::new(HttpFetcher::new(concat!(
            "Spellbar/",
            env!("CARGO_PKG_VERSION")
        ))),
    );
    Ok(Arc::new(StoreRuntime {
        market: Arc::new(market),
        broker,
        official_fetched: AtomicBool::new(false),
    }))
}

fn official_source() -> OfficialSource {
    #[allow(unused_mut, reason = "changed in debug builds only")]
    let mut source = OfficialSource::default();
    #[cfg(debug_assertions)]
    {
        if let Some(url) = std::env::var_os(OFFICIAL_INDEX_ENV) {
            source.index_url = url.to_string_lossy().into_owned();
        }
        if let Some(key) = std::env::var_os(OFFICIAL_KEY_ENV) {
            let key = key.to_string_lossy();
            match spellbar_market::signature::TrustedKeys::parse([&*key]) {
                Ok(keys) => source.keys = keys,
                Err(error) => log::warn!("{OFFICIAL_KEY_ENV}: {error}"),
            }
        }
    }
    source
}

/// Keeps revoked plugins from loading, and from now on refreshes marketplaces once a day
/// and installs the updates that ask for nothing new where the user turned that on.
pub fn watch(app: &AppHandle, store: &Arc<StoreRuntime>, plugins: &Plugins) {
    plugins.set_blocked(store.market.revoked());
    let app = app.clone();
    let store = Arc::clone(store);
    let plugins = plugins.clone();
    let spawned = std::thread::Builder::new()
        .name("store-refresh".into())
        .spawn(move || {
            std::thread::sleep(FIRST_REFRESH);
            loop {
                for (name, result) in store.market.refresh_due(REFRESH_EVERY) {
                    if let Err(error) = result {
                        log::warn!("could not refresh marketplace {name}: {error}");
                    }
                }
                let updated = store.market.auto_update();
                if !updated.is_empty() {
                    log::info!("updated {} plugins on their own", updated.len());
                }
                plugins.set_blocked(store.market.revoked());
                if !updated.is_empty() {
                    plugins.reload();
                }
                changed(&app);
                std::thread::sleep(REFRESH_EVERY);
            }
        });
    if let Err(error) = spawned {
        log::warn!("marketplaces are not refreshed on their own: {error}");
    }
}

/// The root search command that opens the store.
pub fn store_command(app: &AppHandle) -> Command {
    let app = app.clone();
    Command::new(
        "store",
        "Store",
        move |_: &str, _: &ActionContext| -> Result<Outcome, ActionError> {
            let app = app.clone();
            std::thread::spawn(move || open(&app, None, None));
            Ok(ActionOutcome::Close.into())
        },
    )
    .with_subtitle("Spellbar")
    .with_icon(Icon::Glyph {
        name: "store".into(),
    })
    .with_keywords(&[
        "store",
        "extensions",
        "plugins",
        "install",
        "marketplace",
        "browse",
        "update",
    ])
}

/// Opens the store in Settings, at a marketplace or a plugin when given.
pub fn open(app: &AppHandle, marketplace: Option<String>, plugin: Option<String>) {
    let target = StoreTarget {
        marketplace,
        plugin,
    };
    *TARGET.lock().unwrap_or_else(PoisonError::into_inner) = Some(target.clone());
    crate::settings::open(app, Some(PAGE));
    // An open store page takes it now; one that opens takes it when it loads.
    if let Err(error) = (StoreTargetChanged(target)).emit_to(app, crate::settings::LABEL) {
        log::debug!("no store page to tell: {error}");
    }
}

/// Tells the settings window that what the store shows changed.
fn changed(app: &AppHandle) {
    if let Err(error) = StoreChanged.emit_to(app, crate::settings::LABEL) {
        log::debug!("no store page to tell: {error}");
    }
}

// --- What the window sees -------------------------------------------------------------

/// Where the store should open.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoreTarget {
    /// A marketplace's name.
    pub marketplace: Option<String>,
    /// A plugin's ID.
    pub plugin: Option<String>,
}

/// A link asked the store to show something; take it with `store_take_target`.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct StoreTargetChanged(pub StoreTarget);

/// Marketplaces were refreshed or plugins installed in the background.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct StoreChanged;

/// A marketplace, for the store's tabs and its settings.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoreMarketplace {
    /// Its name, as links name it.
    pub name: String,
    /// Its title.
    pub title: String,
    /// What it is.
    pub description: String,
    /// Who runs it.
    pub owner: String,
    /// Where it comes from.
    pub source: String,
    /// The official marketplace: reviewed and signed.
    pub official: bool,
    /// How many plugins it lists.
    pub plugins: u32,
    /// The commit its catalogue was read at.
    pub commit: Option<String>,
    /// When it was last fetched, in milliseconds since the Unix epoch.
    pub fetched_at: Option<f64>,
    /// Why its last refresh failed, or entries it left out.
    pub problems: Vec<String>,
    /// Whether updates that ask for nothing new install on their own.
    pub auto_update: bool,
}

/// How far to trust a plugin.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum StoreTrustKind {
    /// The official marketplace.
    Official,
    /// A marketplace the user added.
    Marketplace,
    /// Installed straight from a source.
    Direct,
}

/// How far to trust a plugin, for the user.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoreTrust {
    /// Which kind.
    pub kind: StoreTrustKind,
    /// The marketplace's title, if any.
    pub title: Option<String>,
}

/// A capability in words.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoreCapability {
    /// The manifest key.
    pub key: String,
    /// One sentence for the user.
    pub summary: String,
    /// Worth a warning.
    pub warning: bool,
}

/// A plugin in the store's list.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts the window shows as badges"
)]
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoreListing {
    /// Its marketplace.
    pub marketplace: String,
    /// That marketplace's title.
    pub marketplace_title: String,
    /// Its ID.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The listed version.
    pub version: String,
    /// What it does.
    pub description: String,
    /// Who made it.
    pub author: String,
    /// Its categories, as manifests spell them.
    pub categories: Vec<String>,
    /// Its icon.
    pub icon: Icon,
    /// The installed version, from any source.
    pub installed: Option<String>,
    /// Whether the installed copy came from this marketplace.
    pub installed_here: bool,
    /// Whether the listed version is newer than the installed one from here.
    pub update: bool,
    /// Why the listed version was withdrawn, if it was.
    pub revoked: Option<String>,
    /// Why it cannot be installed here.
    pub incompatible: Option<String>,
    /// Shown first.
    pub featured: bool,
    /// Asks for something worth a warning.
    pub warning: bool,
}

/// A command of a listed plugin.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoreCommand {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// `view`, `no-view`, `background` or `tray`.
    pub mode: String,
    /// What it does.
    pub description: Option<String>,
}

/// A plugin's page in the store.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoreDetail {
    /// The listing.
    pub listing: StoreListing,
    /// How far to trust it.
    pub trust: StoreTrust,
    /// Its README as Markdown.
    pub readme: Option<String>,
    /// Its screenshots as `data:` URLs.
    pub screenshots: Vec<String>,
    /// What it may do.
    pub capabilities: Vec<StoreCapability>,
    /// Its commands.
    pub commands: Vec<StoreCommand>,
    /// Where it comes from.
    pub source: String,
    /// Its license.
    pub license: Option<String>,
    /// When it was published.
    pub updated: Option<String>,
}

/// The store's list.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoreCatalogue {
    /// The marketplaces.
    pub marketplaces: Vec<StoreMarketplace>,
    /// Every listing of every marketplace.
    pub listings: Vec<StoreListing>,
    /// The categories with listings.
    pub categories: Vec<String>,
    /// Every theme of every marketplace.
    pub themes: Vec<StoreTheme>,
}

/// What an install or update will do; the user agrees with `store_install`.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StorePlan {
    /// Pass it to `store_install` or `store_cancel`.
    pub token: String,
    /// The plugin's ID.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The version to install.
    pub version: String,
    /// Who made it.
    pub author: String,
    /// The installed version, for an update.
    pub installed_version: Option<String>,
    /// The marketplace, or `None` for a direct install.
    pub marketplace: Option<String>,
    /// How far to trust it.
    pub trust: StoreTrust,
    /// Where it comes from.
    pub source: String,
    /// The git commit installed.
    pub commit: Option<String>,
    /// The package's SHA-256.
    pub sha256: Option<String>,
    /// Whether the official build attestation was checked.
    pub attested: bool,
    /// Everything it may do once installed.
    pub capabilities: Vec<StoreCapability>,
    /// What is new or wider than what the user allowed before.
    pub added: Vec<StoreCapability>,
    /// What the new version no longer asks for.
    pub removed: Vec<String>,
    /// The source of the copy from elsewhere this replaces.
    pub replaces: Option<String>,
}

/// An installed plugin, as `plugins.lock` records it.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugin {
    /// Its ID.
    pub id: String,
    /// Its version.
    pub version: String,
    /// Its marketplace, or `None` for a direct install.
    pub marketplace: Option<String>,
    /// Where it came from.
    pub source: String,
    /// The commit or checksum installed.
    pub pinned: String,
    /// A newer version its marketplace lists.
    pub update: Option<String>,
    /// Why its marketplace withdrew this version.
    pub revoked: Option<String>,
    /// Its folder is gone.
    pub missing: bool,
}

fn capabilities(infos: &[CapabilityInfo]) -> Vec<StoreCapability> {
    infos
        .iter()
        .map(|info| StoreCapability {
            key: info.key.to_owned(),
            summary: info.summary.clone(),
            warning: info.warning,
        })
        .collect()
}

fn trust(trust: &Trust) -> StoreTrust {
    match trust {
        Trust::Official => StoreTrust {
            kind: StoreTrustKind::Official,
            title: Some("Spellbar".into()),
        },
        Trust::Marketplace { title, .. } => StoreTrust {
            kind: StoreTrustKind::Marketplace,
            title: Some(title.clone()),
        },
        Trust::Direct => StoreTrust {
            kind: StoreTrustKind::Direct,
            title: None,
        },
    }
}

fn category_name<T: Serialize>(category: &T) -> String {
    serde_json::to_value(category)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[expect(
    clippy::cast_precision_loss,
    reason = "milliseconds since 1970 fit a double exactly for ages"
)]
fn marketplace(info: MarketplaceInfo, auto_update: bool) -> StoreMarketplace {
    StoreMarketplace {
        name: info.name,
        title: info.title,
        description: info.description,
        owner: info.owner,
        source: info.source,
        official: info.official,
        plugins: u32::try_from(info.plugins).unwrap_or(u32::MAX),
        commit: info.commit,
        fetched_at: info.fetched_at.map(|ms| ms as f64),
        problems: info.problems,
        auto_update,
    }
}

fn listing(listing: Listing) -> StoreListing {
    let entry = listing.entry;
    StoreListing {
        marketplace: listing.marketplace,
        marketplace_title: listing.marketplace_title,
        id: entry.id.to_string(),
        name: entry.name,
        version: entry.version.to_string(),
        description: entry.description,
        author: entry.author,
        categories: entry.categories.iter().map(category_name).collect(),
        icon: listing.icon.map_or_else(
            || Icon::Glyph {
                name: "blocks".into(),
            },
            |path| Icon::Image {
                path: path.to_string_lossy().into_owned(),
            },
        ),
        installed: listing.installed,
        installed_here: listing.installed_here,
        update: listing.update,
        revoked: listing.revoked,
        incompatible: listing.incompatible,
        featured: entry.featured,
        warning: entry
            .capabilities
            .describe()
            .iter()
            .any(|capability| capability.warning),
    }
}

fn detail(detail: ListingDetail) -> StoreDetail {
    let entry = &detail.listing.entry;
    let commands = entry
        .commands
        .iter()
        .map(|command| StoreCommand {
            name: command.name.clone(),
            title: command.title.clone(),
            mode: command.mode.as_str().to_owned(),
            description: command.description.clone(),
        })
        .collect();
    let license = entry.license.clone();
    let updated = entry.updated.clone();
    StoreDetail {
        trust: trust(&detail.trust),
        readme: detail.readme,
        screenshots: detail
            .screenshots
            .iter()
            .filter_map(|path| data_url(path))
            .collect(),
        capabilities: capabilities(&detail.capabilities),
        commands,
        source: detail.source,
        license,
        updated,
        listing: listing(detail.listing),
    }
}

/// A screenshot as a `data:` URL, if it is a picture of a kind webviews show.
fn data_url(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_string_lossy().to_ascii_lowercase();
    let mime = match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return None,
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_SCREENSHOT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_SCREENSHOT {
        return None;
    }
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

fn plan(plan: InstallPlan) -> StorePlan {
    StorePlan {
        token: plan.token.to_string(),
        id: plan.id.to_string(),
        name: plan.name,
        version: plan.version,
        author: plan.author,
        installed_version: plan.installed_version,
        marketplace: plan.marketplace,
        trust: trust(&plan.trust),
        source: plan.source,
        commit: plan.commit,
        sha256: plan.sha256,
        attested: plan.attested,
        capabilities: capabilities(&plan.capabilities),
        added: capabilities(&plan.added),
        removed: plan.removed,
        replaces: plan.replaces,
    }
}

fn installed(info: InstalledInfo) -> InstalledPlugin {
    InstalledPlugin {
        id: info.id.to_string(),
        version: info.version,
        marketplace: info.marketplace,
        source: info.source,
        pinned: info.pinned,
        update: info.update,
        revoked: info.revoked,
        missing: info.missing,
    }
}

// --- Commands -------------------------------------------------------------------------

fn store_of(state: &AppState) -> Result<Arc<StoreRuntime>, CommandError> {
    state
        .store
        .clone()
        .ok_or_else(|| CommandError::Unsupported("The store is not available".into()))
}

fn plugin_id(id: &str) -> Result<PluginId, CommandError> {
    PluginId::parse(id).map_err(CommandError::InvalidArgument)
}

fn token(token: &str) -> Result<u64, CommandError> {
    token
        .parse()
        .map_err(|_| CommandError::InvalidArgument(format!("not an install: {token}")))
}

fn failed(error: impl std::fmt::Display) -> CommandError {
    CommandError::Failed(error.to_string())
}

/// Where relative paths typed into the store start: the home folder.
fn base(app: &AppHandle) -> PathBuf {
    app.path().home_dir().unwrap_or_default()
}

/// Runs blocking store work off the async runtime's threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(failed)?
}

impl StoreRuntime {
    fn marketplaces(&self) -> Vec<StoreMarketplace> {
        let lock = self.broker.plugins_lock();
        self.market
            .marketplaces()
            .into_iter()
            .map(|info| {
                let auto = lock
                    .marketplaces
                    .get(&info.name)
                    .is_some_and(|record| record.auto_update);
                marketplace(info, auto)
            })
            .collect()
    }
}

/// Loads the plugins again after an install or removal, minding revocations.
fn plugins_changed(app: &AppHandle, store: &StoreRuntime) {
    if let Some(plugins) = app
        .try_state::<AppState>()
        .and_then(|state| state.plugins.clone())
    {
        plugins.set_blocked(store.market.revoked());
        plugins.reload();
    }
}

/// The marketplaces and their listings. The first call after the app started fetches the
/// official catalogue: it is fetched only once someone opens the store.
#[tauri::command]
pub async fn store_catalogue(
    state: State<'_, AppState>,
    refresh: bool,
) -> Result<StoreCatalogue, CommandError> {
    let store = store_of(&state)?;
    blocking(move || {
        if refresh || !store.official_fetched.swap(true, Ordering::Relaxed) {
            if let Err(error) = store.market.refresh(OFFICIAL) {
                log::warn!("could not fetch the official marketplace: {error}");
            }
            store.market.fetch_icons();
        }
        Ok(StoreCatalogue {
            marketplaces: store.marketplaces(),
            listings: store.market.listings().into_iter().map(listing).collect(),
            categories: store
                .market
                .categories()
                .iter()
                .map(category_name)
                .collect(),
            themes: store
                .market
                .theme_listings()
                .into_iter()
                .map(themes::theme)
                .collect(),
        })
    })
    .await
}

/// A plugin's page: README, screenshots, capabilities and commands.
#[tauri::command]
pub async fn store_detail(
    state: State<'_, AppState>,
    marketplace: String,
    id: String,
) -> Result<StoreDetail, CommandError> {
    let store = store_of(&state)?;
    let id = plugin_id(&id)?;
    blocking(move || {
        store
            .market
            .detail(&marketplace, &id)
            .map(detail)
            .map_err(failed)
    })
    .await
}

/// Adds a marketplace: a git URL, `owner/repo` on GitHub, or a folder.
#[tauri::command]
pub async fn store_add_marketplace(
    app: AppHandle,
    state: State<'_, AppState>,
    source: String,
) -> Result<StoreMarketplace, CommandError> {
    let store = store_of(&state)?;
    let base = base(&app);
    blocking(move || {
        store
            .market
            .add_marketplace(source.trim(), &base)
            .map(|info| marketplace(info, false))
            .map_err(failed)
    })
    .await
}

/// Removes an added marketplace; its plugins are uninstalled when `uninstall`, and kept as
/// direct installs otherwise.
#[tauri::command]
pub async fn store_remove_marketplace(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    uninstall: bool,
) -> Result<(), CommandError> {
    let store = store_of(&state)?;
    let plugins = state.plugins.clone();
    blocking(move || {
        let removed = store
            .market
            .remove_marketplace(&name, uninstall)
            .map_err(failed)?;
        if let Some(plugins) = &plugins {
            for id in &removed {
                if let Err(error) = plugins.clear_data(id) {
                    log::warn!("could not clear the data of {id}: {error}");
                }
            }
        }
        plugins_changed(&app, &store);
        Ok(())
    })
    .await
}

/// Fetches a marketplace again, or every one when `name` is `null`.
#[tauri::command]
pub async fn store_refresh(
    app: AppHandle,
    state: State<'_, AppState>,
    name: Option<String>,
) -> Result<Vec<StoreMarketplace>, CommandError> {
    let store = store_of(&state)?;
    blocking(move || {
        match name {
            Some(name) => {
                store.market.refresh(&name).map_err(failed)?;
            }
            None => {
                for (name, result) in store.market.refresh_due(Duration::ZERO) {
                    if let Err(error) = result {
                        log::warn!("could not refresh marketplace {name}: {error}");
                    }
                }
            }
        }
        store.market.fetch_icons();
        if let Some(plugins) = app
            .try_state::<AppState>()
            .and_then(|state| state.plugins.clone())
        {
            plugins.set_blocked(store.market.revoked());
        }
        Ok(store.marketplaces())
    })
    .await
}

/// Turns automatic updates of a marketplace's plugins on or off. Updates that ask for more
/// always wait for the user.
#[tauri::command]
pub async fn store_set_auto_update(
    state: State<'_, AppState>,
    name: String,
    on: bool,
) -> Result<(), CommandError> {
    let store = store_of(&state)?;
    blocking(move || store.market.set_auto_update(&name, on).map_err(failed)).await
}

/// Downloads and checks a plugin of a marketplace, and says what installing it means.
#[tauri::command]
pub async fn store_prepare(
    state: State<'_, AppState>,
    marketplace: String,
    id: String,
) -> Result<StorePlan, CommandError> {
    let store = store_of(&state)?;
    let id = plugin_id(&id)?;
    blocking(move || {
        store
            .market
            .prepare(&marketplace, &id)
            .map(plan)
            .map_err(failed)
    })
    .await
}

/// Downloads and checks a plugin from a git repository, a folder or a `.spellbar` package.
#[tauri::command]
pub async fn store_prepare_direct(
    app: AppHandle,
    state: State<'_, AppState>,
    source: String,
) -> Result<StorePlan, CommandError> {
    let store = store_of(&state)?;
    let base = base(&app);
    blocking(move || {
        store
            .market
            .prepare_direct(source.trim(), &base)
            .map(plan)
            .map_err(failed)
    })
    .await
}

/// Prepares updating an installed plugin from where it came from.
#[tauri::command]
pub async fn store_prepare_update(
    state: State<'_, AppState>,
    id: String,
) -> Result<StorePlan, CommandError> {
    let store = store_of(&state)?;
    let id = plugin_id(&id)?;
    blocking(move || store.market.prepare_update(&id).map(plan).map_err(failed)).await
}

/// The user said no to a prepared install.
#[tauri::command]
pub async fn store_cancel(state: State<'_, AppState>, token: String) -> Result<(), CommandError> {
    let store = store_of(&state)?;
    let token = self::token(&token)?;
    blocking(move || {
        store.market.cancel(token);
        Ok(())
    })
    .await
}

/// The user agreed: installs the prepared plugin, allows what it declares, records it in
/// `plugins.lock` and loads it.
#[tauri::command]
pub async fn store_install(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> Result<StorePlan, CommandError> {
    let store = store_of(&state)?;
    let token = self::token(&token)?;
    blocking(move || {
        let installed = store.market.commit(token).map(plan).map_err(failed)?;
        plugins_changed(&app, &store);
        Ok(installed)
    })
    .await
}

/// Uninstalls a plugin and forgets what it was allowed; deletes what it stored when
/// `clear_data`.
#[tauri::command]
pub async fn store_uninstall(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    clear_data: bool,
) -> Result<(), CommandError> {
    let store = store_of(&state)?;
    let plugins = state.plugins.clone();
    let id = plugin_id(&id)?;
    blocking(move || {
        store.market.uninstall(&id).map_err(failed)?;
        if clear_data && let Some(plugins) = &plugins {
            plugins.clear_data(&id).map_err(failed)?;
        }
        plugins_changed(&app, &store);
        Ok(())
    })
    .await
}

/// The installed plugins, for Settings › Extensions.
#[tauri::command]
pub async fn store_installed(
    state: State<'_, AppState>,
) -> Result<Vec<InstalledPlugin>, CommandError> {
    let store = store_of(&state)?;
    blocking(move || {
        Ok(store
            .market
            .installed()
            .into_iter()
            .map(installed)
            .collect())
    })
    .await
}

/// Where a link asked the store to open, once.
#[tauri::command]
pub fn store_take_target() -> Option<StoreTarget> {
    TARGET.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// Revoked plugins by ID, for tests of the wiring.
#[cfg(test)]
fn blocked(store: &StoreRuntime) -> std::collections::BTreeMap<PluginId, String> {
    store.market.revoked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_are_taken_once() {
        *TARGET.lock().unwrap_or_else(PoisonError::into_inner) = Some(StoreTarget {
            marketplace: Some("spellbar".into()),
            plugin: Some("acme.hello".into()),
        });
        assert_eq!(
            store_take_target().and_then(|target| target.plugin),
            Some("acme.hello".into())
        );
        assert_eq!(store_take_target(), None);
    }

    #[test]
    fn screenshots_become_data_urls() {
        let dir = tempfile::tempdir().expect("tempdir");
        let png = dir.path().join("a.png");
        std::fs::write(&png, b"\x89PNG").expect("write");
        assert_eq!(
            data_url(&png).as_deref(),
            Some("data:image/png;base64,iVBORw==")
        );
        let svg = dir.path().join("a.svg");
        std::fs::write(&svg, b"<svg/>").expect("write");
        assert_eq!(data_url(&svg), None);
    }

    #[test]
    fn categories_are_spelled_as_in_manifests() {
        assert_eq!(
            category_name(&spellbar_plugin::manifest::Category::DeveloperTools),
            "developer-tools"
        );
    }

    #[test]
    fn the_store_opens_without_network() {
        let dir = tempfile::tempdir().expect("tempdir");
        let broker = Arc::new(Broker::open(dir.path(), dir.path().into()).expect("broker"));
        let market = Market::new(
            MarketPaths {
                plugins: dir.path().join("plugins"),
                cache: dir.path().join("cache"),
                themes: dir.path().join("themes"),
            },
            OfficialSource::default(),
            Arc::clone(&broker),
            Arc::new(spellbar_market::LocalFetcher),
        );
        let store = StoreRuntime {
            market: Arc::new(market),
            broker,
            official_fetched: AtomicBool::new(false),
        };
        let marketplaces = store.marketplaces();
        assert_eq!(marketplaces.len(), 1);
        assert!(marketplaces[0].official);
        assert!(blocked(&store).is_empty());
    }
}
