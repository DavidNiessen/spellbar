//! A plugin on disk: a folder with `spellbar.json` and the built JavaScript in `dist/`
//! (extensions spec, section 7.2).
//!
//! ```text
//! my-plugin/
//!   spellbar.json    the manifest
//!   dist/
//!     <command>.js   one ES module per command, its default export runs the command
//!     widgets/
//!       <widget>.js  one ES module per template widget, its default export renders it
//!   assets/          icons, canvas widget documents and other files the manifest names
//! ```

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::manifest::{MANIFEST_FILE, Manifest, ManifestError, ManifestErrors, WidgetKind};

/// Folder of the built command modules inside a plugin.
pub const DIST_FOLDER: &str = "dist";

/// The largest command module the app loads.
pub const MAX_MODULE_BYTES: u64 = 8 * 1024 * 1024;

/// The largest manifest the app reads.
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

/// A checked plugin folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    /// The plugin folder, as given.
    pub root: PathBuf,
    /// Its manifest.
    pub manifest: Manifest,
}

/// Why a plugin folder cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    /// A file could not be read.
    #[error("{}: {error}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        #[source]
        error: io::Error,
    },
    /// The manifest is not valid, or names files that are missing.
    #[error("{MANIFEST_FILE}: {0}")]
    Manifest(#[from] ManifestErrors),
}

impl Package {
    /// Reads and checks the plugin in `root`: the manifest, and that the icons and command
    /// modules it names exist.
    pub fn load(root: &Path) -> Result<Self, PackageError> {
        let manifest_path = root.join(MANIFEST_FILE);
        let text = read_limited(&manifest_path, MAX_MANIFEST_BYTES)?;
        let manifest = Manifest::parse(&text)?;
        let package = Self {
            root: root.to_path_buf(),
            manifest,
        };
        let missing = package.missing_files();
        if missing.is_empty() {
            Ok(package)
        } else {
            Err(ManifestErrors(missing).into())
        }
    }

    /// Files the manifest names that are not in the folder.
    fn missing_files(&self) -> Vec<ManifestError> {
        let mut errors = Vec::new();
        let mut expect_file = |path: String, relative: &str| {
            if !self.root.join(relative).is_file() {
                errors.push(ManifestError {
                    path,
                    message: format!("{relative} does not exist"),
                });
            }
        };
        if let Some(icon) = &self.manifest.icon {
            expect_file("icon".into(), icon);
        }
        for (index, command) in self.manifest.commands.iter().enumerate() {
            if let Some(icon) = &command.icon {
                expect_file(format!("commands[{index}].icon"), icon);
            }
            expect_file(format!("commands[{index}]"), &module_path(&command.name));
        }
        for (index, widget) in self.manifest.widgets.iter().enumerate() {
            match (widget.kind, &widget.entry) {
                (WidgetKind::Canvas, Some(entry)) => {
                    expect_file(format!("widgets[{index}].entry"), entry);
                }
                _ => expect_file(format!("widgets[{index}]"), &widget_path(&widget.name)),
            }
        }
        for (index, tool) in self.manifest.tools.iter().enumerate() {
            expect_file(format!("tools[{index}]"), &tool_path(&tool.name));
        }
        errors
    }

    /// The module of a tool, relative to the plugin folder: `dist/tools/<name>.js`.
    pub fn tool_module(&self, name: &str) -> PathBuf {
        self.root.join(tool_path(name))
    }

    /// Reads a tool's module.
    pub fn read_tool(&self, name: &str) -> Result<String, PackageError> {
        read_limited(&self.tool_module(name), MAX_MODULE_BYTES)
    }

    /// The module of a command, relative to the plugin folder: `dist/<name>.js`.
    pub fn command_module(&self, name: &str) -> PathBuf {
        self.root.join(module_path(name))
    }

    /// Reads a command's module.
    pub fn read_command(&self, name: &str) -> Result<String, PackageError> {
        read_limited(&self.command_module(name), MAX_MODULE_BYTES)
    }

