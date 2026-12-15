//! Themes (EXT-10): the user's themes folder and the installed themes, followed on disk, and
//! the commands of the theme editor in Settings › Appearance.
//!
//! Windows apply themes themselves (`@spellbar/ui`'s `theme` module): they know the themes
//! that ship with the app, and ask here for the file of any other theme by ID. Themes come
//! from two folders, the user's first:
//!
//! - `themes/<id>.json` in the config folder: themes the user made or imported in the
//!   editor, or put there by hand. The folder syncs with the rest of the configuration.
//! - `themes/<id>/theme.json` in the data folder: themes installed from a marketplace, with
//!   their source in `plugins.lock` (see [`spellbar_market::Market::install_theme`]).
//!
//! Both are watched: a change on disk is announced with [`ThemesChanged`], and windows whose
//! theme changed apply it again, so a theme edited by hand or saved in the editor shows at
//! once everywhere.

use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use spellbar_builtins::general::{DEFAULT_THEME_ID, SettingChange, is_theme_id};
use spellbar_config::{FileWatch, UserFile, watch_folder};
use spellbar_market::theme::{MAX_THEME_BYTES, THEME_FILE, check_theme};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt as _;
use tauri_specta::Event as _;

use crate::error::CommandError;

/// The folder of the user's themes in the config folder, and of installed themes in the data
/// folder.
pub const THEMES_FOLDER: &str = "themes";
/// IDs only themes that ship with Spellbar use.
const RESERVED_PREFIX: &str = "spellbar.";

/// A theme file changed on disk, was saved, installed or removed. Windows read the file of
/// their theme again.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct ThemesChanged;

/// Where a theme file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ThemeOrigin {
    /// The user's themes folder.
    User,
    /// Installed from a marketplace.
    Installed,
}

/// A theme file, as the gallery and the editor show it.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ThemeFileState {
    /// The theme's ID: from the file when it can be read, else from the file name.
    pub id: String,
    /// Which folder it is in.
    pub origin: ThemeOrigin,
    /// The file.
    pub path: String,
    /// Its text; the window checks it with the editor's rules.
    pub text: String,
    /// Why the app cannot use it, when it cannot.
    pub problems: Vec<String>,
}

/// The two theme folders, followed.
pub struct ThemesRuntime {
    user: PathBuf,
    installed: PathBuf,
    _watches: Vec<FileWatch>,
}

impl std::fmt::Debug for ThemesRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThemesRuntime")
            .field("user", &self.user)
            .field("installed", &self.installed)
            .finish_non_exhaustive()
    }
}

impl ThemesRuntime {
    /// Opens the themes folders of `app` and starts following them.
    pub fn start(app: &AppHandle) -> Result<Self, Box<dyn std::error::Error>> {
        let user = crate::paths::config_dir()?.join(THEMES_FOLDER);
        let installed = crate::paths::data_dir()?.join(THEMES_FOLDER);
        let mut watches = Vec::new();
        for (folder, recursive) in [(&user, false), (&installed, true)] {
            let handle = app.clone();
            match watch_folder(folder, recursive, move || changed(&handle)) {
                Ok(watch) => watches.push(watch),
                Err(error) => log::warn!("not following {}: {error}", folder.display()),
            }
        }
        Ok(Self {
            user,
            installed,
            _watches: watches,
        })
    }

    /// The runtime for two folders, without following them (for tests).
    #[cfg(test)]
    fn at(user: PathBuf, installed: PathBuf) -> Self {
        Self {
            user,
            installed,
            _watches: Vec::new(),
        }
    }

