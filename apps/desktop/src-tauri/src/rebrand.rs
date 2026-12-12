//! Carrying over what an earlier name of the product left on a computer.
//!
//! The app's folders are named after its identifier, its credential store entries after the
//! same identifier, and its login item after its name, so a new name ([`brand::CURRENT`])
//! starts on a computer without the settings, snippets, history and keys of the old one
//! ([`brand::PREVIOUS`]). On start, before anything opens those folders, [`carry_over`]:
//!
//! 1. finds the newest earlier name with a configuration or data folder that was not carried
//!    over yet;
//! 2. copies each such folder to a staging folder next to the new one, renames the files
//!    named after the old name (the database), and moves the copy into place in one rename,
//!    so the new folder is complete or absent. A new folder with anything in it is never
//!    touched: data of the new name always wins. The old folder stays, with a [`MARKER_FILE`]
//!    that says where it went, so nothing is lost and it is not carried over twice;
//! 3. moves item IDs of built-in commands (whose provider is named after the product) to the
//!    new name in the database, `commands.toml` and `settings.toml`;
//! 4. copies the clipboard history's key to the new name's credential store service, unless
//!    it has one. Plugin passwords are copied when first read ([`LegacySecrets`]), since
//!    which plugins exist is only known once they load;
//! 5. removes the login item of the old name; the settings create the new one.
//!
//! What it did is returned as a [`Report`], logged once the logger runs. Caches and logs are
//! left behind: they are rebuilt.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use spellbar_core::brand::{self, Brand};
use spellbar_platform::secrets::Secrets;
use spellbar_store::Store;

/// The file left in an old folder once it was carried over.
pub const MARKER_FILE: &str = "MIGRATED";

/// The clipboard history key's entry in the credential store.
const CLIPBOARD_KEY_ENTRY: &str = "clipboard-key";

/// Configuration files that hold item IDs.
const FILES_WITH_ITEM_IDS: &[&str] = &["commands.toml", "settings.toml"];

/// The folders apps keep their configuration and data folders in; an app's folder is the
/// base joined with its identifier, as Tauri resolves them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseDirs {
    /// Holds `app_config_dir`.
    pub config: PathBuf,
    /// Holds `app_data_dir`.
    pub data: PathBuf,
}

impl BaseDirs {
    /// The current user's, or `None` when the OS does not say.
    pub fn of_user() -> Option<Self> {
        Some(Self {
            config: dirs::config_dir()?,
            data: dirs::data_dir()?,
        })
    }

    /// The configuration and data folders of `from` with those of `to`, once each (they are
    /// the same folder on macOS and Windows).
    fn pairs(&self, from: &Brand, to: &Brand) -> Vec<Pair> {
        let mut pairs = vec![Pair {
            old: self.config.join(from.identifier),
            new: self.config.join(to.identifier),
            holds: Holds::Config,
        }];
        let data = Pair {
            old: self.data.join(from.identifier),
            new: self.data.join(to.identifier),
            holds: Holds::Data,
        };
        if data.old == pairs[0].old {
            pairs[0].holds = Holds::Both;
        } else {
            pairs.push(data);
        }
        pairs
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    Config,
    Data,
    Both,
}

#[derive(Debug, Clone)]
struct Pair {
    old: PathBuf,
    new: PathBuf,
    holds: Holds,
}

impl Pair {
    fn config(&self) -> bool {
        matches!(self.holds, Holds::Config | Holds::Both)
    }

    fn data(&self) -> bool {
        matches!(self.holds, Holds::Data | Holds::Both)
    }
}

/// Entries in the OS credential store, by service and name.
pub trait Keychain: Send + Sync {
    /// The secret, or `None` when there is none.
    fn get(&self, service: &str, name: &str) -> Result<Option<Vec<u8>>, String>;
    /// Stores the secret, replacing an earlier one.
    fn set(&self, service: &str, name: &str, secret: &[u8]) -> Result<(), String>;
    /// Deletes the secret; deleting a missing one succeeds.
    fn delete(&self, service: &str, name: &str) -> Result<(), String>;
}

/// The OS credential store.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsKeychain;

impl Keychain for OsKeychain {
    fn get(&self, service: &str, name: &str) -> Result<Option<Vec<u8>>, String> {
        Secrets::new(service)
            .get(name)
            .map_err(|error| error.to_string())
    }

