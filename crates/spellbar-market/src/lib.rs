//! Marketplaces (extensions spec, section 7; EXT-7, EXT-12, EXT-13).
//!
//! - [`formats`]: `spellbar-marketplace.json` (what a marketplace's owner writes) and
//!   `index.json` (the catalogue a marketplace publishes, and what the store shows).
//! - [`source`]: what a person types to add a marketplace or install a plugin, and the
//!   sources a catalogue entry names.
//! - [`git`]: the built-in git client (gitoxide): shallow clones pinned to a commit.
//! - [`package`]: `.spellbar` packages and plugin folders: unpacking, hashing.
//! - [`signature`]: minisign signatures of catalogues and build attestations.
//! - [`market`]: the store: marketplaces, listings, installs, updates and uninstalls,
//!   recorded in `plugins.lock` through the broker.
//! - [`theme`]: theme files (EXT-10) and the rules a theme meets to be installed or saved.

#![warn(missing_docs)]

pub mod formats;
pub mod git;
pub mod market;
pub mod package;
pub mod signature;
pub mod source;
pub mod theme;

#[cfg(test)]
mod schema_tests;

pub use market::{
    CapabilityDiff, Fetcher, HttpFetcher, InstallPlan, InstalledInfo, InstalledTheme, Listing,
    ListingDetail, LocalFetcher, Market, MarketError, MarketPaths, MarketplaceInfo, OfficialSource,
    ThemeDetail, ThemeListing, Trust, capability_diff,
};

/// The file at the root of a marketplace.
pub const MARKETPLACE_FILE: &str = "spellbar-marketplace.json";
/// The catalogue a marketplace publishes.
pub const CATALOGUE_FILE: &str = "index.json";
/// The extension of plugin packages.
pub const PACKAGE_EXTENSION: &str = ".spellbar";
/// The official marketplace's name.
pub const OFFICIAL: &str = "spellbar";
/// The name a copy of the official marketplace (a fork or checkout of its repository) is
/// added under.
pub const OFFICIAL_COPY: &str = "spellbar-copy";

/// Makes ring the TLS provider of the process (the one the app ships), for the HTTP
/// clients that ask for the default.
#[expect(
    deprecated,
    reason = "ring is the TLS provider the app ships; it lacks only post-quantum key exchange"
)]
pub fn install_tls_provider() {
    // Fails only when a provider is installed already, which is as good.
    let _ = rustls::crypto::ring::default_provider().install_default();
}