    /// Every theme file: the user's, then the installed ones, each by ID.
    pub fn files(&self) -> Vec<ThemeFileState> {
        let mut out = Vec::new();
        let mut user: Vec<PathBuf> = fs::read_dir(&self.user)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
                    && !hidden(path)
                    && path.is_file()
            })
            .collect();
        user.sort();
        for path in user {
            out.extend(read_file(&path, ThemeOrigin::User));
        }
        let mut installed: Vec<PathBuf> = fs::read_dir(&self.installed)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| !hidden(path) && path.join(THEME_FILE).is_file())
            .collect();
        installed.sort();
        for folder in installed {
            out.extend(read_file(&folder.join(THEME_FILE), ThemeOrigin::Installed));
        }
        out
    }

    /// The text of the theme `id`: the user's file first, then an installed one. `None` for
    /// themes that ship with the app, and for IDs no file has.
    pub fn source(&self, id: &str) -> Option<String> {
        self.files()
            .into_iter()
            .find(|file| file.id == id && file.problems.is_empty())
            .map(|file| file.text)
    }

    /// The file a user theme with `id` is saved as.
    fn user_file(&self, id: &str) -> PathBuf {
        self.user.join(format!("{id}.json"))
    }

    /// Saves `text` to the user's themes folder; with `replaces`, the user theme of that ID
    /// is removed (the editor renamed it). Returns the saved file.
    pub fn save(&self, text: &str, replaces: Option<&str>) -> Result<ThemeFileState, String> {
        let info = check_theme(text).map_err(|problems| problems.join("\n"))?;
        let id = info.id.as_str();
        if id.starts_with(RESERVED_PREFIX) {
            return Err(format!(
                "IDs starting with \"{RESERVED_PREFIX}\" are for themes that ship with Spellbar; \
                 give the theme your own, such as \"me.{}\"",
                id.trim_start_matches(RESERVED_PREFIX)
            ));
        }
        let path = self.user_file(id);
        UserFile::new(&path)
            .write(text)
            .map_err(|error| format!("Could not save {}: {error}", path.display()))?;
        if let Some(old) = replaces.filter(|old| *old != id && is_theme_id(old)) {
            let old = self.user_file(old);
            if old.is_file() {
                let _ = fs::remove_file(old);
            }
        }
        read_file(&path, ThemeOrigin::User).ok_or_else(|| "The saved theme cannot be read".into())
    }

    /// Removes the user theme `id`.
    pub fn delete(&self, id: &str) -> Result<(), String> {
        if !is_theme_id(id) {
            return Err(format!("\"{id}\" is not a theme ID"));
        }
        let path = self.user_file(id);
        if !path.is_file() {
            return Err(format!("There is no theme {id} in your themes folder"));
        }
        fs::remove_file(&path)
            .map_err(|error| format!("Could not delete {}: {error}", path.display()))
    }

    /// Writes the submission folder of a theme: `themes/<id>/` in `root` with `theme.json`,
    /// `README.md`, `CHANGELOG.md` and the screenshots (PNG) in `metadata/`.
    pub fn prepare_submission(
        root: &Path,
        submission: &Submission,
    ) -> Result<SubmissionWritten, String> {
        let info = check_theme(&submission.theme).map_err(|problems| problems.join("\n"))?;
        if submission.screenshots.is_empty() {
            return Err("A submission needs at least one screenshot".into());
        }
        let folder = root.join(THEMES_FOLDER).join(info.id.as_str());
        let write = |path: &Path, bytes: &[u8]| {
            fs::create_dir_all(path.parent().unwrap_or(&folder))
                .and_then(|()| fs::write(path, bytes))
                .map_err(|error| format!("Could not write {}: {error}", path.display()))
        };
        write(&folder.join(THEME_FILE), submission.theme.as_bytes())?;
        write(&folder.join("README.md"), submission.readme.as_bytes())?;
        write(
            &folder.join("CHANGELOG.md"),
            submission.changelog.as_bytes(),
        )?;
        let metadata = folder.join("metadata");
        if metadata.is_dir() {
            for entry in fs::read_dir(&metadata).into_iter().flatten().flatten() {
                if entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("screenshot-")
                {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        for (index, shot) in submission.screenshots.iter().enumerate() {
            let data = shot.strip_prefix("data:image/png;base64,").unwrap_or(shot);
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|error| format!("Screenshot {} is not base64: {error}", index + 1))?;
            if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err(format!("Screenshot {} is not a PNG image", index + 1));
            }
            write(
                &metadata.join(format!("screenshot-{}.png", index + 1)),
                &bytes,
            )?;
        }
        Ok(SubmissionWritten {
            folder: folder.display().to_string(),
            entry: format!(
                "{{ \"id\": \"{id}\", \"source\": \"{THEMES_FOLDER}/{id}\" }}",
                id = info.id
            ),
        })
    }
}

