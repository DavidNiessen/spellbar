//! Secrets in the operating system's credential store: the Keychain on macOS, the Credential
//! Manager on Windows, and the Secret Service (the desktop keyring or wallet) on Linux.
//!
//! Secrets are binary and named within a service, so several apps (or brands of this one) can
//! keep separate entries.
//!
//! Where there is no credential store (a Linux session without a Secret Service), secrets
//! opened [`with_file`](Secrets::with_file) are kept in an encrypted file instead, whose key
//! is in a file only the user can read; see [`file`]. A secret is looked for in both places,
//! so one kept in the file while the credential store was away is still found once it is
//! back, and moves there when it is next stored.

mod file;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::{Error, Result};

use self::file::SecretFile;

/// Where secrets are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Storage {
    /// In the operating system's credential store.
    CredentialStore,
    /// In an encrypted file, because there is no credential store.
    EncryptedFile,
    /// Nowhere: there is no credential store and no file to fall back to.
    Unavailable,
}

/// A service's entries in the credential store.
#[derive(Clone)]
pub struct Secrets {
    service: String,
    /// Where secrets go when there is no credential store.
    file: Option<Arc<SecretFile>>,
    /// Whether the credential store answers, asked once.
    available: Arc<OnceLock<bool>>,
}

impl PartialEq for Secrets {
    fn eq(&self, other: &Self) -> bool {
        self.service == other.service && self.file_path() == other.file_path()
    }
}

impl Eq for Secrets {}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secrets")
            .field("service", &self.service)
            .field("file", &self.file_path())
            .finish_non_exhaustive()
    }
}

impl Secrets {
    /// The entries of `service`, such as the app's name, in the credential store only.
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            file: None,
            available: Arc::new(OnceLock::new()),
        }
    }

    /// The entries of `service`, kept in an encrypted file in `dir` (`secrets.enc`, its key in
    /// `secrets.key`) when there is no credential store.
    pub fn with_file(service: impl Into<String>, dir: &Path) -> Self {
        Self {
            file: Some(Arc::new(SecretFile::in_dir(dir))),
            ..Self::new(service)
        }
    }

    /// The encrypted file secrets fall back to, if any.
    pub fn file_path(&self) -> Option<PathBuf> {
        self.file.as_ref().map(|file| file.path().to_owned())
    }

    /// Where secrets stored now are kept. Asks the credential store once.
    pub fn storage(&self) -> Storage {
        let available = *self.available.get_or_init(|| {
            match self
                .entry("storage-check")
                .and_then(|entry| match entry.get_secret() {
                    Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
                    Err(err) => Err(store_error("read a secret", &err)),
                }) {
                Err(Error::Unsupported(reason)) => {
                    log::info!("no credential store: {reason}");
                    false
                }
                _ => true,
            }
        });
        match (available, &self.file) {
            (true, _) => Storage::CredentialStore,
            (false, Some(_)) => Storage::EncryptedFile,
            (false, None) => Storage::Unavailable,
        }
    }

    /// The secret named `name`, or `None` when there is none.
    ///
    /// Fails with [`Error::Unsupported`] when no credential store is available and there is
    /// no file to fall back to, for example on a Linux system without a Secret Service.
    pub fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let stored = match self.entry(name).and_then(|entry| match entry.get_secret() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(store_error("read a secret", &err)),
        }) {
            Ok(Some(secret)) => return Ok(Some(secret)),
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        };
        match (&self.file, stored) {
            (Some(file), Ok(None) | Err(Error::Unsupported(_))) => file
                .get(name)
                .map_err(|err| file_error("read a secret", &err)),
            (_, stored) => stored,
        }
    }

    /// Stores `secret` under `name`, replacing an earlier one: in the credential store, or in
    /// the encrypted file when there is none.
    pub fn set(&self, name: &str, secret: &[u8]) -> Result<()> {
        let stored = self.entry(name).and_then(|entry| {
            entry
                .set_secret(secret)
                .map_err(|err| store_error("store a secret", &err))
        });
        match (&self.file, stored) {
            // A copy kept while the credential store was away would outlive the new one.
            (Some(file), Ok(())) => file
                .delete(name)
                .map_err(|err| file_error("delete a secret", &err)),
            (Some(file), Err(Error::Unsupported(reason))) => {
                log::debug!("no credential store ({reason}); keeping {name} in the secrets file");
                file.set(name, secret)
                    .map_err(|err| file_error("store a secret", &err))
            }
            (_, stored) => stored,
        }
    }

    /// Deletes the secret named `name`, wherever it is. Deleting a missing secret succeeds.
    pub fn delete(&self, name: &str) -> Result<()> {
        let deleted = self
            .entry(name)
            .and_then(|entry| match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(err) => Err(store_error("delete a secret", &err)),
            });
        match (&self.file, deleted) {
            (Some(file), Ok(()) | Err(Error::Unsupported(_))) => file
                .delete(name)
                .map_err(|err| file_error("delete a secret", &err)),
            (_, deleted) => deleted,
        }
    }

    fn entry(&self, name: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(&self.service, name)
            .map_err(|err| store_error("open the credential store", &err))
    }
}

fn file_error(api: &'static str, err: &std::io::Error) -> Error {
    Error::Os {
        api,
        message: format!("the secrets file: {err}"),
    }
}

fn store_error(api: &'static str, err: &keyring::Error) -> Error {
    match err {
        keyring::Error::NoDefaultStore
        | keyring::Error::NoStorageAccess(_)
        | keyring::Error::PlatformFailure(_) => {
            Error::unsupported(format!("the credential store ({api}): {err}"))
        }
        _ => Error::Os {
            api,
            message: err.to_string(),
        },
    }
}
