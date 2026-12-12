//! Native file dialogs for commands, attached to the bar. The bar stays open while one shows.

use std::path::PathBuf;

use spellbar_builtins::dialogs::FileDialogs;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};

use crate::bar;

/// Open, save and folder dialogs.
pub struct DesktopDialogs {
    app: AppHandle,
}

impl DesktopDialogs {
    /// Dialogs for `app`'s bar.
    pub fn new(app: &AppHandle) -> Self {
        Self { app: app.clone() }
    }

    /// A file dialog attached to the bar that starts in the user's documents folder.
    fn dialog(&self, title: &str) -> FileDialogBuilder<tauri::Wry> {
        let mut dialog = self.app.dialog().file().set_title(title);
        if let Some(window) = self.app.get_webview_window(bar::LABEL) {
            dialog = dialog.set_parent(&window);
        }
        let paths = self.app.path();
        if let Ok(folder) = paths.document_dir().or_else(|_| paths.home_dir()) {
            dialog = dialog.set_directory(folder);
        }
        dialog
    }
}

impl FileDialogs for DesktopDialogs {
    fn pick_file(&self, title: &str, extensions: &[&str]) -> Option<PathBuf> {
        let _open = bar::hold_open(&self.app);
        self.dialog(title)
            .add_filter("Snippets", extensions)
            .blocking_pick_file()
            .and_then(|path| path.into_path().ok())
    }

    fn save_file(&self, title: &str, default_name: &str) -> Option<PathBuf> {
        let _open = bar::hold_open(&self.app);
        self.dialog(title)
            .set_file_name(default_name)
            .blocking_save_file()
            .and_then(|path| path.into_path().ok())
    }

    fn pick_folder(&self, title: &str) -> Option<PathBuf> {
        let _open = bar::hold_open(&self.app);
        // Folders of scripts and projects usually live in the home folder.
        let mut dialog = self.dialog(title);
        if let Ok(home) = self.app.path().home_dir() {
            dialog = dialog.set_directory(home);
        }
        dialog
            .blocking_pick_folder()
            .and_then(|path| path.into_path().ok())
    }
}
