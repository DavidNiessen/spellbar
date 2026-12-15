//! The app's secrets: the API keys of AI providers and the `password` preferences of plugins.
//!
//! They are kept in the operating system's credential store. Where there is none (a Linux
//! session without a Secret Service), they are kept in an encrypted file in the data folder,
//! `secrets.enc`, whose key is in `secrets.key`, a file only the user can read: the way the
//! clipboard history keeps its key there. Settings says so beside the fields that take them.

use std::path::Path;
use std::sync::OnceLock;

use spellbar_platform::secrets::{Secrets, Storage};
use tauri::{AppHandle, Runtime};

/// The secrets, shared, so the credential store is asked about once and the file is written
/// by one writer.
static SECRETS: OnceLock<Secrets> = OnceLock::new();

/// The app's secrets, kept in `data_dir` when there is no credential store.
pub fn app_secrets<R: Runtime>(app: &AppHandle<R>, data_dir: &Path) -> Secrets {
    SECRETS
        .get_or_init(|| Secrets::with_file(app.config().identifier.clone(), data_dir))
        .clone()
}

/// Whether secrets stored now go to the encrypted file, because there is no credential store.
pub fn in_file() -> bool {
    SECRETS
        .get()
        .is_some_and(|secrets| secrets.storage() == Storage::EncryptedFile)
}