    fn set(&self, service: &str, name: &str, secret: &[u8]) -> Result<(), String> {
        Secrets::new(service)
            .set(name, secret)
            .map_err(|error| error.to_string())
    }

    fn delete(&self, service: &str, name: &str) -> Result<(), String> {
        Secrets::new(service)
            .delete(name)
            .map_err(|error| error.to_string())
    }
}

/// Entries that start an app at login, by the app's name.
pub trait LoginItems {
    /// Removes the entry of `app_name`; `true` when there was one.
    fn remove(&self, app_name: &str) -> Result<bool, String>;
}

/// The OS login items, as the autostart plugin registers them.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsLoginItems;

impl LoginItems for OsLoginItems {
    fn remove(&self, app_name: &str) -> Result<bool, String> {
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        let mut builder = auto_launch::AutoLaunchBuilder::new();
        builder
            .set_app_name(app_name)
            .set_app_path(&program.display().to_string());
        #[cfg(target_os = "macos")]
        builder.set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent);
        let entry = builder.build().map_err(|error| error.to_string())?;
        if !entry.is_enabled().map_err(|error| error.to_string())? {
            return Ok(false);
        }
        entry.disable().map_err(|error| error.to_string())?;
        Ok(true)
    }
}

/// What the carrying over needs of the computer.
pub struct Environment<'a> {
    /// Where app folders are.
    pub dirs: BaseDirs,
    /// The credential store.
    pub keychain: &'a dyn Keychain,
    /// Login items.
    pub login_items: &'a dyn LoginItems,
    /// The database's file name in the data folder.
    pub database_file: &'a str,
}

/// What [`carry_over`] did, to log once the logger runs.
#[derive(Debug, Default)]
#[must_use]
pub struct Report {
    /// The earlier name whose files were carried over, if any.
    pub from: Option<Brand>,
    /// What happened, in order.
    pub messages: Vec<(log::Level, String)>,
}

impl Report {
    fn info(&mut self, message: String) {
        self.messages.push((log::Level::Info, message));
    }

    fn warn(&mut self, message: String) {
        self.messages.push((log::Level::Warn, message));
    }

    /// Writes the messages to the log.
    pub fn log(&self) {
        for (level, message) in &self.messages {
            log::log!(target: "rebrand", *level, "{message}");
        }
    }
}

/// Carries over the newest earlier name's folders, keys and login item, once. See the module
/// documentation.
pub fn carry_over(env: &Environment<'_>) -> Report {
    carry_over_between(env, &brand::CURRENT, brand::PREVIOUS)
}

fn carry_over_between(env: &Environment<'_>, current: &Brand, previous: &[Brand]) -> Report {
    let mut report = Report::default();
    for old in previous {
        let pairs = env.dirs.pairs(old, current);
        let pending = pairs
            .iter()
            .any(|pair| pair.old.is_dir() && !pair.old.join(MARKER_FILE).exists());
        if !pending {
            continue;
        }
        report.from = Some(*old);
        carry_brand(env, old, current, &pairs, &mut report);
        break;
    }
    report
}