    /// The module of a template widget, relative to the plugin folder:
    /// `dist/widgets/<name>.js`.
    pub fn widget_module(&self, name: &str) -> PathBuf {
        self.root.join(widget_path(name))
    }

    /// Reads a template widget's module.
    pub fn read_widget(&self, name: &str) -> Result<String, PackageError> {
        read_limited(&self.widget_module(name), MAX_MODULE_BYTES)
    }

    /// The absolute path of a file the manifest names (already checked to stay inside the
    /// folder by the manifest rules).
    pub fn asset(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
}

fn module_path(command: &str) -> String {
    format!("{DIST_FOLDER}/{command}.js")
}

fn widget_path(widget: &str) -> String {
    format!("{DIST_FOLDER}/widgets/{widget}.js")
}

fn tool_path(tool: &str) -> String {
    format!("{DIST_FOLDER}/tools/{tool}.js")
}

fn read_limited(path: &Path, limit: u64) -> Result<String, PackageError> {
    let io_error = |error| PackageError::Io {
        path: path.to_path_buf(),
        error,
    };
    let size = fs::metadata(path).map_err(io_error)?.len();
    if size > limit {
        return Err(io_error(io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("larger than {limit} bytes"),
        )));
    }
    fs::read_to_string(path).map_err(io_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, text).expect("write");
    }

    const MANIFEST: &str = r#"{
        "id": "acme.hello", "name": "Hello", "version": "1.0.0",
        "description": "Says hello.", "author": "acme", "engine": "^1.0.0",
        "icon": "assets/icon.png",
        "commands": [{ "name": "say-hello", "title": "Say Hello", "mode": "no-view" }]
    }"#;

    #[test]
    fn loads_a_complete_folder() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(dir.path(), "spellbar.json", MANIFEST);
        write(dir.path(), "assets/icon.png", "png");
        write(dir.path(), "dist/say-hello.js", "export default () => {}");
        let package = Package::load(dir.path()).expect("loads");
        assert_eq!(package.manifest.id.as_str(), "acme.hello");
        assert_eq!(
            package.read_command("say-hello").expect("module"),
            "export default () => {}"
        );
    }

    #[test]
    fn names_missing_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(dir.path(), "spellbar.json", MANIFEST);
        let Err(PackageError::Manifest(ManifestErrors(errors))) = Package::load(dir.path()) else {
            panic!("expected manifest errors");
        };
        let rendered: Vec<String> = errors.iter().map(ToString::to_string).collect();
        assert_eq!(
            rendered,
            [
                "icon: assets/icon.png does not exist",
                "commands[0]: dist/say-hello.js does not exist"
            ]
        );
    }

    #[test]
    fn widgets_need_their_module_or_entry() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(
            dir.path(),
            "spellbar.json",
            r#"{
                "id": "acme.board", "name": "Board", "version": "1.0.0",
                "description": "Shows things.", "author": "acme", "engine": "^1.0.0",
                "widgets": [
                    { "name": "status", "title": "Status", "sizes": ["small"] },
                    { "name": "art", "title": "Art", "sizes": ["medium"], "kind": "canvas",
                      "entry": "assets/art/index.html" }
                ]
            }"#,
        );
        let Err(PackageError::Manifest(ManifestErrors(errors))) = Package::load(dir.path()) else {
            panic!("expected manifest errors");
        };
        let rendered: Vec<String> = errors.iter().map(ToString::to_string).collect();
        assert_eq!(
            rendered,
            [
                "widgets[0]: dist/widgets/status.js does not exist",
                "widgets[1].entry: assets/art/index.html does not exist"
            ]
        );
        write(
            dir.path(),
            "dist/widgets/status.js",
            "export default () => null",
        );
        write(dir.path(), "assets/art/index.html", "<!doctype html>");
        let package = Package::load(dir.path()).expect("loads");
        assert_eq!(
            package.read_widget("status").expect("module"),
            "export default () => null"
        );
    }

    #[test]
    fn a_folder_without_manifest_is_an_io_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let error = Package::load(dir.path()).expect_err("no manifest");
        assert!(matches!(error, PackageError::Io { .. }), "{error}");
    }
}