fn hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

/// Reads one theme file; `None` when it cannot be read at all.
fn read_file(path: &Path, origin: ThemeOrigin) -> Option<ThemeFileState> {
    let size = fs::metadata(path).ok()?.len();
    let fallback_id = match origin {
        ThemeOrigin::User => path.file_stem(),
        ThemeOrigin::Installed => path.parent().and_then(Path::file_name),
    }
    .map(|name| name.to_string_lossy().into_owned())
    .unwrap_or_default();
    let (text, id, problems) = if size > MAX_THEME_BYTES {
        (
            String::new(),
            fallback_id,
            vec![format!("larger than {} KB", MAX_THEME_BYTES / 1024)],
        )
    } else {
        match fs::read_to_string(path) {
            Ok(text) => match check_theme(&text) {
                Ok(info) => (text, info.id.to_string(), Vec::new()),
                Err(problems) => (text, fallback_id, problems),
            },
            Err(error) => (String::new(), fallback_id, vec![error.to_string()]),
        }
    };
    Some(ThemeFileState {
        id,
        origin,
        path: path.display().to_string(),
        text,
        problems,
    })
}

/// Tells every window that theme files changed.
pub fn changed(app: &AppHandle) {
    if let Err(error) = ThemesChanged.emit(app) {
        log::warn!("could not announce changed themes: {error}");
    }
}

/// The text of the theme `id` when it is a file, for the first paint of a window.
pub fn source_of(app: &AppHandle, id: &str) -> Option<String> {
    if id == DEFAULT_THEME_ID {
        return None;
    }
    app.try_state::<ThemesRuntime>()?.source(id)
}

/// What "Prepare for Submission" writes.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Submission {
    /// The theme file's text.
    pub theme: String,
    /// `README.md`.
    pub readme: String,
    /// `CHANGELOG.md`.
    pub changelog: String,
    /// PNG screenshots as base64 or `data:image/png;base64,` URLs.
    pub screenshots: Vec<String>,
}

/// Where a submission was written.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SubmissionWritten {
    /// The theme's folder.
    pub folder: String,
    /// The line to add under `themes` in `spellbar-marketplace.json`.
    pub entry: String,
}

fn runtime<'a>(state: &'a State<'_, ThemesRuntime>) -> &'a ThemesRuntime {
    state.inner()
}

/// The theme files of the user's themes folder and the installed themes.
#[tauri::command]
pub async fn themes_list(
    state: State<'_, ThemesRuntime>,
) -> Result<Vec<ThemeFileState>, CommandError> {
    Ok(runtime(&state).files())
}

/// The text of the theme `id`, for a window to apply; `null` for themes that ship with the
/// app.
#[tauri::command]
pub async fn themes_source(
    state: State<'_, ThemesRuntime>,
    id: String,
) -> Result<Option<String>, CommandError> {
    Ok(runtime(&state).source(&id))
}

/// Saves a theme to the user's themes folder; `replaces` names the ID it had before.
#[tauri::command]
pub async fn themes_save(
    app: AppHandle,
    state: State<'_, ThemesRuntime>,
    text: String,
    replaces: Option<String>,
) -> Result<ThemeFileState, CommandError> {
    let saved = runtime(&state)
        .save(&text, replaces.as_deref())
        .map_err(CommandError::InvalidArgument)?;
    changed(&app);
    Ok(saved)
}

/// Deletes a theme from the user's themes folder. When it was the theme in use, the default
/// theme takes its place.
#[tauri::command]
pub async fn themes_delete(
    app: AppHandle,
    state: State<'_, ThemesRuntime>,
    id: String,
) -> Result<(), CommandError> {
    runtime(&state)
        .delete(&id)
        .map_err(CommandError::InvalidArgument)?;
    forget_if_in_use(&app, &id);
    changed(&app);
    Ok(())
}

