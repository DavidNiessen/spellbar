//! Where the app keeps its config and data folders (SET-3, SET-4).
//!
//! Resolved once, before anything opens them:
//!
//! - **Data folder**: `SPELLBAR_DATA_DIR` when set, else the OS's place for app data
//!   (named after the app's identifier). It holds history, indexes, models, plugins and
//!   everything else that belongs to one computer, and never moves on its own.
//! - **Config folder**: `SPELLBAR_CONFIG_DIR` when set; else the folder chosen in
//!   Settings › Sync, recorded in `sync.json` in the data folder (so the choice stays on
//!   this computer); else the OS's place for app config. Pointing it at a synced folder
//!   or a git repository is how settings travel between computers.
//!
//! Both variables take an absolute path or one starting with `~`. Moving the config folder
//! takes a restart, so the folders stay the same while the app runs.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Serialize;
use spellbar_core::brand;

/// Moves the config folder.
pub const CONFIG_DIR_VARIABLE: &str = "SPELLBAR_CONFIG_DIR";
/// Moves the data folder.
pub const DATA_DIR_VARIABLE: &str = "SPELLBAR_DATA_DIR";
/// The data folder's file with this computer's sync choices, the config folder among them.
pub const LOCAL_SETTINGS_FILE: &str = "sync.json";

/// Where the config folder's location came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum ConfigSource {
    /// The OS's place for app config.
    Default,
    /// `SPELLBAR_CONFIG_DIR`.
    Environment,
    /// Chosen in Settings › Sync.
    Chosen,
}

/// The app's folders.
#[derive(Debug, Clone)]
pub struct Folders {
    /// The config folder in use.
    pub config: PathBuf,
    /// Where it came from.
    pub config_source: ConfigSource,
    /// The OS's place for the config folder.
    pub default_config: PathBuf,
    /// The data folder.
    pub data: PathBuf,
    /// Why the folders could not be found, when they could not.
    error: Option<String>,
}

static FOLDERS: OnceLock<Folders> = OnceLock::new();

/// The folders, resolved on first use.
pub fn folders() -> &'static Folders {
    FOLDERS.get_or_init(|| {
        let home = dirs::home_dir();
        resolve(
            &|name| std::env::var_os(name),
            dirs::config_dir().map(|base| base.join(brand::CURRENT.identifier)),
            dirs::data_dir().map(|base| base.join(brand::CURRENT.identifier)),
            home.as_deref(),
        )
    })
}

/// The config folder.
///
/// # Errors
///
/// Fails when the OS does not say where app folders go.
pub fn config_dir() -> io::Result<PathBuf> {
    let folders = folders();
    match &folders.error {
        Some(error) => Err(io::Error::other(error.clone())),
        None => Ok(folders.config.clone()),
    }
}

/// The data folder.
///
/// # Errors
///
/// Fails when the OS does not say where app folders go.
pub fn data_dir() -> io::Result<PathBuf> {
    let folders = folders();
    match &folders.error {
        Some(error) => Err(io::Error::other(error.clone())),
        None => Ok(folders.data.clone()),
    }
}

/// `~` and `~/…` from `home`; other paths as they are when absolute.
pub fn expand(text: &str, home: Option<&Path>) -> Option<PathBuf> {
    let text = text.trim();
    let path = if text == "~" {
        home?.to_path_buf()
    } else if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        home?.join(rest)
    } else {
        PathBuf::from(text)
    };
    path.is_absolute().then_some(path)
}

/// The config folder chosen in `sync.json` of `data`, if one is.
pub fn chosen_config(data: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let text = std::fs::read_to_string(data.join(LOCAL_SETTINGS_FILE)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .inspect_err(|error| log::warn!("{LOCAL_SETTINGS_FILE} is unreadable: {error}"))
        .ok()?;
    expand(value.get("configFolder")?.as_str()?, home)
}

fn resolve(
    variable: &dyn Fn(&str) -> Option<std::ffi::OsString>,
    default_config: Option<PathBuf>,
    default_data: Option<PathBuf>,
    home: Option<&Path>,
) -> Folders {
    let from_variable = |name: &str| {
        let value = variable(name)?;
        let text = value.to_str()?;
        if text.trim().is_empty() {
            return None;
        }
        let path = expand(text, home);
        if path.is_none() {
            log::warn!("{name} must be an absolute path or start with ~; ignored");
        }
        path
    };
    let (Some(default_config), Some(default_data)) = (default_config, default_data) else {
        return Folders {
            config: PathBuf::new(),
            config_source: ConfigSource::Default,
            default_config: PathBuf::new(),
            data: PathBuf::new(),
            error: Some("The system does not say where apps keep their files".into()),
        };
    };
    let data = from_variable(DATA_DIR_VARIABLE).unwrap_or(default_data);
    let (config, config_source) = if let Some(path) = from_variable(CONFIG_DIR_VARIABLE) {
        (path, ConfigSource::Environment)
    } else if let Some(path) = chosen_config(&data, home) {
        (path, ConfigSource::Chosen)
    } else {
        (default_config.clone(), ConfigSource::Default)
    };
    Folders {
        config,
        config_source,
        default_config,
        data,
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;

    use super::*;

    /// An absolute path from a Unix-style one: on Windows absolute paths start with a drive.
    fn absolute(path: &str) -> PathBuf {
        PathBuf::from(if cfg!(windows) {
            format!("C:{path}")
        } else {
            path.to_owned()
        })
    }

    fn folders_with(variables: &[(&str, &str)], data_dir: &Path) -> Folders {
        let variables: HashMap<String, OsString> = variables
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
            .collect();
        resolve(
            &|name| variables.get(name).cloned(),
            Some(absolute("/os/config/app")),
            Some(data_dir.to_path_buf()),
            Some(&absolute("/home/ada")),
        )
    }

    #[test]
    fn variables_then_the_chosen_folder_then_the_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = dir.path();
        let folders = folders_with(&[], data);
        assert_eq!(folders.config, absolute("/os/config/app"));
        assert_eq!(folders.config_source, ConfigSource::Default);

        std::fs::write(
            data.join(LOCAL_SETTINGS_FILE),
            r#"{"configFolder": "~/Sync/Spellbar"}"#,
        )
        .expect("written");
        let folders = folders_with(&[], data);
        assert_eq!(folders.config, absolute("/home/ada/Sync/Spellbar"));
        assert_eq!(folders.config_source, ConfigSource::Chosen);

        let config = absolute("/tmp/config");
        let folders = folders_with(
            &[(CONFIG_DIR_VARIABLE, config.to_str().expect("text"))],
            data,
        );
        assert_eq!(folders.config, config);
        assert_eq!(folders.config_source, ConfigSource::Environment);

        // A data folder from the variable is where the chosen folder is looked up.
        let folders = folders_with(&[(DATA_DIR_VARIABLE, "~/data")], data);
        assert_eq!(folders.data, absolute("/home/ada/data"));
        assert_eq!(folders.config_source, ConfigSource::Default);

        // Relative paths and empty values are ignored.
        let folders = folders_with(
            &[(CONFIG_DIR_VARIABLE, "relative"), (DATA_DIR_VARIABLE, " ")],
            data,
        );
        assert_eq!(folders.config_source, ConfigSource::Chosen);
        assert_eq!(folders.data, data);
    }

    #[test]
    fn missing_os_folders_are_an_error() {
        let folders = resolve(&|_| None, None, None, None);
        assert!(folders.error.is_some());
    }
}
