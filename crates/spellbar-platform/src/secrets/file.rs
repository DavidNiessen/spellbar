//! Secrets in an encrypted file, for systems without a credential store (a Linux session
//! without a Secret Service).
//!
//! The secrets are one JSON object, encrypted as a whole with XChaCha20-Poly1305 under a
//! random 24-byte nonce that is new on every write. The 32-byte key lives in a file of its own
//! that only the user can read, beside the secrets, the same way the clipboard history keeps
//! its key there: that protects the secrets as well as the user's account does, which is what
//! any app data gets on such a system, and keeps them out of backups and synced folders that
//! take the encrypted file without its key.
//!
//! Every change writes a new file next to the old one and renames it over, so a crash leaves
//! either the old secrets or the new ones.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

/// Length of the key.
const KEY_LEN: usize = 32;
/// Length of the nonce stored before the ciphertext.
const NONCE_LEN: usize = 24;
/// The first byte of the file: its format.
const VERSION: u8 = 1;
/// What the ciphertext is bound to, so the key cannot be used for anything else.
const CONTEXT: &[u8] = b"Spellbar secrets file v1";

/// The secrets, by name.
type Values = BTreeMap<String, Vec<u8>>;

/// An encrypted file of secrets and the file of its key.
#[derive(Debug)]
pub(super) struct SecretFile {
    path: PathBuf,
    key_path: PathBuf,
    /// Writes are read, changed and written whole, one at a time.
    lock: Mutex<()>,
}

impl SecretFile {
    /// The secrets in `dir`: `secrets.enc`, with its key in `secrets.key`.
    pub(super) fn in_dir(dir: &Path) -> Self {
        Self {
            path: dir.join("secrets.enc"),
            key_path: dir.join("secrets.key"),
            lock: Mutex::new(()),
        }
    }

    /// The path of the encrypted file.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// The secret named `name`.
    pub(super) fn get(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self.read()?.remove(name))
    }

    /// Stores `secret` under `name`.
    pub(super) fn set(&self, name: &str, secret: &[u8]) -> io::Result<()> {
        self.edit(|values| {
            values.insert(name.to_owned(), secret.to_vec());
        })
    }

    /// Deletes the secret named `name`, if there is one.
    pub(super) fn delete(&self, name: &str) -> io::Result<()> {
        self.edit(|values| {
            values.remove(name);
        })
    }

    fn edit(&self, change: impl FnOnce(&mut Values)) -> io::Result<()> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut values = self.read()?;
        let before = values.clone();
        change(&mut values);
        if values == before {
            return Ok(());
        }
        if values.is_empty() {
            return remove_if_present(&self.path);
        }
        self.write(&values)
    }

    /// The secrets; none when there is no file yet.
    fn read(&self) -> io::Result<Values> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Values::new()),
            Err(error) => return Err(error),
        };
        let Some(key) = self.read_key()? else {
            return Err(io::Error::other(format!(
                "{} cannot be read: its key file {} is missing",
                self.path.display(),
                self.key_path.display()
            )));
        };
        let plaintext = Zeroizing::new(decrypt(&key, &bytes).ok_or_else(|| {
            io::Error::other(format!(
                "{} cannot be decrypted with {}",
                self.path.display(),
                self.key_path.display()
            ))
        })?);
        serde_json::from_slice(&plaintext).map_err(io::Error::other)
    }

    fn write(&self, values: &Values) -> io::Result<()> {
        let key = match self.read_key()? {
            Some(key) => key,
            None => self.make_key()?,
        };
        let plaintext = Zeroizing::new(serde_json::to_vec(values).map_err(io::Error::other)?);
        let sealed = encrypt(&key, &plaintext)?;
        let temporary = self.path.with_extension("enc.new");
        write_private(&temporary, &sealed, false)?;
        fs::rename(&temporary, &self.path).inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })
    }

    fn read_key(&self) -> io::Result<Option<Zeroizing<[u8; KEY_LEN]>>> {
        match fs::read(&self.key_path) {
            Ok(bytes) => {
                let bytes = Zeroizing::new(bytes);
                let key: [u8; KEY_LEN] = bytes.as_slice().try_into().map_err(|_| {
                    io::Error::other(format!("{} has the wrong length", self.key_path.display()))
                })?;
                Ok(Some(Zeroizing::new(key)))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Makes a key and its file. Fails rather than replace a key file that appeared meanwhile.
    fn make_key(&self) -> io::Result<Zeroizing<[u8; KEY_LEN]>> {
        let mut key = Zeroizing::new([0; KEY_LEN]);
        getrandom::fill(key.as_mut_slice()).map_err(io::Error::other)?;
        write_private(&self.key_path, key.as_slice(), true)?;
        Ok(key)
    }
}

/// Writes `bytes` to a file only the user can read; with `new`, only if there is none yet.
fn write_private(path: &Path, bytes: &[u8], new: bool) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true);
    if new {
        options.create_new(true);
    } else {
        options.create(true).truncate(true);
    }
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .inspect_err(|_| {
            // Never leave a partial file behind.
            let _ = fs::remove_file(path);
        })
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// The version byte, the nonce and the ciphertext with its tag.
fn encrypt(key: &[u8; KEY_LEN], plaintext: &[u8]) -> io::Result<Vec<u8>> {
    let mut nonce = [0; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(io::Error::other)?;
    let cipher = XChaCha20Poly1305::new(key.into());
    let ciphertext = cipher
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plaintext,
                aad: CONTEXT,
            },
        )
        .map_err(|_| io::Error::other("the secrets could not be encrypted"))?;
    let mut sealed = Vec::with_capacity(1 + NONCE_LEN + ciphertext.len());
    sealed.push(VERSION);
    sealed.extend_from_slice(&nonce);
    sealed.extend_from_slice(&ciphertext);
    Ok(sealed)
}