/// Switches to the default theme when `id` is in use and no file of it is left.
pub fn forget_if_in_use(app: &AppHandle, id: &str) {
    let Some(state) = app.try_state::<crate::state::AppState>() else {
        return;
    };
    let in_use = state.settings_runtime().settings().appearance.theme_id == id;
    let still_there = app
        .try_state::<ThemesRuntime>()
        .is_some_and(|themes| themes.source(id).is_some());
    if in_use
        && !still_there
        && let Err(error) =
            crate::settings::change(app, &SettingChange::ThemeId(DEFAULT_THEME_ID.into()))
    {
        log::warn!("could not go back to the default theme: {error}");
    }
}

/// Asks for a theme file to import; its text, or `null` when cancelled.
#[tauri::command]
pub async fn themes_import(
    app: AppHandle,
    window: tauri::WebviewWindow,
) -> Result<Option<String>, CommandError> {
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Import Theme")
        .set_parent(&window)
        .add_filter("Theme", &["json"]);
    if let Ok(dir) = app.path().download_dir() {
        dialog = dialog.set_directory(dir);
    }
    let Some(path) = dialog
        .blocking_pick_file()
        .and_then(|path| path.into_path().ok())
    else {
        return Ok(None);
    };
    let size = fs::metadata(&path)
        .map_err(|error| CommandError::Failed(error.to_string()))?
        .len();
    if size > MAX_THEME_BYTES {
        return Err(CommandError::InvalidArgument(format!(
            "{} is larger than {} KB: not a theme file",
            path.display(),
            MAX_THEME_BYTES / 1024
        )));
    }
    fs::read_to_string(&path)
        .map(Some)
        .map_err(|error| CommandError::Failed(format!("{}: {error}", path.display())))
}

/// Saves a theme's text where the user picks; the path, or `null` when cancelled.
#[tauri::command]
pub async fn themes_export(
    app: AppHandle,
    window: tauri::WebviewWindow,
    text: String,
    file_name: String,
) -> Result<Option<String>, CommandError> {
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Export Theme")
        .set_parent(&window)
        .set_file_name(file_name)
        .add_filter("Theme", &["json"]);
    if let Ok(dir) = app.path().download_dir() {
        dialog = dialog.set_directory(dir);
    }
    let Some(path) = dialog
        .blocking_save_file()
        .and_then(|path| path.into_path().ok())
    else {
        return Ok(None);
    };
    fs::write(&path, text)
        .map_err(|error| CommandError::Failed(format!("{}: {error}", path.display())))?;
    Ok(Some(path.display().to_string()))
}

/// Writes `themes/<id>/` for a pull request to a marketplace: into `folder`, or a folder the
/// user picks when it is `null` (`null` when cancelled).
#[tauri::command]
pub async fn themes_prepare_submission(
    app: AppHandle,
    window: tauri::WebviewWindow,
    submission: Submission,
    folder: Option<String>,
) -> Result<Option<SubmissionWritten>, CommandError> {
    let root = if let Some(folder) = folder.filter(|folder| !folder.trim().is_empty()) {
        PathBuf::from(folder.trim())
    } else {
        let picked = app
            .dialog()
            .file()
            .set_title("Choose the Marketplace Repository")
            .set_parent(&window)
            .blocking_pick_folder()
            .and_then(|path| path.into_path().ok());
        let Some(path) = picked else {
            return Ok(None);
        };
        path
    };
    if !root.is_dir() {
        return Err(CommandError::InvalidArgument(format!(
            "{} is not a folder",
            root.display()
        )));
    }
    ThemesRuntime::prepare_submission(&root, &submission)
        .map(Some)
        .map_err(CommandError::InvalidArgument)
}

