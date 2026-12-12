//! Native file dialogs, which the app provides to commands that import, export or add
//! folders.

use std::path::PathBuf;

/// Native file dialogs. Each call blocks until the user answers; call it off the UI thread.
pub trait FileDialogs: Send + Sync {
    /// Asks for a file to open; `None` when the user cancels.
    fn pick_file(&self, title: &str, extensions: &[&str]) -> Option<PathBuf>;
    /// Asks where to save a file; `None` when the user cancels.
    fn save_file(&self, title: &str, default_name: &str) -> Option<PathBuf>;
    /// Asks for a folder; `None` when the user cancels.
    fn pick_folder(&self, title: &str) -> Option<PathBuf>;
}
