//! Clipboard history: its encryption key, the watcher, and putting clips back.
//!
//! The history's key lives in the OS credential store. Where there is none (a Linux system
//! without a Secret Service), it lives in a key file readable only by the user, next to the
//! database; that protects the history as well as the user's account does, which is what any
//! app data gets there.
//!
//! A key is never replaced while an existing history might still be opened with it: only
//! when the credential store says there is no key at all (it was deleted, or the user moved
//! to a new keyring) does the app start a new, empty history. When the credential store fails
//! for any other reason, clipboard history stays off until the next start.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spellbar_builtins::clipboard::{ClipboardOutput, ClipboardService};
use spellbar_platform::clipboard::Contents;
use spellbar_platform::secrets::Secrets;
use spellbar_store::{ClipboardHistory, ClipboardKey, ClipboardOptions, Store};
use tauri::AppHandle;
use zeroize::Zeroizing;

use crate::bar;
use crate::output::Output;

/// Name of the key's entry in the credential store.
const KEY_ENTRY: &str = "clipboard-key";
/// File name of the key where there is no credential store.
const KEY_FILE: &str = "clipboard.key";
/// How often old clips are pruned (retention applies to clips not copied for a while).
const PRUNE_INTERVAL: Duration = Duration::from_hours(1);

/// Where a key came from, which decides what to do when it does not open the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyOrigin {
    /// An existing key.
    Existing,
    /// Made now because the credential store had no key: a history made with an earlier key
    /// cannot be read any more and is started over.
    NewInCredentialStore,
    /// Made now in a key file because there is no credential store: a history made with an
    /// earlier key may belong to a credential store that is only unavailable right now, so it
    /// is kept and clipboard history stays off.
    NewInFile,
}

/// Opens the clipboard history with its key, making a key on first use. Returns `None`, after
/// logging why, when the history cannot be opened.
pub fn open_history(store: &Store, secrets: &Secrets, data_dir: &Path) -> Option<ClipboardHistory> {
    let key_file = data_dir.join(KEY_FILE);
    let (key, origin) = match load_key(secrets, &key_file) {
        Ok(found) => found,
        Err(error) => {
            log::error!("clipboard history is off: no encryption key: {error}");
            return None;
        }
    };
    // Kept to open the history again after starting it over; `store.clipboard` takes the key.
    let backup = Zeroizing::new(*key.as_bytes());
    match store.clipboard(key, ClipboardOptions::default()) {
        Ok(history) => Some(history),
        Err(spellbar_store::Error::ClipboardKeyMismatch) => match origin {
            KeyOrigin::NewInCredentialStore => {
                log::warn!(
                    "the clipboard history's key is gone from the credential store; starting a \
                     new history"
                );
                reopen_with_new_history(store, &backup)
            }
            KeyOrigin::NewInFile => {
                log::error!(
                    "clipboard history is off: it was made with a key from the credential \
                     store, which is not available now"
                );
                // The new key file opens nothing; the credential store's key may come back.
                if let Err(error) = std::fs::remove_file(&key_file) {
                    log::warn!("could not remove {}: {error}", key_file.display());
                }
                None
            }
            KeyOrigin::Existing => {
                log::error!("clipboard history is off: its key does not match the history");
                None
            }
        },
        Err(error) => {
            log::error!("clipboard history is off: {error}");
            None
        }
    }
}

fn reopen_with_new_history(
    store: &Store,
    key: &[u8; ClipboardKey::LEN],
) -> Option<ClipboardHistory> {
    let key = ClipboardKey::from_bytes(*key);
    let reopened = store
        .reset_clipboard()
        .and_then(|_| store.clipboard(key, ClipboardOptions::default()));
    match reopened {
        Ok(history) => Some(history),
        Err(error) => {
            log::error!("clipboard history is off: {error}");
            None
        }
    }
}

/// The key from the key file if there is one, else from the credential store, making one if
/// neither has it.
fn load_key(secrets: &Secrets, key_file: &Path) -> Result<(ClipboardKey, KeyOrigin), String> {
    if let Some(key) = read_key_file(key_file)? {
        return Ok((key, KeyOrigin::Existing));
    }
    match secrets.get(KEY_ENTRY) {
        Ok(Some(bytes)) => {
            let key = key_from(&Zeroizing::new(bytes))
                .ok_or_else(|| "the credential store's key has the wrong length".to_owned())?;
            Ok((key, KeyOrigin::Existing))
        }
        Ok(None) => {
            let key = generate()?;
            secrets
                .set(KEY_ENTRY, key.as_bytes())
                .map_err(|error| format!("could not store a new key: {error}"))?;
            log::info!("made a new clipboard history key in the credential store");
            Ok((key, KeyOrigin::NewInCredentialStore))
        }
        Err(spellbar_platform::Error::Unsupported(reason)) => {
            log::warn!("no credential store ({reason}); keeping the clipboard key in a file");
            let key = generate()?;
            write_key_file(key_file, key.as_bytes())?;
            Ok((key, KeyOrigin::NewInFile))
        }
        Err(error) => Err(error.to_string()),
    }
}