fn carry_brand(
    env: &Environment<'_>,
    old: &Brand,
    current: &Brand,
    pairs: &[Pair],
    report: &mut Report,
) {
    let mut carried_data = false;
    for pair in pairs {
        match carry_folder(pair, old, current) {
            Ok(Outcome::Copied) => {
                report.info(format!(
                    "carried {} over from {} to {}",
                    match pair.holds {
                        Holds::Config => "the settings",
                        Holds::Data => "the data",
                        Holds::Both => "the settings and data",
                    },
                    pair.old.display(),
                    pair.new.display()
                ));
                if pair.config() {
                    for file in FILES_WITH_ITEM_IDS {
                        rename_item_ids_in(&pair.new.join(file), old, current, report);
                    }
                }
                if pair.data() {
                    carried_data = true;
                    rename_item_ids_in_store(
                        &pair.new.join(env.database_file),
                        old,
                        current,
                        report,
                    );
                }
            }
            Ok(Outcome::Absent | Outcome::Done) => {}
            Ok(Outcome::Kept) => report.info(format!(
                "kept {} as it is: it is in use already; {} was not carried over",
                pair.new.display(),
                pair.old.display()
            )),
            Err(error) => report.warn(format!(
                "could not carry over {} to {}: {error}",
                pair.old.display(),
                pair.new.display()
            )),
        }
    }
    if carried_data {
        carry_keychain_entry(env.keychain, old, current, CLIPBOARD_KEY_ENTRY, report);
        match env.login_items.remove(old.name) {
            Ok(true) => report.info(format!(
                "removed the login item of {}; the settings decide whether {} starts at login",
                old.name, current.name
            )),
            Ok(false) => {}
            Err(error) => report.warn(format!(
                "could not remove the login item of {}: {error}",
                old.name
            )),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// There is no old folder.
    Absent,
    /// The old folder was carried over before.
    Done,
    /// The new folder has something in it already.
    Kept,
    /// The old folder was copied to the new one.
    Copied,
}

fn carry_folder(pair: &Pair, old: &Brand, current: &Brand) -> io::Result<Outcome> {
    if !pair.old.is_dir() {
        return Ok(Outcome::Absent);
    }
    if pair.old.join(MARKER_FILE).exists() {
        return Ok(Outcome::Done);
    }
    if pair.new.exists() && !is_empty_dir(&pair.new)? {
        return Ok(Outcome::Kept);
    }
    let name = pair
        .new
        .file_name()
        .ok_or_else(|| io::Error::other("the new folder has no name"))?;
    let staging = pair
        .new
        .with_file_name(format!(".{}.carrying-over", name.to_string_lossy()));
    if staging.exists() {
        // Left by a start that stopped half-way.
        fs::remove_dir_all(&staging)?;
    }
    let staged = copy_tree(&pair.old, &staging)
        .and_then(|()| rename_branded_entries(&staging, old, current))
        .and_then(|()| {
            if pair.new.exists() {
                fs::remove_dir(&pair.new)?;
            }
            fs::rename(&staging, &pair.new)
        });
    if let Err(error) = staged {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    fs::write(
        pair.old.join(MARKER_FILE),
        format!(
            "{} was renamed to {}. This folder was copied to\n{}\nwhen {} first started; \
             nothing reads it any more, and it can be deleted.\n",
            old.name,
            current.name,
            pair.new.display(),
            current.name
        ),
    )?;
    Ok(Outcome::Copied)
}

fn is_empty_dir(path: &Path) -> io::Result<bool> {
    Ok(fs::read_dir(path)?.next().is_none())
}

/// Copies the folder `from` to `to`, which must not exist, with permissions; symbolic links
/// are copied as links on Unix and skipped elsewhere.
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&source, &target)?;
        } else if kind.is_file() {
            fs::copy(&source, &target)?;
        } else if kind.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(fs::read_link(&source)?, &target)?;
        }
    }
    fs::set_permissions(to, fs::metadata(from)?.permissions())
}

/// Renames the entries of `dir` named after the old brand, such as its database and the
/// database's journal files.
fn rename_branded_entries(dir: &Path, old: &Brand, current: &Brand) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let renamed = name
            .replace(old.slug, current.slug)
            .replace(old.name, current.name);
        if renamed != name {
            let target = dir.join(&renamed);
            if !target.exists() {
                fs::rename(entry.path(), target)?;
            }
        }
    }
    Ok(())
}

/// Item IDs of built-in commands in a TOML file: quoted strings and keys that start with the
/// old provider (the old slug and a colon) start with the new one.
fn rename_item_ids(text: &str, old: &Brand, current: &Brand) -> String {
    let mut text = text.to_owned();
    for quote in ['"', '\''] {
        text = text.replace(
            &format!("{quote}{}:", old.slug),
            &format!("{quote}{}:", current.slug),
        );
    }
    text
}

fn rename_item_ids_in(path: &Path, old: &Brand, current: &Brand, report: &mut Report) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let renamed = rename_item_ids(&text, old, current);
    if renamed == text {
        return;
    }
    match fs::write(path, renamed) {
        Ok(()) => report.info(format!(
            "renamed built-in command IDs in {}",
            path.display()
        )),
        Err(error) => report.warn(format!("could not update {}: {error}", path.display())),
    }
}