/// The plaintext, or `None` for another format, a damaged file or another key.
fn decrypt(key: &[u8; KEY_LEN], sealed: &[u8]) -> Option<Vec<u8>> {
    let (&version, rest) = sealed.split_first()?;
    if version != VERSION || rest.len() < NONCE_LEN {
        return None;
    }
    let (nonce, ciphertext) = rest.split_at(NONCE_LEN);
    let nonce = <&XNonce>::try_from(nonce).ok()?;
    XChaCha20Poly1305::new(key.into())
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad: CONTEXT,
            },
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_secrets_encrypted_with_a_private_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = SecretFile::in_dir(dir.path());
        assert_eq!(file.get("token").expect("get"), None);
        file.set("token", b"s3cret-value").expect("set");
        file.set("other", b"two").expect("set");
        assert_eq!(
            file.get("token").expect("get").as_deref(),
            Some(&b"s3cret-value"[..])
        );

        // Nothing of the secret is in the file, and the key is the user's alone.
        let sealed = fs::read(dir.path().join("secrets.enc")).expect("file");
        assert!(!sealed.windows(6).any(|window| window == b"s3cret"));
        assert!(!sealed.windows(5).any(|window| window == b"token"));
        #[cfg(unix)]
        for name in ["secrets.enc", "secrets.key"] {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(dir.path().join(name))
                .expect("meta")
                .permissions();
            assert_eq!(mode.mode() & 0o777, 0o600, "{name}");
        }

        // Another instance reads them; deleting the last one removes the file.
        let again = SecretFile::in_dir(dir.path());
        assert_eq!(
            again.get("other").expect("get").as_deref(),
            Some(&b"two"[..])
        );
        again.delete("token").expect("delete");
        again.delete("missing").expect("delete");
        assert_eq!(file.get("token").expect("get"), None);
        again.delete("other").expect("delete");
        assert!(!dir.path().join("secrets.enc").exists());
        // The key stays for the next secret.
        assert!(dir.path().join("secrets.key").exists());
        again.set("next", b"3").expect("set");
        assert_eq!(file.get("next").expect("get").as_deref(), Some(&b"3"[..]));
    }

    #[test]
    fn a_damaged_file_or_a_lost_key_is_an_error_not_an_empty_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = SecretFile::in_dir(dir.path());
        file.set("token", b"value").expect("set");
        let path = dir.path().join("secrets.enc");
        let mut sealed = fs::read(&path).expect("file");
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        fs::write(&path, &sealed).expect("damage");
        assert!(file.get("token").is_err());
        // A change does not silently drop what cannot be read.
        assert!(file.set("other", b"x").is_err());

        fs::remove_file(&path).expect("remove");
        file.set("token", b"value").expect("set");
        fs::remove_file(dir.path().join("secrets.key")).expect("remove key");
        assert!(file.get("token").is_err());
    }
}
