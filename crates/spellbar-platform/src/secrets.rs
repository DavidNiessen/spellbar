//! Secrets in the operating system's credential store: the Keychain on macOS, the Credential
//! Manager on Windows, and the Secret Service (the desktop keyring or wallet) on Linux.
//!
//! Secrets are binary and named within a service, so several apps (or brands of this one) can
//! keep separate entries.

use std::fmt;

use crate::{Error, Result};

/// A service's entries in the credential store.
#[derive(Clone, PartialEq, Eq)]
pub struct Secrets {
    service: String,
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secrets")
            .field("service", &self.service)
            .finish()
    }
}

impl Secrets {
    /// The entries of `service`, such as the app's name.
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    /// The secret named `name`, or `None` when there is none.
    ///
    /// Fails with [`Error::Unsupported`] when no credential store is available, for example
    /// on a Linux system without a Secret Service.
    pub fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        match self.entry(name)?.get_secret() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(store_error("read a secret", &err)),
        }
    }

    /// Stores `secret` under `name`, replacing an earlier one.
    pub fn set(&self, name: &str, secret: &[u8]) -> Result<()> {
        self.entry(name)?
            .set_secret(secret)
            .map_err(|err| store_error("store a secret", &err))
    }

    /// Deletes the secret named `name`. Deleting a missing secret succeeds.
    pub fn delete(&self, name: &str) -> Result<()> {
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(store_error("delete a secret", &err)),
        }
    }

    fn entry(&self, name: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(&self.service, name)
            .map_err(|err| store_error("open the credential store", &err))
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