fn rename_item_ids_in_store(path: &Path, old: &Brand, current: &Brand, report: &mut Report) {
    if !path.is_file() {
        return;
    }
    match Store::open(path).and_then(|store| store.rename_provider(old.slug, current.slug)) {
        Ok(0) => {}
        Ok(rows) => report.info(format!(
            "moved {rows} ranking and argument rows of built-in commands to their new IDs"
        )),
        Err(error) => report.warn(format!(
            "could not move what ranking learned about built-in commands: {error}"
        )),
    }
}

/// Copies one credential store entry from the old service to the new one, unless the new one
/// has it.
fn carry_keychain_entry(
    keychain: &dyn Keychain,
    old: &Brand,
    current: &Brand,
    name: &str,
    report: &mut Report,
) {
    match keychain.get(current.identifier, name) {
        Ok(Some(_)) => return,
        Ok(None) => {}
        Err(error) => {
            report.info(format!(
                "no credential store to carry \"{name}\" over: {error}"
            ));
            return;
        }
    }
    let secret = match keychain.get(old.identifier, name) {
        Ok(Some(secret)) => secret,
        Ok(None) => return,
        Err(error) => {
            report.warn(format!(
                "could not read \"{name}\" of {}: {error}",
                old.name
            ));
            return;
        }
    };
    match keychain.set(current.identifier, name, &secret) {
        Ok(()) => report.info(format!(
            "copied \"{name}\" in the credential store from {} to {}",
            old.identifier, current.identifier
        )),
        Err(error) => report.warn(format!(
            "could not copy \"{name}\" in the credential store: {error}"
        )),
    }
}

/// The credential store services of earlier names, read when the current one lacks an entry:
/// a found entry is copied to the current service, so it is carried over the first time it
/// is needed. Deleting an entry deletes it from the earlier services too, so it does not come
/// back.
#[derive(Clone)]
pub struct LegacySecrets {
    keychain: Arc<dyn Keychain>,
    services: Vec<&'static str>,
}

impl std::fmt::Debug for LegacySecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LegacySecrets")
            .field("services", &self.services)
            .finish_non_exhaustive()
    }
}

impl LegacySecrets {
    /// The services of [`brand::PREVIOUS`] in `keychain`.
    pub fn new(keychain: Arc<dyn Keychain>) -> Self {
        Self::with_services(
            keychain,
            brand::PREVIOUS.iter().map(|old| old.identifier).collect(),
        )
    }

    pub(crate) fn with_services(keychain: Arc<dyn Keychain>, services: Vec<&'static str>) -> Self {
        Self { keychain, services }
    }

    /// The entry `name` of the newest earlier service that has one.
    pub fn find(&self, name: &str) -> Option<Vec<u8>> {
        self.services
            .iter()
            .find_map(|service| match self.keychain.get(service, name) {
                Ok(found) => found,
                Err(error) => {
                    log::debug!("credential store of {service}: {error}");
                    None
                }
            })
    }