/// Picks a color from the screen (COLOR-1's picker); `#rrggbb`, or `null` when cancelled.
#[tauri::command]
pub async fn themes_pick_color(app: AppHandle) -> Result<Option<String>, CommandError> {
    crate::color_picker::pick_from_screen(&app)
        .map(|picked| picked.map(|rgb| format!("#{:02x}{:02x}{:02x}", rgb.r, rgb.g, rgb.b)))
        .map_err(CommandError::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIDNIGHT: &str = include_str!("../../../../themes/spellbar.midnight/theme.json");

    fn mine(id: &str) -> String {
        MIDNIGHT.replace("\"spellbar.midnight\"", &format!("\"{id}\""))
    }

    fn runtime() -> (tempfile::TempDir, ThemesRuntime) {
        let dir = tempfile::tempdir().expect("temp dir");
        let runtime = ThemesRuntime::at(dir.path().join("config"), dir.path().join("data"));
        (dir, runtime)
    }

    #[test]
    fn saves_lists_renames_and_deletes_user_themes() {
        let (_dir, themes) = runtime();
        assert!(themes.files().is_empty());
        let saved = themes.save(&mine("me.night"), None).expect("saved");
        assert_eq!(saved.id, "me.night");
        assert_eq!(saved.origin, ThemeOrigin::User);
        assert!(saved.path.ends_with("me.night.json"));
        assert_eq!(
            themes.source("me.night").as_deref(),
            Some(mine("me.night").as_str())
        );

        // Saving under a new ID replaces the old file.
        themes
            .save(&mine("me.midnight"), Some("me.night"))
            .expect("renamed");
        let ids: Vec<String> = themes.files().into_iter().map(|file| file.id).collect();
        assert_eq!(ids, ["me.midnight"]);

        themes.delete("me.midnight").expect("deleted");
        assert!(themes.files().is_empty());
        assert!(themes.delete("me.midnight").is_err());
    }

    #[test]
    fn refuses_themes_that_cannot_be_used_and_reserved_ids() {
        let (_dir, themes) = runtime();
        let reserved = themes.save(MIDNIGHT, None).expect_err("reserved");
        assert!(reserved.contains("me.midnight"), "{reserved}");
        let unreadable = mine("me.dim").replace("#e6edff", "#1a1f30");
        let error = themes.save(&unreadable, None).expect_err("unreadable");
        assert!(error.starts_with("colors.dark.text: contrast"), "{error}");
    }

    #[test]
    fn user_themes_come_before_installed_ones_and_broken_files_say_why() {
        let (dir, themes) = runtime();
        let installed = dir.path().join("data/acme.midnight");
        fs::create_dir_all(&installed).expect("folder");
        fs::write(installed.join(THEME_FILE), mine("acme.midnight")).expect("installed");
        fs::create_dir_all(dir.path().join("config")).expect("folder");
        fs::write(dir.path().join("config/broken.json"), "{").expect("broken");
        fs::write(
            dir.path().join("config/acme.midnight.json"),
            mine("acme.midnight").replace("Midnight", "My Midnight"),
        )
        .expect("user copy");
        let files = themes.files();
        let summary: Vec<(String, ThemeOrigin, bool)> = files
            .iter()
            .map(|file| (file.id.clone(), file.origin, file.problems.is_empty()))
            .collect();
        assert_eq!(
            summary,
            [
                ("acme.midnight".into(), ThemeOrigin::User, true),
                ("broken".into(), ThemeOrigin::User, false),
                ("acme.midnight".into(), ThemeOrigin::Installed, true),
            ]
        );
        assert!(
            themes
                .source("acme.midnight")
                .is_some_and(|text| text.contains("My Midnight"))
        );
        assert_eq!(themes.source("broken"), None);
    }

    #[test]
    fn prepares_a_submission_folder() {
        let dir = tempfile::tempdir().expect("temp dir");
        let png = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\nrest")
        );
        let submission = Submission {
            theme: mine("acme.midnight"),
            readme: "# Midnight\n".into(),
            changelog: "# Changelog\n\n## 1.0.0\n".into(),
            screenshots: vec![png.clone(), png],
        };
        let written = ThemesRuntime::prepare_submission(dir.path(), &submission).expect("written");
        let folder = dir.path().join("themes").join("acme.midnight");
        assert_eq!(written.folder, folder.display().to_string());
        assert_eq!(
            written.entry,
            r#"{ "id": "acme.midnight", "source": "themes/acme.midnight" }"#
        );
        for file in [
            "theme.json",
            "README.md",
            "CHANGELOG.md",
            "metadata/screenshot-1.png",
            "metadata/screenshot-2.png",
        ] {
            assert!(folder.join(file).is_file(), "{file}");
        }
        let bad = Submission {
            screenshots: vec!["bm90IGEgcG5n".into()],
            ..submission
        };
        assert!(ThemesRuntime::prepare_submission(dir.path(), &bad).is_err());
    }
}
