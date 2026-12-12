//! Definitions in the desktop app (DICT-1, BAR-4): the system's dictionary where there is
//! one, and downloading the open dictionary into the data folder.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spellbar_builtins::dictionary::{Dictionary, DictionaryHost, DictionaryProvider};
use spellbar_core::SearchEngine;

/// The folder in the data folder that holds the downloaded dictionary.
const FOLDER: &str = "dictionary";
/// The most a dictionary download may be, well above the real size.
const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;
/// How often a download tells of its progress, in bytes.
const PROGRESS_STEP: u64 = 256 * 1024;

/// Registers Define Word and definitions in root search.
pub fn start(engine: &SearchEngine, data_dir: &Path) -> Arc<Dictionary> {
    let dictionary = Dictionary::new(Arc::new(DesktopHost), data_dir.join(FOLDER));
    engine.register(Arc::new(DictionaryProvider::new(&dictionary)));
    dictionary
}

/// Asks the operating system for definitions and downloads over HTTPS.
struct DesktopHost;

impl DictionaryHost for DesktopHost {
    fn system_definition(&self, word: &str) -> Option<String> {
        spellbar_platform::dictionary::define(word)
            .inspect_err(|error| log::debug!("the system dictionary failed: {error}"))
            .ok()
            .flatten()
    }

    fn download(&self, url: &str, progress: &dyn Fn(u64, Option<u64>)) -> Result<Vec<u8>, String> {
        let failed = |error: &dyn std::fmt::Display| {
            log::warn!("downloading the dictionary failed: {error}");
            "The dictionary could not be downloaded. Check the internet connection and try again."
                .to_owned()
        };
        let mut response = agent().get(url).call().map_err(|error| failed(&error))?;
        let total = response.body().content_length();
        if total.is_some_and(|total| total > MAX_DOWNLOAD) {
            return Err(failed(&"the file is larger than expected"));
        }
        let mut reader = response
            .body_mut()
            .with_config()
            .limit(MAX_DOWNLOAD)
            .reader();
        let mut bytes = Vec::with_capacity(usize::try_from(total.unwrap_or(0)).unwrap_or_default());
        let mut buffer = vec![0; 64 * 1024];
        let mut reported = 0;
        loop {
            let read = reader.read(&mut buffer).map_err(|error| failed(&error))?;
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..read]);
            let received = bytes.len() as u64;
            if received - reported >= PROGRESS_STEP {
                reported = received;
                progress(received, total);
            }
        }
        progress(bytes.len() as u64, total);
        Ok(bytes)
    }
}

/// An HTTP client that checks certificates the way the operating system does and honours
/// the proxy in the environment.
#[expect(
    deprecated,
    reason = "ring lacks post-quantum key exchange; the download is public and its checksum is fixed"
)]
fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_mins(10)))
        .user_agent(concat!("Spellbar/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}
