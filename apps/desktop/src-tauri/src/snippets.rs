//! Snippets in the desktop app: their file, inserting into other applications, file dialogs
//! and text expansion.

use std::path::PathBuf;
use std::sync::Arc;

use spellbar_builtins::clipboard::ClipboardService;
use spellbar_builtins::snippets::{Expander, SnippetHost, SnippetStore, Snippets};
use spellbar_config::{FileWatch, UserFile};
use spellbar_core::{Icon, SearchEngine, ViewController};
use spellbar_platform::insert::{InsertOptions, insert_text};
use spellbar_platform::keyboard::Injector;
use spellbar_platform::selection::{Fallback, selected_text};
use tauri::{AppHandle, Manager};

use crate::dialogs::DesktopDialogs;
use crate::ipc::PresentedView;
use crate::output::Output;
use crate::state::AppState;
use crate::{bar, hud};

/// Name of the snippets file in the app's config folder.
const SNIPPETS_FILE: &str = "snippets.toml";

/// Snippets as the app runs them. Dropping it stops following the file.
pub struct SnippetsRuntime {
    /// Expands keywords; feed it the key events of the app's keyboard watch.
    pub expander: Arc<Expander>,
    /// The snippets, for `{snippet}` placeholders elsewhere.
    pub store: Arc<SnippetStore>,
    _file_watch: Option<FileWatch>,
}

/// Opens the snippets file and registers the snippet providers. Text expansion runs once
/// the runtime's expander gets key events.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    output: Arc<Output>,
    clipboard: Option<Arc<ClipboardService>>,
) -> Result<SnippetsRuntime, Box<dyn std::error::Error>> {
    let path = snippets_path()?;
    let store = SnippetStore::open(UserFile::new(path));
    // The settings window's editor and counts follow the file, hand edits included.
    let handle = app.clone();
    store.on_change(move || crate::settings::ipc::commands_changed(&handle));
    let file_watch = store
        .watch()
        .inspect_err(|error| log::warn!("not watching the snippets file: {error}"))
        .ok();
    let host = Arc::new(DesktopHost {
        app: app.clone(),
        output,
    });
    let snippets = Snippets::new(Arc::clone(&store), host, clipboard);
    engine.register(Arc::new(
        spellbar_builtins::snippets::SnippetsProvider::new(&snippets),
    ));
    engine.register(Arc::new(spellbar_builtins::snippets::commands(
        &snippets,
        Arc::new(DesktopDialogs::new(app)),
    )));
    Ok(SnippetsRuntime {
        expander: Arc::new(Expander::new(snippets)),
        store,
        _file_watch: file_watch,
    })
}

fn snippets_path() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = crate::paths::config_dir()?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(SNIPPETS_FILE))
}

/// Carries out what snippets ask of the app.
struct DesktopHost {
    app: AppHandle,
    output: Arc<Output>,
}

impl SnippetHost for DesktopHost {
    fn hide_bar(&self) {
        bar::hide(&self.app);
    }

    fn show_hud(&self, message: &str) {
        hud::show(&self.app, message);
    }

    fn show_failure(&self, message: &str) {
        hud::show_failure(&self.app, message);
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        self.output.copy_text(text)
    }

    fn insert(&self, text: &str, caret: Option<usize>) -> Result<(), String> {
        let options = InsertOptions {
            caret,
            ..InsertOptions::default()
        };
        insert_text(text, &options).map_err(|error| error.to_string())
    }

    fn selection(&self) -> Option<String> {
        selected_text(Fallback::CopyShortcut)
            .inspect_err(|error| log::warn!("could not read the selected text: {error}"))
            .ok()
            .flatten()
    }

    fn delete_backwards(&self, count: usize) -> Result<(), String> {
        Injector::new()
            .and_then(|injector| injector.send_backspaces(count))
            .map_err(|error| error.to_string())
    }

    fn show_view(&self, view: Box<dyn ViewController>) {
        let state = self.app.state::<AppState>();
        let view = state.engine.views().open(view);
        bar::present(
            &self.app,
            PresentedView {
                view,
                icon: Icon::Glyph {
                    name: "text".into(),
                },
            },
        );
    }

    fn has_focus(&self) -> bool {
        bar::app_has_focus(&self.app)
    }
}
