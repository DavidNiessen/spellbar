//! Themes in the store (EXT-10): the themes of every marketplace, a theme's page with its
//! file for the live preview, and installing, updating and uninstalling themes. A theme is
//! data the windows read, so installing asks for no approval: it is checked against the
//! catalogue's SHA-256 and the theme rules, and its windows apply it once the user picks it.

use spellbar_market::{InstalledTheme, ThemeDetail, ThemeListing};
use tauri::{AppHandle, State};

use super::{StoreTrust, blocking, data_url, failed, plugin_id, store_of, trust};
use crate::error::CommandError;
use crate::state::AppState;
use crate::themes;

/// A theme in the store.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoreTheme {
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
    /// What it looks like.
    pub description: String,
    /// Who made it.
    pub author: String,
    /// Its licence.
    pub license: Option<String>,
    /// Meant for people who need more contrast.
    pub high_contrast: bool,
    /// `light`, `dark` or both.
    pub appearances: Vec<String>,
    /// Panel, text, accent and selection per appearance, for its card.
    pub swatches: Vec<Vec<String>>,
    /// The installed version, from any marketplace.
    pub installed: Option<String>,
    /// Whether the installed copy came from this marketplace.
    pub installed_here: bool,
    /// Whether the listed version is newer than the installed one from here.
    pub update: bool,
    /// When this version was published.
    pub updated: Option<String>,
}

/// A theme's page in the store.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StoreThemeDetail {
    /// The listing.
    pub listing: StoreTheme,
    /// How far to trust it.
    pub trust: StoreTrust,
    /// Its README as Markdown.
    pub readme: Option<String>,
    /// Its screenshots as `data:` URLs.
    pub screenshots: Vec<String>,
    /// Where it comes from.
    pub source: String,
    /// The theme file, for the preview.
    pub text: String,
}

/// An installed theme, as `plugins.lock` records it.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct InstalledThemeInfo {
    /// Its ID.
    pub id: String,
    /// Its version.
    pub version: String,
    /// Its marketplace, or `None` once that marketplace was removed.
    pub marketplace: Option<String>,
    /// Where it came from.
    pub source: String,
    /// The commit or checksum installed.
    pub pinned: String,
    /// A newer version its marketplace lists.
    pub update: Option<String>,
    /// Its file is gone.
    pub missing: bool,
}

pub(super) fn theme(listing: ThemeListing) -> StoreTheme {
    let entry = listing.entry;
    StoreTheme {
        marketplace: listing.marketplace,
        marketplace_title: listing.marketplace_title,
        id: entry.id.to_string(),
        name: entry.name,
        version: entry.version.to_string(),
        description: entry.description,
        author: entry.author,
        license: entry.license,
        high_contrast: entry.high_contrast,
        appearances: entry.appearances,
        swatches: entry.swatches,
        installed: listing.installed,
        installed_here: listing.installed_here,
        update: listing.update,
        updated: entry.updated,
    }
}

fn detail(detail: ThemeDetail) -> StoreThemeDetail {
    StoreThemeDetail {
        trust: trust(&detail.trust),
        readme: detail.readme,
        screenshots: detail
            .screenshots
            .iter()
            .filter_map(|path| data_url(path))
            .collect(),
        source: detail.source,
        text: detail.text,
        listing: theme(detail.listing),
    }
}

fn installed(info: InstalledTheme) -> InstalledThemeInfo {
    InstalledThemeInfo {
        id: info.id.to_string(),
        version: info.version,
        marketplace: info.marketplace,
        source: info.source,
        pinned: info.pinned,
        update: info.update,
        missing: info.missing,
    }
}

/// A theme's page: README, screenshots and its file for the preview.
#[tauri::command]
pub async fn store_theme_detail(
    state: State<'_, AppState>,
    marketplace: String,
    id: String,
) -> Result<StoreThemeDetail, CommandError> {
    let store = store_of(&state)?;
    let id = plugin_id(&id)?;
    blocking(move || {
        store
            .market
            .theme_detail(&marketplace, &id)
            .map(detail)
            .map_err(failed)
    })
    .await
}

/// Installs a theme of a marketplace, or updates it to the listed version.
#[tauri::command]
pub async fn store_install_theme(
    app: AppHandle,
    state: State<'_, AppState>,
    marketplace: String,
    id: String,
) -> Result<InstalledThemeInfo, CommandError> {
    let store = store_of(&state)?;
    let id = plugin_id(&id)?;
    blocking(move || {
        let info = store
            .market
            .install_theme(&marketplace, &id)
            .map(installed)
            .map_err(failed)?;
        themes::changed(&app);
        super::changed(&app);
        Ok(info)
    })
    .await
}

/// Uninstalls a theme. When it was in use, the default theme takes its place.
#[tauri::command]
pub async fn store_uninstall_theme(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), CommandError> {
    let store = store_of(&state)?;
    let id = plugin_id(&id)?;
    blocking(move || {
        store.market.uninstall_theme(&id).map_err(failed)?;
        themes::forget_if_in_use(&app, id.as_str());
        themes::changed(&app);
        super::changed(&app);
        Ok(())
    })
    .await
}

/// The installed themes, by ID.
#[tauri::command]
pub async fn store_installed_themes(
    state: State<'_, AppState>,
) -> Result<Vec<InstalledThemeInfo>, CommandError> {
    let store = store_of(&state)?;
    blocking(move || {
        Ok(store
            .market
            .installed_themes()
            .into_iter()
            .map(installed)
            .collect())
    })
    .await
}