    /// Deletes `name` from every earlier service.
    pub fn delete(&self, name: &str) {
        for service in &self.services {
            if let Err(error) = self.keychain.delete(service, name) {
                log::debug!("credential store of {service}: {error}");
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;

    const OLD: Brand = Brand {
        name: "Oldname",
        slug: "oldname",
        identifier: "io.example.oldname",
    };
    const NEW: Brand = Brand {
        name: "Newname",
        slug: "newname",
        identifier: "io.example.newname",
    };

    /// A credential store in memory.
    #[derive(Default)]
    pub(crate) struct FakeKeychain {
        entries: Mutex<HashMap<(String, String), Vec<u8>>>,
        unavailable: bool,
    }

    impl FakeKeychain {
        pub(crate) fn with(entries: &[(&str, &str, &[u8])]) -> Self {
            Self {
                entries: Mutex::new(
                    entries
                        .iter()
                        .map(|(service, name, secret)| {
                            (((*service).to_owned(), (*name).to_owned()), secret.to_vec())
                        })
                        .collect(),
                ),
                unavailable: false,
            }
        }

        pub(crate) fn entry(&self, service: &str, name: &str) -> Option<Vec<u8>> {
            self.entries
                .lock()
                .expect("lock")
                .get(&(service.to_owned(), name.to_owned()))
                .cloned()
        }
    }

    impl Keychain for FakeKeychain {
        fn get(&self, service: &str, name: &str) -> Result<Option<Vec<u8>>, String> {
            if self.unavailable {
                return Err("no secret service".into());
            }
            Ok(self.entry(service, name))
        }

        fn set(&self, service: &str, name: &str, secret: &[u8]) -> Result<(), String> {
            self.entries
                .lock()
                .expect("lock")
                .insert((service.to_owned(), name.to_owned()), secret.to_vec());
            Ok(())
        }

        fn delete(&self, service: &str, name: &str) -> Result<(), String> {
            self.entries
                .lock()
                .expect("lock")
                .remove(&(service.to_owned(), name.to_owned()));
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeLoginItems {
        registered: Mutex<Vec<String>>,
    }

    impl LoginItems for FakeLoginItems {
        fn remove(&self, app_name: &str) -> Result<bool, String> {
            let mut registered = self.registered.lock().expect("lock");
            let before = registered.len();
            registered.retain(|name| name != app_name);
            Ok(registered.len() != before)
        }
    }

    struct Fixture {
        _root: tempfile::TempDir,
        dirs: BaseDirs,
        keychain: FakeKeychain,
        login_items: FakeLoginItems,
    }

    impl Fixture {
        /// Separate configuration and data bases, as on Linux.
        fn new() -> Self {
            let root = tempfile::tempdir().expect("tempdir");
            let dirs = BaseDirs {
                config: root.path().join("config"),
                data: root.path().join("data"),
            };
            Self {
                _root: root,
                dirs,
                keychain: FakeKeychain::default(),
                login_items: FakeLoginItems::default(),
            }
        }

        /// One base for both, as on macOS and Windows.
        fn shared() -> Self {
            let mut fixture = Self::new();
            fixture.dirs.data = fixture.dirs.config.clone();
            fixture
        }

        fn run(&self) -> Report {
            let env = Environment {
                dirs: self.dirs.clone(),
                keychain: &self.keychain,
                login_items: &self.login_items,
                database_file: "newname.db",
            };
            carry_over_between(&env, &NEW, &[OLD])
        }

        fn old_config(&self) -> PathBuf {
            self.dirs.config.join(OLD.identifier)
        }
        fn new_config(&self) -> PathBuf {
            self.dirs.config.join(NEW.identifier)
        }
        fn old_data(&self) -> PathBuf {
            self.dirs.data.join(OLD.identifier)
        }
        fn new_data(&self) -> PathBuf {
            self.dirs.data.join(NEW.identifier)
        }

        /// Settings, commands and snippets, the database with a built-in command's ranking,
        /// the clipboard key in the credential store and a login item.
        fn old_install(&self) {
            let config = self.old_config();
            fs::create_dir_all(config.join("scripts")).expect("file system");
            fs::write(
                config.join("settings.toml"),
                "[fallbacks]\norder = [\"oldname:search\", \"web:google\"]\n",
            )
            .expect("file system");
            fs::write(
                config.join("commands.toml"),
                "# mine\nfavorites = ['oldname:emoji', \"apps:term\"]\n\n[commands.\"oldname:emoji\"]\nalias = \"em\"\n",
            )
            .expect("file system");
            fs::write(
                config.join("snippets.toml"),
                "[[snippets]]\nkeyword = \"oldname:x\"\n",
            )
            .expect("file system");
            fs::write(config.join("scripts").join("hello.sh"), "#!/bin/sh\n").expect("file system");

            let data = self.old_data();
            fs::create_dir_all(data.join("dictionary")).expect("file system");
            fs::write(data.join("dictionary").join("words.bin"), b"words").expect("file system");
            fs::write(data.join("onboarding.json"), "{}").expect("file system");
            fs::write(data.join("plugin-grants.json"), "{}").expect("file system");
            let store = Store::open(data.join("oldname.db")).expect("store");
            store
                .record_selection("em", "oldname:emoji")
                .expect("store");
            drop(store);

            self.keychain
                .set(OLD.identifier, CLIPBOARD_KEY_ENTRY, b"key")
                .expect("keychain");
            self.login_items
                .registered
                .lock()
                .expect("lock")
                .push(OLD.name.into());
        }
    }

    #[test]
    fn carries_over_settings_data_keys_and_the_login_item() {
        let fixture = Fixture::new();
        fixture.old_install();

        let report = fixture.run();
        assert_eq!(report.from, Some(OLD));
        assert!(
            report
                .messages
                .iter()
                .all(|(level, _)| *level == log::Level::Info),
            "{report:?}"
        );

        let config = fixture.new_config();
        assert_eq!(
            fs::read_to_string(config.join("commands.toml")).expect("file system"),
            "# mine\nfavorites = ['newname:emoji', \"apps:term\"]\n\n[commands.\"newname:emoji\"]\nalias = \"em\"\n"
        );
        assert_eq!(
            fs::read_to_string(config.join("settings.toml")).expect("file system"),
            "[fallbacks]\norder = [\"newname:search\", \"web:google\"]\n"
        );
        // User text is left as written.
        assert_eq!(
            fs::read_to_string(config.join("snippets.toml")).expect("file system"),
            "[[snippets]]\nkeyword = \"oldname:x\"\n"
        );
        assert!(config.join("scripts").join("hello.sh").is_file());

        let data = fixture.new_data();
        assert!(!data.join("oldname.db").exists());
        let store = Store::open(data.join("newname.db")).expect("store");
        assert!(store.item_usage("newname:emoji").expect("store").is_some());
        assert_eq!(store.item_usage("oldname:emoji").expect("store"), None);
        assert_eq!(
            fs::read(data.join("dictionary").join("words.bin")).expect("file system"),
            b"words"
        );
        assert!(data.join("onboarding.json").is_file());

        assert_eq!(
            fixture.keychain.entry(NEW.identifier, CLIPBOARD_KEY_ENTRY),
            Some(b"key".to_vec())
        );
        assert!(
            fixture
                .login_items
                .registered
                .lock()
                .expect("lock")
                .is_empty()
        );

        // The old folders stay, marked, with what they had.
        assert!(fixture.old_config().join(MARKER_FILE).is_file());
        assert!(fixture.old_data().join(MARKER_FILE).is_file());
        assert!(fixture.old_data().join("oldname.db").is_file());
        assert_eq!(
            fixture.keychain.entry(OLD.identifier, CLIPBOARD_KEY_ENTRY),
            Some(b"key".to_vec())
        );
        // No staging folders are left.
        for base in [&fixture.dirs.config, &fixture.dirs.data] {
            let names: Vec<_> = fs::read_dir(base)
                .expect("file system")
                .map(|entry| entry.expect("file system").file_name())
                .collect();
            assert_eq!(names.len(), 2, "{names:?}");
        }
    }

    #[test]
    fn runs_once() {
        let fixture = Fixture::new();
        fixture.old_install();
        let _ = fixture.run();
        fs::write(fixture.new_config().join("settings.toml"), "changed").expect("file system");

        let again = fixture.run();
        assert_eq!(again.from, None);
        assert!(again.messages.is_empty());
        assert_eq!(
            fs::read_to_string(fixture.new_config().join("settings.toml")).expect("file system"),
            "changed"
        );
    }

    #[test]
    fn never_overwrites_the_new_names_data() {
        let fixture = Fixture::new();
        fixture.old_install();
        fs::create_dir_all(fixture.new_config()).expect("file system");
        fs::write(fixture.new_config().join("settings.toml"), "mine").expect("file system");
        fixture
            .keychain
            .set(NEW.identifier, CLIPBOARD_KEY_ENTRY, b"new key")
            .expect("keychain");

        let report = fixture.run();
        assert_eq!(
            fs::read_to_string(fixture.new_config().join("settings.toml")).expect("file system"),
            "mine"
        );
        assert!(!fixture.new_config().join("commands.toml").exists());
        assert!(!fixture.old_config().join(MARKER_FILE).exists());
        assert!(
            report
                .messages
                .iter()
                .any(|(_, message)| message.starts_with("kept ")),
            "{report:?}"
        );
        // The data folder did not exist, so it was carried over, but the key was kept.
        assert!(fixture.new_data().join("newname.db").is_file());
        assert_eq!(
            fixture.keychain.entry(NEW.identifier, CLIPBOARD_KEY_ENTRY),
            Some(b"new key".to_vec())
        );
    }

    #[test]
    fn an_empty_new_folder_is_replaced() {
        let fixture = Fixture::new();
        fixture.old_install();
        fs::create_dir_all(fixture.new_config()).expect("file system");
        let _ = fixture.run();
        assert!(fixture.new_config().join("settings.toml").is_file());
    }

    #[test]
    fn a_shared_base_is_carried_over_once() {
        let fixture = Fixture::shared();
        fixture.old_install();
        let report = fixture.run();
        let folder = fixture.new_config();
        assert!(folder.join("commands.toml").is_file());
        assert!(folder.join("newname.db").is_file());
        assert_eq!(
            report
                .messages
                .iter()
                .filter(|(_, message)| message.starts_with("carried"))
                .count(),
            1,
            "{report:?}"
        );
        let store = Store::open(folder.join("newname.db")).expect("store");
        assert!(store.item_usage("newname:emoji").expect("store").is_some());
    }

    #[test]
    fn nothing_to_carry_over_without_old_folders() {
        let fixture = Fixture::new();
        let report = fixture.run();
        assert_eq!(report.from, None);
        assert!(report.messages.is_empty());
        assert!(!fixture.new_config().exists());
    }

    #[test]
    fn a_missing_credential_store_is_no_failure() {
        let mut fixture = Fixture::new();
        fixture.old_install();
        fixture.keychain.unavailable = true;
        let report = fixture.run();
        assert!(fixture.new_data().join("newname.db").is_file());
        assert!(
            report
                .messages
                .iter()
                .any(|(level, message)| *level == log::Level::Info
                    && message.contains("no credential store")),
            "{report:?}"
        );
    }

    #[test]
    fn a_half_done_copy_is_started_over() {
        let fixture = Fixture::new();
        fixture.old_install();
        let staging = fixture
            .dirs
            .config
            .join(format!(".{}.carrying-over", NEW.identifier));
        fs::create_dir_all(&staging).expect("file system");
        fs::write(staging.join("partial"), "x").expect("file system");
        let _ = fixture.run();
        assert!(!staging.exists());
        assert!(!fixture.new_config().join("partial").exists());
        assert!(fixture.new_config().join("settings.toml").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn keeps_private_files_private() {
        use std::os::unix::fs::PermissionsExt as _;

        let fixture = Fixture::new();
        fixture.old_install();
        let key = fixture.old_data().join("clipboard.key");
        fs::write(&key, [7; 32]).expect("file system");
        fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).expect("file system");
        let _ = fixture.run();
        let copied = fs::metadata(fixture.new_data().join("clipboard.key")).expect("file system");
        assert_eq!(copied.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn plugin_secrets_come_from_earlier_services_until_deleted() {
        let keychain = Arc::new(FakeKeychain::with(&[(
            OLD.identifier,
            "plugin/acme.hello//token",
            b"s3cret",
        )]));
        let legacy = LegacySecrets::with_services(keychain.clone(), vec![OLD.identifier]);
        assert_eq!(
            legacy.find("plugin/acme.hello//token"),
            Some(b"s3cret".to_vec())
        );
        assert_eq!(legacy.find("plugin/acme.hello//other"), None);
        legacy.delete("plugin/acme.hello//token");
        assert_eq!(legacy.find("plugin/acme.hello//token"), None);
    }

    #[test]
    fn the_brand_matches_the_tauri_configuration() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("valid JSON");
        assert_eq!(config["identifier"], brand::CURRENT.identifier);
        assert_eq!(config["productName"], brand::CURRENT.name);
        let schemes: Vec<&str> = config["plugins"]["deep-link"]["desktop"]["schemes"]
            .as_array()
            .expect("schemes")
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();
        let expected: Vec<&str> = std::iter::once(crate::links::SCHEME)
            .chain(brand::LINK_ALIASES.iter().copied())
            .collect();
        assert_eq!(schemes, expected);
        assert_eq!(crate::links::SCHEME, brand::CURRENT.slug);
    }
}