fn key_from(bytes: &[u8]) -> Option<ClipboardKey> {
    let bytes: Zeroizing<[u8; ClipboardKey::LEN]> = Zeroizing::new(bytes.try_into().ok()?);
    Some(ClipboardKey::from_bytes(*bytes))
}

fn generate() -> Result<ClipboardKey, String> {
    ClipboardKey::generate().map_err(|error| format!("could not make a key: {error}"))
}

fn read_key_file(path: &Path) -> Result<Option<ClipboardKey>, String> {
    match std::fs::read(path) {
        Ok(bytes) => key_from(&Zeroizing::new(bytes))
            .map(Some)
            .ok_or_else(|| format!("{} has the wrong length", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("could not read {}: {error}", path.display())),
    }
}

/// Writes a new key file that only the user can read. Fails if one exists.
fn write_key_file(path: &Path, key: &[u8]) -> Result<(), String> {
    use std::io::Write as _;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(path)
        .map_err(|error| format!("could not create {}: {error}", path.display()))?;
    file.write_all(key)
        .and_then(|()| file.sync_all())
        .map_err(|error| {
            // Never leave a partial key behind. Only a file made here is removed.
            drop(file);
            let _ = std::fs::remove_file(path);
            format!("could not write {}: {error}", path.display())
        })
}

/// Puts clips back through the app's clipboard, hiding the bar before pasting.
pub struct DesktopOutput {
    app: AppHandle,
    output: Arc<Output>,
}

impl DesktopOutput {
    pub fn new(app: AppHandle, output: Arc<Output>) -> Self {
        Self { app, output }
    }
}

impl ClipboardOutput for DesktopOutput {
    fn copy(&self, contents: &Contents) -> Result<(), String> {
        self.output.copy(contents)
    }

    fn paste(&self, contents: &Contents) -> Result<(), String> {
        bar::hide(&self.app);
        self.output.paste(contents)
    }

    fn notify(&self, message: &str) {
        crate::hud::show(&self.app, message);
    }

    fn notify_failure(&self, message: &str) {
        crate::hud::show_failure(&self.app, message);
    }

    fn has_focus(&self) -> bool {
        bar::app_has_focus(&self.app)
    }
}

/// Prunes the history now and then, for as long as the app runs.
pub fn prune_periodically(service: &Arc<ClipboardService>) {
    let service = Arc::downgrade(service);
    let spawned = std::thread::Builder::new()
        .name("clipboard-prune".into())
        .spawn(move || {
            loop {
                let Some(service) = service.upgrade() else {
                    return;
                };
                service.prune();
                drop(service);
                std::thread::sleep(PRUNE_INTERVAL);
            }
        });
    if let Err(error) = spawned {
        log::warn!("not pruning the clipboard history: {error}");
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn key_file(data_dir: &Path) -> PathBuf {
        data_dir.join(KEY_FILE)
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "spellbar-clipboard-key-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn key_files_are_private_and_never_overwritten() {
        let dir = temp_dir("private");
        let path = key_file(&dir);
        write_key_file(&path, &[7; 32]).expect("written");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path)
                .expect("exists")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(write_key_file(&path, &[8; 32]).is_err());
        let key = read_key_file(&path).expect("readable").expect("present");
        assert_eq!(key.as_bytes(), &[7; 32]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_and_missing_key_files() {
        let dir = temp_dir("malformed");
        let path = key_file(&dir);
        assert!(read_key_file(&path).expect("no error").is_none());
        std::fs::write(&path, b"short").expect("written");
        assert!(read_key_file(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_file_opens_its_history_again() {
        let dir = temp_dir("reopen");
        let store = Store::open_in_memory().expect("store");
        write_key_file(&key_file(&dir), &[9; 32]).expect("written");
        // The key file wins, so the credential store is never asked.
        let secrets = Secrets::new("spellbar-test-unused");
        assert!(open_history(&store, &secrets, &dir).is_some());
        assert!(open_history(&store, &secrets, &dir).is_some());

        // A different key file does not reset the history.
        std::fs::remove_file(key_file(&dir)).expect("removed");
        write_key_file(&key_file(&dir), &[1; 32]).expect("written");
        assert!(open_history(&store, &secrets, &dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
